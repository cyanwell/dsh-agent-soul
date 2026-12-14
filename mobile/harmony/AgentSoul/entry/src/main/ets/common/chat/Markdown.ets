// 轻量 Markdown 解析（照安卓 MarkdownParser.kt 移植，不引第三方库）。覆盖面对齐电脑端 workspace/markdown.rs：
// 标题 h1–h6、围栏代码块、GFM 表格（左 / 中 / 右对齐）、引用（相邻行合并）、有序 / 无序列表（平铺）、分隔线、段落；
// 行内：`代码`、**粗体**、*斜体* / _斜体_、~~删除线~~、[文字](链接)。不支持数学公式（电脑端也不支持）。
// 流式输出途中：没闭合的代码围栏按「到末尾为止」当代码块；没闭合的行内标记按原文显示。
// 纯逻辑，不碰界面；渲染在 view/chat/MarkdownView.ets。

export enum MdKind {
  Heading = 1,
  Paragraph = 2,
  Code = 3,
  Table = 4,
  Quote = 5,
  ListItem = 6,
  Rule = 7
}

export enum MdAlign {
  Left = 1,
  Center = 2,
  Right = 3
}

/** 一个块。按 kind 取对应的字段，其余字段是默认值。 */
export class MdBlock {
  kind: MdKind = MdKind.Paragraph;
  /** 标题级别 1–6。 */
  level: number = 0;
  /** 标题、段落、引用、列表项的文字；代码块的代码。 */
  text: string = '';
  /** 代码块的语言（可能是空串）。 */
  lang: string = '';
  /** 代码块的围栏闭合了没有（流式途中可能还没闭合）。 */
  closed: boolean = true;
  header: string[] = [];
  aligns: MdAlign[] = [];
  /** 表格正文，每行列数已经补齐到和表头一样。 */
  rows: string[][] = [];
  ordered: boolean = false;
  /** 有序列表的序号（如「3.」）；无序列表是「•」。 */
  marker: string = '';
  /** 缩进层级（每两个空格一级）。 */
  indent: number = 0;

  constructor(kind: MdKind) {
    this.kind = kind;
  }
}

function textBlock(kind: MdKind, text: string): MdBlock {
  const b = new MdBlock(kind);
  b.text = text;
  return b;
}

const FENCE: RegExp = /^\s{0,3}(`{3,}|~{3,})\s*([^`\s]*)?.*$/;
const HEADING: RegExp = /^\s{0,3}(#{1,6})\s+(.*?)\s*#*\s*$/;
const RULE: RegExp = /^\s{0,3}([-*_])(\s*\1){2,}\s*$/;
const ULIST: RegExp = /^(\s*)[-*+]\s+(.*)$/;
const OLIST: RegExp = /^(\s*)(\d{1,9})[.)]\s+(.*)$/;
const QUOTE: RegExp = /^\s{0,3}>\s?(.*)$/;
const TABLE_SEP: RegExp = /^\s*\|?\s*:?-+:?\s*(\|\s*:?-+:?\s*)*\|?\s*$/;

function isBlank(s: string): boolean {
  return s.trim().length === 0;
}

/** s 全由字符 c 组成。 */
function allOf(s: string, c: string): boolean {
  for (let k = 0; k < s.length; k++) {
    if (s.charAt(k) !== c) {
      return false;
    }
  }
  return true;
}

function trimStartOf(s: string): string {
  return s.replace(/^\s+/, '');
}

function trimEndOf(s: string): string {
  return s.replace(/\s+$/, '');
}

function alignOf(cell: string): MdAlign {
  const t = cell.trim();
  if (t.startsWith(':') && t.endsWith(':')) {
    return MdAlign.Center;
  }
  if (t.endsWith(':')) {
    return MdAlign.Right;
  }
  return MdAlign.Left;
}

