// 导入社区主题包的本地审核（U-14），照安卓 ui/theme/community/SoulthemeAudit.kt 逐条移植（规则、代码、文案都一样）。
// 规则出处是电脑端 v4.2.4 src/web/theme-audit.mjs 的三红线，手机只做其中一部分（见安卓文件头）。
// ArkTS 不让用 any / unknown：JSON 解析成 JNode 树（kind 区分对象、数组、字符串、数、布尔、null）。

export const JN_NULL: number = 0;
export const JN_BOOL: number = 1;
export const JN_NUM: number = 2;
export const JN_STR: number = 3;
export const JN_ARR: number = 4;
export const JN_OBJ: number = 5;

/** 解析出来的 JSON 节点。 */
export class JNode {
  kind: number = JN_NULL;
  b: boolean = false;
  n: number = 0;
  s: string = '';
  arr: JNode[] = [];
  /** 对象的键按出现顺序。 */
  keys: string[] = [];
  obj: Map<string, JNode> = new Map<string, JNode>();

  get(k: string): JNode | undefined {
    return this.kind === JN_OBJ ? this.obj.get(k) : undefined;
  }

  str(k: string): string | undefined {
    const v = this.get(k);
    return v !== undefined && v.kind === JN_STR ? v.s : undefined;
  }

  /** 写了而且不是 null。 */
  present(k: string): boolean {
    const v = this.get(k);
    return v !== undefined && v.kind !== JN_NULL;
  }
}

export class JsonError extends Error {
}

class JParser {
  s: string;
  i: number = 0;

  constructor(s: string) {
    this.s = s;
  }

  ws(): void {
    while (this.i < this.s.length) {
      const c = this.s.charCodeAt(this.i);
      if (c === 0x20 || c === 0x0A || c === 0x0D || c === 0x09) {
        this.i++;
      } else {
        break;
      }
    }
  }

  value(depth: number): JNode {
    if (depth > 64) {
      throw new JsonError('嵌套太深');
    }
    if (this.i >= this.s.length) {
      throw new JsonError('意外的结尾');
    }
    const c = this.s.charAt(this.i);
    if (c === '{') {
      return this.objv(depth);
    }
    if (c === '[') {
      return this.arrv(depth);
    }
    if (c === '"') {
      const n = new JNode();
      n.kind = JN_STR;
      n.s = this.strv();
      return n;
    }
    if (this.s.startsWith('true', this.i)) {
      this.i += 4;
      const n = new JNode();
      n.kind = JN_BOOL;
      n.b = true;
      return n;
    }
    if (this.s.startsWith('false', this.i)) {
      this.i += 5;
      const n = new JNode();
      n.kind = JN_BOOL;
      return n;
    }
    if (this.s.startsWith('null', this.i)) {
      this.i += 4;
      return new JNode();
    }
    if (c === '-' || (c >= '0' && c <= '9')) {
      return this.numv();
    }
    throw new JsonError(`第 ${this.i} 个字符不认识：${c}`);
  }

  objv(depth: number): JNode {
    this.i++;
    const n = new JNode();
    n.kind = JN_OBJ;
    this.ws();
    if (this.s.charAt(this.i) === '}') {
      this.i++;
      return n;
    }
    for (;;) {
      this.ws();
      if (this.s.charAt(this.i) !== '"') {
        throw new JsonError(`第 ${this.i} 个字符处要一个键名`);
      }
      const k = this.strv();
      if (n.obj.has(k)) {
        throw new JsonError(`重复的键：${k}`);
      }
      this.ws();
      if (this.s.charAt(this.i) !== ':') {
        throw new JsonError(`第 ${this.i} 个字符处缺冒号`);
      }
      this.i++;
      this.ws();
      n.obj.set(k, this.value(depth + 1));
      n.keys.push(k);
      this.ws();
      const c = this.s.charAt(this.i);
      if (c === ',') {
        this.i++;
        continue;
      }
      if (c === '}') {
        this.i++;
        return n;
      }
      throw new JsonError(`第 ${this.i} 个字符处要逗号或右花括号`);
    }
  }

