// test/v462-adaptive-folding-v4.test.mjs —— Dynamic Adaptive Folding v4.0 全套验收测试
import test from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

import { FRAME } from '../src/session/frame.mjs';
import {
  TOOL_FOLD_TIERS,
  resolveToolFoldTier,
  resolveKnownToolDigest,
  extractToolDigest,
  extractFileReadSymbols,
  shouldFoldToolOutput,
  createInMemoryToolLogStub,
} from '../src/tools/digest-protocol.mjs';
import {
  resolveAdaptiveBand,
  detectTurnArchetype,
  resolveAdaptiveBandParams,
  createFoldingFeedbackState,
  recordToolReadForFeedback,
  recordRereadOfMaskedPtr,
  isRefAutoHot,
  createSessionPinRegistry,
  MAX_AUTO_HOT_REFS,
  MAX_PIN_SLOTS,
} from '../src/memory/huanqi/step-masker.mjs';
import { createToolLogReadDef, sliceUtf8ByBytes } from '../src/tools/tool-log-read.mjs';
import { projectTurnFoldFrames, prepareHarnessContext } from '../src/agent/context-manager.mjs';
import { AgentLoop, ACTIVE_TURN_OUTPUT_MAX, TOOL_OUTPUT_LRU_MAX } from '../src/agent/loop.mjs';
import { buildSessionVitalsPayload } from '../src/web/routes/huanqi-routes.mjs';

function makeBigText(label, lines = 220) {
  return Array.from({ length: lines }, (_, i) => `${label} line#${i + 1}: payload content filler text for adaptive folding test`).join('\n');
}

function makeTempSessionStore(sid = 's_v462_test') {
  const tmpRoot = fs.mkdtempSync(path.join(os.tmpdir(), 'as-v462-'));
  const sessDir = path.join(tmpRoot, sid);
  fs.mkdirSync(sessDir, { recursive: true });
  const frames = [];
  const store = {
    root: tmpRoot,
    load(id) {
      return id === sid ? { id: sid, frames: frames.slice() } : null;
    },
    readAll(id) {
      return id === sid ? frames.slice() : [];
    },
    recent(id, n = 200) {
      return id === sid ? frames.slice(-n) : [];
    },
    append(id, type, payload = {}) {
      const f = { seq: frames.length + 1, type, ts: new Date().toISOString(), ...payload };
      if (id === sid) frames.push(f);
      return f;
    },
    cleanup() {
      fs.rmSync(tmpRoot, { recursive: true, force: true });
    },
  };
  return { store, tmpRoot, sessDir, sid };
}

test('1. Layer 1 水位机迟滞跃迁（GREEN/YELLOW/RED）与回落防抖', () => {
  // GREEN -> YELLOW (>=30%), GREEN -> RED (>=60%)
  assert.equal(resolveAdaptiveBand(0.20, 'GREEN'), 'GREEN');
  assert.equal(resolveAdaptiveBand(0.299, 'GREEN'), 'GREEN');
  assert.equal(resolveAdaptiveBand(0.30, 'GREEN'), 'YELLOW');
  assert.equal(resolveAdaptiveBand(0.65, 'GREEN'), 'RED');

  // YELLOW hysteresis: stays YELLOW between 0.251 and 0.599
  assert.equal(resolveAdaptiveBand(0.28, 'YELLOW'), 'YELLOW');
  assert.equal(resolveAdaptiveBand(0.251, 'YELLOW'), 'YELLOW');
  assert.equal(resolveAdaptiveBand(0.25, 'YELLOW'), 'GREEN');
  assert.equal(resolveAdaptiveBand(0.60, 'YELLOW'), 'RED');

  // RED hysteresis: stays RED above 0.52
  assert.equal(resolveAdaptiveBand(0.55, 'RED'), 'RED');
  assert.equal(resolveAdaptiveBand(0.521, 'RED'), 'RED');
  assert.equal(resolveAdaptiveBand(0.52, 'RED'), 'YELLOW');
  assert.equal(resolveAdaptiveBand(0.20, 'RED'), 'GREEN');

  const g = resolveAdaptiveBandParams('GREEN', 'general');
  const y = resolveAdaptiveBandParams('YELLOW', 'general');
  const r = resolveAdaptiveBandParams('RED', 'general');
  assert.equal(g.batchStride, 10);
  assert.equal(g.minMaskCharsTier1, Infinity);
  assert.equal(g.minMaskCharsTier2, 6000);
  assert.equal(g.keepPastTurnsTier1, 2);

  assert.equal(y.batchStride, 8);
  assert.equal(y.keepRecentSteps, 8);
  assert.equal(y.minMaskCharsTier2, 2400);
  assert.equal(y.keepPastTurnsTier1, 1);

  assert.equal(r.batchStride, 4);
  assert.equal(r.keepRecentSteps, 4);
  assert.equal(r.minMaskCharsTier2, 1800);
  assert.equal(r.keepPastTurnsTier1, 0);
});