/** 解析整段 Markdown。流式输出时每次全量重解析就行。 */
export function parseMarkdown(src: string): MdBlock[] {
  const lines: string[] = src.replace(/\r\n/g, '\n').split('\n');
  const out: MdBlock[] = [];
  let para = '';
  const flushPara = (): void => {
    if (!isBlank(para)) {
      out.push(textBlock(MdKind.Paragraph, para.trim()));
    }
    para = '';
  };
  let i = 0;
  while (i < lines.length) {
    const line = lines[i];
    const fence = line.match(FENCE);
    if (fence !== null) {
      flushPara();
      const mark = fence[1] ?? '```';
      const lang = fence[2] ?? '';
      const body: string[] = [];
      let j = i + 1;
      let closed = false;
      while (j < lines.length) {
        const t = lines[j].trim();
        if (t.startsWith(mark.substring(0, 3)) && allOf(t, mark.charAt(0)) && t.length >= mark.length) {
          closed = true;
          break;
        }
        body.push(lines[j]);
        j++;
      }
      const b = new MdBlock(MdKind.Code);
      b.lang = lang;
      b.text = body.join('\n');
      b.closed = closed;
      out.push(b);
      i = closed ? j + 1 : j;
      continue;
    }
    if (isBlank(line)) {
      flushPara();
      i++;
      continue;
    }
    const heading = line.match(HEADING);
    if (heading !== null) {
      flushPara();
      const b = textBlock(MdKind.Heading, heading[2] ?? '');
      b.level = (heading[1] ?? '#').length;
      out.push(b);
      i++;
      continue;
    }
    if (RULE.test(line)) {
      flushPara();
      out.push(new MdBlock(MdKind.Rule));
      i++;
      continue;
    }
    // 表格：本行有 |，下一行是分隔行；分隔行要带 |（或者表头行以 | 开头），免得「a | b」下面一行 --- 被当成表格
    if (line.includes('|') && i + 1 < lines.length && TABLE_SEP.test(lines[i + 1]) && lines[i + 1].includes('-') &&
      (lines[i + 1].includes('|') || trimStartOf(line).startsWith('|'))) {
      flushPara();
      const header = splitRow(line);
      const seps = splitRow(lines[i + 1]);
      const rows: string[][] = [];
      let j = i + 2;
      while (j < lines.length && lines[j].includes('|') && !isBlank(lines[j])) {
        rows.push(splitRow(lines[j]));
        j++;
      }
      const n = header.length;
      const b = new MdBlock(MdKind.Table);
      b.header = header;
      const aligns: MdAlign[] = [];
      for (let c = 0; c < n; c++) {
        aligns.push(c < seps.length ? alignOf(seps[c]) : MdAlign.Left);
      }
      b.aligns = aligns;
      b.rows = rows.map((r: string[]) => {
        const full: string[] = [];
        for (let c = 0; c < n; c++) {
          full.push(c < r.length ? r[c] : '');
        }
        return full;
      });
      out.push(b);
      i = j;
      continue;
    }
    const q = line.match(QUOTE);
    if (q !== null) {
      flushPara();
      const buf: string[] = [q[1] ?? ''];
      let j = i + 1;
      while (j < lines.length) {
        const m = lines[j].match(QUOTE);
        if (m === null) {
          break;
        }
        buf.push(m[1] ?? '');
        j++;
      }
      out.push(textBlock(MdKind.Quote, buf.join('\n').trim()));
      i = j;
      continue;
    }
    const ol = line.match(OLIST);
    if (ol !== null) {
      flushPara();
      const b = textBlock(MdKind.ListItem, ol[3] ?? '');
      b.ordered = true;
      b.marker = `${ol[2] ?? '1'}.`;
      b.indent = Math.floor((ol[1] ?? '').length / 2);
      out.push(b);
      i++;
      continue;
    }
    const ul = line.match(ULIST);
    if (ul !== null) {
      flushPara();
      const b = textBlock(MdKind.ListItem, ul[2] ?? '');
      b.ordered = false;
      b.marker = '•';
      b.indent = Math.floor((ul[1] ?? '').length / 2);
      out.push(b);
      i++;
      continue;
    }
    // 列表项的续行：缩进的普通行接到上一个列表项
    if (para.length === 0 && out.length > 0 && out[out.length - 1].kind === MdKind.ListItem && line.startsWith('  ')) {
      const last = out[out.length - 1];
      last.text = `${last.text}\n${line.trim()}`;
      i++;
      continue;
    }
    if (para.length > 0) {
      para += '\n';
    }
    para += trimEndOf(line);
    i++;
  }
  flushPara();
  return out;
}

function splitRow(line: string): string[] {
  let s = line.trim();
  if (s.startsWith('|')) {
    s = s.substring(1);
  }
  if (s.endsWith('|') && !s.endsWith('\\|')) {
    s = s.substring(0, s.length - 1);
  }
  const cells: string[] = [];
  let cur = '';
  let k = 0;
  let inCode = false;
  while (k < s.length) {
    const c = s.charAt(k);
    if (c === '\\' && k + 1 < s.length && s.charAt(k + 1) === '|') {
      cur += '|';
      k++;
    } else if (c === '`') {
      inCode = !inCode;
      cur += c;
    } else if (c === '|' && !inCode) {
      cells.push(cur.trim());
      cur = '';
    } else {
      cur += c;
    }
    k++;
  }
  cells.push(cur.trim());
  return cells;
}

