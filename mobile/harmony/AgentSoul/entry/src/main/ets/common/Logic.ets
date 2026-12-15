// 纯逻辑：帧分组、工具组标题、状态和类型的中文、供应商标识（照安卓 ChatItems.kt / ProvidersScreen.kt）。
import {
  FrameItem,
  KeyStatus,
  PhaseKind,
  ToolRun,
  ToolRunStatus,
  TurnPhase,
  copyTool
} from '../engine/EngineApi';

/** 默认账本名（同安卓 DEFAULT_LEDGER_NAME）。 */
export const DEFAULT_LEDGER_NAME: string = '记忆账本';

/** 界面条目：单条帧，或者一组连续的工具调用。 */
export interface ChatItem {
  key: string;
  frame?: FrameItem;
  tools?: ToolRun[];
  /** 被回溯跳过了（U-24，FrameItem.rewoundAway）：整项画灰；工具组里有一帧被跳过就算。 */
  away?: boolean;
}

const SHOWN_EVENTS: string[] = ['step-limit', 'loop-repeat-break', 'huanqi-native-compact', 'huanqi-break'];

/** 界面上要显示的帧（其余帧类型不显示）。 */
export function shownFrame(f: FrameItem): boolean {
  if (f.kind === 'user' || f.kind === 'tool_call' || f.kind === 'tool_result' || f.kind === 'error') {
    return true;
  }
  if (f.kind === 'assistant') {
    return f.text.trim().length > 0;
  }
  if (f.kind === 'summary') {
    return f.subKind === 'native-checkpoint';
  }
  if (f.kind === 'event') {
    return SHOWN_EVENTS.includes(f.subKind ?? '');
  }
  // 回溯控制帧（U-24，§1.19 A）：画一条分隔线「回溯到 <label>（跳过 N 帧）」
  if (f.kind === 'rewind') {
    return f.rewind !== undefined;
  }
  return false;
}

/** 把帧序列分成「单条」和「工具组」：连续的 tool_call / tool_result 合成一组，结果按工具名配给最近一个还没结果的调用。 */
export function groupFrames(frames: FrameItem[]): ChatItem[] {
  const out: ChatItem[] = [];
  let calls: ToolRun[] = [];
  let first = 0;
  let inGroup = false;
  let away = false;
  const close = (): void => {
    if (inGroup && calls.length > 0) {
      // 历史里只有调用、没有结果的（回合被打断）：不算在跑
      const done: ToolRun[] = calls.map((c: ToolRun) => {
        const x = copyTool(c);
        if (x.status === ToolRunStatus.Running) {
          x.status = ToolRunStatus.Done;
        }
        return x;
      });
      const item: ChatItem = { key: `t${first}`, tools: done, away: away };
      out.push(item);
    }
    calls = [];
    inGroup = false;
    away = false;
  };
  for (const f of frames) {
    if (!shownFrame(f)) {
      continue;
    }
    const isTool = f.kind === 'tool_call' || f.kind === 'tool_result';
    if (!isTool) {
      close();
      const item: ChatItem = { key: `f${f.seq}`, frame: f, away: f.rewoundAway === true };
      out.push(item);
      continue;
    }
    if (!inGroup) {
      inGroup = true;
      first = f.seq;
    }
    if (f.rewoundAway === true) {
      away = true;
    }
    const name = f.toolName ?? '?';
    if (f.kind === 'tool_call') {
      const c: ToolRun = { id: `c${f.seq}`, name: name, args: f.text, status: ToolRunStatus.Running };
      calls.push(c);
    } else {
      let idx = -1;
      for (let i = calls.length - 1; i >= 0; i--) {
        if (calls[i].name === name && calls[i].result === undefined) {
          idx = i;
          break;
        }
      }
      if (idx >= 0) {
        calls[idx].result = f.text;
        calls[idx].status = ToolRunStatus.Done;
      } else {
        const r: ToolRun = { id: `r${f.seq}`, name: name, args: '', result: f.text, status: ToolRunStatus.Done };
        calls.push(r);
      }
    }
  }
  close();
  return out;
}

/** 进行中回合的工具事件按 id 合并（后来的覆盖先来的）。 */
export function mergeTool(list: ToolRun[], e: ToolRun): ToolRun[] {
  const out = list.slice();
  const i = out.findIndex((t: ToolRun) => t.id === e.id);
  if (i >= 0) {
    const merged = copyTool(e);
    if (merged.args.length === 0) {
      merged.args = out[i].args;
    }
    out[i] = merged;
  } else {
    out.push(copyTool(e));
  }
  return out;
}

/** 工具组标题（电脑端 tool_group.rs:236-257）。 */
export function toolGroupSummary(calls: ToolRun[]): string {
  const running = calls.filter((c: ToolRun) => c.status === ToolRunStatus.Running).length;
  const errs = calls.filter((c: ToolRun) => c.status === ToolRunStatus.Failed || c.status === ToolRunStatus.Denied).length;
  let total = 0;
  let known = 0;
  for (const c of calls) {
    if (c.durationMs !== undefined) {
      total += c.durationMs;
      known += 1;
    }
  }
  let dur = '';
  if (running > 0) {
    dur = '执行中';
  } else if (known === 0) {
    dur = '已完成';
  } else if (total >= 1000) {
    dur = `${(total / 1000).toFixed(1)}s`;
  } else {
    dur = `${total}ms`;
  }
  if (running > 0) {
    return `正在执行工具 · ${calls.length} 次调用（进行中 ${running}）`;
  }
  if (errs > 0) {
    return `执行耗时 ${dur} · ${calls.length} 次工具调用（${errs} 异常）`;
  }
  return `执行耗时 ${dur} · ${calls.length} 次工具调用`;
}

