// test/v300-huanqi-virtual-memory.test.mjs —— AgentSoul v3.0 Wave 2 换气虚拟内存端到端验收
import test from 'node:test';
import assert from 'node:assert/strict';
import { FRAME } from '../src/session/frame.mjs';
import { projectTurnFoldFrames } from '../src/agent/context-manager.mjs';
import {
  DEFAULT_STEP_MASK_CONFIG,
  mapCurrentTurnToolWaves,
  isProtectedMutationTool,
} from '../src/memory/huanqi/step-masker.mjs';
import {
  computeWorkingSetBreakdown,
  shouldTriggerEpochCompaction,
  extractPagedOutContract,
  createPagedOutRegistry,
} from '../src/memory/huanqi/working-set.mjs';

function makeBigPayload(label, repeat = 260) {
  return Array.from({ length: repeat }, (_, i) => `${label} line#${i + 1}: detailed search match record payload text`).join('\n');
}

test('1. 单回合 8 步长循环：严格保留最近 3 步完整原文，第 1-5 步大只读输出无损指针化，报错/写操作/活跃锁 100% 免疫', () => {
  assert.equal(DEFAULT_STEP_MASK_CONFIG.keepRecentSteps, 3);
  const tid = 'turn-long-001';
  const sid = 'sess-v3-huanqi';
  const frames = [
    { seq: 1, type: FRAME.USER, turnId: tid, text: '帮我彻底排查 8 个模块的日志并修复 bug' },
  ];

  let seq = 2;
  // 构造 8 步同一回合内的工具波次
  for (let step = 1; step <= 8; step += 1) {
    const callId = `call-${step}`;
    let toolName = 'soul_echo_search';
    let ok = true;
    let lifecycleKey = null;
    let lifecycleScope = null;
    if (step === 2) {
      ok = false; // 第 2 步是报错帧：必须免疫遮蔽
    } else if (step === 3) {
      toolName = 'write_file'; // 第 3 步是写操作确认：必须免疫遮蔽
    } else if (step === 4) {
      lifecycleKey = 'swarm:job-99';
      lifecycleScope = 'result'; // 第 4 步处于活跃任务锁：必须免疫遮蔽
    }

    frames.push({
      seq: seq++,
      type: FRAME.TOOL_CALL,
      turnId: tid,
      callId,
      name: toolName,
      args: { query: `step-${step}` },
      ...(lifecycleKey ? { lifecycleKey, lifecycleScope } : {}),
    });
    frames.push({
      seq: seq++,
      type: FRAME.TOOL_RESULT,
      turnId: tid,
      callId,
      name: toolName,
      ok,
      content: (ok ? '' : '[失败] ') + makeBigPayload(`STEP_${step}_${toolName}`),
      ...(lifecycleKey ? { lifecycleKey, lifecycleScope } : {}),
    });
  }

  const { totalWaves } = mapCurrentTurnToolWaves(frames, tid);
  assert.equal(totalWaves, 8);

  const proj = projectTurnFoldFrames(frames, {
    sessionId: sid,
    currentTurnId: tid,
    isLifecycleActive: (k) => k === 'swarm:job-99',
    stepMaskEnabled: true,
    stepMaskKeepSteps: 3,
  });

  const resultsByCall = new Map();
  for (const f of proj.frames) {
    if (f.type === FRAME.TOOL_RESULT) resultsByCall.set(f.callId, f);
  }

  // 第 1 步和第 5 步是超 3 步的纯只读大观察 → 必须触发步级无损遮蔽
  for (const maskedCall of ['call-1', 'call-5']) {
    const f = resultsByCall.get(maskedCall);
    assert.equal(f.__stepMasked, true, `${maskedCall} 应触发步级无损遮蔽`);
    assert.ok(String(f.__projectedContent).includes(`v4log:${sid}#seq=`), `${maskedCall} 必须携带不可变门牌`);
    assert.ok(f.__projectedContent.length < f.__origChars * 0.25, `${maskedCall} 应大幅压缩字符数`);
  }

  // 第 2 步（报错）、第 3 步（write_file）、第 4 步（活跃锁）→ 即使距尾 > 3 步也 100% 保护原样展开
  for (const protectedCall of ['call-2', 'call-3', 'call-4']) {
    const f = resultsByCall.get(protectedCall);
    assert.notEqual(f.__stepMasked, true, `${protectedCall} 属于白名单硬保护，绝不可提前遮蔽`);
    assert.ok(String(f.__projectedContent).includes('line#200'), `${protectedCall} 应保留完整原文`);
  }

  // 最近 3 步（第 6、7、8 步）→ 100% 保留完整原文
  for (const recentCall of ['call-6', 'call-7', 'call-8']) {
    const f = resultsByCall.get(recentCall);
    assert.notEqual(f.__stepMasked, true, `${recentCall} 在最近 3 步内，绝不可遮蔽`);
    assert.ok(String(f.__projectedContent).includes('line#250'), `${recentCall} 应保留完整原文`);
  }

  assert.equal(proj.stepMaskedCount, 2);
  assert.ok(proj.stepMaskedSavedTokens > 5000, '步级遮蔽应省下数千 Token');
  assert.equal(isProtectedMutationTool('edit_file'), true);
  assert.equal(isProtectedMutationTool('soul_echo_search'), false);
});

