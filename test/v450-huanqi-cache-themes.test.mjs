import test from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import http from 'node:http';
import os from 'node:os';
import path from 'node:path';
import vm from 'node:vm';
import { Readable } from 'node:stream';
import { fileURLToPath } from 'node:url';

import { SessionStore } from '../src/session/store.mjs';
import { FRAME } from '../src/session/frame.mjs';
import {
  compactNativeSession,
  compactNativeSessionAsync,
} from '../src/agent/context-manager.mjs';
import { handleHuanqiRoutes } from '../src/web/routes/huanqi-routes.mjs';
import {
  LlmClient,
  appendTailToOpenAIMessages,
  computeCacheBoundaryDiagnostics,
  readCacheBoundaryMeta,
} from '../src/llm/client.mjs';
import { buildRuntimeTail, readRuntimeTailMeta } from '../src/agent/runtime-tail.mjs';
import {
  defaultOverrides,
  sanitizeOverrides,
  normalizeP3rCastId,
  sanitizeP3rWallpaperSlug,
  readThemeState,
  listThemes,
  handleThemesApi,
} from '../src/web/themes.mjs';
import {
  autoHuanqi,
  handleContextApi,
  setHostScanner,
  setIntervener,
  setHuanqiRunsFile,
} from '../src/adapters/context-http.mjs';

const HERE = path.dirname(fileURLToPath(import.meta.url));
const REPO_ROOT = path.resolve(HERE, '..');

function makeTmpDir(prefix) {
  return fs.mkdtempSync(path.join(os.tmpdir(), prefix));
}

function rmDir(dir) {
  try { fs.rmSync(dir, { recursive: true, force: true }); } catch { /* ignore */ }
}

function makeMockReq(method, url, body = null) {
  const chunks = body != null ? [Buffer.from(JSON.stringify(body), 'utf8')] : [];
  const r = Readable.from(chunks);
  r.method = method;
  r.url = url;
  r.headers = { 'content-type': 'application/json' };
  r.socket = { remoteAddress: '127.0.0.1' };
  return r;
}

function makeMockRes() {
  return {
    status: 0,
    headers: {},
    body: null,
    writeHead(s, h) {
      this.status = s;
      Object.assign(this.headers, h || {});
    },
    end(b) {
      this.body = b;
    },
    json() {
      return this.body ? JSON.parse(Buffer.isBuffer(this.body) ? this.body.toString('utf8') : String(this.body)) : null;
    },
  };
}

function startMockOpenAIServer(handler) {
  return new Promise((resolve, reject) => {
    const requests = [];
    const srv = http.createServer(async (req, res) => {
      let raw = '';
      for await (const c of req) raw += c;
      let body = {};
      try { body = JSON.parse(raw || '{}'); } catch { body = {}; }
      requests.push(body);
      handler(req, res, body, requests.length - 1);
    });
    srv.on('error', reject);
    srv.listen(0, '127.0.0.1', () => {
      resolve({
        url: 'http://127.0.0.1:' + srv.address().port,
        requests,
        close: () => {
          srv.closeAllConnections?.();
          return new Promise((r) => srv.close(() => r()));
        },
      });
    });
  });
}

function extractShellHuanqiFeedbackHelper() {
  const html = fs.readFileSync(path.join(REPO_ROOT, 'src', 'web', 'shell.html'), 'utf8');
  const start = html.indexOf('const HUANQI_FIDELITY_REASON_LABELS =');
  assert.ok(start >= 0, 'shell.html 必须包含 HUANQI_FIDELITY_REASON_LABELS');
  const end = html.indexOf('async function triggerHuanqiCompact()', start);
  assert.ok(end > start, 'shell.html 必须包含 triggerHuanqiCompact()');
  const snippet = html.slice(start, end);
  const sandbox = {
    formatNum: (n) => String(n),
    fmtCompactTokens: (n) => `${n}`,
  };
  vm.runInNewContext(`${snippet}\nthis.__exported = formatHuanqiCompactFeedback;`, sandbox);
  assert.equal(typeof sandbox.__exported, 'function');
  return { html, formatHuanqiCompactFeedback: sandbox.__exported };
}

// ─── 1. 换气保真拦截返回字段（force 不可绕过 + dryRun/正式一致） ──────────────