export function toolStatusLabel(s: ToolRunStatus): string {
  if (s === ToolRunStatus.Running) {
    return '运行中';
  }
  if (s === ToolRunStatus.Ok) {
    return '成功';
  }
  if (s === ToolRunStatus.Failed) {
    return '异常';
  }
  if (s === ToolRunStatus.Denied) {
    return '被拒';
  }
  return '已完成';
}

/** 回合状态的中文（安卓 ChatScreen 同款）。 */
export function phaseLabel(p: TurnPhase): string {
  if (p.kind === PhaseKind.Requesting) {
    return `第 ${p.step} 步：请求中`;
  }
  if (p.kind === PhaseKind.Streaming) {
    return `第 ${p.step} 步：输出中`;
  }
  if (p.kind === PhaseKind.RunningTool) {
    return `第 ${p.step} 步：执行 ${p.tool}`;
  }
  if (p.kind === PhaseKind.WaitingUser) {
    return '等你回答';
  }
  if (p.kind === PhaseKind.WaitingApproval) {
    return '等你批准';
  }
  if (p.kind === PhaseKind.Finishing) {
    return '收尾';
  }
  return '排队';
}

/** 事件帧的中文。 */
export function eventLabel(subKind: string | undefined): string {
  if (subKind === 'step-limit') {
    return '步数到了本轮上限';
  }
  if (subKind === 'loop-repeat-break') {
    return '检测到重复调用，已熔断';
  }
  if (subKind === 'huanqi-native-compact') {
    return '上下文换气整理';
  }
  if (subKind === 'huanqi-break') {
    return '已触发换气熔断';
  }
  return '事件';
}

/** 账本条目类型的中文名（类型代码是协议，照旧）。 */
export function ledgerTypeLabel(t: string): string {
  if (t === 'fact') {
    return '事实';
  }
  if (t === 'gain') {
    return '得';
  }
  if (t === 'loss') {
    return '失';
  }
  if (t === 'promise') {
    return '承诺';
  }
  if (t === 'lead') {
    return '主导';
  }
  if (t === 'shelved') {
    return '搁置';
  }
  if (t === 'persona') {
    return '人格';
  }
  if (t === 'container') {
    return '容器';
  }
  return t;
}

/** 门牌给人看：`墨:12` 显示成「<账本名> 第 12 行」，别的门牌原样。 */
export function displayRef(ref: string, ledgerName: string): string {
  const s = ref.trim();
  const m = s.match(/^墨:([1-9][0-9]*)$/);
  if (m === null) {
    return ref;
  }
  return `${ledgerName} 第 ${m[1]} 行`;
}

export function keyLabel(k: KeyStatus): string {
  if (k === KeyStatus.Stored) {
    return 'key 已加密保存';
  }
  if (k === KeyStatus.NeedsReentry) {
    return 'key 需要重新输入';
  }
  if (k === KeyStatus.NotNeeded) {
    return '免 key';
  }
  return '还没有 key';
}

/** 内置预设的别名（与 soul-llm 预设表一致）：自定义供应商不能占用。撞了引擎也会拦，这里只是提前避开。 */
const PRESET_ALIASES: string[] = ['deepseek', 'google', 'google-gemini', 'claude', 'qwen', 'kimi', 'lm-studio'];

/** 标识规则：小写字母或数字开头，只含小写字母、数字、_、-，最多 48 位。 */
export function validProviderId(id: string): boolean {
  return /^[a-z0-9][a-z0-9_-]{0,47}$/.test(id);
}

function slug(s: string): string {
  return s.toLowerCase().replace(/[^a-z0-9]+/g, '-').replace(/^-+/, '').replace(/-+$/, '');
}

/** 从名称（其次是 Base URL 的主机名）生成标识：英文小写、数字、连字符，重名就加序号（同安卓 deriveProviderId）。 */
export function deriveProviderId(name: string, baseUrl: string, taken: string[]): string {
  const hostMatch = baseUrl.trim().toLowerCase().match(/^https?:\/\/([^\/:?#]+)/);
  let host = hostMatch === null ? '' : hostMatch[1];
  if (host.startsWith('www.')) {
    host = host.substring(4);
  }
  let base = slug(name);
  if (base.length === 0) {
    base = slug(host);
  }
  if (base.length === 0) {
    base = 'custom';
  }
  base = base.substring(0, 40).replace(/-+$/, '');
  if (base.length === 0) {
    base = 'custom';
  }
  let id = base;
  let i = 2;
  while (taken.includes(id) || PRESET_ALIASES.includes(id)) {
    id = `${base}-${i}`;
    i += 1;
  }
  return id;
}

/** 毫秒时间戳 → 「MM-DD HH:mm」。 */
export function shortTime(ms: number): string {
  const d = new Date(ms);
  const pad = (n: number): string => (n < 10 ? `0${n}` : `${n}`);
  return `${pad(d.getMonth() + 1)}-${pad(d.getDate())} ${pad(d.getHours())}:${pad(d.getMinutes())}`;
}