  arrv(depth: number): JNode {
    this.i++;
    const n = new JNode();
    n.kind = JN_ARR;
    this.ws();
    if (this.s.charAt(this.i) === ']') {
      this.i++;
      return n;
    }
    for (;;) {
      this.ws();
      n.arr.push(this.value(depth + 1));
      this.ws();
      const c = this.s.charAt(this.i);
      if (c === ',') {
        this.i++;
        continue;
      }
      if (c === ']') {
        this.i++;
        return n;
      }
      throw new JsonError(`第 ${this.i} 个字符处要逗号或右方括号`);
    }
  }

  strv(): string {
    this.i++;
    let out = '';
    for (;;) {
      if (this.i >= this.s.length) {
        throw new JsonError('字符串没有结尾');
      }
      const c = this.s.charAt(this.i++);
      if (c === '"') {
        return out;
      }
      if (c === '\\') {
        if (this.i >= this.s.length) {
          throw new JsonError('字符串没有结尾');
        }
        const e = this.s.charAt(this.i++);
        if (e === '"' || e === '\\' || e === '/') {
          out += e;
        } else if (e === 'b') {
          out += '\b';
        } else if (e === 'f') {
          out += '\f';
        } else if (e === 'n') {
          out += '\n';
        } else if (e === 'r') {
          out += '\r';
        } else if (e === 't') {
          out += '\t';
        } else if (e === 'u') {
          const h = this.s.substring(this.i, this.i + 4);
          if (h.length < 4 || !/^[0-9a-fA-F]{4}$/.test(h)) {
            throw new JsonError(`\\u 转义不对：${h}`);
          }
          out += String.fromCharCode(parseInt(h, 16));
          this.i += 4;
        } else {
          throw new JsonError(`不认识的转义：\\${e}`);
        }
      } else if (c.charCodeAt(0) < 0x20) {
        throw new JsonError('字符串里有控制字符');
      } else {
        out += c;
      }
    }
  }

  numv(): JNode {
    const start = this.i;
    const m = /^-?\d*(\.\d*)?([eE][+-]?\d*)?/.exec(this.s.substring(this.i));
    const t = m !== null ? m[0] : '';
    this.i += t.length;
    const v = Number(t);
    if (t.length === 0 || t === '-' || !Number.isFinite(v)) {
      throw new JsonError(`第 ${start} 个字符处数字不对`);
    }
    const n = new JNode();
    n.kind = JN_NUM;
    n.n = v;
    return n;
  }
}

/** 严格解析：重复键报错、嵌套最多 64 层、后面不能有多余内容。 */
export function parseStrictJson(text: string): JNode {
  const p = new JParser(text);
  p.ws();
  const v = p.value(0);
  p.ws();
  if (p.i !== text.length) {
    throw new JsonError(`第 ${p.i} 个字符后面还有多余的内容`);
  }
  return v;
}

// —— 审核 ——

export interface AuditIssue {
  code: string;
  path: string;
  message: string;
}

/** 审核通过、要存下来的主题：色值都已经解析成 #AARRGGBB。 */
export interface CommunityTheme {
  id: string;
  name: string;
  shortLabel: string;
  isLight: boolean;
  author: string;
  version: string;
  /** 槽位名 → '#AARRGGBB'（ArkUI 的颜色字符串）。 */
  colors: Record<string, string>;
  radiusPx: number;
  borderWidthPx: number;
}

export interface SoulthemeReport {
  blockers: AuditIssue[];
  advisories: AuditIssue[];
  ignored: string[];
  isPackage: boolean;
  theme?: CommunityTheme;
}

export const THEME_SLOTS: string[] = [
  'surface.void', 'surface.canvas', 'surface.card', 'surface.elevated', 'surface.input', 'surface.code', 'surface.glass',
  'surface.glassStrong', 'text.primary', 'text.secondary', 'text.muted', 'text.code', 'accent.primary', 'accent.secondary',
  'accent.highlight', 'accent.warm', 'semantic.ok', 'semantic.warn', 'semantic.err', 'semantic.info', 'border.subtle',
  'border.default', 'border.glow', 'decor.seal'
];