test('1. 换气保真拦截：force 无法绕过，dryRun 与正式调用均返回完整结构化字段且绝不落盘', () => {
  const dir = makeTmpDir('as-v450-fidelity-block-');
  const store = new SessionStore(dir);
  try {
    const sid = store.create(dir, 'fidelity-block-fixture').id;
    for (let i = 0; i < 24; i++) {
      store.append(sid, FRAME.USER, {
        text: `必须保留模块 src/mod/item-${i}.mjs，延迟预算 latency_${i} = ${100 + i}ms，错误码 ERR_BLOCK_${i}。`,
      });
      store.append(sid, FRAME.ASSISTANT, { text: `已记录条目 ${i}。` });
    }
    const framesBefore = store.load(sid).frames;
    const opts = {
      store,
      sessionId: sid,
      reason: 'manual-lung-huanqi',
      force: true,
      ratio: 0.5,
      keepTailFrames: 6,
      checkpointOpts: { maxRestoreAnchors: 1, minRetention: 1 },
    };

    const dry = compactNativeSession({ ...opts, dryRun: true });
    assert.equal(dry.ok, true);
    assert.equal(dry.dryRun, true);
    assert.equal(dry.compacted, false);
    assert.equal(dry.wouldCommit, false);
    assert.equal(dry.skippedReason, 'fidelity-blocked');
    assert.equal(dry.savedTokens, 0);
    assert.ok(dry.fidelityBlockDetails && dry.fidelityBlockDetails.blocked === true);
    assert.ok(Array.isArray(dry.fidelityBlockDetails.reasons) && dry.fidelityBlockDetails.reasons.length > 0);
    assert.deepEqual(store.load(sid).frames, framesBefore, 'dryRun 绝不落盘');

    const live = compactNativeSession({ ...opts, dryRun: false });
    assert.equal(live.ok, true);
    assert.equal(live.dryRun, false);
    assert.equal(live.compacted, false);
    assert.equal(live.wouldCommit, false);
    assert.equal(live.skippedReason, 'fidelity-blocked');
    assert.equal(live.savedTokens, 0);
    assert.ok(live.fidelityBlockDetails && live.fidelityBlockDetails.blocked === true);
    assert.ok(live.fidelityBlockDetails.adaptiveFallback);
    assert.equal(live.fidelityBlockDetails.adaptiveFallback.used, false);
    assert.deepEqual(store.load(sid).frames, framesBefore, 'fidelity-blocked 绝不落盘');
  } finally {
    store.closeAll();
    rmDir(dir);
  }
});

// ─── 2. 安全边界自动缩小批次分段尝试（含工具调用配对、条件原文、纠正记录与二次压缩） ──

