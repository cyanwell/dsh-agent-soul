// 引擎事件总线（G02 / G13，照 UI-CONTRACT §1.16 和安卓 EngineEventsBridge 的语义）。把引擎事件变成界面能直接用的两样东西：
// 1. 状态：只读告警、收件箱未读数、待处理的「续跑 / 放弃」数、正在跑的回合数，写进 AppStorage，界面用 @StorageProp 绑；
//    同步读法：readOnlyState()、inboxUnread()、pendingCount()、activeTurnCount()、activeTurnList()。
// 2. 监听器：onAttention（要用户处理的提问 / 审批 / 收件箱超时）、onTurnStarted、onTurnEnded（任何回合结束，恰好一次）、
//    onDoctorReport（体检报告，FFI 17 起鸿蒙也转发）。注册函数返回注销函数；页面在 aboutToDisappear 里调它。
// 3. 最近一次体检报告（同安卓 EngineEventsBridge.lastDoctor）：lastDoctorReport()，AppStorage 里有时间和总判定。
// 谁往里写：LiveEngine（消费 EngineEventQueue + 每个回合的回合流）、FakeEngine（模拟）。
// 界面只订阅、只读，不要调 publish* / noteTurnStarted / reportTurnEnded / syncActiveTurns / resetBus。
// ArkTS 只有一个 JS 线程：这里的函数都在主线程上同步执行，监听器按注册顺序调，一个出错不影响别的。
// 这个文件不 import 原生绑定（预览器里也能用）。
import {
  ActiveTurn,
  AttentionEvent,
  DoctorReportInfo,
  ReadOnlyInfo,
  ReadOnlyKind,
  TurnEnd,
  TurnEndedEvent,
  TurnOriginKind
} from './EngineApi';

// —— AppStorage 的 key（界面用 @StorageProp 绑；常量和字面值都可以写） ——

/** 只读级别（number）：0 没有只读 / 1 账本只读 / 2 整体只读（同 ReadOnlyKind）。 */
export const BUS_READ_ONLY_LEVEL_KEY: string = 'busReadOnlyLevel';
/** 只读告警的一句话（string，可以直接放进常驻横幅）；空串表示没有只读。 */
export const BUS_READ_ONLY_TEXT_KEY: string = 'busReadOnlyText';
/** 收件箱未读数（number）。 */
export const BUS_INBOX_UNREAD_KEY: string = 'busInboxUnread';
/** 待处理的「续跑 / 放弃」数（number）。 */
export const BUS_PENDING_KEY: string = 'busPendingResolutions';
/** 正在跑的回合数（number，含自主回合）。 */
export const BUS_ACTIVE_TURNS_KEY: string = 'busActiveTurns';
/** App 在不在前台（boolean）。EntryAbility 在 onForeground / onBackground 里写；后台时 attention 要发系统通知（G13）。 */
export const BUS_APP_VISIBLE_KEY: string = 'busAppVisible';
/** 最近一次体检的时间（string，ISO；空串 = 这个引擎还没体检过）。体检页 / 六层状态可以绑它决定要不要重取。 */
export const BUS_DOCTOR_AT_KEY: string = 'busDoctorAt';
/** 最近一次体检的总判定（number，同 StepLevel：1 Ok / 2 Warn / 3 Error / 4 Pending / 5 Info；0 = 还没体检过）。 */
export const BUS_DOCTOR_OVERALL_KEY: string = 'busDoctorOverall';

export type AttentionListener = (e: AttentionEvent) => void;
export type TurnStartedListener = (t: ActiveTurn) => void;
export type TurnEndedListener = (e: TurnEndedEvent) => void;
export type DoctorListener = (r: DoctorReportInfo) => void;

/** 总线记着的一个在跑的回合：开始时刻用 App 自己的钟（算耗时用）。 */
class TurnTrack {
  turnId: string;
  sessionId: string;
  origin: TurnOriginKind;
  startedAt: string;
  startedMs: number;

  constructor(t: ActiveTurn, startedMs: number) {
    this.turnId = t.turnId;
    this.sessionId = t.sessionId;
    this.origin = t.origin;
    this.startedAt = t.startedAt;
    this.startedMs = startedMs;
  }

  view(): ActiveTurn {
    const a: ActiveTurn = { turnId: this.turnId, sessionId: this.sessionId, origin: this.origin, startedAt: this.startedAt };
    return a;
  }
}

/** 最近结束过的回合 id 记这么多个，用来去重（回合流和引擎事件都会报结束，谁先到算谁）。 */
const RECENT_MAX: number = 64;

let readOnly: ReadOnlyInfo | null = null;
let visible: boolean = true;
let unread: number = 0;
let pending: number = 0;
let attentionListeners: AttentionListener[] = [];
let startedListeners: TurnStartedListener[] = [];
let endedListeners: TurnEndedListener[] = [];
let doctorListeners: DoctorListener[] = [];
let lastDoctor: DoctorReportInfo | null = null;
const tracks: Map<string, TurnTrack> = new Map<string, TurnTrack>();
let recentlyEnded: string[] = [];