/** 简单的字符串散列（djb2），给块算 ForEach 的 key：内容变了 key 就变，块会重建。 */
function hashOf(s: string): number {
  let h = 5381;
  for (let k = 0; k < s.length; k++) {
    h = ((h << 5) + h + s.charCodeAt(k)) | 0;
  }
  return h >>> 0;
}

/** 块在 ForEach 里的 key：位置 + 种类 + 内容散列。流式时只有最后一个块的 key 会变。 */
export function blockKey(b: MdBlock, index: number): string {
  let content = b.text;
  if (b.kind === MdKind.Table) {
    content = b.header.join('|') + '\n' + b.rows.map((r: string[]) => r.join('|')).join('\n');
  }
  return `${index}:${b.kind}:${b.level}:${b.closed ? 1 : 0}:${b.indent}:${b.marker}:${content.length}:${hashOf(content)}`;
}

// —— 行内 ——

/** 一段行内文字及其样式。link 非空表示链接；note 为真表示这是补在链接后面的地址说明（淡色）。 */
export interface MdSpan {
  text: string;
  bold: boolean;
  italic: boolean;
  strike: boolean;
  code: boolean;
  link: string;
  note: boolean;
}

function spanOf(text: string, bold: boolean, italic: boolean, strike: boolean, code: boolean, link: string): MdSpan {
  const s: MdSpan = { text: text, bold: bold, italic: italic, strike: strike, code: code, link: link, note: false };
  return s;
}

const LINK: RegExp = /^\[([^\]\n]+)\]\(([^)\s]+)(?:\s+"[^"]*")?\)/;
const ESCAPABLE: string = '\\`*_~[]()#|>-';

/** 行内解析的中间状态（代替安卓里的 StringBuilder + 闭包）。 */
class InlineState {
  out: MdSpan[] = [];
  buf: string = '';
}

function flushBuf(st: InlineState, bold: boolean, italic: boolean, strike: boolean): void {
  if (st.buf.length > 0) {
    st.out.push(spanOf(st.buf, bold, italic, strike, false, ''));
  }
  st.buf = '';
}

function isSpaceChar(c: string): boolean {
  return /\s/.test(c);
}

/** 字母或数字（非 ASCII 字符一律算字母，汉字词中间的 _ 不算斜体）。 */
function isWordChar(c: string): boolean {
  if (c.length === 0) {
    return false;
  }
  if (/[A-Za-z0-9]/.test(c)) {
    return true;
  }
  return c.charCodeAt(0) > 0x7F && !isSpaceChar(c);
}

function parseInto(s: string, bold: boolean, italic: boolean, strike: boolean, st: InlineState): void {
  let i = 0;
  while (i < s.length) {
    const c = s.charAt(i);
    // 转义
    if (c === '\\' && i + 1 < s.length && ESCAPABLE.includes(s.charAt(i + 1))) {
      st.buf += s.charAt(i + 1);
      i += 2;
      continue;
    }
    if (c === '`') {
      const end = s.indexOf('`', i + 1);
      if (end > i) {
        flushBuf(st, bold, italic, strike);
        st.out.push(spanOf(s.substring(i + 1, end), false, false, false, true, ''));
        i = end + 1;
        continue;
      }
    }
    if (c === '[') {
      const m = s.substring(i).match(LINK);
      if (m !== null) {
        flushBuf(st, bold, italic, strike);
        st.out.push(spanOf(m[1] ?? '', bold, italic, strike, false, m[2] ?? ''));
        i += m[0].length;
        continue;
      }
    }
    const two = i + 1 < s.length ? s.substring(i, i + 2) : '';
    if (two === '**' || two === '__' || two === '~~') {
      const end = s.indexOf(two, i + 2);
      if (end > i + 2) {
        flushBuf(st, bold, italic, strike);
        const inner = s.substring(i + 2, end);
        if (two === '~~') {
          parseInto(inner, bold, italic, true, st);
          flushBuf(st, bold, italic, true);
        } else {
          parseInto(inner, true, italic, strike, st);
          flushBuf(st, true, italic, strike);
        }
        i = end + 2;
        continue;
      }
    }
    if ((c === '*' || c === '_') && i + 1 < s.length && !isSpaceChar(s.charAt(i + 1))) {
      // _ 在词中间（如 snake_case）不算斜体
      const wordInside = c === '_' && i > 0 && isWordChar(s.charAt(i - 1));
      const end = s.indexOf(c, i + 1);
      if (!wordInside && end > i + 1 && !isSpaceChar(s.charAt(end - 1)) &&
        !(c === '_' && end + 1 < s.length && isWordChar(s.charAt(end + 1)))) {
        flushBuf(st, bold, italic, strike);
        parseInto(s.substring(i + 1, end), bold, true, strike, st);
        flushBuf(st, bold, true, strike);
        i = end + 1;
        continue;
      }
    }
    st.buf += c;
    i++;
  }
  flushBuf(st, bold, italic, strike);
}

