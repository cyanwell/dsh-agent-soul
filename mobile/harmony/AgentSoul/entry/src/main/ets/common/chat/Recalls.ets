// 主动想起（FFI 17 UpdateKind.MemoryRecall，契约 §1.17 C）的线索：怎么留、挂在哪一轮下面、卡上写什么
// （照安卓 chat/RecallCard.kt、ChatViewModel.noteRecalls / fillAnchors / placeRecalls）。
//
// 线索不落帧：回合结束、重读历史后引擎里就没有了，所以界面自己按「会话 id + turnId」留着、自己去重（接回回合时引擎可能补发同一条）。
// 留在这个模块里（不放在对话页组件里）：对话页组件重建了也还在；只在内存里，App 重启就没了（电脑端也只在实时事件里有）。
// 引擎重启（engineGeneration 变了）就整个清空：指向旧数据根的门牌换根后不一定还对得上。
//
// 挂在哪：想起只在用户回合第 1 步推，这时这一轮的用户消息已经落盘，而且是会话里最后一条用户发的消息（插话有标记，不算），
// 所以推来后去查一次最近的帧，把它记成这条线索的 anchor（用户帧的 seq）。还没对上号时，先显示在进行中回合的最上面。
import { EchoSurfaceKind, FrameItem, MemoryRecallInfo } from '../../engine/EngineApi';
import { engineGeneration } from '../../engine/EngineHolder';
import { displayRef } from '../Logic';
import { docDisplayPath, docOfPtr, echoTime, sessionOfPtr } from './EchoText';

/**
 * 徽章上的字（同安卓 RECALL_BADGE）：设置里这项叫「主动想起」，引擎放进包尾的那段也叫「主动想起」，
 * 用「想起了」用户才对得上；也不会和会话检索、ECHO 检索的结果混在一起。
 */
export const RECALL_BADGE: string = '想起了';

/** 正文片段最多显示多少字（同电脑端 truncate_chars(snippet, 160)）。 */
export const RECALL_SNIPPET_MAX: number = 160;

/** 一条线索和它挂在哪一轮下面。 */
export class RecallMark {
  /** 界面 ForEach 用的键，留存期间不变。 */
  key: string;
  sessionId: string;
  /** 推这条线索的回合；推来时还不知道（startTurn 还没返回）是空串，拿到控制后补上。 */
  turnId: string;
  /** 推来时对话页的跟随号（turnId 还不知道时靠它认是不是进行中的这一轮）。 */
  follow: number;
  /** 这一轮用户消息的帧号；还没对上号是 -1。 */
  anchor: number;
  recall: MemoryRecallInfo;

  constructor(key: string, sessionId: string, turnId: string, follow: number, anchor: number, recall: MemoryRecallInfo) {
    this.key = key;
    this.sessionId = sessionId;
    this.turnId = turnId;
    this.follow = follow;
    this.anchor = anchor;
    this.recall = recall;
  }
}

let marks: RecallMark[] = [];
let marksGeneration: number = 0;
let markSeq: number = 0;
let followSeq: number = 0;

/** 引擎代数变了就清空（对话页没开着时重启过也不会留下旧线索）。 */
function sync(): void {
  const g = engineGeneration();
  if (g !== marksGeneration) {
    marksGeneration = g;
    marks = [];
  }
}

function copyRecall(r: MemoryRecallInfo): MemoryRecallInfo {
  const c: MemoryRecallInfo = {
    ptr: r.ptr,
    snippet: r.snippet,
    score: r.score,
    surface: r.surface,
    origin: r.origin,
    sessionId: r.sessionId,
    sessionTitle: r.sessionTitle,
    t: r.t
  };
  return c;
}

function copyMark(m: RecallMark): RecallMark {
  return new RecallMark(m.key, m.sessionId, m.turnId, m.follow, m.anchor, copyRecall(m.recall));
}

function sameRecall(a: MemoryRecallInfo, b: MemoryRecallInfo): boolean {
  return a.ptr === b.ptr && a.snippet === b.snippet && a.score === b.score;
}

/** 新的跟随号（全局递增：对话页组件重建了也不会和留着的线索撞号）。 */
export function nextFollowToken(): number {
  followSeq += 1;
  return followSeq;
}