// —— 订阅（界面用） ——

/** 需要用户处理的事（ask_user / 审批 / 收件箱超时）。返回注销函数。 */
export function onAttention(l: AttentionListener): () => void {
  attentionListeners.push(l);
  return () => {
    offAttention(l);
  };
}

export function offAttention(l: AttentionListener): void {
  attentionListeners = attentionListeners.filter((x: AttentionListener) => x !== l);
}

/** 有回合开始了（含续跑、自主回合）。返回注销函数。 */
export function onTurnStarted(l: TurnStartedListener): () => void {
  startedListeners.push(l);
  return () => {
    offTurnStarted(l);
  };
}

export function offTurnStarted(l: TurnStartedListener): void {
  startedListeners = startedListeners.filter((x: TurnStartedListener) => x !== l);
}

/** 任何回合结束（恰好一次）。返回注销函数。 */
export function onTurnEnded(l: TurnEndedListener): () => void {
  endedListeners.push(l);
  return () => {
    offTurnEnded(l);
  };
}

export function offTurnEnded(l: TurnEndedListener): void {
  endedListeners = endedListeners.filter((x: TurnEndedListener) => x !== l);
}

/** 有新的体检报告（runDoctor 的结果、心跳或别处触发的体检；同一份只发一次）。返回注销函数。 */
export function onDoctorReport(l: DoctorListener): () => void {
  doctorListeners.push(l);
  return () => {
    offDoctorReport(l);
  };
}

export function offDoctorReport(l: DoctorListener): void {
  doctorListeners = doctorListeners.filter((x: DoctorListener) => x !== l);
}

// —— 同步读（界面用） ——

/** 当前的只读告警；没有是 null。 */
export function readOnlyState(): ReadOnlyInfo | null {
  const cur = readOnly;
  if (cur === null) {
    return null;
  }
  return copyReadOnly(cur);
}

function copyReadOnly(s: ReadOnlyInfo): ReadOnlyInfo {
  const r: ReadOnlyInfo = { level: s.level, code: s.code, reason: s.reason };
  return r;
}

export function inboxUnread(): number {
  return unread;
}

export function pendingCount(): number {
  return pending;
}

export function activeTurnCount(): number {
  return tracks.size;
}

/** App 在不在前台（G13：attention 来时在后台就发系统通知）。 */
export function appVisible(): boolean {
  return visible;
}

/** 这个引擎最近一次体检报告（同安卓 lastDoctor）；还没体检过（或刚换了引擎）是 null。只读，不要改它。 */
export function lastDoctorReport(): DoctorReportInfo | null {
  return lastDoctor;
}

/** 总线知道的在跑的回合（按开始先后）。要以引擎为准时用 EngineApi.activeTurns()。 */
export function activeTurnList(): ActiveTurn[] {
  const list: TurnTrack[] = [];
  tracks.forEach((t: TurnTrack) => {
    list.push(t);
  });
  list.sort((a: TurnTrack, b: TurnTrack) => a.startedMs - b.startedMs);
  return list.map((t: TurnTrack) => t.view());
}

/** 只读告警的一句话（同安卓 ReadOnlyBanner 的说法）；没有只读返回空串。 */
export function readOnlyText(s: ReadOnlyInfo | null): string {
  if (s === null || s.level === ReadOnlyKind.None) {
    return '';
  }
  const head = s.level === ReadOnlyKind.Whole ? '整体只读：现在不能写任何东西' : '账本只读：现在不能写账本';
  const code = s.code.length > 0 ? `（${s.code}）` : '';
  return `${head}${code}${s.reason}`;
}

// —— 写入（只给引擎实现用） ——

function levelNumber(k: ReadOnlyKind): number {
  if (k === ReadOnlyKind.Whole) {
    return 2;
  }
  if (k === ReadOnlyKind.LedgerOnly) {
    return 1;
  }
  return 0;
}

export function publishReadOnly(s: ReadOnlyInfo | null): void {
  const next: ReadOnlyInfo | null = s !== null && s.level !== ReadOnlyKind.None ? copyReadOnly(s) : null;
  readOnly = next;
  AppStorage.setOrCreate<number>(BUS_READ_ONLY_LEVEL_KEY, next !== null ? levelNumber(next.level) : 0);
  AppStorage.setOrCreate<string>(BUS_READ_ONLY_TEXT_KEY, readOnlyText(next));
}

export function publishInboxUnread(n: number): void {
  unread = Math.max(0, Math.round(n));
  AppStorage.setOrCreate<number>(BUS_INBOX_UNREAD_KEY, unread);
}

export function publishPending(n: number): void {
  pending = Math.max(0, Math.round(n));
  AppStorage.setOrCreate<number>(BUS_PENDING_KEY, pending);
}

/** 前后台切换（EntryAbility 调；换引擎时不清）。 */
export function publishAppVisible(v: boolean): void {
  visible = v;
  AppStorage.setOrCreate<boolean>(BUS_APP_VISIBLE_KEY, v);
}

function publishActive(): void {
  AppStorage.setOrCreate<number>(BUS_ACTIVE_TURNS_KEY, tracks.size);
}