function sameStyle(a: MdSpan, b: MdSpan): boolean {
  return a.link.length === 0 && b.link.length === 0 && !a.code && !b.code && !a.note && !b.note &&
    a.bold === b.bold && a.italic === b.italic && a.strike === b.strike;
}

function mergeAdjacent(list: MdSpan[]): MdSpan[] {
  const out: MdSpan[] = [];
  for (const s of list) {
    if (out.length > 0 && sameStyle(out[out.length - 1], s)) {
      const last = out[out.length - 1];
      last.text = last.text + s.text;
    } else {
      out.push(s);
    }
  }
  return out;
}

/** http(s) 链接才让点；别的链接只显示，不打开。 */
export function isWebLink(url: string): boolean {
  return url.startsWith('http://') || url.startsWith('https://');
}

/**
 * 行内解析。标记没闭合就按原文显示（流式输出途中常见）。
 * 非 http(s) 的链接后面补一段淡色的「（地址）」，同安卓。
 */
export function parseInline(text: string): MdSpan[] {
  const st = new InlineState();
  parseInto(text, false, false, false, st);
  flushBuf(st, false, false, false);
  const merged = mergeAdjacent(st.out);
  const out: MdSpan[] = [];
  for (const s of merged) {
    out.push(s);
    if (s.link.length > 0 && !isWebLink(s.link)) {
      const n = spanOf(`（${s.link}）`, false, false, false, false, '');
      n.note = true;
      out.push(n);
    }
  }
  return out;
}

// —— 表格列宽 ——

/** 估算显示宽度：汉字等宽字符算 2，其余算 1。 */
function displayLen(s: string): number {
  let n = 0;
  for (let k = 0; k < s.length; k++) {
    n += s.charCodeAt(k) > 0x2E80 ? 2 : 1;
  }
  return n;
}

/** 每列宽度按最长内容估算（夹在 64～240vp，同安卓）。 */
export function columnWidths(header: string[], rows: string[][]): number[] {
  const out: number[] = [];
  for (let c = 0; c < header.length; c++) {
    let maxLen = displayLen(header[c]);
    for (const r of rows) {
      if (c < r.length) {
        maxLen = Math.max(maxLen, displayLen(r[c]));
      }
    }
    out.push(Math.min(240, Math.max(64, maxLen * 7 + 20)));
  }
  return out;
}

// —— 代码高亮（电脑端 markdown.rs 的配色语义，同安卓 highlightLine） ——

export enum TokKind {
  Plain = 1,
  Keyword = 2,
  Str = 3,
  Comment = 4,
  Num = 5,
  TypeName = 6
}

export interface CodeTok {
  text: string;
  kind: TokKind;
}

function tokOf(text: string, kind: TokKind): CodeTok {
  const t: CodeTok = { text: text, kind: kind };
  return t;
}

const KEYWORDS: Set<string> = new Set<string>([
  // rust
  'fn', 'let', 'mut', 'pub', 'struct', 'enum', 'impl', 'trait', 'use', 'mod', 'match', 'if', 'else', 'for', 'while', 'loop',
  'return', 'break', 'continue', 'as', 'in', 'where', 'self', 'Self', 'crate', 'super', 'async', 'await', 'move', 'ref',
  'const', 'static', 'type', 'dyn', 'unsafe',
  // js / ts / kotlin / python / sql / shell 常见
  'function', 'var', 'class', 'interface', 'extends', 'implements', 'new', 'this', 'import', 'export', 'from', 'default',
  'try', 'catch', 'finally', 'throw', 'typeof', 'instanceof', 'null', 'undefined', 'true', 'false', 'val', 'fun', 'object',
  'when', 'is', 'data', 'sealed', 'override', 'private', 'public', 'protected',
  'def', 'lambda', 'None', 'True', 'False', 'and', 'or', 'not', 'elif', 'with', 'yield', 'pass', 'raise', 'except',
  'select', 'where', 'insert', 'update', 'delete', 'create', 'table', 'join', 'on', 'group', 'by', 'order', 'limit',
  'values', 'into',
  'SELECT', 'FROM', 'WHERE', 'INSERT', 'UPDATE', 'DELETE', 'CREATE', 'TABLE', 'JOIN', 'ON', 'GROUP', 'BY', 'ORDER', 'LIMIT',
  'VALUES', 'INTO',
  'echo', 'fi', 'then', 'do', 'done', 'case', 'esac'
]);