test('2. 换气按安全边界自动缩小批次：整批保真未通过时自动缩小，保护工具配对/条件原文/纠正记录且支持二次压缩', async () => {
  const dir = makeTmpDir('as-v450-adaptive-batch-');
  const store = new SessionStore(dir);
  try {
    const sid = store.create(dir, 'adaptive-batch-fixture').id;
    // 前段（可安全保真压缩的冗长讨论 + 条件原文 + 纠正记录 + 工具调用配对）
    const p1 = store.append(sid, FRAME.USER, {
      text: '端口为 8210。',
    });
    store.append(sid, FRAME.ASSISTANT, {
      text: '收到初始端口配置说明。' + '这里是冗长的早期架构背景排查日志与详细说明。'.repeat(18),
    });
    store.append(sid, FRAME.USER, {
      text: `更正 #seq=${p1.seq} 端口为 8123。`,
    });
    store.append(sid, FRAME.USER, {
      text: '必须保留灰度开关，禁止跳过只读门禁。' + '补充背景讨论说明。'.repeat(16),
    });
    store.append(sid, FRAME.TOOL_CALL, {
      callId: 'call_pair_1',
      name: 'read_file',
      args: { path: 'docs/plan.md' },
    });
    store.append(sid, FRAME.TOOL_RESULT, {
      callId: 'call_pair_1',
      name: 'read_file',
      ok: true,
      content: '规划文档详细输出内容。'.repeat(40),
    });
    store.append(sid, FRAME.ASSISTANT, {
      text: '已完成首轮核查。' + '详细总结早期排查过程与结论说明。'.repeat(20),
    });
    for (let i = 0; i < 6; i++) {
      store.append(sid, FRAME.USER, {
        text: `第 ${i + 1} 轮普通背景讨论：` + '这里记录一般性过程描述与非关键叙述内容。'.repeat(18),
      });
      store.append(sid, FRAME.ASSISTANT, {
        text: `第 ${i + 1} 轮回复说明：` + '继续推进当前普通文档整理步骤。'.repeat(18),
      });
    }
    // 中段（放入大量密集关键约束，使整批 50% 在 maxRestoreAnchors=6 下必然保真拦截）
    for (let j = 0; j < 26; j++) {
      store.append(sid, FRAME.USER, {
        text: `必须保留 src/core/unit_${j}.mjs 且不得修改阈值 metric_${j} = ${200 + j}ms，错误码 ERR_OVERFLOW_${j}。`,
      });
      store.append(sid, FRAME.ASSISTANT, {
        text: `已登记密集约束 ${j}。`,
      });
    }
    // 热尾
    for (let k = 0; k < 6; k++) {
      store.append(sid, FRAME.USER, { text: `热尾最新问答 ${k}` });
      store.append(sid, FRAME.ASSISTANT, { text: `热尾最新答复 ${k}` });
    }

    const beforeCount = store.load(sid).frames.length;
    const baseOpts = {
      store,
      sessionId: sid,
      reason: 'manual-lung-huanqi',
      force: true,
      ratio: 0.75,
      keepTailFrames: 6,
      checkpointOpts: { maxRestoreAnchors: 6 },
    };

    // 关闭自适应缩小批次时，整批 75% 必然触发 fidelity-blocked
    const blockedWithoutFallback = compactNativeSession({
      ...baseOpts,
      dryRun: true,
      checkpointOpts: { maxRestoreAnchors: 6, adaptiveBatchFallback: false },
    });
    assert.equal(blockedWithoutFallback.wouldCommit, false);
    assert.equal(blockedWithoutFallback.skippedReason, 'fidelity-blocked');
    assert.equal(blockedWithoutFallback.savedTokens, 0);

    // 开启默认自适应安全批次缩小：dryRun 应准确预测 wouldCommit=true 且不写盘
    const dryRes = compactNativeSession({ ...baseOpts, dryRun: true });
    assert.equal(dryRes.ok, true);
    assert.equal(dryRes.dryRun, true);
    assert.equal(dryRes.compacted, false);
    assert.equal(dryRes.wouldCommit, true);
    assert.equal(dryRes.skippedReason, null);
    assert.equal(dryRes.fidelityBlockDetails, null);
    assert.ok(dryRes.savedTokens > 0, `dryRun 缩小批次后应真实节省正数 tokens，实际=${dryRes.savedTokens}`);
    assert.ok(dryRes.adaptiveFallback && dryRes.adaptiveFallback.used === true);
    assert.ok(dryRes.adaptiveFallback.finalCut < dryRes.adaptiveFallback.initialCut);
    assert.equal(store.load(sid).frames.length, beforeCount, 'dryRun 绝不修改帧日志');

    // 正式执行压缩：应成功落盘，保存条件原文与更正后的端口 8123（不还原已作废 8210），且不拆散 TOOL_CALL/TOOL_RESULT
    const liveRes = compactNativeSession({ ...baseOpts, dryRun: false });
    assert.equal(liveRes.ok, true);
    assert.equal(liveRes.compacted, true);
    assert.equal(liveRes.wouldCommit, true);
    assert.equal(liveRes.skippedReason, null);
    assert.equal(liveRes.fidelityBlockDetails, null);
    assert.ok(liveRes.savedTokens > 0);
    assert.ok(liveRes.adaptiveFallback && liveRes.adaptiveFallback.used === true);

    const allFramesAfter = store.load(sid).frames;
    const summaryFrame = allFramesAfter.find((f) => f.seq === liveRes.summarySeq);
    assert.ok(summaryFrame && summaryFrame.type === 'summary');
    assert.match(summaryFrame.text, /必须保留灰度开关/, '条件原文必须完整保留');
    assert.match(summaryFrame.text, /8123/, '更正后的端口必须保留');
    assert.doesNotMatch(summaryFrame.text, /\b8210\b/, '已作废旧端口绝不可复活');

    // 验证切点两侧工具调用配对完整
    const compactedSlice = allFramesAfter.filter((f) => f.seq >= liveRes.coveredFromSeq && f.seq <= liveRes.coveredToSeq);
    const tailSlice = allFramesAfter.filter((f) => f.seq >= liveRes.tailStartSeq && f.seq < liveRes.summarySeq);
    if (tailSlice.length > 0) {
      assert.notEqual(tailSlice[0].type, FRAME.TOOL_RESULT, '热尾首帧绝不能是孤立 TOOL_RESULT');
    }
    const compactedCallIds = new Set(compactedSlice.filter((f) => f.type === FRAME.TOOL_CALL && f.callId).map((f) => f.callId));
    for (const tf of tailSlice) {
      if (tf.type === FRAME.TOOL_RESULT && tf.callId) {
        assert.equal(compactedCallIds.has(tf.callId), false, '被压缩段与热尾之间绝不能拆散 TOOL_CALL/TOOL_RESULT');
      }
    }

    // 追加新一轮并触发异步二次压缩：验证二次压缩仍可回查首轮原话帧并通过保真
    for (let m = 0; m < 6; m++) {
      store.append(sid, FRAME.USER, { text: `第二阶段普通推进 ${m}：` + '常规说明记录。'.repeat(16) });
      store.append(sid, FRAME.ASSISTANT, { text: `第二阶段回复 ${m}：` + '常规回复内容。'.repeat(16) });
    }
    const secondRes = await compactNativeSessionAsync({
      store,
      sessionId: sid,
      reason: 'second-pass',
      force: true,
      ratio: 0.4,
      keepTailFrames: 6,
      checkpointOpts: { modelFill: false, maxRestoreAnchors: 16 },
    });
    assert.equal(secondRes.ok, true);
    assert.equal(typeof secondRes.wouldCommit, 'boolean');
    assert.ok(secondRes.compacted === true || secondRes.skippedReason === 'fidelity-blocked');
    if (secondRes.compacted) {
      assert.equal(secondRes.fidelity.pass, true);
      assert.ok(secondRes.savedTokens >= 0);
    }
  } finally {
    store.closeAll();
    rmDir(dir);
  }
});

// ─── 3. 并行工具调用配对安全切点校验 ──────────────────────────────────────────