test('2. Layer 2 回合形态先验 heuristic（coding / research / general）', () => {
  const codingFrames = [
    { type: FRAME.TOOL_CALL, turnId: 't1', name: 'read_file' },
    { type: FRAME.TOOL_CALL, turnId: 't1', name: 'read_file_range' },
    { type: FRAME.TOOL_CALL, turnId: 't1', name: 'run_shell' },
    { type: FRAME.TOOL_CALL, turnId: 't1', name: 'edit_file' },
  ];
  assert.equal(detectTurnArchetype(codingFrames, 't1'), 'coding');
  const cp = resolveAdaptiveBandParams('YELLOW', 'coding');
  assert.equal(cp.keepRecentSteps, 10); // 8 + 2
  assert.equal(cp.enableSameFileSupersede, true);

  const researchFrames = [
    { type: FRAME.TOOL_CALL, turnId: 't2', name: 'soul_echo_search' },
    { type: FRAME.TOOL_CALL, turnId: 't2', name: 'web_search' },
    { type: FRAME.TOOL_CALL, turnId: 't2', name: 'run_shell' },
    { type: FRAME.TOOL_CALL, turnId: 't2', name: 'run_shell' },
  ];
  assert.equal(detectTurnArchetype(researchFrames, 't2'), 'research');
  assert.equal(resolveAdaptiveBandParams('YELLOW', 'research').keepRecentSteps, 10);

  const generalFrames = [
    { type: FRAME.TOOL_CALL, turnId: 't3', name: 'run_shell' },
    { type: FRAME.TOOL_CALL, turnId: 't3', name: 'job_status' },
  ];
  assert.equal(detectTurnArchetype(generalFrames, 't3'), 'general');
  assert.equal(resolveAdaptiveBandParams('YELLOW', 'general').keepRecentSteps, 8);
});

