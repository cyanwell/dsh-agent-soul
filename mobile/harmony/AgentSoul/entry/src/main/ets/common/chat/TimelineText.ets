// 检查点时间轴（U-24，契约 §1.19 A）和检索白盒归因（U-20，§1.19 B）的纯文字规则。
// 照安卓 ui/chat/TimelineText.kt、ui/echo/EchoExplainText.kt，单测用例相同（src/test/TimelineText.test.ets）。
import { EngineError, KindCount } from '../../engine/EngineApi';

/** 检查点种类的中文名：bookmark / safety / compaction / base；认不出的原样。 */
export function cpKindLabel(kind: string): string {
  switch (kind) {
    case 'bookmark':
      return '书签';
    case 'safety':
      return '保护点';
    case 'compaction':
      return '换气';
    case 'base':
      return '会话开头';
    default:
      return kind;
  }
}

/** 原因的中文说法。 */
export function cpReasonLabel(reason: string): string {
  switch (reason) {
    case 'manual':
      return '手动';
    case 'pre-rewind-safety':
      return '回溯前自动保护';
    case 'watermark':
      return '到水位自动换气';
    default:
      return reason;
  }
}

/** 一行标题：有 label 用 label，没有就用种类名。 */
export function cpTitle(kind: string, label: string): string {
  const l = label.trim();
  return l.length > 0 ? l : cpKindLabel(kind);
}

/** 1234567 → 1.23M；45678 → 45.7K；其余原样。 */
export function compactNum(n: number): string {
  if (n >= 1000000) {
    return `${(n / 1000000).toFixed(2)}M`;
  }
  if (n >= 1000) {
    return `${(n / 1000).toFixed(1)}K`;
  }
  return `${n}`;
}

/** 「N 帧 · 约 T token」。 */
export function cpStatLine(frames: number, tokens: number): string {
  return `${frames} 帧 · 约 ${compactNum(tokens)} token`;
}

/** 带正负号的差值：+12 / −3 / 0（负号用 U+2212）。 */
export function signedNum(n: number): string {
  if (n > 0) {
    return `+${compactNum(n)}`;
  }
  if (n < 0) {
    return `−${compactNum(-n)}`;
  }
  return '0';
}

/** 帧类型的中文名。 */
export function frameKindName(kind: string): string {
  switch (kind) {
    case 'user':
      return '用户';
    case 'assistant':
      return '回复';
    case 'tool_call':
      return '工具调用';
    case 'tool_result':
      return '工具结果';
    case 'summary':
      return '检查点';
    case 'event':
      return '事件';
    case 'error':
      return '错误';
    case 'system':
      return '系统';
    default:
      return kind;
  }
}

/** 种类计数的一行：按次数降序、同次数按名字；空的给「无」。 */
export function kindsLine(list: KindCount[]): string {
  const xs = list.filter((k: KindCount) => k.count > 0);
  xs.sort((a: KindCount, b: KindCount) => a.count !== b.count ? b.count - a.count : (a.kind < b.kind ? -1 : (a.kind > b.kind ? 1 : 0)));
  const s = xs.map((k: KindCount) => `${frameKindName(k.kind)} ${k.count}`).join(' · ');
  return s.length > 0 ? s : '无';
}

/** 回溯预览的确认文字。 */
export function rewindConfirmText(title: string, hiddenFrames: number, hiddenTokens: number): string {
  return `回溯到「${title}」：之后的 ${hiddenFrames} 帧（约 ${compactNum(hiddenTokens)} token）会被跳过，不再进模型的上下文。` +
    '原话一帧不删，还能检索、导出；回溯前会自动打一个保护点，随时可以撤销。';
}

/** 对话里回溯分隔线的文字。 */
export function rewindDividerText(label: string, hiddenFrames: number): string {
  const l = label.trim();
  return `回溯到「${l.length > 0 ? l : '检查点'}」（跳过 ${hiddenFrames} 帧）`;
}