export const SOULTHEME_MAX_BYTES: number = 256 * 1024;
const TEXT_MIN: number = 4.5;
const FLAGSHIP_ADVISORY: number = 7.0;
const BORDER_MIN: number = 1.65;
const MUTED_MIN: number = 3.0;
const FORBIDDEN_KEYS: string[] = ['__proto__', 'constructor', 'prototype'];
const RESERVED_IDS: string[] = ['exports', 'pr-submissions', '_exports', '_pr-submissions', '_internal', 'backups', 'staging', 'tmp',
  'cache', 'store', 'runtime'];
const SURFACE_STYLES: string[] = ['glass', 'liquid-glass', 'paper', 'chamfer', 'bookmark', 'double-rim', 'solid'];

interface Bound {
  field: string;
  lo: number;
  hi: number;
}

const GEOMETRY: Bound[] = [
  { field: 'radiusPx', lo: 0, hi: 36 },
  { field: 'glassBlurPx', lo: 0, hi: 48 },
  { field: 'borderWidthPx', lo: 0.5, hi: 4 },
  { field: 'chamferPx', lo: 0, hi: 24 },
  { field: 'doubleRimInsetPx', lo: 0, hi: 12 },
  { field: 'noiseAmount', lo: 0, hi: 0.2 }
];

export class Rgba {
  r: number;
  g: number;
  b: number;
  a: number;

  constructor(r: number, g: number, b: number, a: number) {
    this.r = r;
    this.g = g;
    this.b = b;
    this.a = a;
  }

  /** '#AARRGGBB'。 */
  argb(): string {
    const h = (x: number): string => {
      const v = Math.round(Math.min(255, Math.max(0, x)));
      return (v < 16 ? '0' : '') + v.toString(16).toUpperCase();
    };
    return `#${h(Math.min(1, Math.max(0, this.a)) * 255)}${h(this.r)}${h(this.g)}${h(this.b)}`;
  }
}

function fmt(r: number): string {
  return r.toFixed(2);
}

function jsLen(s: string): number {
  return s.length;
}

/** JSON 里的数或数字字符串 → 数（同 JS 的 Number(x) 对这两种给的有限值）；别的给 undefined。 */
function numOf(v: JNode | undefined): number | undefined {
  if (v === undefined) {
    return undefined;
  }
  if (v.kind === JN_NUM) {
    return v.n;
  }
  if (v.kind === JN_STR) {
    const t = v.s.trim();
    if (t.length === 0) {
      return undefined;
    }
    const x = Number(t);
    return Number.isFinite(x) ? x : undefined;
  }
  return undefined;
}

export function parseColor(v: JNode | undefined): Rgba | undefined {
  if (v === undefined || v.kind !== JN_STR) {
    return undefined;
  }
  return parseColorText(v.s);
}

export function parseColorText(raw: string): Rgba | undefined {
  const s = raw.trim();
  if (s.length === 0) {
    return undefined;
  }
  if (s.startsWith('#')) {
    const h = s.substring(1);
    if (!/^[0-9a-fA-F]+$/.test(h)) {
      return undefined;
    }
    const x = (i: number, n: number): number => parseInt(n === 1 ? h.charAt(i) + h.charAt(i) : h.substring(i, i + n), 16);
    if (h.length === 3) {
      return new Rgba(x(0, 1), x(1, 1), x(2, 1), 1);
    }
    if (h.length === 4) {
      return new Rgba(x(0, 1), x(1, 1), x(2, 1), x(3, 1) / 255);
    }
    if (h.length === 6) {
      return new Rgba(x(0, 2), x(2, 2), x(4, 2), 1);
    }
    if (h.length === 8) {
      return new Rgba(x(0, 2), x(2, 2), x(4, 2), x(6, 2) / 255);
    }
    return undefined;
  }
  const m = /^rgba?\(\s*([+-]?\d+(?:\.\d+)?)\s*,\s*([+-]?\d+(?:\.\d+)?)\s*,\s*([+-]?\d+(?:\.\d+)?)(?:\s*,\s*([+-]?\d*(?:\.\d+)?))?\s*\)$/i.exec(s);
  if (m === null) {
    return undefined;
  }
  const r = Number(m[1]);
  const g = Number(m[2]);
  const b = Number(m[3]);
  // JS 的 Number('') 是 0：rgba(1,2,3,) 这种写法电脑端当透明度 0
  const a = m[4] === undefined ? 1 : Number(m[4]);
  if (!Number.isFinite(r) || !Number.isFinite(g) || !Number.isFinite(b) || !Number.isFinite(a)) {
    return undefined;
  }
  if (r < 0 || r > 255 || g < 0 || g > 255 || b < 0 || b > 255 || a < 0 || a > 1) {
    return undefined;
  }
  return new Rgba(r, g, b, a);
}