test('3. Layer 3 抖动自愈（autoHotRefs 上限 4 + +4 keepRecentSteps）与严格单调前缀', () => {
  const fb = createFoldingFeedbackState();
  // 同文件 10 步内重读 >=2 次触发热保护
  assert.equal(recordToolReadForFeedback(fb, { filePath: '/repo/a.mjs', step: 1 }).triggered, false);
  const hit = recordToolReadForFeedback(fb, { filePath: '/repo/a.mjs', step: 5 });
  assert.equal(hit.triggered, true);
  assert.equal(fb.boostActive, true);
  assert.equal(fb.keepStepsBoost, 4);
  assert.equal(isRefAutoHot(fb, { filePath: '/repo/a.mjs' }), true);

  // autoHotRefs 上限 4（LRU 驱逐）
  for (let i = 1; i <= 6; i++) {
    recordToolReadForFeedback(fb, { filePath: `/repo/f${i}.mjs`, step: 20 });
    recordToolReadForFeedback(fb, { filePath: `/repo/f${i}.mjs`, step: 21 });
  }
  assert.equal(fb.autoHotRefs.size, MAX_AUTO_HOT_REFS);
  assert.equal(isRefAutoHot(fb, { filePath: '/repo/f6.mjs' }), true);
  assert.equal(isRefAutoHot(fb, { filePath: '/repo/a.mjs' }), false);

  // 单调前缀：已在先前步骤遮蔽的帧，即使后来水位降为 GREEN 或被 pin，也绝不回滚历史前缀
  const sid = 's_mono';
  const tid = 't_mono';
  const frames = [{ seq: 1, type: FRAME.USER, turnId: tid, text: 'start' }];
  let seq = 2;
  for (let step = 1; step <= 18; step++) {
    frames.push({ seq: seq++, type: FRAME.TOOL_CALL, turnId: tid, step, callId: `c${step}`, name: 'run_shell', args: { command: `cmd-${step}` } });
    frames.push({ seq: seq++, type: FRAME.TOOL_RESULT, turnId: tid, step, callId: `c${step}`, name: 'run_shell', ok: true, content: makeBigText(`CMD_${step}`, 120) });
  }

  const fbMono = createFoldingFeedbackState();
  const pinReg = createSessionPinRegistry();

  // 第 1 次投影在 RED（70%）下，早期大日志被遮蔽并记入 committedMaskedKeys
  const pRed = projectTurnFoldFrames(frames, {
    sessionId: sid,
    currentTurnId: tid,
    foldingMode: 'adaptive',
    usageRatio: 0.70,
    prevBand: 'RED',
    pinRegistry: pinReg,
    foldingFeedbackState: fbMono,
    committedMaskedKeys: fbMono.committedMaskedKeys,
  });
  const c1Red = pRed.frames.find((f) => f.type === FRAME.TOOL_RESULT && f.callId === 'c1');
  assert.equal(c1Red.__stepMasked, true);
  const c1Ptr = c1Red.__ptr;
  assert.ok(fbMono.committedMaskedKeys.has(c1Ptr));

  // 回读被遮蔽 ptr 触发抖动自愈
  const thrash = recordRereadOfMaskedPtr(fbMono, c1Ptr, '', 19);
  assert.equal(thrash.triggered, true);
  assert.equal(fbMono.boostActive, true);
  assert.equal(resolveAdaptiveBandParams('RED', 'general', fbMono).keepRecentSteps, 8); // 4 + 4

  // 随后把 c1 pin 上并把水位降到 15%（GREEN）→ c1 必须保持遮蔽（单调前缀），绝不原地改写历史！
  pinReg.pin({ ptr: c1Ptr, reason: 'keep reference' });
  const pGreenLater = projectTurnFoldFrames(frames, {
    sessionId: sid,
    currentTurnId: tid,
    foldingMode: 'adaptive',
    usageRatio: 0.15,
    prevBand: 'GREEN',
    pinRegistry: pinReg,
    foldingFeedbackState: fbMono,
    committedMaskedKeys: fbMono.committedMaskedKeys,
  });
  const c1Green = pGreenLater.frames.find((f) => f.type === FRAME.TOOL_RESULT && f.callId === 'c1');
  assert.equal(c1Green.__stepMasked, true, '已遮蔽历史帧必须保持单调前缀');
  assert.equal(c1Green.__projectedContent, c1Red.__projectedContent);
});

