// 对话页的小块纯逻辑：续跑横幅文案、肺活量条的档位 / 来源 / 数字写法、换气结果的说法（照安卓 ChatScreen / HarnessUi / ChatViewModel）。
import {
  CompactResult,
  ContextLevelKind,
  ContextVitalsInfo,
  PendingTurnKind,
  WindowSourceKind
} from '../../engine/EngineApi';
import { Palette } from '../Theme';

// —— 续跑 / 放弃横幅（G01，契约 §3.2） ——

/** 横幅标题（同安卓 ChatScreen 的 NoticeCard 标题）。 */
export function pendingTitle(kind: PendingTurnKind): string {
  if (kind === PendingTurnKind.Unconfirmed) {
    return '上一次请求发出后结果不明（不会自动重发）';
  }
  return '上一个回合被中断了（不会自动重发）';
}

/** 横幅说明：结果不明要写清楚「请求已经发出、续跑可能重复执行」；两种都说明「直接发新消息就当放弃」。 */
export function pendingHint(kind: PendingTurnKind): string {
  if (kind === PendingTurnKind.Unconfirmed) {
    return '上一次请求已经发出，但没收到结果，不知道做没做成：续跑可能重复执行。也可以放弃；直接发新消息就当放弃。';
  }
  return '可以接着上次停下的地方续跑，也可以放弃；直接发新消息就当放弃。';
}

// —— 肺活量条（G07，契约 §1.10） ——

/** 空的水位（还没取到时占位用）。 */
export const EMPTY_VITALS: ContextVitalsInfo = {
  sessionId: '',
  provider: '',
  model: '',
  estimatedTokens: 0,
  windowTokens: 0,
  windowSource: WindowSourceKind.Default,
  budgetTokens: 0,
  usageRatio: 0,
  level: ContextLevelKind.Ok,
  watermarkWarn: 0.45,
  watermarkAlert: 0.6,
  watermarkEmergency: 0.8,
  frameCount: 0,
  calibrated: false,
  canCompact: false
};

/** 档位的中文（电脑端 composer.rs:785-791）。 */
export function levelLabel(level: ContextLevelKind): string {
  if (level === ContextLevelKind.Emergency) {
    return '紧急';
  }
  if (level === ContextLevelKind.Alert) {
    return '预警';
  }
  if (level === ContextLevelKind.Warn) {
    return '温和';
  }
  return '充沛';
}

/** 档位的颜色：紧急 err、预警 warn、温和 info、充沛 accentPrimary（同安卓 levelLook）。 */
export function levelColor(level: ContextLevelKind, p: Palette): string {
  if (level === ContextLevelKind.Emergency) {
    return p.err;
  }
  if (level === ContextLevelKind.Alert) {
    return p.warn;
  }
  if (level === ContextLevelKind.Warn) {
    return p.info;
  }
  return p.accentPrimary;
}

export function windowSourceLabel(s: WindowSourceKind): string {
  if (s === WindowSourceKind.User) {
    return '手动覆写';
  }
  if (s === WindowSourceKind.Upstream) {
    return '上游探测';
  }
  if (s === WindowSourceKind.Preset) {
    return '预设';
  }
  return '默认';
}

/** 1234567 → 1.23M；45678 → 45.7K。 */
export function compactTokens(n: number): string {
  if (n >= 1000000) {
    return `${(n / 1000000).toFixed(2)}M`;
  }
  if (n >= 1000) {
    return `${(n / 1000).toFixed(1)}K`;
  }
  return `${Math.round(n)}`;
}

/** 0.4567 → 46。 */
export function percentOf(ratio: number): number {
  return Math.round(ratio * 100);
}

/** 比例夹到 0..1（usageRatio 上限是 1.5）。 */
export function clampRatio(ratio: number): number {
  if (Number.isNaN(ratio) || ratio < 0) {
    return 0;
  }
  return Math.min(1, ratio);
}

/** 肺活量明细第一行：估算 / 窗口（来源）· 帧数 · 校准没有。 */
export function vitalsLine(v: ContextVitalsInfo): string {
  const cal = v.calibrated ? ' · 已按真实用量校准' : ' · 未校准';
  return `估算 ${compactTokens(v.estimatedTokens)} / 窗口 ${compactTokens(v.windowTokens)}（${windowSourceLabel(v.windowSource)}）· ${v.frameCount} 帧${cal}`;
}

/** 肺活量明细第二行：水位线和每步预算。 */
export function watermarkLine(v: ContextVitalsInfo): string {
  return `水位线：温和 ${percentOf(v.watermarkWarn)}% · 预警 ${percentOf(v.watermarkAlert)}% · 紧急 ${percentOf(v.watermarkEmergency)}% · 每步预算 ${compactTokens(v.budgetTokens)}`;
}

/** 换气结果的一句话（同安卓 ChatViewModel.compact）。 */
export function compactMessage(r: CompactResult, useModel: boolean): string {
  if (!r.compacted && r.reason === 'below-min-frames') {
    return '内容还少，不用换气';
  }
  if (!r.compacted && r.reason === 'no-safe-cut-point') {
    return '现在找不到安全的切分点，稍后再试';
  }
  if (!r.compacted) {
    return `没有换气：${r.reason}`;
  }
  let msg = `换气完成：整理了 ${r.compactedFrames} 帧，省下约 ${r.savedTokens} token`;
  if (useModel && !r.usedModel) {
    msg += `（模型提炼没成功：${r.degradeReason ?? '原因不明'}，用了规则版）`;
  }
  return msg;
}

// —— 贴图（G06） ——

/** 当前模型不收图时的提示（附件入口置灰时显示）。 */
export const NO_VISION_HINT: string = '这个模型不收图片：到 设置 → 模型 里换一个，或在模型配置里打开图片识别';

/** [0, 1, …, n-1]，给 ForEach 用。 */
export function indexList(n: number): number[] {
  const out: number[] = [];
  for (let k = 0; k < n; k++) {
    out.push(k);
  }
  return out;
}