/** 时间轴相关错误的中文说法（§1.19 A 规则）。 */
export function timelineError(e: Error): string {
  if (e instanceof EngineError) {
    switch (e.code) {
      case 'TURN_ACTIVE':
        return '这个会话有回合在跑，或者正在换气：等它结束再来';
      case 'REWIND_STALE':
        return '中间有了新内容，这次确认作废了：请重新确认';
      case 'REWIND_TOKEN_INVALID':
        return '确认已过期或已经用过：请重新确认';
      default:
        return e.message;
    }
  }
  return e.message;
}

/** 令牌作废（要重新预览）。 */
export function rewindStale(e: Error): boolean {
  return e instanceof EngineError && (e.code === 'REWIND_STALE' || e.code === 'REWIND_TOKEN_INVALID');
}

// —— 检索白盒归因（U-20） ——
// 手机的检索只有一路：n-gram 词面，加上时间加分。没有向量、精排、2-hop，抽屉里不造这几路的数。

/** 分数保留两位。 */
export function score2(x: number): string {
  return x.toFixed(2);
}

/** 匹配方式：phrase 整串命中、terms 按词命中。 */
export function whyMatchLine(kind: string, matched: number, total: number): string {
  if (kind === 'phrase') {
    return '整串命中';
  }
  if (kind === 'terms') {
    return `按词命中：${matched} / ${total} 个词`;
  }
  return `${kind}：${matched} / ${total}`;
}

/** 最终分的算式：「词面 0.67 + 时间 0.10 = 0.77」；没有时间加分时只写词面。 */
export function whyFormula(lexical: number, temporal: number, total: number): string {
  return temporal === 0 ? `词面 ${score2(lexical)} = ${score2(total)}` :
    `词面 ${score2(lexical)} + 时间 ${score2(temporal)} = ${score2(total)}`;
}

/** 时间加分的原因；undefined 表示查询里没有时间意图（不显示这一行）。 */
export function whyTemporalReason(r?: string): string | undefined {
  if (r === undefined) {
    return undefined;
  }
  switch (r) {
    case 'in_window':
      return '在查询的时间范围内，加分';
    case 'outside_window':
      return '不在查询的时间范围内';
    case 'no_time':
      return '这条没有时间，不加分';
    default:
      return r;
  }
}

/** 走了哪几路。 */
export function whyChannels(list: string[]): string {
  const s = list.map((c: string) => c === 'ngram' ? '词面（n-gram）' : (c === 'temporal' ? '时间加分' : c)).join(' + ');
  return s.length > 0 ? s : '词面（n-gram）';
}

/** 没命中的词有几个。 */
export function whyMissed(matched: number, total: number): number {
  return Math.max(0, total - matched);
}

/** CRAG 裁决的说法；这一版内核恒为 undefined。 */
export function verdictText(v?: string): string | undefined {
  if (v === undefined) {
    return undefined;
  }
  switch (v) {
    case 'correct':
      return '结果可信';
    case 'ambiguous':
      return '结果存疑，建议换个说法再查';
    case 'incorrect':
      return '结果不相关';
    default:
      return v;
  }
}

function pad2(n: number): string {
  return n < 10 ? `0${n}` : `${n}`;
}

/** 毫秒 → MM-dd HH:mm。offsetMin 是相对 UTC 的分钟数（东八区 480）；单测给 0。 */
function mmddhhmm(ms: number, offsetMin: number): string {
  const d = new Date(ms + offsetMin * 60000);
  return `${pad2(d.getUTCMonth() + 1)}-${pad2(d.getUTCDate())} ${pad2(d.getUTCHours())}:${pad2(d.getUTCMinutes())}`;
}

/** 解析出的时间窗：「时间窗：12-01 00:00 ～ 12-08 00:00（上周）」；起止都没有时 undefined。 */
export function temporalWindowText(startMs: number | undefined, endMs: number | undefined, phrases: string[],
  offsetMin: number = -new Date().getTimezoneOffset()): string | undefined {
  if (startMs === undefined && endMs === undefined) {
    return undefined;
  }
  const a = startMs !== undefined ? mmddhhmm(startMs, offsetMin) : '不限';
  const b = endMs !== undefined ? mmddhhmm(endMs, offsetMin) : '现在';
  const ph = phrases.filter((p: string) => p.trim().length > 0).join('、');
  return `时间窗：${a} ～ ${b}` + (ph.length > 0 ? `（${ph}）` : '');
}