/**
 * 记下一份体检报告。runDoctor 的返回值和引擎事件 Doctor 是同一份，会各报一次：时间、深浅、耗时都一样的只通知一次监听器。
 */
export function publishDoctor(r: DoctorReportInfo): void {
  const prev = lastDoctor;
  const same = prev !== null && prev.at === r.at && prev.mode === r.mode && prev.ms === r.ms;
  lastDoctor = r;
  AppStorage.setOrCreate<string>(BUS_DOCTOR_AT_KEY, r.at);
  AppStorage.setOrCreate<number>(BUS_DOCTOR_OVERALL_KEY, r.overall);
  if (same) {
    return;
  }
  const list = doctorListeners.slice();
  for (const l of list) {
    try {
      l(r);
    } catch (err) {
      console.warn(`AgentSoul 体检报告监听器出错：${(err as Error).message}`);
    }
  }
}

export function publishAttention(e: AttentionEvent): void {
  const list = attentionListeners.slice();
  for (const l of list) {
    try {
      l(e);
    } catch (err) {
      console.warn(`AgentSoul attention 监听器出错：${(err as Error).message}`);
    }
  }
}

/** 引擎给的开始时间（ISO 文本）换成毫秒；解析不了就用现在。 */
export function startedMsOf(startedAt: string): number {
  if (startedAt.length === 0) {
    return Date.now();
  }
  const ms = Date.parse(startedAt);
  return Number.isNaN(ms) ? Date.now() : ms;
}

/**
 * 记一个回合开始了（同一个回合 id 只记一次；刚结束过的不再记）。startedMs 是 App 的钟，
 * 开回合的地方传调用前的 Date.now()，接回的回合传 startedMsOf(引擎给的开始时间)。
 */
export function noteTurnStarted(t: ActiveTurn, startedMs: number): void {
  if (tracks.has(t.turnId) || recentlyEnded.includes(t.turnId)) {
    return;
  }
  const track = new TurnTrack(t, startedMs);
  tracks.set(t.turnId, track);
  publishActive();
  const list = startedListeners.slice();
  for (const l of list) {
    try {
      l(track.view());
    } catch (err) {
      console.warn(`AgentSoul turnStarted 监听器出错：${(err as Error).message}`);
    }
  }
}

/**
 * 报一个回合结束了。回合流收到 Finished、引擎事件收到 TurnFinished 都会报，同一个回合 id 只发一次 turnEnded。
 * sessionIdHint / originHint 只在总线没记着这个回合时用。
 */
export function reportTurnEnded(turnId: string, end: TurnEnd, steps: number, sessionIdHint: string,
  originHint: TurnOriginKind): void {
  const track = tracks.get(turnId);
  if (track !== undefined) {
    tracks.delete(turnId);
    publishActive();
  }
  if (recentlyEnded.includes(turnId)) {
    return;
  }
  recentlyEnded.push(turnId);
  if (recentlyEnded.length > RECENT_MAX) {
    recentlyEnded = recentlyEnded.slice(recentlyEnded.length - RECENT_MAX);
  }
  const now = Date.now();
  const startedMs = track !== undefined ? track.startedMs : now;
  const ms = Math.max(0, now - startedMs);
  const e: TurnEndedEvent = {
    sessionId: track !== undefined ? track.sessionId : sessionIdHint,
    turnId: turnId,
    outcome: end.kind,
    detail: end.detail,
    origin: track !== undefined ? track.origin : originHint,
    durationMs: ms,
    durationSec: Math.round(ms / 1000),
    steps: steps
  };
  const list = endedListeners.slice();
  for (const l of list) {
    try {
      l(e);
    } catch (err) {
      console.warn(`AgentSoul turnEnded 监听器出错：${(err as Error).message}`);
    }
  }
}

/**
 * 按引擎当前的在跑回合对一次账（回到前台、引擎事件丢过时）：缺的补记（照常发 turnStarted，开始时刻用引擎给的），
 * 引擎已经没有的悄悄去掉（结束方式不知道，不发 turnEnded）。
 */
export function syncActiveTurns(list: ActiveTurn[]): void {
  const live: string[] = list.map((t: ActiveTurn) => t.turnId);
  const stale: string[] = [];
  tracks.forEach((t: TurnTrack, id: string) => {
    if (!live.includes(id)) {
      stale.push(id);
    }
  });
  for (const id of stale) {
    tracks.delete(id);
  }
  for (const t of list) {
    noteTurnStarted(t, startedMsOf(t.startedAt));
  }
  publishActive();
}

/** 换引擎（或重启引擎）时清掉状态（监听器保留：页面注册的不用重新注册）。由 EngineHolder 调。 */
export function resetBus(): void {
  tracks.clear();
  recentlyEnded = [];
  lastDoctor = null;
  AppStorage.setOrCreate<string>(BUS_DOCTOR_AT_KEY, '');
  AppStorage.setOrCreate<number>(BUS_DOCTOR_OVERALL_KEY, 0);
  publishReadOnly(null);
  publishInboxUnread(0);
  publishPending(0);
  publishActive();
}
