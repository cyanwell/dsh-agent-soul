#!/usr/bin/env node
// tools/checkpoint-timeline-selftest.mjs —— 会话压缩与时间连续性 + 模型有效窗口专项自检（Design v0.2 §9.8）
//
// 隐私红线：仅使用内存与系统临时目录脱敏夹具，绝不触碰生产数据目录。

import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';

import { estimateSegmentedTokens, createTokenUsageCalibrator } from '../src/llm/token-estimate.mjs';
import {
  resolveEffectiveContextWindow,
  computeEffectiveContextBudget,
  isContextLengthOverflowError,
} from '../src/llm/context-window.mjs';
import { DEFAULTS } from '../src/config.mjs';
import { SessionStore } from '../src/session/store.mjs';
import { FRAME } from '../src/session/frame.mjs';
import { compactNativeSession, compactNativeSessionAsync, CHECKPOINT_TIMELINE_FORMAT } from '../src/agent/context-manager.mjs';
import {
  buildTimelineSkeleton,
  validateAndMergeModelFill,
  finalizeTimelineState,
  renderTimelineCheckpoint,
  formatCheckpointTailAge,
} from '../src/agent/checkpoint-timeline.mjs';
import { createEmptyThreadState, ingestFramesIntoThreadStateSync } from '../src/agent/session-threads.mjs';

let pass = 0;
let fail = 0;

function check(label, cond, detail = '') {
  if (cond) {
    pass += 1;
    console.log(`  ✓ ${label}${detail ? '  ' + detail : ''}`);
  } else {
    fail += 1;
    console.error(`  ✗ ${label}${detail ? '  ' + detail : ''}`);
  }
}