test('4. digest-protocol 三档分级：Tier 0 永不折、Tier 1 符号摘要+同文件 supersede、harness_list_subtasks 摘要优先 subtasks', () => {
  const tier0AlwaysNever = [
    'tool_log_read', 'soul_echo_open', 'soul_frame', 'soul_query',
    'todo_write', 'todo_read', 'harness_list_subtasks',
  ];
  const tier0List = [
    ...tier0AlwaysNever, 'edit_file', 'patch_file', 'write_file',
  ];
  for (const t of tier0List) {
    assert.equal(resolveToolFoldTier(t), TOOL_FOLD_TIERS.TIER_0, `${t} 必须是 Tier 0`);
    assert.equal(shouldFoldToolOutput('X'.repeat(20000), '[TOOL_REF x]', { tier: TOOL_FOLD_TIERS.TIER_0 }), false);
  }
  for (const t of tier0AlwaysNever) {
    assert.equal(resolveKnownToolDigest(t).foldPolicy, 'never', `${t} foldPolicy 必须为 never`);
  }
  assert.equal(resolveToolFoldTier('run_shell', { ok: false }), TOOL_FOLD_TIERS.TIER_0);
  assert.equal(resolveToolFoldTier('run_shell', { isPinned: true }), TOOL_FOLD_TIERS.TIER_0);
  assert.equal(resolveToolFoldTier('read_file_range'), TOOL_FOLD_TIERS.TIER_1);
  assert.equal(resolveToolFoldTier('run_shell'), TOOL_FOLD_TIERS.TIER_2);

  // read_file_range 符号提取
  const codeSample = `
export async function loadUser(id) { return id; }
export class SessionManager {}
function helperFn() {}
const localConst = 1;
def py_func(): pass
fn rust_fn() {}
`;
  const syms = extractFileReadSymbols(codeSample, 6);
  assert.deepEqual(syms, ['loadUser', 'SessionManager', 'helperFn', 'localConst', 'py_func', 'rust_fn']);
  const dRead = extractToolDigest(
    { name: 'read_file_range', digest: resolveKnownToolDigest('read_file_range') },
    { path: 'src/a.mjs', startLine: 1, endLine: 20 },
    null,
    codeSample,
    { ok: true },
  );
  assert.ok(dRead.summary.includes('syms=['), `summary 应包含符号名: ${dRead.summary}`);

  // harness_list_subtasks 摘要优先 subtasks 状态列表而非 activeTurns
  const subPayload = JSON.stringify({
    activeTurns: [{ id: 'turn-noise-1' }, { id: 'turn-noise-2' }],
    subtasks: [
      { id: 'sub_1', status: 'running' },
      { id: 'sub_2', status: 'done' },
    ],
  });
  const dSub = extractToolDigest(
    { name: 'harness_list_subtasks', digest: resolveKnownToolDigest('harness_list_subtasks') },
    {},
    null,
    subPayload,
    { ok: true },
  );
  assert.ok(dSub.summary.startsWith('subtasks[2](sub_1:running, sub_2:done)'), dSub.summary);

  // 同文件 supersede（coding + YELLOW）
  const frames = [
    { seq: 1, type: FRAME.USER, turnId: 'tc', text: 'refactor' },
    { seq: 2, type: FRAME.TOOL_CALL, turnId: 'tc', step: 1, callId: 'r1', name: 'read_file', args: { path: 'src/foo.mjs' } },
    { seq: 3, type: FRAME.TOOL_RESULT, turnId: 'tc', step: 1, callId: 'r1', name: 'read_file', ok: true, content: makeBigText('OLD_FOO', 100) },
    { seq: 4, type: FRAME.TOOL_CALL, turnId: 'tc', step: 2, callId: 'r2', name: 'read_file', args: { path: 'src/foo.mjs' } },
    { seq: 5, type: FRAME.TOOL_RESULT, turnId: 'tc', step: 2, callId: 'r2', name: 'read_file', ok: true, content: makeBigText('NEW_FOO', 100) },
  ];
  const proj = projectTurnFoldFrames(frames, {
    sessionId: 's_sup',
    currentTurnId: 'tc',
    foldingMode: 'adaptive',
    usageRatio: 0.45,
    prevBand: 'YELLOW',
  });
  const r1 = proj.frames.find((f) => f.callId === 'r1' && f.type === FRAME.TOOL_RESULT);
  const r2 = proj.frames.find((f) => f.callId === 'r2' && f.type === FRAME.TOOL_RESULT);
  assert.equal(r1.__superseded, true);
  assert.ok(r1.__projectedContent.includes('[TOOL_SUPERSEDED by=r2'));
  assert.notEqual(r2.__superseded, true);
  assert.ok(r2.__projectedContent.includes('NEW_FOO'));
});

