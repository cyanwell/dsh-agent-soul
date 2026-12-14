// 门牌和检索共用的小工具（照安卓 ui/echo/EchoText.kt、EchoOpenSheet.kt 的 echoOpenFailure、chat/SessionSearch.kt）：
// 面的叫法和颜色、时间、门牌拆解、打不开时的说法、片段里的检索词高亮。
// 门牌格式见契约 §1.17 A：`v4log:<会话>#seq=<n>`、`v4log:<会话>#seq=<a>-<b>`、`墨:<行>`、`file:soul/<路径>:<行>`。
// 交给引擎的永远是门牌原文；`墨:12` 给人看时用 common/Logic.ets 的 displayRef。
import { EchoSurfaceKind, EchoTargetKind, EngineError, describeError } from '../../engine/EngineApi';
import { Palette } from '../Theme';

/** 面的中文名。 */
export function surfaceLabel(s: EchoSurfaceKind): string {
  if (s === EchoSurfaceKind.Ledger) {
    return '账本';
  }
  if (s === EchoSurfaceKind.Docs) {
    return '书房';
  }
  return '会话';
}

/** 面的颜色：会话用主强调色，账本用暖色（主题里没有单独的暖强调色，借警示色），书房用次强调色。 */
export function surfaceColor(s: EchoSurfaceKind, p: Palette): string {
  if (s === EchoSurfaceKind.Ledger) {
    return p.warn;
  }
  if (s === EchoSurfaceKind.Docs) {
    return p.accentSecondary;
  }
  return p.accentPrimary;
}

/** 门牌打开的种类对应到面（抽屉里的徽章和颜色跟检索结果一致）。 */
export function surfaceOfTarget(k: EchoTargetKind): EchoSurfaceKind {
  if (k === EchoTargetKind.Ledger) {
    return EchoSurfaceKind.Ledger;
  }
  if (k === EchoTargetKind.File) {
    return EchoSurfaceKind.Docs;
  }
  return EchoSurfaceKind.Sessions;
}

function pad2(n: number): string {
  return n < 10 ? `0${n}` : `${n}`;
}

/** ISO 时间换成本机的短时间：今年的写「12-09 10:22」，别的年份带上年。没有给空串，解析不了原样给。 */
export function echoTime(iso: string | undefined): string {
  if (iso === undefined || iso.trim().length === 0) {
    return '';
  }
  const ms = Date.parse(iso);
  if (Number.isNaN(ms)) {
    return iso;
  }
  const d = new Date(ms);
  const hm = `${pad2(d.getMonth() + 1)}-${pad2(d.getDate())} ${pad2(d.getHours())}:${pad2(d.getMinutes())}`;
  return d.getFullYear() === new Date().getFullYear() ? hm : `${d.getFullYear()}-${hm}`;
}

/** 会话门牌拆出来的会话 id 和起始帧号（范围门牌取起点；拆不出帧号是 -1）。 */
export class PtrSession {
  sessionId: string;
  seq: number;

  constructor(sessionId: string, seq: number) {
    this.sessionId = sessionId;
    this.seq = seq;
  }
}

/** 会话门牌 `v4log:<会话>#seq=<n>` 拆成会话 id 和帧号；不是会话门牌返回 null。 */
export function sessionOfPtr(ptr: string): PtrSession | null {
  const p = ptr.trim();
  if (!p.startsWith('v4log:')) {
    return null;
  }
  const rest = p.substring('v4log:'.length);
  const cut = rest.indexOf('#seq=');
  const sid = (cut >= 0 ? rest.substring(0, cut) : rest).trim();
  if (sid.length === 0) {
    return null;
  }
  let seq = -1;
  if (cut >= 0) {
    const tail = rest.substring(cut + '#seq='.length);
    const dash = tail.indexOf('-');
    const n = (dash >= 0 ? tail.substring(0, dash) : tail).trim();
    if (/^[0-9]+$/.test(n)) {
      seq = parseInt(n, 10);
    }
  }
  return new PtrSession(sid, seq);
}

/** 账本门牌 `墨:<行>` 的行号；不是账本门牌返回 -1。 */
export function ledgerRowOfPtr(ptr: string): number {
  const p = ptr.trim();
  if (!p.startsWith('墨:')) {
    return -1;
  }
  const n = p.substring('墨:'.length).trim();
  return /^[0-9]+$/.test(n) ? parseInt(n, 10) : -1;
}

/** 书房门牌拆出来的路径和行号（`file:<路径>` 是整个文件，行号是 -1）。 */
export class PtrDoc {
  path: string;
  line: number;

