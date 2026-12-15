// src/memory/huanqi/step-masker.mjs —— 换气 v3.0 Stage 1：单回合步级无损观察遮蔽引擎
// ============================================================================
// 理论依据：
//   - JetBrains Research (NeurIPS): Agent 上下文 ~84% 来自工具观察输出，结构化指针遮蔽旧观察
//     即可腰斩推理成本并匹配/超越昂贵 LLM 摘要，同时彻底避免摘要吞掉错误信号引发死循环。
//   - ECHO 第一性哲学「全忆永不删」：遮蔽仅发生在发给模型前的内存投影，磁盘原帧 100% 无损，
//     每条遮蔽胶囊均携带不可变门牌 v4log:<sid>#seq=<seq>（或 toolPtr），点击/调用即可零损耗回页。
//
// 硬保护白名单（绝不提前遮蔽）：
//   1. 当前回合最近 keepRecentSteps 步（默认 3 步，用户拍板选项 A）；
//   2. 失败/报错帧（ok === false 或 [失败] 前缀）；
//   3. 活跃生命周期锁（lifecycleKey 仍在进行中）；
//   4. 写操作/编辑确认类工具（write_file / edit_file / apply_patch / create / delete 等）或 foldPolicy === 'never'；
//   5. 短小输出（< minMaskChars，默认 1200 字符）。

import { FRAME } from '../../session/frame.mjs';
import {
  extractToolDigest,
  renderToolPointer,
  resolveKnownToolDigest,
} from '../../tools/digest-protocol.mjs';

export const DEFAULT_STEP_MASK_CONFIG = Object.freeze({
  enabled: true,
  keepRecentSteps: 3,
  minMaskChars: 1200,
  // Cache-Aware 压力门槛：单回合内工具观察总字符未超过该阈值（默认 96KB ≈ 43K tokens）前，
  // 保持 100% 逐字节 append-only，严防低水位短工具链提前改写历史帧击穿 95%-99% Prompt Prefix KV Cache。
  pressureChars: 96000,
});

const WRITE_OR_MUTATE_TOOL_RE = /(?:write|edit|patch|delete|remove|create|mkdir|rename|move|commit|push|apply|save|set_|update_|put_|post_)/i;

/**
 * 判定该工具是否属于变更/写入确认型（此类输出通常短且承载状态契约，单回合内不提前遮蔽）。
 */
export function isProtectedMutationTool(toolName) {
  const n = String(toolName || '').trim();
  if (!n) return false;
  return WRITE_OR_MUTATE_TOOL_RE.test(n);
}

/**
 * 为当前回合内的 TOOL_RESULT 帧按时间顺序划定「步波次索引（stepWaveIndex）」。
 * 同一批连续的 TOOL_RESULT（无中间 ASSISTANT/TOOL_CALL 隔断）归为同一步。
 * 返回 Map<frameArrayIdx, { waveIdx, wavesFromLatest }>。
 */
export function mapCurrentTurnToolWaves(frames, currentTurnId) {
  const waveByIdx = new Map();
  if (!Array.isArray(frames) || !currentTurnId) {
    return { waveByIdx, totalWaves: 0 };
  }
  const tid = String(currentTurnId);
  let wave = -1;
  let inResultRun = false;

  for (let i = 0; i < frames.length; i += 1) {
    const f = frames[i];
    if (!f) continue;
    const isThisTurn = f.turnId && String(f.turnId) === tid;
    if (isThisTurn && f.type === FRAME.TOOL_RESULT) {
      if (!inResultRun) {
        wave += 1;
        inResultRun = true;
      }
      waveByIdx.set(i, { waveIdx: wave, wavesFromLatest: 0 });
    } else if (isThisTurn && (f.type === FRAME.TOOL_CALL || f.type === FRAME.ASSISTANT || f.type === FRAME.USER)) {
      inResultRun = false;
    }
  }

  const totalWaves = wave + 1;
  if (totalWaves > 0) {
    const latestWave = totalWaves - 1;
    for (const info of waveByIdx.values()) {
      info.wavesFromLatest = latestWave - info.waveIdx;
    }
  }
  return { waveByIdx, totalWaves };
}