export function compositeOver(fg: Rgba, bg: Rgba): Rgba {
  const alpha = Math.max(0, Math.min(1, fg.a));
  if (alpha >= 0.999) {
    return new Rgba(fg.r, fg.g, fg.b, 1);
  }
  const inv = 1 - alpha;
  return new Rgba(fg.r * alpha + bg.r * inv, fg.g * alpha + bg.g * inv, fg.b * alpha + bg.b * inv, 1);
}

/** 没写 colorScheme 时判断明暗：画布（没有就用 surface.void）的相对亮度 ≥ 0.5 算浅色；都没有按深色。 */
export function inferLight(tokens: JNode): boolean {
  const surface = tokens.get('surface');
  if (surface === undefined) {
    return false;
  }
  const bg = parseColor(surface.get('canvas')) ?? parseColor(surface.get('void'));
  return bg !== undefined && luminance(bg) >= 0.5;
}

function luminance(c: Rgba): number {
  const lin = (v: number): number => {
    const s = Math.max(0, Math.min(255, v)) / 255;
    return s <= 0.04045 ? s / 12.92 : Math.pow((s + 0.055) / 1.055, 2.4);
  };
  return 0.2126 * lin(c.r) + 0.7152 * lin(c.g) + 0.0722 * lin(c.b);
}

export function contrastRatio(fgIn: Rgba, bgIn: Rgba): number {
  const bg = bgIn.a < 1 ? compositeOver(bgIn, new Rgba(0, 0, 0, 1)) : bgIn;
  const fg = fgIn.a < 1 ? compositeOver(fgIn, bg) : fgIn;
  const l1 = luminance(fg);
  const l2 = luminance(bg);
  return (Math.max(l1, l2) + 0.05) / (Math.min(l1, l2) + 0.05);
}

function hasDangerousKey(v: JNode, depth: number): boolean {
  if (depth > 12) {
    return false;
  }
  if (v.kind === JN_OBJ) {
    for (const k of v.keys) {
      if (FORBIDDEN_KEYS.includes(k)) {
        return true;
      }
      const x = v.obj.get(k);
      if (x !== undefined && hasDangerousKey(x, depth + 1)) {
        return true;
      }
    }
    return false;
  }
  if (v.kind === JN_ARR) {
    return v.arr.some((x: JNode) => hasDangerousKey(x, depth + 1));
  }
  return false;
}

function issue(code: string, path: string, message: string): AuditIssue {
  const x: AuditIssue = { code: code, path: path, message: message };
  return x;
}

function emptyObj(): JNode {
  const n = new JNode();
  n.kind = JN_OBJ;
  return n;
}

function objOr(v: JNode | undefined): JNode {
  return v !== undefined && v.kind === JN_OBJ ? v : emptyObj();
}