test('2. Stage 2 Cache-Aware 守门决策：严防 0-token 空压与冷却期击穿 KV Cache', () => {
  // 2a. 经 Stage 1 泄压后低于水位 → 绝不触发整段重写
  const g1 = shouldTriggerEpochCompaction({
    calibratedWatermark: 0.65,
    watermarkThreshold: 0.72,
    historySlotTokens: 30000,
    budgetTokens: 100000,
  });
  assert.equal(g1.allow, false);
  assert.equal(g1.reason, 'below_watermark_after_step_mask');

  // 2b. 水位超标但历史体量太小（系统前缀占比高）→ 严禁空压
  const g2 = shouldTriggerEpochCompaction({
    calibratedWatermark: 0.85,
    watermarkThreshold: 0.72,
    historySlotTokens: 3000,
    budgetTokens: 100000,
  });
  assert.equal(g2.allow, false);
  assert.equal(g2.reason, 'history_too_small_avoid_zero_save');

  // 2c. 冷却期内且增量小 → 护住 KV Cache 不重压
  const g3 = shouldTriggerEpochCompaction({
    calibratedWatermark: 0.85,
    watermarkThreshold: 0.72,
    historySlotTokens: 40000,
    budgetTokens: 100000,
    stepsSinceLastCompact: 1,
    historyGrowthSinceCompact: 1200,
  });
  assert.equal(g3.allow, false);
  assert.equal(g3.reason, 'cooldown_protect_kv_cache');

  // 2d. 真正满载且净省远超成本 → 放行纪元切换
  const g4 = shouldTriggerEpochCompaction({
    calibratedWatermark: 0.85,
    watermarkThreshold: 0.72,
    historySlotTokens: 50000,
    budgetTokens: 100000,
    stepsSinceLastCompact: 5,
    compactRatio: 0.5,
  });
  assert.equal(g4.allow, true);
  assert.ok(g4.estNetSave > 15000);
});

test('3. 三层虚拟内存水位分解 + 换气×ECHO 双向契约（pagedOutPtrs & pinnedAnchors）', () => {
  const ws = computeWorkingSetBreakdown({
    slotTokens: { persona: 8000, manual: 10000, index: 2000, history: 28000, input: 1000, material: 1000 },
    totalTokens: 50000,
    budgetTokens: 100000,
    foldedTools: { count: 10, savedTokens: 35000 },
    stepMasked: { count: 4, savedTokens: 18000 },
    cacheHitRatio: 0.91,
  });
  assert.equal(ws.version, 'huanqi-vm/3.0');
  assert.equal(ws.layers.prefixLockedTokens, 20000);
  assert.equal(ws.layers.warmPointerTokens, 650);
  assert.equal(ws.pointers.savedTokens, 35000);
  assert.equal(ws.cacheShield.status, 'strong');

  const contract = extractPagedOutContract([
    { seq: 10, type: FRAME.USER, text: '红线规定：严禁修改这 8 个 AuraBot 文件' },
    { seq: 11, type: FRAME.TOOL_RESULT, toolPtr: 'v4log:s1#seq=11', ok: false, content: 'Error: ECONNREFUSED 3002' },
    { seq: 12, type: FRAME.ASSISTANT, text: '好，普通闲聊一句' },
  ], 's1');
  assert.equal(contract.pagedOutPtrs.length, 3);
  assert.ok(contract.pinnedAnchors.length >= 2, '应精准锁定硬红线与报错锚点');

  const reg = createPagedOutRegistry(2);
  reg.record('s1', ['p1', 'p2', 'p3']);
  assert.deepEqual(reg.list('s1'), ['p2', 'p3']);
});