test('5. 跨回合动态折叠策略：GREEN 留 2 回合 Tier 1，YELLOW 留 1 回合，RED 仅留 Tier 0 与 pin', () => {
  const frames = [
    { seq: 1, type: FRAME.USER, turnId: 't1', text: 'u1' },
    { seq: 2, type: FRAME.TOOL_CALL, turnId: 't1', callId: 'c1', name: 'read_file', args: { path: 'a.mjs' } },
    { seq: 3, type: FRAME.TOOL_RESULT, turnId: 't1', callId: 'c1', name: 'read_file', ok: true, content: makeBigText('T1_FILE', 100) },
    { seq: 4, type: FRAME.USER, turnId: 't2', text: 'u2' },
    { seq: 5, type: FRAME.TOOL_CALL, turnId: 't2', callId: 'c2', name: 'read_file', args: { path: 'b.mjs' } },
    { seq: 6, type: FRAME.TOOL_RESULT, turnId: 't2', callId: 'c2', name: 'read_file', ok: true, content: makeBigText('T2_FILE', 100) },
    { seq: 7, type: FRAME.USER, turnId: 't3', text: 'u3' },
  ];

  const pinReg = createSessionPinRegistry();
  const gProj = projectTurnFoldFrames(frames, {
    sessionId: 's_cross',
    currentTurnId: 't3',
    foldingMode: 'adaptive',
    usageRatio: 0.20,
    prevBand: 'GREEN',
    pinRegistry: pinReg,
  });
  assert.ok(gProj.frames.find((f) => f.callId === 'c1' && f.type === FRAME.TOOL_RESULT).__projectedContent.includes('T1_FILE'));
  assert.ok(gProj.frames.find((f) => f.callId === 'c2' && f.type === FRAME.TOOL_RESULT).__projectedContent.includes('T2_FILE'));

  const yProj = projectTurnFoldFrames(frames, {
    sessionId: 's_cross',
    currentTurnId: 't3',
    foldingMode: 'adaptive',
    usageRatio: 0.45,
    prevBand: 'YELLOW',
    pinRegistry: pinReg,
  });
  assert.equal(yProj.frames.find((f) => f.callId === 'c1' && f.type === FRAME.TOOL_RESULT).__folded, true);
  assert.ok(yProj.frames.find((f) => f.callId === 'c2' && f.type === FRAME.TOOL_RESULT).__projectedContent.includes('T2_FILE'));

  // Pin t1's file in RED mode -> still protected
  pinReg.pin({ filePath: 'a.mjs', reason: 'critical' });
  const rProj = projectTurnFoldFrames(frames, {
    sessionId: 's_cross',
    currentTurnId: 't3',
    foldingMode: 'adaptive',
    usageRatio: 0.75,
    prevBand: 'RED',
    pinRegistry: pinReg,
  });
  assert.ok(rProj.frames.find((f) => f.callId === 'c1' && f.type === FRAME.TOOL_RESULT).__projectedContent.includes('T1_FILE'));
  assert.equal(rProj.frames.find((f) => f.callId === 'c2' && f.type === FRAME.TOOL_RESULT).__folded, true);
});