/**
 * 记下一条线索。同一回合（turnId 相同，或者 turnId 还不知道时跟随号相同）里内容一样的算重复，不记。
 * 返回 true 表示是新的。
 */
export function noteRecall(sessionId: string, turnId: string, follow: number, r: MemoryRecallInfo): boolean {
  sync();
  if (sessionId.length === 0) {
    return false;
  }
  const dup = marks.some((m: RecallMark) => m.sessionId === sessionId &&
    ((turnId.length > 0 && m.turnId === turnId) || m.follow === follow) && sameRecall(m.recall, r));
  if (dup) {
    return false;
  }
  markSeq += 1;
  marks.push(new RecallMark(`rc${markSeq}`, sessionId, turnId, follow, -1, copyRecall(r)));
  return true;
}

/** 拿到回合控制后，把这次跟随里推来、还不知道回合 id 的线索补上 turnId。 */
export function bindRecallTurn(follow: number, turnId: string): void {
  sync();
  if (turnId.length === 0) {
    return;
  }
  for (const m of marks) {
    if (m.follow === follow && m.turnId.length === 0) {
      m.turnId = turnId;
    }
  }
}

/** 这个会话的线索（按推来的先后；给的是副本，界面拿去放进 @State 不会动到这里的）。 */
export function recallsOf(sessionId: string): RecallMark[] {
  sync();
  return marks.filter((m: RecallMark) => m.sessionId === sessionId).map((m: RecallMark) => copyMark(m));
}

/**
 * 给这个会话里还没对上号的线索定下挂在哪条用户消息下面。pick 返回用户帧的 seq；返回 -1 表示这条先不动。
 * 有改动返回 true。
 */
export function fillAnchors(sessionId: string, pick: (m: RecallMark) => number): boolean {
  sync();
  let changed = false;
  for (const m of marks) {
    if (m.sessionId !== sessionId || m.anchor >= 0) {
      continue;
    }
    const seq = pick(m);
    if (seq >= 0) {
      m.anchor = seq;
      changed = true;
    }
  }
  return changed;
}

/** 推来这条线索的是不是正在跟的这一轮（turnId 还不知道时按跟随号认）。 */
function ofTurn(m: RecallMark, follow: number, turnId: string): boolean {
  return m.follow === follow || (turnId.length > 0 && m.turnId === turnId);
}

/** 这一轮（跟随号 follow / 回合 turnId）的线索挂到用户帧 seq 下面。有改动返回 true。 */
export function anchorTurnRecalls(sessionId: string, follow: number, turnId: string, seq: number): boolean {
  if (seq < 0) {
    return false;
  }
  return fillAnchors(sessionId, (m: RecallMark): number => ofTurn(m, follow, turnId) ? seq : -1);
}

/** 兜底：这个会话里还没对上号的线索都挂到用户帧 seq 下面（推来时没查到用户帧、回合已经不在跟了）。 */
export function anchorLooseRecalls(sessionId: string, seq: number): boolean {
  if (seq < 0) {
    return false;
  }
  return fillAnchors(sessionId, (m: RecallMark): number => seq);
}

/** 线索摆在哪：under 挂在已加载页里的用户消息下面；live 摆在进行中回合的最上面。 */
export class RecallPlacement {
  under: RecallMark[];
  live: RecallMark[];

  constructor(under: RecallMark[], live: RecallMark[]) {
    this.under = under;
    this.live = live;
  }
}

/**
 * 把这个会话的线索分开摆（同安卓 placeRecalls）：用户帧在已加载页里的，挂在那条消息下面；
 * 进行中回合（liveOn，跟随号 liveFollow，回合 id liveTurnId）的线索还没对上号、或者那条用户帧还没刷出来的，摆到进行中回合的最上面。
 * 挂的那条用户消息在更早的历史里（还没往前翻到）就先不显示。
 */
export function placeRecalls(sessionId: string, frames: FrameItem[], liveOn: boolean, liveFollow: number,
  liveTurnId: string): RecallPlacement {
  const all = recallsOf(sessionId);
  if (all.length === 0) {
    return new RecallPlacement([], []);
  }
  const users = new Set<number>(frames.filter((f: FrameItem) => f.kind === 'user').map((f: FrameItem) => f.seq));
  const under: RecallMark[] = all.filter((m: RecallMark) => m.anchor >= 0 && users.has(m.anchor));
  const live: RecallMark[] = liveOn ?
    all.filter((m: RecallMark) => ofTurn(m, liveFollow, liveTurnId) && (m.anchor < 0 || !users.has(m.anchor))) : [];
  return new RecallPlacement(under, live);
}