  constructor(path: string, line: number) {
    this.path = path;
    this.line = line;
  }
}

/** 书房门牌 `file:<路径>:<行>` 拆成路径和行号；不是书房门牌返回 null。 */
export function docOfPtr(ptr: string): PtrDoc | null {
  const p = ptr.trim();
  if (!p.startsWith('file:')) {
    return null;
  }
  const rest = p.substring('file:'.length);
  const cut = rest.lastIndexOf(':');
  if (cut > 0) {
    const tail = rest.substring(cut + 1);
    if (/^[0-9]+$/.test(tail)) {
      return new PtrDoc(rest.substring(0, cut), parseInt(tail, 10));
    }
  }
  return new PtrDoc(rest, -1);
}

/** 书房路径给人看：去掉开头的 `soul/`。 */
export function docDisplayPath(path: string): string {
  return path.startsWith('soul/') ? path.substring('soul/'.length) : path;
}

/** 门牌打不开时给人看的说明。retryable 为 false 的（门牌不对、东西不在了）重试也没用，不给重试。 */
export class EchoFailure {
  title: string;
  detail: string;
  retryable: boolean;

  constructor(title: string, detail: string, retryable: boolean) {
    this.title = title;
    this.detail = detail;
    this.retryable = retryable;
  }
}

/** 门牌打不开的说法：PTR_INVALID 和 NOT_FOUND 单独讲清楚（契约 §1.17 A）；别的参数错误不给重试，其余能重试。 */
export function echoOpenFailure(e: Error): EchoFailure {
  if (e instanceof EngineError) {
    if (e.code === 'PTR_INVALID') {
      const said = e.message.trim().length > 0 ? `\n引擎的说法：${e.message}` : '';
      return new EchoFailure(
        '这个门牌打不开',
        '门牌格式不对，或者指向书房以外的地方。能打开的门牌有三种：' +
          'v4log:<会话>#seq=<n>（对话里的一帧）、墨:<行号>（账本的一行）、file:soul/<路径>:<行>（书房文件的一行）。' + said,
        false
      );
    }
    if (e.code === 'NOT_FOUND') {
      return new EchoFailure(
        '原文已经不在了',
        `门牌格式没错，但它指的东西找不到：会话可能已经删掉了，或者账本、文件里没有这一行。（${e.message}）`,
        false
      );
    }
    if (e.field.length > 0) {
      return new EchoFailure('这个门牌打不开', e.message, false);
    }
    return new EchoFailure('没打开', e.message, true);
  }
  return new EchoFailure('没打开', describeError(e), true);
}

/** 会话检索命中的帧类型说法（同安卓 SessionSearch.hitKind）。 */
export function hitKindLabel(kind: string): string {
  if (kind === 'user') {
    return '你说的';
  }
  if (kind === 'assistant') {
    return '回复';
  }
  if (kind === 'tool_call') {
    return '工具调用';
  }
  if (kind === 'tool_result') {
    return '工具结果';
  }
  if (kind === 'summary') {
    return '检查点';
  }
  if (kind === 'event') {
    return '事件';
  }
  return kind;
}

/** 片段里的一段：on = 是检索词，要标出来。 */
export class HighlightPart {
  text: string;
  on: boolean;

  constructor(text: string, on: boolean) {
    this.text = text;
    this.on = on;
  }
}

/** 把片段按检索词切成几段（不分大小写，多个词用空格分开，每处都标；同安卓 highlightTerms）。 */
export function highlightParts(text: string, query: string): HighlightPart[] {
  const terms = query.trim().split(/\s+/).filter((t: string) => t.length > 0);
  if (terms.length === 0 || text.length === 0) {
    return [new HighlightPart(text, false)];
  }
  const lower = text.toLowerCase();
  const marks: boolean[] = [];
  for (let k = 0; k < text.length; k++) {
    marks.push(false);
  }
  for (const t of terms) {
    const lt = t.toLowerCase();
    let i = lower.indexOf(lt);
    while (i >= 0 && lt.length > 0) {
      for (let k = i; k < Math.min(i + lt.length, text.length); k++) {
        marks[k] = true;
      }
      i = lower.indexOf(lt, i + lt.length);
    }
  }
  const out: HighlightPart[] = [];
  let i = 0;
  while (i < text.length) {
    const on = marks[i];
    let j = i;
    while (j < text.length && marks[j] === on) {
      j++;
    }
    out.push(new HighlightPart(text.substring(i, j), on));
    i = j;
  }
  return out;
}