test('6. Layer 4 tool_log_read：pin/unpin 5 槽位 LRU + 3 回合 TTL + 已折老帧 append-only 带出', async () => {
  const stub = createInMemoryToolLogStub();
  const putRes = await stub.put({
    sessionId: 's_pin',
    callId: 'c_big',
    toolName: 'run_shell',
    ok: true,
    rawArgsJson: '{}',
    rawOutput: 'PINNED_APPEND_ONLY_PAYLOAD_XYZ\n'.repeat(20),
  });
  const pinReg = createSessionPinRegistry({ maxSlots: MAX_PIN_SLOTS, defaultTtlTurns: 3 });
  const def = createToolLogReadDef({ getClient: () => stub, getPinRegistry: () => pinReg });

  // 钉住 6 条 → LRU 驱逐第 1 条
  for (let i = 1; i <= 6; i++) {
    const res = await def.handler({ mode: 'pin', filePath: `/p/file${i}.mjs`, reason: `r${i}` }, { sessionId: 's_pin', pinRegistry: pinReg });
    assert.equal(res.ok, true);
    if (i === 6) {
      assert.equal(res.activePins.length, 5);
      assert.equal(res.evicted.filePath, '/p/file1.mjs');
    }
  }
  assert.equal(pinReg.isPinned({ filePath: '/p/file1.mjs' }), false);
  assert.equal(pinReg.isPinned({ filePath: '/p/file6.mjs' }), true);

  // 3 回合 TTL 自动过期
  pinReg.advanceTurn();
  assert.equal(pinReg.size(), 5);
  pinReg.advanceTurn();
  assert.equal(pinReg.size(), 5);
  const expired = pinReg.advanceTurn();
  assert.equal(expired.length, 5);
  assert.equal(pinReg.size(), 0);

  // pin 已折老帧：不改旧帧，返回 appendOnly: true + text
  const fb = createFoldingFeedbackState();
  fb.committedMaskedKeys.add(putRes.ptr);
  const maskedPin = await def.handler(
    { mode: 'pin', ptr: putRes.ptr, reason: 'need exact' },
    { sessionId: 's_pin', pinRegistry: pinReg, foldingFeedbackState: fb, isPtrMasked: (p) => fb.committedMaskedKeys.has(p) },
  );
  assert.equal(maskedPin.ok, true);
  assert.equal(maskedPin.alreadyMasked, true);
  assert.equal(maskedPin.appendOnly, true);
  assert.ok(String(maskedPin.text).includes('PINNED_APPEND_ONLY_PAYLOAD_XYZ'));

  // unpin all
  const unpinAll = await def.handler({ mode: 'unpin', all: true }, { sessionId: 's_pin', pinRegistry: pinReg });
  assert.equal(unpinAll.ok, true);
  assert.equal(unpinAll.activePins.length, 0);
});

test('7. 单行 32KB 压缩 JSON 字节续读 100% 完整还原 + grep 命中行尾居中窗口 + slice(pin:true)', async () => {
  const items = Array.from({ length: 500 }, (_, i) => ({
    id: i,
    payload: `record_data_${String(i).padStart(4, '0')}_abcdefghijklmnopqrstuvwxyz`,
  }));
  items.push({ id: 9999, marker: 'TAIL_NEEDLE_FOUND_HERE_OK' });
  const json32k = JSON.stringify({ items });
  const origBytes = Buffer.byteLength(json32k, 'utf8');
  assert.ok(origBytes > 32000, `Expected >32KB JSON, got ${origBytes}`);
  assert.equal(json32k.split('\n').length, 1);

  const stub = createInMemoryToolLogStub();
  const putRes = await stub.put({
    sessionId: 's_json',
    callId: 'c_json',
    toolName: 'run_shell',
    ok: true,
    rawArgsJson: '{}',
    rawOutput: json32k,
  });
  const pinReg = createSessionPinRegistry();
  const def = createToolLogReadDef({ getClient: () => stub, getPinRegistry: () => pinReg });

  // 连续翻页直至 100% 读回字节
  let offsetBytes = 0;
  let pages = 0;
  const chunks = [];
  let firstPage = null;
  while (true) {
    const page = await def.handler(
      { mode: 'slice', ptr: putRes.ptr, maxBytes: 4000, offsetBytes, ...(pages === 0 ? { pin: true } : {}) },
      { sessionId: 's_json', pinRegistry: pinReg },
    );
    assert.equal(page.ok, true);
    if (!firstPage) firstPage = page;
    chunks.push(page.text);
    pages += 1;
    if (!page.truncated || page.nextOffsetBytes == null) break;
    assert.ok(page.nextOffsetBytes > offsetBytes, 'nextOffsetBytes 必须严格递增');
    offsetBytes = page.nextOffsetBytes;
    assert.ok(pages < 30, '翻页次数不应异常膨胀');
  }
  assert.ok(pages >= 8);
  assert.equal(chunks.join(''), json32k, '连续字节翻页拼接后必须 100% 等于原始 32KB JSON');
  assert.ok(firstPage.pinned && firstPage.pinned.ptr === putRes.ptr, 'slice(..., pin:true) 必须一次生效');

  // grep 命中行尾关键词不被行首 512B 截断
  const gr = await def.handler(
    { mode: 'grep', ptr: putRes.ptr, pattern: 'TAIL_NEEDLE_FOUND_HERE_OK' },
    { sessionId: 's_json', pinRegistry: pinReg },
  );
  assert.equal(gr.ok, true);
  assert.equal(gr.totalHits, 1);
  assert.ok(gr.matches[0].text.includes('TAIL_NEEDLE_FOUND_HERE_OK'), 'grep 居中窗口必须保留行尾命中词');
  assert.ok(gr.matches[0].text.startsWith('…'), '居中窗口左侧应带省略标记');

  // offsetChars 续读游标（含多字节 UTF-8 字符）
  const asciiOff = sliceUtf8ByBytes('abcdef', { offsetChars: 3, maxBytes: 256 });
  assert.equal(asciiOff.text, 'def');
  assert.equal(asciiOff.offsetBytes, 3);
  const cjkOff = sliceUtf8ByBytes('你好世界ABCDEF', { offsetChars: 2, maxBytes: 256 });
  assert.equal(cjkOff.text, '世界ABCDEF');
  assert.equal(cjkOff.offsetBytes, Buffer.byteLength('你好', 'utf8'));
  const handlerOff = await def.handler(
    { mode: 'slice', ptr: putRes.ptr, offsetChars: origBytes - 10, maxBytes: 256 },
    { sessionId: 's_json', pinRegistry: pinReg },
  );
  assert.equal(handlerOff.ok, true);
  assert.equal(handlerOff.offsetBytes, origBytes - 10);
  assert.equal(handlerOff.text, json32k.slice(-10));
});