/** 会话删了，它的线索也不留（门牌已经打不开了）。 */
export function forgetSessionRecalls(sessionId: string): void {
  sync();
  marks = marks.filter((m: RecallMark) => m.sessionId !== sessionId);
}

/** 全部清掉（引擎重启后对话页整页重载时调）。 */
export function clearRecalls(): void {
  marksGeneration = engineGeneration();
  marks = [];
}

/** 这一页里最后一条用户发的消息的帧号（插话不算）；没有是 -1。 */
export function lastUserSeq(frames: FrameItem[]): number {
  for (let i = frames.length - 1; i >= 0; i--) {
    if (frames[i].kind === 'user' && !frames[i].steer) {
      return frames[i].seq;
    }
  }
  return -1;
}

// —— 卡上写什么 ——

/** 正文片段：空白和换行压成一个空格，最多 max 个字（按字符算，不把表情劈成两半），超出加「…」。 */
export function recallSnippet(text: string, max: number = RECALL_SNIPPET_MAX): string {
  const t = text.replace(/\s+/g, ' ').trim();
  let count = 0;
  let i = 0;
  while (i < t.length) {
    if (count === max) {
      return t.substring(0, i).replace(/\s+$/, '') + '…';
    }
    const c = t.charCodeAt(i);
    i += (c >= 0xD800 && c <= 0xDBFF && i + 1 < t.length) ? 2 : 1;
    count += 1;
  }
  return t;
}

/** 分值，两位小数。 */
export function recallScore(score: number): string {
  return score.toFixed(2);
}

function tail10(s: string): string {
  return s.substring(Math.max(0, s.length - 10));
}

/**
 * 线索从哪来：会话写会话标题（localTitle 是本机改过的名字，没有就用引擎给的）、账本写「<账本名> 第 N 行」、书房写文件路径。
 */
export function recallSource(r: MemoryRecallInfo, ledgerName: string, localTitle: string): string {
  if (r.surface === EchoSurfaceKind.Ledger) {
    // 门牌 `墨:12` 照账本页的写法说成「<账本名> 第 12 行」
    const d = displayRef(r.ptr, ledgerName);
    return d !== r.ptr ? d : ledgerName;
  }
  if (r.surface === EchoSurfaceKind.Docs) {
    const doc = docOfPtr(r.ptr);
    if (doc === null) {
      return '书房';
    }
    return `书房 · ${docDisplayPath(doc.path)}${doc.line >= 0 ? ` 第 ${doc.line} 行` : ''}`;
  }
  const engineTitle = r.sessionTitle ?? '';
  const title = localTitle.trim().length > 0 ? localTitle : engineTitle;
  if (title.trim().length > 0) {
    return `会话「${title}」`;
  }
  let sid = r.sessionId ?? '';
  if (sid.length === 0) {
    const ps = sessionOfPtr(r.ptr);
    sid = ps !== null ? ps.sessionId : '';
  }
  return `会话 ${tail10(sid)}`;
}

/** 来源、谁同步来的（「来自 …」）、时间（换成本机时间；书房没有时间）连成一行。 */
export function recallMeta(r: MemoryRecallInfo, ledgerName: string, localTitle: string): string {
  const parts: string[] = [recallSource(r, ledgerName, localTitle)];
  const origin = (r.origin ?? '').trim();
  if (origin.length > 0) {
    // 引擎已经写成「来自 <电脑名>」；万一只给了电脑名，补上「来自」
    parts.push(origin.startsWith('来自') ? origin : `来自 ${origin}`);
  }
  const t = echoTime(r.t);
  if (t.length > 0) {
    parts.push(t);
  }
  return parts.join(' · ');
}

/** 点开线索时门牌抽屉的标题：会话线索给会话标题，账本、书房的抽屉自己会写来源（给空串）。 */
export function recallSheetTitle(r: MemoryRecallInfo, localTitle: string): string {
  if (r.surface !== EchoSurfaceKind.Sessions) {
    return '';
  }
  if (localTitle.trim().length > 0) {
    return localTitle;
  }
  return r.sessionTitle ?? '';
}
