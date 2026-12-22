// 对话页回合控制的纯逻辑（照安卓 chat/TurnControls.kt、ChatItems.groupFrames、providers/pickEffort）：
// 本轮步数上限的几档和本机记忆、步数到顶横幅的说法、会话级模型的写法和挡位挑选、历史思考挂到回复上、检索跳转找条目。
import {
  FrameItem,
  ModelProfileInfo,
  UNLIMITED_STEPS,
  reasoningEffortLabel
} from '../../engine/EngineApi';
import { ChatItem } from '../Logic';

// —— 本轮步数上限（A32 / F05，同安卓 StepCap、电脑端输入区「步数」那一组） ——

/**
 * 输入区「步数」的一档。steps 是发新消息时填给 startTurn 的 maxSteps：
 * -1 = 跟随设置（不传，用设置里的 maxSteps）；0（UNLIMITED_STEPS）= 不封顶，内核仍有 500 步的安全上限。
 * key 是存在本机的写法，short 是按钮上的短字。
 */
export class StepCap {
  key: string;
  steps: number;
  short: string;
  label: string;

  constructor(key: string, steps: number, short: string, label: string) {
    this.key = key;
    this.steps = steps;
    this.short = short;
    this.label = label;
  }
}

export const STEP_CAP_FOLLOW: StepCap = new StepCap('follow', -1, '跟随', '跟随设置（用设置里的步数上限）');

/** 几档（同安卓 StepCap.entries）。 */
export const STEP_CAPS: StepCap[] = [
  STEP_CAP_FOLLOW,
  new StepCap('120', 120, '120', '120 步'),
  new StepCap('300', 300, '300', '300 步'),
  new StepCap('unlimited', UNLIMITED_STEPS, '∞', '不封顶（防失控安全上限 500 步）')
];

/** AppStorage 键（经 PersistentStorage 落盘）：选的那一档，之后每次发新消息都按它（插话不受影响）。 */
export const STEP_CAP_KEY: string = 'chatStepCap';

let stepCapPersisted: boolean = false;

/** 读本机记住的那一档（第一次调时登记落盘；要在界面起来以后调，比如 aboutToAppear 里）。 */
export function loadStepCap(): string {
  if (!stepCapPersisted) {
    stepCapPersisted = true;
    PersistentStorage.persistProp(STEP_CAP_KEY, STEP_CAP_FOLLOW.key);
  }
  return stepCapOf(AppStorage.get<string>(STEP_CAP_KEY) ?? STEP_CAP_FOLLOW.key).key;
}

export function saveStepCap(key: string): void {
  AppStorage.setOrCreate<string>(STEP_CAP_KEY, stepCapOf(key).key);
}

/** 按 key 找那一档；认不得的当「跟随设置」。 */
export function stepCapOf(key: string): StepCap {
  const hit = STEP_CAPS.find((c: StepCap) => c.key === key);
  return hit !== undefined ? hit : STEP_CAP_FOLLOW;
}

/** 选了一档后的短提示（同安卓）。 */
export function stepCapToast(c: StepCap): string {
  if (c.steps < 0) {
    return '本轮步数改回跟随设置';
  }
  if (c.steps === UNLIMITED_STEPS) {
    return '本轮步数不封顶（防失控安全上限 500 步）';
  }
  return `本轮步数上限设为 ${c.steps} 步`;
}

// —— 步数到顶（A33，电脑端 appendContinueCard） ——

/** 横幅正文：走了几步（回合流的 Finished 带 steps；只从总线知道结束时可能是 0）。 */
export function stepLimitText(steps: number): string {
  if (steps > 0) {
    return `这一轮走了 ${steps} 步，到了上限，阶段成果已经保存。要接着做吗？`;
  }
  return '这一轮的步数到了上限，阶段成果已经保存。要接着做吗？';
}

// —— 会话级模型（A31 / FFI 17） ——

/** 思考挡位的后缀「 · 思考 高」；没有就是空串。 */
export function effortSuffix(effort: string): string {
  return effort.length > 0 ? ` · 思考 ${reasoningEffortLabel(effort)}` : '';
}

/**
 * 选模型时带的思考强度（同安卓 pickEffort）：模型不支持思考（或能力查不到）就不发，给空串；
 * 支持时沿用当前已选的挡位（这个模型也有这一挡才行），否则用它的默认挡。
 */
export function pickEffort(prof: ModelProfileInfo | null, current: string): string {
  if (prof === null || !prof.supportsReasoning) {
    return '';
  }
  if (current.length > 0 && (current === 'off' || prof.reasoningEfforts.includes(current))) {
    return current;
  }
  return prof.defaultReasoningEffort;
}

// —— 历史帧的思考（FFI 17 FrameItem.reasoning） ——

function withReasoningText(f: FrameItem, reasoning: string): FrameItem {
  const c: FrameItem = {
    seq: f.seq,
    kind: f.kind,
    subKind: f.subKind,
    t: f.t,
    text: f.text,
    toolName: f.toolName,
    steer: f.steer,
    images: f.images,
    reasoning: reasoning,
    rewoundAway: f.rewoundAway,
    rewind: f.rewind
  };
  return c;
}

/**
 * 历史思考挂到回复上（同安卓 groupFrames）：同一轮里各步的思考攒起来，挂到这一轮下一条显示出来的回复上，
 * 和进行中回合一样一轮一个思考块；中间只有思考、没有正文的步照旧不单独显示。用户开了新的一轮（插话不算），上一轮没挂出去的丢掉。
 * 没有可挂的就原样返回 items。
 */
export function withReasoning(items: ChatItem[], frames: FrameItem[]): ChatItem[] {
  const bySeq = new Map<number, string>();
  let thinking = '';
  for (const f of frames) {
    if (f.kind === 'user' && !f.steer) {
      thinking = '';
    }
    if (f.kind !== 'assistant') {
      continue;
    }
    const r = (f.reasoning ?? '').trim();
    if (r.length > 0) {
      thinking = thinking.length > 0 ? `${thinking}\n\n${r}` : r;
    }
    if (f.text.trim().length > 0 && thinking.length > 0) {
      bySeq.set(f.seq, thinking);
      thinking = '';
    }
  }
  if (bySeq.size === 0) {
    return items;
  }
  return items.map((it: ChatItem) => {
    const f = it.frame;
    if (f === undefined) {
      return it;
    }
    const r = bySeq.get(f.seq);
    if (r === undefined) {
      return it;
    }
    const out: ChatItem = { key: it.key, frame: withReasoningText(f, r), away: it.away };
    return out;
  });
}

// —— 检索跳转 ——

/** 条目从哪一帧开始：单条就是那一帧，工具组的键是 `t<第一帧>`。 */
function itemStartSeq(it: ChatItem): number {
  const f = it.frame;
  if (f !== undefined) {
    return f.seq;
  }
  const n = parseInt(it.key.substring(1), 10);
  return Number.isNaN(n) ? -1 : n;
}

/** 帧号 seq 落在哪一个条目里（那一帧本身不显示就算到它前面最近的一条）；都在它后面给 0，没有条目给 -1。 */
export function itemIndexOfSeq(items: ChatItem[], seq: number): number {
  if (items.length === 0) {
    return -1;
  }
  let idx = 0;
  for (let i = 0; i < items.length; i++) {
    const s = itemStartSeq(items[i]);
    if (s >= 0 && s <= seq) {
      idx = i;
    } else if (s > seq) {
      break;
    }
  }
  return idx;
}