function redline1(tokens: JNode, blockers: AuditIssue[], advisories: AuditIssue[]): Record<string, string> | undefined {
  const surface = objOr(tokens.get('surface'));
  const text = objOr(tokens.get('text'));
  const accent = objOr(tokens.get('accent'));
  const border = objOr(tokens.get('border'));
  const canvasRaw = parseColor(surface.get('canvas'));
  const cardRaw = parseColor(surface.get('card'));
  const primaryRaw = parseColor(text.get('primary'));
  const secondaryRaw = parseColor(text.get('secondary'));
  const accentRaw = parseColor(accent.get('primary'));
  if (canvasRaw === undefined || cardRaw === undefined || primaryRaw === undefined || secondaryRaw === undefined ||
    accentRaw === undefined) {
    blockers.push(issue('R1_CORE_TOKENS_MISSING', '/tokens',
      '缺少核心色值（surface.canvas、surface.card、text.primary、text.secondary、accent.primary）'));
    return undefined;
  }
  const black = new Rgba(0, 0, 0, 1);
  const canvas = canvasRaw.a < 1 ? compositeOver(canvasRaw, black) : canvasRaw;
  const card = cardRaw.a < 1 ? compositeOver(cardRaw, canvas) : cardRaw;
  const check = (path: string, fg: Rgba, bg: Rgba, isPrimary: boolean): void => {
    const r = contrastRatio(fg, bg);
    if (r < TEXT_MIN) {
      blockers.push(issue('R1_TEXT_CONTRAST', path, `对比度 ${fmt(r)}:1，低于 ${TEXT_MIN}:1`));
    } else if (r < FLAGSHIP_ADVISORY && isPrimary) {
      advisories.push(issue('R1_FLAGSHIP_CONTRAST_ADVISORY', path, `对比度 ${fmt(r)}:1，旗舰标准建议 ≥ 7:1`));
    }
  };
  check('/tokens/text/primary', primaryRaw, canvas, true);
  check('/tokens/text/primary', primaryRaw, card, true);
  check('/tokens/text/secondary', secondaryRaw, canvas, false);
  check('/tokens/text/secondary', secondaryRaw, card, false);
  check('/tokens/accent/primary', accentRaw, canvas, false);
  check('/tokens/accent/primary', accentRaw, card, false);
  const codeText = parseColor(text.get('code')) ?? primaryRaw;
  const codeBgRaw = parseColor(surface.get('code')) ?? canvas;
  const codeBg = codeBgRaw.a < 1 ? compositeOver(codeBgRaw, canvas) : codeBgRaw;
  const codeRatio = contrastRatio(codeText, codeBg);
  if (codeRatio < TEXT_MIN) {
    blockers.push(issue('R1_CODE_TEXT_CONTRAST', '/tokens/text/code', `代码文字对比度 ${fmt(codeRatio)}:1，低于 ${TEXT_MIN}:1`));
  } else if (codeRatio < FLAGSHIP_ADVISORY) {
    advisories.push(issue('R1_FLAGSHIP_CODE_CONTRAST_ADVISORY', '/tokens/text/code',
      `代码文字对比度 ${fmt(codeRatio)}:1，旗舰标准建议 ≥ 7:1`));
  }
  const borderRaw = parseColor(border.get('default'));
  if (borderRaw === undefined) {
    blockers.push(issue('R1_BORDER_DEFAULT_MISSING', '/tokens/border/default', '缺少 border.default'));
  } else {
    const onCanvas = contrastRatio(borderRaw, canvas);
    const onCard = contrastRatio(borderRaw, card);
    if (onCanvas < BORDER_MIN) {
      blockers.push(issue('R1_BORDER_CONTRAST', '/tokens/border/default', `边框在画布上对比度 ${fmt(onCanvas)}:1，低于 ${BORDER_MIN}:1`));
    }
    if (onCard < BORDER_MIN) {
      blockers.push(issue('R1_BORDER_CONTRAST', '/tokens/border/default', `边框在卡片上对比度 ${fmt(onCard)}:1，低于 ${BORDER_MIN}:1`));
    }
  }
  const inputRaw = parseColor(surface.get('input')) ?? canvas;
  const input = inputRaw.a < 1 ? compositeOver(inputRaw, canvas) : inputRaw;
  const elevatedRaw = parseColor(surface.get('elevated')) ?? card;
  const elevated = elevatedRaw.a < 1 ? compositeOver(elevatedRaw, card) : elevatedRaw;
  const muted = parseColor(text.get('muted')) ?? secondaryRaw;
  const onInput = contrastRatio(primaryRaw, input);
  const onElevated = contrastRatio(primaryRaw, elevated);
  const mutedOnCard = contrastRatio(muted, card);
  const mutedOnInput = contrastRatio(muted, input);
  if (onInput < TEXT_MIN) {
    blockers.push(issue('R1_INPUT_TEXT_CONTRAST', '/tokens/surface/input', `输入框上主文字对比度 ${fmt(onInput)}:1，低于 ${TEXT_MIN}:1`));
  }
  if (onElevated < TEXT_MIN) {
    blockers.push(issue('R1_ELEVATED_TEXT_CONTRAST', '/tokens/surface/elevated',
      `浮层上主文字对比度 ${fmt(onElevated)}:1，低于 ${TEXT_MIN}:1`));
  }
  if (mutedOnCard < MUTED_MIN) {
    blockers.push(issue('R1_MUTED_TEXT_CONTRAST', '/tokens/text/muted', `弱化文字在卡片上对比度 ${fmt(mutedOnCard)}:1，低于 ${MUTED_MIN}:1`));
  } else if (mutedOnCard < TEXT_MIN) {
    advisories.push(issue('R1_MUTED_TEXT_ADVISORY', '/tokens/text/muted', `弱化文字在卡片上对比度 ${fmt(mutedOnCard)}:1，正文建议 ≥ ${TEXT_MIN}:1`));
  }
  if (mutedOnInput < MUTED_MIN) {
    blockers.push(issue('R1_MUTED_INPUT_CONTRAST', '/tokens/text/muted', `弱化文字在输入框上对比度 ${fmt(mutedOnInput)}:1，低于 ${MUTED_MIN}:1`));
  }
  const out: Record<string, string> = {};
  for (const slot of THEME_SLOTS) {
    const dot = slot.indexOf('.');
    const c = parseColor(objOr(tokens.get(slot.substring(0, dot))).get(slot.substring(dot + 1)));
    if (c !== undefined) {
      out[slot] = c.argb();
    }
  }
  return out;
}