async function main() {
  console.log('\n① 分段 Token 估算与模型有效窗口解析');
  const enTok = estimateSegmentedTokens('The quick brown fox jumps over the lazy dog. '.repeat(20));
  const oldEnTok = Math.ceil(('The quick brown fox jumps over the lazy dog. '.repeat(20)).length / 2.2);
  check('英文分段估算修正 /2.2 高估', enTok < oldEnTok * 0.75, `${enTok} vs ${oldEnTok}`);

  const cal = createTokenUsageCalibrator();
  cal.observe({ modelId: 'm1', sessionId: 's1', estimatedTokens: 1000, actualInputTokens: 1150 });
  check('EMA 真实 usage 校准因子生效', cal.getFactor('m1') > 1.0 && cal.getFactor('m1') <= 1.45, `factor=${cal.getFactor('m1')}`);

  const cfg = structuredClone(DEFAULTS);
  const wDefault = resolveEffectiveContextWindow({ config: cfg, providerId: 'custom', modelId: 'unknown-local-model' });
  check('上游未知模型默认 1M 并标注 default 提示', wDefault.contextWindowSource === 'default' && wDefault.contextWindow === 1048576 && Boolean(wDefault.warning));
  const wPreset = resolveEffectiveContextWindow({ config: cfg, providerId: 'anthropic', modelId: 'claude-sonnet-4-5' });
  check('内置预设模型标注为 preset', wPreset.contextWindowSource === 'preset' && wPreset.contextWindow === 200000);
  cfg.llm.provider = 'custom';
  cfg.llm.contextWindow = 32768;
  const wUser = resolveEffectiveContextWindow({ config: cfg, providerId: 'custom', modelId: 'unknown-local-model' });
  check('用户手动窗口覆盖优先级最高', wUser.contextWindowSource === 'user' && wUser.contextWindow === 32768);

  const b32 = computeEffectiveContextBudget({ contextWindow: 32768, maxOutputTokens: 4096 });
  check('32K 小窗有效预算早于上游报错触发', b32.budgetTokens === Math.floor(32768 * 0.90) - 4096 - Math.floor(32768*0.05) && b32.budgetTokens+4096 < 32768, `budget=${b32.budgetTokens}`);
  check('OpenAI 超长 400 精准识别', isContextLengthOverflowError({ status: 400, message: 'context_length_exceeded' }, 'openai') === true);
  check('普通参数 400 绝不误判为超长', isContextLengthOverflowError({ status: 400, message: 'invalid_parameter' }, 'openai') === false);

  console.log('\n② 回合级线索归类、HMM 权重与时间轴两段校验');
  const baseT = Date.UTC(2026, 11, 7, 15, 0, 0);
  const thState = createEmptyThreadState('st_self');
  ingestFramesIntoThreadStateSync(thState, [
    { seq: 1, t: baseT, type: FRAME.USER, text: '核查 rolling.rs 分卷压缩与 CRC32 校验' },
    { seq: 2, t: baseT + 60_000, type: FRAME.ASSISTANT, text: 'rolling.rs 分卷 deflate 与 CRC32 已核实正常' },
    { seq: 3, t: baseT + 120_000, type: FRAME.USER, text: '那这个呢？' },
    { seq: 4, t: baseT + 180_000, type: FRAME.ASSISTANT, text: 'rolling.rs 索引重建也正常' },
    { seq: 5, t: baseT + 240_000, type: FRAME.USER, text: '换个话题，themes.html 暗色卡片圆角与配色优化' },
    { seq: 6, t: baseT + 300_000, type: FRAME.ASSISTANT, text: 'themes.html 暗色渐变背景和卡片圆角已梳理' },
    { seq: 7, t: baseT + 360_000, type: FRAME.USER, text: '把 themes.html 卡片圆角改成 14px 并调高对比度' },
    { seq: 8, t: baseT + 420_000, type: FRAME.ASSISTANT, text: 'themes.html 暗色卡片圆角与对比度已更新' },
    { seq: 9, t: baseT + 500_000, type: FRAME.USER, text: '回到 rolling.rs 再确认一下配额 prune 和 CRC32' },
    { seq: 10, t: baseT + 560_000, type: FRAME.ASSISTANT, text: 'rolling.rs 配额清理不会破坏 CRC32 封存' },
  ]);
  check('A→B→A 回归同线索且短追问不裂线', thState.threads.length === 2 && thState.threads[0].episodes.length >= 2 && thState.activeThreadId === 'T1');

  const sk = buildTimelineSkeleton({
    sessionId: 'st_self',
    toCompact: [
      { seq: 1, t: baseT, type: FRAME.USER, text: '核查压缩机制与绝对时间锚点' },
      { seq: 2, t: baseT + 60_000, type: FRAME.ASSISTANT, text: '已核实需采用绝对时间与门牌' },
      { seq: 3, t: baseT + 9 * 3600_000, type: FRAME.USER, text: '决定采用同步模型填写，保留陪伴事件' },
      { seq: 4, t: baseT + 9 * 3600_000 + 60_000, type: FRAME.ASSISTANT, text: '已记录同步模型填写与陪伴开关' },
    ],
    coveredFromSeq: 1,
    coveredToSeq: 4,
    generatedAtMs: baseT + 9 * 3600_000 + 120_000,
  });
  validateAndMergeModelFill(sk, JSON.stringify({
    episodes: [
      { episodeId: sk.newEpisodes[0].episodeId, kind: '发现', fact: '昨天 10:30 核查完成', relation: '' }, // 应被拦下
      { episodeId: sk.newEpisodes[1].episodeId, kind: '决定', decider: '用户', fact: '同步模型填写并保留陪伴事件', relation: '' },
    ],
  }));
  check('校验器精准拦截模型自拟时刻与相对时间词', sk.modelFillMeta.rejectedFields >= 1);
  const stFinal = finalizeTimelineState(sk);
  const txt1 = renderTimelineCheckpoint(stFinal);
  const txt2 = renderTimelineCheckpoint(stFinal);
  check('检查点重复渲染 100% 逐字节稳定', txt1 === txt2);
  check('跨 9 小时间隔插入显式间隔标记', txt1.includes('间隔约 9 小时'));
  check('包尾距今换算行格式正确', formatCheckpointTailAge({ timelineState: stFinal }, new Date(stFinal.coveredEndMs + 18 * 60_000)).includes('约 18 分钟'));

  console.log('\n③ 临时会话端到端压缩落盘');
  const tmpDir = fs.mkdtempSync(path.join(os.tmpdir(), 'as-ckpt-self-'));
  try {
    const store = new SessionStore(tmpDir);
    const sid = store.create(tmpDir, null, { id: 's_self_ckpt' }).id;
    for (let i = 1; i <= 8; i++) {
      store.append(sid, FRAME.USER, { text: `推进第 ${i} 步模块测试与验收` });
      store.append(sid, FRAME.ASSISTANT, { text: `已完成第 ${i} 步校验与记录` });
    }
    const cSync = compactNativeSession({ store, sessionId: sid, reason: 'selftest', keepTailFrames: 4, ratio: 0.6, force: true });
    check('同步 compactNativeSession 产出 thread-timeline-v1', cSync.ok && cSync.compacted && cSync.format === CHECKPOINT_TIMELINE_FORMAT);
    const cAsync = await compactNativeSessionAsync({ store, sessionId: sid, reason: 'selftest-async', keepTailFrames: 2, ratio: 0.6, force: true, checkpointOpts: { modelFill: false } });
    check('异步连环 compactNativeSessionAsync 继承前序检查点', cAsync.ok && cAsync.compacted && cAsync.coveredFromSeq === 1);
  } finally {
    try { fs.rmSync(tmpDir, { recursive: true, force: true }); } catch { /* ignore */ }
  }

  console.log(`\n自检汇总：${pass} 通过 / ${fail} 失败`);
  process.exit(fail === 0 ? 0 : 1);
}

main().catch((err) => {
  console.error(err);
  process.exit(1);
});