/**
 * 判定当前回合内的某条 TOOL_RESULT 是否应当触发「步级无损观察遮蔽」，若触发则生成紧凑指针文本。
 */
export function tryStepMaskToolResult({
  frame,
  rawText,
  wavesFromLatest,
  sessionId,
  pairedArgs = {},
  isFailed = false,
  isLifecycleActive = false,
  config = DEFAULT_STEP_MASK_CONFIG,
}) {
  const cfg = Object.assign({}, DEFAULT_STEP_MASK_CONFIG, config || {});
  if (cfg.enabled === false) return { masked: false };
  if (!frame || frame.type !== FRAME.TOOL_RESULT) return { masked: false };

  const keepSteps = Math.max(1, Math.trunc(Number(cfg.keepRecentSteps) || DEFAULT_STEP_MASK_CONFIG.keepRecentSteps));
  const minChars = Math.max(256, Math.trunc(Number(cfg.minMaskChars) || DEFAULT_STEP_MASK_CONFIG.minMaskChars));

  // 白名单硬保护
  if (wavesFromLatest < keepSteps) return { masked: false, reason: 'within_recent_steps' };
  if (isFailed) return { masked: false, reason: 'failed_tool_protected' };
  if (isLifecycleActive) return { masked: false, reason: 'lifecycle_active_protected' };
  if (frame.foldPolicy === 'never') return { masked: false, reason: 'fold_policy_never' };
  if (isProtectedMutationTool(frame.name)) return { masked: false, reason: 'mutation_tool_protected' };

  const text = String(rawText || '');
  if (text.length < minChars) return { masked: false, reason: 'below_min_chars' };
  if (
    text.startsWith('[TOOL_REF ')
    || text.startsWith('[TOOL_SUPERSEDED ')
    || text.startsWith('[STEP_MASK ')
  ) {
    return { masked: false, reason: 'already_masked' };
  }

  const ptr = frame.toolPtr || `v4log:${sessionId || 'unknown'}#seq=${frame.seq ?? '?'}`;
  let pointerText = '';
  let summary = '';

  if (typeof frame.pointerText === 'string' && frame.pointerText.trim() && frame.pointerText.length < text.length * 0.65) {
    pointerText = frame.pointerText.trim();
    summary = String(frame.digestSummary || '').trim();
  } else {
    const spec = resolveKnownToolDigest(frame.name) || { kind: 'generic', foldPolicy: 'auto' };
    const digest = extractToolDigest(
      { name: frame.name || 'tool', digest: spec },
      pairedArgs,
      text,
      text,
      { ok: true },
    );
    summary = String(digest.summary || '').trim();
    pointerText = renderToolPointer({
      ptr,
      toolName: frame.name || 'tool',
      ok: true,
      origBytes: Buffer.byteLength(text, 'utf8'),
      origLines: text ? text.split('\n').length : 0,
      targetLine: digest.targetLine,
      summary,
      highlights: digest.highlights,
    });
  }

  // 必须净省至少 35% 字符才执行遮蔽，避免无效折腾
  if (!pointerText || pointerText.length >= text.length * 0.65) {
    return { masked: false, reason: 'insufficient_savings' };
  }

  const savedChars = Math.max(0, text.length - pointerText.length);
  return {
    masked: true,
    ptr,
    pointerText,
    summary,
    origChars: text.length,
    foldedChars: pointerText.length,
    savedChars,
    savedTokens: Math.ceil(savedChars / 2.2),
    wavesFromLatest,
  };
}

export default {
  DEFAULT_STEP_MASK_CONFIG,
  isProtectedMutationTool,
  mapCurrentTurnToolWaves,
  tryStepMaskToolResult,
};