function redline3(manifest: JNode, blockers: AuditIssue[], advisories: AuditIssue[]): void {
  const name = (manifest.str('name') ?? '').trim();
  if (name.length === 0 || jsLen(name) > 80) {
    blockers.push(issue('R3_NAME_LENGTH', '/name', `名称要 1 到 80 个字（现在 ${jsLen(name)} 个）`));
  }
  const short = (manifest.str('shortLabel') ?? '').trim();
  if (short.length > 0) {
    if (jsLen(short) > 16 || /[\r\n\t]/.test(short)) {
      blockers.push(issue('R3_SHORT_LABEL_TOO_LONG', '/shortLabel', `短标签最多 16 个字（现在 ${jsLen(short)} 个）`));
    } else if (jsLen(short) > 8) {
      advisories.push(issue('R3_SHORT_LABEL_RECOMMENDED_LENGTH', '/shortLabel', '短标签超过 8 个字，窄的地方会被截断'));
    }
  }
  const surf = objOr(manifest.get('surface'));
  const style = surf.get('style');
  if (style !== undefined && style.kind !== JN_NULL) {
    const s = style.kind === JN_STR ? style.s : (style.kind === JN_NUM ? `${style.n}` : (style.kind === JN_BOOL ? `${style.b}` : '?'));
    if (!SURFACE_STYLES.includes(s)) {
      blockers.push(issue('R3_SURFACE_STYLE_UNSUPPORTED', '/surface/style', `不认识的 surface.style：${s}`));
    }
  }
  for (const g of GEOMETRY) {
    const v = surf.get(g.field);
    if (v === undefined || v.kind === JN_NULL) {
      continue;
    }
    const n = numOf(v);
    if (n === undefined || n < g.lo || n > g.hi) {
      blockers.push(issue('R3_GEOMETRY_OUT_OF_RANGE', `/surface/${g.field}`, `surface.${g.field} 要在 ${g.lo} 到 ${g.hi} 之间`));
    }
  }
  const cc = surf.get('chamferCorners');
  if (cc !== undefined && cc.kind !== JN_NULL) {
    const bad = cc.kind !== JN_ARR || cc.arr.length !== 4 || cc.arr.some((x: JNode) => {
      const n = numOf(x);
      return n === undefined || n < 0 || n > 24;
    });
    if (bad) {
      blockers.push(issue('R3_CHAMFER_CORNERS_INVALID', '/surface/chamferCorners', 'surface.chamferCorners 要是 4 个 0 到 24 之间的数'));
    }
  }
}