test('8. >250 次工具调用单回合压测：activeTurnOutputs 0 驱逐 + 热路径零 structuredClone', () => {
  const { store, sid } = makeTempSessionStore('s_stress_260');
  try {
    const loop = new AgentLoop({ store, llm: { model: 'test-model' }, config: { context: {} } });
    assert.equal(ACTIVE_TURN_OUTPUT_MAX, 1000);
    assert.equal(TOOL_OUTPUT_LRU_MAX, 200);

    const tid = 'turn_stress_260';
    loop.beginActiveTurnOutputs(tid);
    const sharedArgs = { path: 'src/big.mjs', nested: { a: [1, 2, 3] } };

    for (let i = 1; i <= 260; i++) {
      loop.recordToolOutput({
        sessionId: sid,
        turnId: tid,
        step: i,
        callId: `call_${i}`,
        name: 'read_file',
        args: sharedArgs,
        ok: true,
        content: `OUT_${i}: ${'x'.repeat(2048)}`,
      });
    }

    const bucket = loop.__activeTurnOutputs.get(tid);
    assert.equal(bucket.entries.size, 260);
    assert.equal(bucket.evictedCount, 0, '单回合 260 次调用必须 0 驱逐');
    const first = loop.getToolOutput(sid, 'call_1', { turnId: tid });
    assert.ok(first && first.content.startsWith('OUT_1:'), '第 1 条工具输出必须完好保留');
    assert.equal(first.args, sharedArgs, '只读热路径不得再对 args 执行 structuredClone');

    // finally 释放后迁入全局 bounded 200 LRU
    const moved = loop.releaseActiveTurnOutputs(tid);
    assert.equal(moved, 260);
    assert.equal(loop.__activeTurnOutputs.has(tid), false);
    assert.equal(loop.__toolOutputs.size, TOOL_OUTPUT_LRU_MAX);
    loop.dispose();
  } finally {
    store.cleanup();
  }
});