test('3. 工具调用配对边界保护：并行 TOOL_CALL/TOOL_RESULT 组绝不被切点拆散', () => {
  const dir = makeTmpDir('as-v450-tool-pair-');
  const store = new SessionStore(dir);
  try {
    const sid = store.create(dir, 'tool-pair-fixture').id;
    store.append(sid, FRAME.USER, { text: '开场讨论内容。'.repeat(20) });
    store.append(sid, FRAME.ASSISTANT, { text: '开场答复内容。'.repeat(20) });
    store.append(sid, FRAME.TOOL_CALL, { callId: 'parallel_1', name: 'read_file', args: { path: 'a.txt' } });
    store.append(sid, FRAME.TOOL_CALL, { callId: 'parallel_2', name: 'read_file', args: { path: 'b.txt' } });
    store.append(sid, FRAME.TOOL_RESULT, { callId: 'parallel_1', name: 'read_file', ok: true, content: 'A'.repeat(200) });
    store.append(sid, FRAME.TOOL_RESULT, { callId: 'parallel_2', name: 'read_file', ok: true, content: 'B'.repeat(200) });
    store.append(sid, FRAME.ASSISTANT, { text: '已读取两个文件。' });
    store.append(sid, FRAME.USER, { text: '继续下一步。' });
    store.append(sid, FRAME.ASSISTANT, { text: '好的。' });

    // totalActive=9, ratio=0.35 -> desiredCut=4（恰好落在 parallel_2 与 TOOL_RESULT(parallel_1) 之间）
    const dry = compactNativeSession({
      store,
      sessionId: sid,
      force: true,
      dryRun: true,
      ratio: 0.35,
      keepTailFrames: 2,
    });
    assert.equal(dry.ok, true);
    const frames = store.load(sid).frames.filter((f) => f.type !== FRAME.SESSION);
    const compacted = frames.filter((f) => f.seq <= dry.coveredToSeq);
    const tail = frames.filter((f) => f.seq >= dry.tailStartSeq);
    assert.notEqual(tail[0].type, FRAME.TOOL_RESULT);
    const headIds = new Set(compacted.filter((f) => f.type === FRAME.TOOL_CALL).map((f) => f.callId));
    for (const tf of tail) {
      if (tf.type === FRAME.TOOL_RESULT) {
        assert.equal(headIds.has(tf.callId), false, `callId=${tf.callId} 不得跨切点分裂`);
      }
    }
  } finally {
    store.closeAll();
    rmDir(dir);
  }
});

// ─── 4. /api/context/huanqi 路由与 shell.html 拒绝文案不误报「整理完成」 ────────

test('4. huanqi-routes.mjs 与 shell.html：保真拦截时绝不误报「整理完成」，直白展示未保存/原因/释放 0 tokens', async () => {
  const dir = makeTmpDir('as-v450-huanqi-route-');
  const store = new SessionStore(dir);
  try {
    const sid = store.create(dir, 'route-fidelity-block').id;
    // 构造同槽位未消解冲突（8210 vs 9999 无更正指令），触发 unresolved_binding 保真硬拦截
    store.append(sid, FRAME.USER, { text: '端口为 8210。' });
    store.append(sid, FRAME.ASSISTANT, { text: '好的，记录 8210。' });
    store.append(sid, FRAME.USER, { text: '端口为 9999。' });
    store.append(sid, FRAME.ASSISTANT, { text: '好的，记录 9999。' });
    for (let i = 0; i < 14; i++) {
      store.append(sid, FRAME.USER, { text: `后续补充消息 ${i}` });
      store.append(sid, FRAME.ASSISTANT, { text: `后续答复 ${i}` });
    }

    const req = makeMockReq('POST', '/api/context/huanqi', {
      sessionId: sid,
      reason: 'manual-lung-huanqi',
      force: true,
      keepTailFrames: 4,
      ratio: 0.5,
    });
    const res = makeMockRes();
    const handled = await handleHuanqiRoutes(req, res, new URL('http://127.0.0.1/api/context/huanqi'), {
      config: { context: {}, llm: { maxTokens: 4096 } },
      llm: null,
      store,
      loop: {},
      tools: null,
      json: (r, status, payload) => {
        r.writeHead(status, { 'Content-Type': 'application/json' });
        r.end(JSON.stringify(payload));
      },
      readBody: async () => ({
        sessionId: sid,
        reason: 'manual-lung-huanqi',
        force: true,
        keepTailFrames: 4,
        ratio: 0.5,
      }),
      isLoopbackReq: () => true,
      readonlyEnabled: () => false,
      rejection: () => ({ ok: false, code: 'SOUL_READONLY' }),
    });
    assert.equal(handled, true);
    assert.equal(res.status, 200);
    const body = res.json();
    assert.equal(body.ok, true);
    assert.equal(body.compacted, false);
    assert.equal(body.wouldCommit, false);
    assert.equal(body.skipped, true);
    assert.equal(body.skippedReason, 'fidelity-blocked');
    assert.equal(body.savedTokens, 0);
    assert.equal(body.pagedOutRecorded, 0);
    assert.ok(body.fidelityBlockDetails && body.fidelityBlockDetails.blocked === true);
    assert.match(body.message, /未保存/);
    assert.match(body.message, /保真保护拦截/);
    assert.match(body.message, /0 tokens/);
    assert.doesNotMatch(body.message, /整理完成/);

    // 直接实测 shell.html 中的 formatHuanqiCompactFeedback 分支
    const { formatHuanqiCompactFeedback } = extractShellHuanqiFeedbackHelper();
    const blockedFb = formatHuanqiCompactFeedback(body);
    assert.equal(blockedFb.kind, 'warn');
    assert.equal(blockedFb.shouldReloadSession, false);
    assert.match(blockedFb.text, /未保存/);
    assert.match(blockedFb.text, /保真保护拦截/);
    assert.match(blockedFb.text, /0 tokens/);
    assert.doesNotMatch(blockedFb.text, /整理完成/);

    // 即使后端未传 skipped=true，仅传 ok:true, compacted:false, skippedReason:'fidelity-blocked' 也绝不误报
    const rawBlockedFb = formatHuanqiCompactFeedback({
      ok: true,
      compacted: false,
      skippedReason: 'fidelity-blocked',
      savedTokens: 0,
      fidelityBlockDetails: { reasons: ['condition_missing', 'conflicts_detected'] },
    });
    assert.equal(rawBlockedFb.kind, 'warn');
    assert.equal(rawBlockedFb.shouldReloadSession, false);
    assert.match(rawBlockedFb.text, /关键条件原文缺失/);
    assert.match(rawBlockedFb.text, /摘要与原文存在冲突/);
    assert.match(rawBlockedFb.text, /0 tokens/);
    assert.doesNotMatch(rawBlockedFb.text, /整理完成/);

    const minFramesFb = formatHuanqiCompactFeedback({
      ok: true,
      compacted: false,
      skippedReason: 'below-min-frames',
      savedTokens: 0,
    });
    assert.match(minFramesFb.text, /未保存/);
    assert.match(minFramesFb.text, /0 tokens/);
    assert.doesNotMatch(minFramesFb.text, /整理完成/);

    const okFb = formatHuanqiCompactFeedback({
      ok: true,
      compacted: true,
      compactedFrames: 18,
      keptTailFrames: 12,
      savedTokens: 3200,
    });
    assert.equal(okFb.kind, 'ok');
    assert.equal(okFb.shouldReloadSession, true);
    assert.match(okFb.text, /换气整理完成/);
    assert.match(okFb.text, /折叠 18 帧/);
    assert.match(okFb.text, /保留 12 帧/);
  } finally {
    store.closeAll();
    rmDir(dir);
  }
});