function utf8Length(s: string): number {
  let n = 0;
  for (let i = 0; i < s.length; i++) {
    const c = s.charCodeAt(i);
    if (c < 0x80) {
      n += 1;
    } else if (c < 0x800) {
      n += 2;
    } else if (c >= 0xD800 && c <= 0xDBFF) {
      n += 4;
      i++;
    } else {
      n += 3;
    }
  }
  return n;
}

function validId(id: string): boolean {
  return /^[a-z0-9][a-z0-9_-]{0,63}$/.test(id);
}

/** 审核一份文件的原文。builtinIds：手机旗舰主题的 id（重名一律拒）。 */
export function auditSoultheme(raw: string, builtinIds: string[]): SoulthemeReport {
  const blockers: AuditIssue[] = [];
  const advisories: AuditIssue[] = [];
  const ignored: string[] = [];
  const done = (isPackage: boolean): SoulthemeReport => {
    const r: SoulthemeReport = { blockers: blockers, advisories: advisories, ignored: ignored, isPackage: isPackage };
    return r;
  };
  const text = raw.startsWith('\uFEFF') ? raw.substring(1) : raw;
  if (utf8Length(text) > SOULTHEME_MAX_BYTES) {
    blockers.push(issue('R2_MANIFEST_OVERSIZED', '/', '文件超过 256 KB'));
    return done(false);
  }
  let top: JNode;
  try {
    top = parseStrictJson(text);
  } catch (e) {
    blockers.push(issue('JSON_INVALID', '/', `不是合法的 JSON：${(e as Error).message}`));
    return done(false);
  }
  if (top.kind !== JN_OBJ) {
    blockers.push(issue('R2_MANIFEST_NOT_OBJECT', '/', '文件内容必须是一个 JSON 对象'));
    return done(false);
  }
  if (hasDangerousKey(top, 0)) {
    blockers.push(issue('R2_DANGEROUS_KEYS', '/', '含有 __proto__ / constructor / prototype 这类危险键'));
  }
  const pkgSchema = top.str('schema');
  const isPackage = pkgSchema !== undefined && pkgSchema.startsWith('agentsoul.soultheme/');
  let manifest: JNode = top;
  if (isPackage) {
    if (pkgSchema !== 'agentsoul.soultheme/v1' && pkgSchema !== 'agentsoul.soultheme/v1.1') {
      blockers.push(issue('UNSUPPORTED_PACKAGE_SCHEMA', '/schema', `不认识的主题包版本：${pkgSchema}`));
    }
    const m = top.get('manifest');
    if (m === undefined || m.kind !== JN_OBJ) {
      blockers.push(issue('PACKAGE_MANIFEST_MISSING', '/manifest', '主题包里没有清单（manifest）'));
      return done(true);
    }
    const ms = m.str('schema');
    if (pkgSchema === 'agentsoul.soultheme/v1' && ms !== 'agentsoul.theme/v1') {
      blockers.push(issue('R2_SCHEMA_PAIR_MISMATCH', '/manifest/schema', 'v1 的包要配 v1 的清单'));
    }
    if (pkgSchema === 'agentsoul.soultheme/v1.1' && ms !== 'agentsoul.theme/v1.1') {
      blockers.push(issue('R2_SCHEMA_PAIR_MISMATCH', '/manifest/schema', 'v1.1 的包要配 v1.1 的清单'));
    }
    const assets = top.get('assets');
    if (assets !== undefined && assets.kind === JN_OBJ && assets.keys.length > 0) {
      ignored.push(`包里的资源（${assets.keys.length} 个：图片、字体等）`);
    }
    manifest = m;
  }
  const schema = manifest.str('schema');
  if (schema !== 'agentsoul.theme/v1' && schema !== 'agentsoul.theme/v1.1') {
    blockers.push(issue('UNSUPPORTED_THEME_SCHEMA', '/schema', `不认识的主题清单版本：${schema ?? ''}`));
  }
  const id = (manifest.str('id') ?? '').trim();
  if (!validId(id) || FORBIDDEN_KEYS.includes(id)) {
    blockers.push(issue('R2_INVALID_THEME_ID', '/id', `主题 id「${id}」不合规：只能用小写字母、数字、- 和 _，最长 64 个字`));
  } else if (RESERVED_IDS.includes(id.toLowerCase())) {
    blockers.push(issue('R2_RESERVED_THEME_ID', '/id', `主题 id「${id}」是保留字`));
  } else if (builtinIds.includes(id)) {
    blockers.push(issue('R2_BUILTIN_ID_COLLISION', '/id', `主题 id「${id}」和内置旗舰主题重名`));
  }
  // 明暗（U-39）：写了就要是 dark / light（不分大小写），没写（顶层和 meta 里都没有）按画布亮度判断，同电脑端运行时
  const meta = manifest.get('meta');
  const topHasScheme = manifest.get('colorScheme') !== undefined;
  const metaScheme = meta !== undefined ? meta.get('colorScheme') : undefined;
  const schemeDeclared = topHasScheme || metaScheme !== undefined;
  const schemeNode = topHasScheme ? manifest.get('colorScheme') : metaScheme;
  const scheme = schemeNode !== undefined && schemeNode.kind === JN_STR ? schemeNode.s.trim().toLowerCase() : undefined;
  if (schemeDeclared && scheme !== 'dark' && scheme !== 'light') {
    blockers.push(issue('MOBILE_COLOR_SCHEME_INVALID', '/colorScheme', 'colorScheme 要写 dark 或 light；不写的话按画布亮度自动判断'));
  }
  const tokens = objOr(manifest.get('tokens'));
  const colors = redline1(tokens, blockers, advisories);
  redline3(manifest, blockers, advisories);

  const backdrop = manifest.get('backdrop');
  if (backdrop !== undefined && backdrop.kind === JN_OBJ) {
    if (backdrop.present('image') || backdrop.present('fallbackAsset')) {
      ignored.push('背景图');
    }
    if (backdrop.present('ambient') || backdrop.present('scrim')) {
      ignored.push('环境光和遮罩渐变');
    }
  }
  if (manifest.present('fonts') || manifest.present('typography')) {
    ignored.push('字体');
  }
  const ea = manifest.get('externalAssets');
  if (ea !== undefined && ea.kind === JN_OBJ && ea.keys.length > 0) {
    ignored.push(`外部资源（${ea.keys.length} 个）`);
  }
  if (manifest.present('companion') || manifest.present('sceneSlots')) {
    ignored.push('伴随立绘和场景');
  }
  if (manifest.present('motion')) {
    ignored.push('动效设置（手机按自己的动效档）');
  }
  if (manifest.present('preview')) {
    ignored.push('预览图');
  }
  // v1.2 的界面壳声明（U-38）：照收不拒
  if (manifest.present('shell_profile') || manifest.present('shellProfile')) {
    ignored.push('界面壳声明（shell_profile，手机没有壳层）');
  }
  if (tokens.present('controls')) {
    ignored.push('控件配色（tokens.controls，手机控件跟主色走）');
  }
  const acc = tokens.get('accent');
  if (acc !== undefined && acc.kind === JN_OBJ && (acc.present('gradient') || acc.present('glow'))) {
    ignored.push('强调色渐变和光晕');
  }

  const r = done(isPackage);
  if (blockers.length === 0 && colors !== undefined) {
    const surf = objOr(manifest.get('surface'));
    const t: CommunityTheme = {
      id: id,
      name: (manifest.str('name') ?? '').trim(),
      shortLabel: (manifest.str('shortLabel') ?? '').trim(),
      isLight: schemeDeclared ? scheme === 'light' : inferLight(tokens),
      author: (manifest.str('author') ?? '').trim().substring(0, 80),
      version: (manifest.str('version') ?? '').trim().substring(0, 32),
      colors: colors,
      radiusPx: numOf(surf.get('radiusPx')) ?? 12,
      borderWidthPx: numOf(surf.get('borderWidthPx')) ?? 1
    };
    r.theme = t;
  }
  return r;
}