test('9. loop.mjs 压缩跳过退避冷却 + liveBudget 跨重启持久化消除 39% 水位分裂', () => {
  const { store, sid } = makeTempSessionStore('s_persist_budget');
  try {
    store.append(sid, FRAME.USER, { turnId: 't1', text: 'hello' });
    const loop1 = new AgentLoop({ store, llm: { model: 'test-model' }, config: { context: {} } });

    // 退避冷却
    const b1 = loop1.recordCompactSkipBackoff(sid, 'fidelity-blocked', { reasons: ['condition_missing'] });
    assert.equal(b1.consecutiveFailures, 1);
    assert.equal(b1.cooldownMs, 5000);
    assert.ok(loop1.getCompactBackoff(sid) !== null);
    const b2 = loop1.recordCompactSkipBackoff(sid, 'fidelity-blocked');
    assert.equal(b2.consecutiveFailures, 2);
    assert.equal(b2.cooldownMs, 10000);
    loop1.clearCompactBackoff(sid);
    assert.equal(loop1.getCompactBackoff(sid), null);

    // liveBudget 持久化
    loop1.recordSessionBudget(sid, {
      kept: 42,
      keptTokens: 48000,
      totalTokens: 60300,
      calibratedTotalTokens: 60300,
      budgetTokens: 56000,
      contextWindow: 128000,
      contextWindowSource: 'aurabot-override',
      watermarkRatio: 1.0768,
      foldingState: {
        mode: 'adaptive',
        band: 'RED',
        emoji: '🔴',
        label: '红灯·紧缩',
        activePinCount: 2,
        maxPinSlots: 5,
      },
    });
    loop1.dispose();

    // 模拟进程重启：新建空内存 AgentLoop，huanqi-routes 仍读回准确 56000 预算（而非 39%）
    const loop2 = new AgentLoop({ store, llm: { model: 'kimi-k3.2-flash' }, config: { context: {} } });
    const vitals = buildSessionVitalsPayload({
      targetSid: sid,
      config: { context: {} },
      llm: { model: 'kimi-k3.2-flash' },
      store,
      loop: loop2,
      tools: null,
    });
    assert.equal(vitals.source, 'live-budget-persisted');
    assert.equal(vitals.budgetTokens, 56000);
    assert.equal(vitals.estimatedTokens, 60300);
    assert.ok(vitals.usageRatio > 1.0, `重启后应保持 >100% 真实水位，实际=${vitals.usageRatio}`);
    assert.equal(vitals.foldingState.band, 'RED');
    assert.equal(vitals.foldingState.activePinCount, 2);
    loop2.dispose();
  } finally {
    store.cleanup();
  }
});

test('10. prepareHarnessContext 全字段透传 + shell.html 诚实徽章与状态栏 pill 验收', () => {
  const { store, sid } = makeTempSessionStore('s_prep_cfg');
  try {
    store.append(sid, FRAME.USER, { turnId: 't1', text: 'inspect code' });
    const prepared = prepareHarnessContext({
      store,
      sessionId: sid,
      currentTurnId: 't1',
      foldingMode: 'adaptive',
      greenRatio: 0.30,
      yellowRatio: 0.60,
      stepMaskEnabled: true,
      stepMaskKeepSteps: 8,
      stepMaskMinChars: 2400,
      stepMaskPressureChars: 96000,
      maxTokens: 128000,
      autoCompact: false,
      readonly: true,
    });
    assert.ok(prepared.foldingState);
    assert.equal(prepared.foldingState.mode, 'adaptive');
    assert.equal(prepared.foldingState.band, 'GREEN');
    assert.equal(prepared.foldingState.emoji, '🟢');
  } finally {
    store.cleanup();
  }

  const shellHtml = fs.readFileSync(fileURLToPath(new URL('../src/web/shell.html', import.meta.url)), 'utf8');
  assert.ok(shellHtml.includes('id="lungFoldingPill"'), 'shell.html 必须包含状态栏折叠 pill');
  assert.ok(shellHtml.includes('上下文已折叠'), 'shell.html 必须区分上下文已折叠');
  assert.ok(shellHtml.includes('展开全文'), 'shell.html 必须诚实显示展开全文');
  assert.ok(shellHtml.includes('已钉住 📌'), 'shell.html 必须显示已钉住 📌');
  assert.ok(shellHtml.includes('contextFolded') && shellHtml.includes('previewTruncated'));
});