// ─── 5. Issue #80: runtime tail 缓存边界诊断与稳定前缀边界保护选项 ─────────────

test('5. Issue #80: client.mjs 结构化缓存边界诊断（无正文/无密钥泄露）与稳定前缀边界保护', async () => {
  const SECRET_PROMPT = '绝密提示词正文_DO_NOT_LEAK_BODY';
  const SECRET_TAIL = '临时包尾运行态_DO_NOT_LEAK_TAIL';
  const MOCK_KEY = 'mock-secret-key-do-not-leak-0000';
  const tail1 = buildRuntimeTail([{ id: 'runtime-state', text: SECRET_TAIL + ' step-1' }]);
  const tail2 = buildRuntimeTail([{ id: 'runtime-state', text: SECRET_TAIL + ' step-2' }]);
  const tools = [
    { type: 'function', function: { name: 'inspect_log', description: '读日志', parameters: { type: 'object', properties: { p: { type: 'string' } } } } },
  ];

  const step1Body = [
    { role: 'system', content: '固定系统人设与规则：' + SECRET_PROMPT },
    { role: 'user', content: '帮我检查服务状态：' + SECRET_PROMPT },
  ];
  const step2Body = [
    ...step1Body,
    {
      role: 'assistant',
      content: '',
      tool_calls: [{ id: 'tc_1', type: 'function', function: { name: 'inspect_log', arguments: '{"p":"app.log"}' } }],
    },
    { role: 'tool', tool_call_id: 'tc_1', content: 'ok: healthy' },
  ];

  // A) 直接测试 appendTailToOpenAIMessages 的三种边界模式
  const defMsgs = step1Body.map((m) => ({ ...m }));
  const defPlace = appendTailToOpenAIMessages(defMsgs, tail1.text);
  assert.equal(defPlace.mode, 'merged-text');
  assert.equal(defPlace.boundaryProtected, false);
  assert.equal(defMsgs.length, 2);

  const partMsgs = step1Body.map((m) => ({ ...m }));
  const partPlace = appendTailToOpenAIMessages(partMsgs, tail1.text, { tailBoundaryMode: 'part' });
  assert.equal(partPlace.mode, 'boundary-part');
  assert.equal(partPlace.boundaryProtected, true);
  assert.equal(partPlace.stablePrefixEndIndex, 1);
  assert.equal(partPlace.stablePrefixPartIndex, 0);
  assert.equal(partMsgs.length, 2, 'part 模式不产生连续两条 user');
  assert.ok(Array.isArray(partMsgs[1].content) && partMsgs[1].content.length === 2);
  assert.equal(partMsgs[1].content[0].text, step1Body[1].content, '稳定用户正文块逐字节不变');
  assert.equal(partMsgs[1].content[1].text, tail1.text, '临时包尾位于独立末尾块');

  const sepMsgs = step1Body.map((m) => ({ ...m }));
  const sepPlace = appendTailToOpenAIMessages(sepMsgs, tail1.text, { preserveStablePrefixBoundary: true });
  assert.equal(sepPlace.mode, 'boundary-message');
  assert.equal(sepPlace.boundaryProtected, true);
  assert.equal(sepPlace.stablePrefixEndIndex, 1);
  assert.equal(sepMsgs.length, 3);
  assert.deepEqual(sepMsgs[1], step1Body[1], 'separate-message 模式不污染历史 user 帧');
  assert.deepEqual(sepMsgs[2], { role: 'user', content: tail1.text });

  // B) 端到端 mock OpenAI 服务对照：默认模式 vs 稳定前缀边界保护模式 + cached_tokens 对照
  let callNum = 0;
  const srv = await startMockOpenAIServer((_req, res) => {
    callNum += 1;
    const cached = callNum % 2 === 0 ? (callNum <= 2 ? 400 : 980) : 0;
    res.writeHead(200, { 'Content-Type': 'application/json' });
    res.end(JSON.stringify({
      choices: [{ message: { role: 'assistant', content: 'ok' } }],
      usage: {
        prompt_tokens: 1200,
        completion_tokens: 20,
        total_tokens: 1220,
        prompt_tokens_details: { cached_tokens: cached },
      },
    }));
  });

  try {
    // 1. 默认模式（保持向后兼容）：诊断准确捕捉 merged-text 导致 wire 前缀比稳定正文前缀短
    const cliDefault = new LlmClient({
      provider: 'openai',
      protocol: 'openai',
      baseUrl: srv.url,
      apiKey: MOCK_KEY,
      model: 'gpt-4o-mini',
      stream: false,
    });
    const builtDefault = cliDefault.buildOpenAIBody(step1Body, tools, cliDefault.resolveProfile({ runtimeTail: tail1 }));
    assert.equal(readRuntimeTailMeta(builtDefault).mode, 'merged-text');
    assert.equal(JSON.stringify(builtDefault).includes('prefixFingerprint'), false, '诊断元数据不可随报文外发');
    const builtDiag = readCacheBoundaryMeta(builtDefault);
    assert.ok(builtDiag && builtDiag.stablePrefix.prefixFingerprint);
    assert.equal(JSON.stringify(builtDiag).includes(SECRET_PROMPT), false, '诊断绝不泄露正文');
    assert.equal(JSON.stringify(builtDiag).includes(SECRET_TAIL), false, '诊断绝不泄露包尾文本');

    await cliDefault.chat(step1Body, tools, null, { runtimeTail: tail1 });
    await cliDefault.chat(step2Body, tools, null, { runtimeTail: tail2 });
    const dDefault = cliDefault.getCacheBoundaryDiagnostics();
    assert.deepEqual(dDefault.roleSequence, ['system', 'user', 'assistant', 'tool', 'user']);
    assert.equal(dDefault.prefixContinuity.hasPrevious, true);
    assert.equal(dDefault.prefixContinuity.longestCommonStableMessages, 2);
    assert.equal(dDefault.prefixContinuity.longestCommonWireMessages, 1, '默认 merged-text 合并会破坏第 2 条 user 的线上前缀匹配');
    assert.equal(dDefault.prefixContinuity.tailDisruptedWirePrefix, true);
    assert.equal(dDefault.cacheUsage.status, 'available');
    assert.equal(dDefault.cacheUsage.cachedTokens, 400);
    assert.equal(dDefault.cacheUsage.promptTokens, 1200);

    // 2. 开启稳定前缀边界保护：跨步 wire 前缀 100% 保持一致，不污染历史帧
    const cliProtected = new LlmClient({
      provider: 'openai',
      protocol: 'openai',
      baseUrl: srv.url,
      apiKey: MOCK_KEY,
      model: 'gpt-4o-mini',
      stream: false,
      preserveStablePrefixBoundary: true,
    });
    await cliProtected.chat(step1Body, tools, null, { runtimeTail: tail1 });
    await cliProtected.chat(step2Body, tools, null, { runtimeTail: tail2 });
    const dProtected = cliProtected.stats().cacheBoundary;
    assert.deepEqual(dProtected.roleSequence, ['system', 'user', 'assistant', 'tool', 'user']);
    assert.equal(dProtected.tailPlacement.mode, 'boundary-message');
    assert.equal(dProtected.tailPlacement.boundaryProtected, true);
    assert.equal(dProtected.stablePrefix.mutatesLastBodyMessage, false);
    assert.equal(dProtected.stablePrefix.tailSeparatedAsMessage, true);
    assert.equal(dProtected.prefixContinuity.longestCommonStableMessages, 2);
    assert.equal(dProtected.prefixContinuity.longestCommonWireMessages, 2, '稳定前缀边界保护下跨步线上前缀完全复用');
    assert.equal(dProtected.prefixContinuity.tailDisruptedWirePrefix, false);
    assert.equal(dProtected.cacheUsage.cachedTokens, 980);

    // 零正文/零密钥泄露断言
    const serialized = JSON.stringify({ dDefault, dProtected, stats: cliProtected.stats() });
    assert.equal(serialized.includes(SECRET_PROMPT), false);
    assert.equal(serialized.includes(SECRET_TAIL), false);
    assert.equal(serialized.includes(MOCK_KEY), false);

    // 纯函数 computeCacheBoundaryDiagnostics 也支持直接对照
    const pureDiag = computeCacheBoundaryDiagnostics(builtDefault, {
      protocol: 'openai',
      stableBodyMessages: step1Body,
      tools: builtDefault.tools,
    });
    assert.equal(pureDiag.stablePrefix.messageCount, 2);
    assert.equal(pureDiag.hasRuntimeTail, true);

    // 3. 热重载 reconfigure({ preserveStablePrefixBoundary: true -> 'part' -> false }) 必须即时生效（不锁死旧 tailBoundaryMode）
    const cliHot = new LlmClient({
      provider: 'openai',
      protocol: 'openai',
      baseUrl: srv.url,
      apiKey: MOCK_KEY,
      model: 'gpt-4o-mini',
      stream: false,
    });
    assert.equal(cliHot.tailBoundaryMode, 'default');
    cliHot.reconfigure({ preserveStablePrefixBoundary: true });
    assert.equal(cliHot.preserveStablePrefixBoundary, true);
    assert.equal(cliHot.tailBoundaryMode, 'separate-message');
    const hotOn = cliHot.buildOpenAIBody(step1Body, tools, cliHot.resolveProfile({ runtimeTail: tail1 }));
    assert.equal(hotOn.messages.length, 3);
    assert.equal(readRuntimeTailMeta(hotOn).mode, 'boundary-message');
    assert.equal(readRuntimeTailMeta(hotOn).boundaryProtected, true);

    cliHot.reconfigure({ preserveStablePrefixBoundary: 'part' });
    assert.equal(cliHot.tailBoundaryMode, 'part');
    const hotPart = cliHot.buildOpenAIBody(step1Body, tools, cliHot.resolveProfile({ runtimeTail: tail1 }));
    assert.equal(hotPart.messages.length, 2);
    assert.equal(readRuntimeTailMeta(hotPart).mode, 'boundary-part');

    cliHot.reconfigure({ preserveStablePrefixBoundary: false });
    assert.equal(cliHot.preserveStablePrefixBoundary, false);
    assert.equal(cliHot.tailBoundaryMode, 'default');
    const hotOff = cliHot.buildOpenAIBody(step1Body, tools, cliHot.resolveProfile({ runtimeTail: tail1 }));
    assert.equal(hotOff.messages.length, 2);
    assert.equal(readRuntimeTailMeta(hotOff).mode, 'merged-text');
    assert.equal(readRuntimeTailMeta(hotOff).boundaryProtected, false);
  } finally {
    await srv.close();
  }

  // 4. 严格模板拒绝 tool -> user 时，boundary-message 降级为 merged-tool 后必须同步清除 boundaryProtected=false
  let strictCalls = 0;
  const strictSrv = await startMockOpenAIServer((_req, res, body) => {
    strictCalls += 1;
    const msgs = Array.isArray(body.messages) ? body.messages : [];
    const last = msgs[msgs.length - 1];
    const prev = msgs[msgs.length - 2];
    if (prev && prev.role === 'tool' && last && last.role === 'user') {
      res.writeHead(400, { 'Content-Type': 'application/json' });
      res.end(JSON.stringify({ error: { message: "Unexpected role 'user' after role 'tool'" } }));
      return;
    }
    res.writeHead(200, { 'Content-Type': 'application/json' });
    res.end(JSON.stringify({
      choices: [{ message: { role: 'assistant', content: 'fallback ok' } }],
      usage: { prompt_tokens: 800, completion_tokens: 10, total_tokens: 810, prompt_tokens_details: { cached_tokens: 300 } },
    }));
  });
  try {
    const cliStrict = new LlmClient({
      provider: 'openai',
      protocol: 'openai',
      baseUrl: strictSrv.url,
      apiKey: MOCK_KEY,
      model: 'strict-local',
      stream: false,
      preserveStablePrefixBoundary: true,
    });
    const r = await cliStrict.chat(step2Body, tools, null, { runtimeTail: tail2 });
    assert.equal(r.text, 'fallback ok');
    assert.equal(strictCalls, 2);
    const dStrict = cliStrict.getCacheBoundaryDiagnostics();
    assert.equal(dStrict.tailPlacement.mode, 'merged-tool');
    assert.equal(dStrict.tailPlacement.boundaryProtected, false, '降级并入 tool 消息后不得继续宣称 boundaryProtected=true');
    assert.equal(dStrict.stablePrefix.mutatesLastBodyMessage, true);
    assert.equal(dStrict.cacheUsage.cachedTokens, 300);
  } finally {
    await strictSrv.close();
  }
});