const HASH_COMMENT_LANGS: string[] = ['python', 'py', 'sh', 'bash', 'shell', 'zsh', 'toml', 'yaml', 'yml', 'ps1', 'powershell'];

function isDigitChar(c: string): boolean {
  return c >= '0' && c <= '9';
}

function isIdentStart(c: string): boolean {
  return /[A-Za-z_]/.test(c) || (c.length > 0 && c.charCodeAt(0) > 0x7F && !isSpaceChar(c));
}

function isIdentChar(c: string): boolean {
  return isIdentStart(c) || isDigitChar(c);
}

/** 按行切词；不做完整语法分析，只给关键字、字符串、注释、数字、类型名上色。 */
export function highlightLine(line: string, lang: string): CodeTok[] {
  const lower = lang.toLowerCase();
  const hashComment = HASH_COMMENT_LANGS.includes(lower);
  const dashComment = lower === 'sql';
  const out: CodeTok[] = [];
  let plain = '';
  const flushPlain = (): void => {
    if (plain.length > 0) {
      out.push(tokOf(plain, TokKind.Plain));
    }
    plain = '';
  };
  let i = 0;
  while (i < line.length) {
    const c = line.charAt(i);
    const rest = line.substring(i);
    if ((rest.startsWith('//') && !hashComment) || (hashComment && c === '#') || (dashComment && rest.startsWith('--'))) {
      flushPlain();
      out.push(tokOf(rest, TokKind.Comment));
      return out;
    }
    if (c === '"' || c === '\'' || c === '`') {
      let j = i + 1;
      while (j < line.length && line.charAt(j) !== c) {
        if (line.charAt(j) === '\\') {
          j++;
        }
        j++;
      }
      const end = Math.min(j + 1, line.length);
      flushPlain();
      out.push(tokOf(line.substring(i, end), TokKind.Str));
      i = end;
      continue;
    }
    if (isDigitChar(c) && (i === 0 || !isIdentChar(line.charAt(i - 1)))) {
      let j = i;
      while (j < line.length && (isIdentChar(line.charAt(j)) || line.charAt(j) === '.')) {
        j++;
      }
      flushPlain();
      out.push(tokOf(line.substring(i, j), TokKind.Num));
      i = j;
      continue;
    }
    if (isIdentStart(c)) {
      let j = i;
      while (j < line.length && isIdentChar(line.charAt(j))) {
        j++;
      }
      const w = line.substring(i, j);
      let kind = TokKind.Plain;
      const first = w.charAt(0);
      if (KEYWORDS.has(w)) {
        kind = TokKind.Keyword;
      } else if (w.length > 1 && first >= 'A' && first <= 'Z') {
        kind = TokKind.TypeName;
      } else if (j < line.length && line.charAt(j) === '!') {
        // rust 宏
        kind = TokKind.TypeName;
      }
      if (kind === TokKind.Plain) {
        plain += w;
      } else {
        flushPlain();
        out.push(tokOf(w, kind));
      }
      i = j;
      continue;
    }
    plain += c;
    i++;
  }
  flushPlain();
  return out;
}

/** 整段代码切词：逐行高亮，行与行之间插一个换行（放进同一个 Text 的 Span 里）。 */
export function codeTokens(code: string, lang: string): CodeTok[] {
  const lines = code.split('\n');
  const out: CodeTok[] = [];
  for (let k = 0; k < lines.length; k++) {
    if (k > 0) {
      out.push(tokOf('\n', TokKind.Plain));
    }
    const toks = highlightLine(lines[k], lang);
    for (const t of toks) {
      out.push(t);
    }
  }
  return out;
}

/** 行号栏的文字：1\n2\n3…… */
export function lineNumbers(count: number): string {
  const nums: string[] = [];
  for (let k = 1; k <= count; k++) {
    nums.push(`${k}`);
  }
  return nums.join('\n');
}