// ─── 6. P3R 18 张高清壁纸重启同步保留（themes.mjs） ───────────────────────────

test('6. themes.mjs: defaultOverrides 与 sanitizeOverrides 保留 p3rCastId / p3rWallpaperSlug 并拦截非法值', async () => {
  const def = defaultOverrides();
  assert.equal(def.p3rCastId, null);
  assert.equal(def.p3rWallpaperSlug, null);

  // 全部 9 角色 + 别名 + 18 张高清壁纸 slug 合法通过
  const casts = ['gemini', 'deepseek', 'gpt', 'claude', 'kimi', 'qwen', 'minimax', 'grok', 'glm'];
  for (const c of casts) {
    assert.equal(normalizeP3rCastId(c), c);
    assert.equal(normalizeP3rCastId(`p3r-${c}`), c);
    assert.equal(sanitizeP3rWallpaperSlug(`${c}_s1`), `${c}_s1`);
    assert.equal(sanitizeP3rWallpaperSlug(`${c}_s2`), `${c}_s2`);
  }
  assert.equal(normalizeP3rCastId('chatgpt'), 'gpt');
  assert.equal(normalizeP3rCastId('p3r_ani'), 'grok');
  assert.equal(sanitizeP3rWallpaperSlug('gpt-allout'), 'gpt-allout');

  // 非法值 / 路径穿越 / 过长值清洗为 null
  const dirty = sanitizeOverrides({
    p3rCastId: 'evil-cast',
    p3rWallpaperSlug: '../etc/passwd',
  });
  assert.equal(dirty.p3rCastId, null);
  assert.equal(dirty.p3rWallpaperSlug, null);
  assert.equal(sanitizeP3rWallpaperSlug('a/b'), null);
  assert.equal(sanitizeP3rWallpaperSlug('a\\b'), null);
  assert.equal(sanitizeP3rWallpaperSlug('x'.repeat(65)), null);

  // 端到端 POST /api/themes/active 落盘 → 重启读取 → 局部更新其他轴，p3r 字段均不重置为 null
  const dataDir = makeTmpDir('as-v450-themes-p3r-');
  try {
    const res1 = makeMockRes();
    await handleThemesApi(
      makeMockReq('POST', '/api/themes/active', {
        activeThemeId: 'p3r-reload',
        overrides: {
          backdropMode: 'image',
          p3rCastId: 'p3r-deepseek',
          p3rWallpaperSlug: 'deepseek_s2',
        },
      }),
      res1,
      '/api/themes/active',
      { dataDir },
    );
    assert.equal(res1.status, 200);
    const j1 = res1.json();
    assert.equal(j1.state.overrides.p3rCastId, 'deepseek');
    assert.equal(j1.state.overrides.p3rWallpaperSlug, 'deepseek_s2');

    // 模拟重启后从磁盘重新读取 state.json 与 GET /api/themes
    const reloaded = readThemeState(dataDir);
    assert.equal(reloaded.overrides.p3rCastId, 'deepseek');
    assert.equal(reloaded.overrides.p3rWallpaperSlug, 'deepseek_s2');
    const listed = listThemes({ dataDir });
    assert.equal(listed.state.overrides.p3rCastId, 'deepseek');
    assert.equal(listed.state.overrides.p3rWallpaperSlug, 'deepseek_s2');

    // 更新无关覆写项（fontScale）时，既有 p3rCastId 与 p3rWallpaperSlug 保持不丢失
    const res2 = makeMockRes();
    await handleThemesApi(
      makeMockReq('POST', '/api/themes/active', {
        overrides: { fontScale: 1.1 },
      }),
      res2,
      '/api/themes/active',
      { dataDir },
    );
    assert.equal(res2.status, 200);
    const j2 = res2.json();
    assert.equal(j2.state.overrides.fontScale, 1.1);
    assert.equal(j2.state.overrides.p3rCastId, 'deepseek');
    assert.equal(j2.state.overrides.p3rWallpaperSlug, 'deepseek_s2');
  } finally {
    rmDir(dataDir);
  }
});

// ─── 7. Issue #34: GET /api/huanqi/auto 未连桥接且扫到 0 会话文案不再误导 ────────

test('7. Issue #34: context-http.mjs 未连桥接且未扫到会话时明确提示桥接未连，不再说这是正常结果', async () => {
  const dir = makeTmpDir('as-v450-auto-huanqi-');
  const runsFile = path.join(dir, 'huanqi-runs.jsonl');
  setHuanqiRunsFile(runsFile);
  setIntervener(null);
  try {
    // 场景 A: viaBridge=false 且 sessions=[] -> 明确提示桥接未连/未扫到会话
    setHostScanner(async () => ({ viaBridge: false, sessions: [], byLevel: {} }));
    const outDirect = await autoHuanqi({ activeMinutes: 120, dryRun: true });
    assert.equal(outDirect.ok, true);
    assert.equal(outDirect.viaBridge, false);
    assert.equal(outDirect.scanned, 0);
    assert.match(outDirect.note, /桥接未连/);
    assert.match(outDirect.note, /未扫到/);
    assert.doesNotMatch(outDirect.note, /这是正常结果/);
    assert.match(outDirect.noAction, /桥接未连/);

    const req = makeMockReq('GET', '/api/huanqi/auto');
    const res = makeMockRes();
    const handled = await handleContextApi(req, res, { dispatch: {} });
    assert.equal(handled, true);
    assert.equal(res.status, 200);
    const httpOut = res.json();
    assert.equal(httpOut.viaBridge, false);
    assert.equal(httpOut.scanned, 0);
    assert.match(httpOut.note, /桥接未连/);
    assert.doesNotMatch(httpOut.note, /这是正常结果/);

    // 场景 B: 已连桥接且扫到正常会话 -> 保持「这是正常结果」
    setHostScanner(async () => ({
      viaBridge: true,
      sessions: [{ sessionId: 'demo-s1', level: 'ok', longTurns: 1, totalTurns: 3, median: 0.52 }],
      byLevel: { ok: 1 },
    }));
    const outOk = await autoHuanqi({ activeMinutes: 120, dryRun: true });
    assert.equal(outOk.ok, true);
    assert.equal(outOk.viaBridge, true);
    assert.equal(outOk.scanned, 1);
    assert.match(outOk.note, /这是正常结果/);
    assert.match(outOk.noAction, /^no-hot/);
  } finally {
    setHostScanner(null);
    setHuanqiRunsFile(null);
    rmDir(dir);
  }
});
