// 远程提问卡的表单逻辑（UI-CONTRACT §1.18 E，照安卓 RemoteCards.kt 的表单部分）：
// - 只按受限形状解析平铺的 JSON Schema：type = object，properties 里每个字段是字符串、带枚举的字符串、数字、整数、布尔、
//   字符串多选（items 带枚举）；别的类型标成「手机上填不了」。JSON.parse 的结果只当 Record<string, Object> 读，逐项按 typeof 取值，
//   立刻转成下面的类；
// - 本地先校验（必填、长度、范围、枚举、格式），合格才组出 contentJson 交给引擎，引擎还会再校验一遍；
// - 网址提问（url 模式）的拆解也在这里：主机名、编码后的主机名、有没有「@」前面那一段。
import url from '@ohos.url';
import { RemoteElicitationInfo } from '../../engine/EngineApi';

export const MODE_FORM: string = 'form';
export const MODE_URL: string = 'url';

/** 表单字段的种类：字符串、带枚举的字符串、数字、整数、布尔、字符串多选；别的手机上填不了。 */
export enum FieldType {
  Text = 1,
  Choice = 2,
  Number = 3,
  Integer = 4,
  Boolean = 5,
  Multi = 6,
  Unsupported = 7
}

/** 一个枚举选项：值和显示名（enumNames / oneOf 的 title，没有就用值）。 */
export class FormChoice {
  value: string;
  label: string;

  constructor(value: string, label: string) {
    this.value = value;
    this.label = label;
  }
}

export class FormField {
  name: string;
  label: string;
  description: string | null;
  type: FieldType;
  required: boolean;
  choices: FormChoice[] = [];
  /** 字符串的 format：email / uri / date / date-time。 */
  format: string | null = null;
  min: number | null = null;
  max: number | null = null;
  minLength: number | null = null;
  maxLength: number | null = null;
  minItems: number | null = null;
  maxItems: number | null = null;
  /** 字符串、枚举、数字的默认值（数字也按文字存，提交时再解析）。 */
  defaultText: string | null = null;
  defaultBool: boolean | null = null;
  defaultMulti: string[] | null = null;

  constructor(name: string, label: string, description: string | null, type: FieldType, required: boolean) {
    this.name = name;
    this.label = label;
    this.description = description;
    this.type = type;
    this.required = required;
  }
}

export class FormSchema {
  title: string | null;
  description: string | null;
  fields: FormField[];

  constructor(title: string | null, description: string | null, fields: FormField[]) {
    this.title = title;
    this.description = description;
    this.fields = fields;
  }
}

// —— 从 JSON 里按类型取值（不认的类型一律当没有） ——

type JsonObj = Record<string, Object>;

function isObj(v: Object | null | undefined): boolean {
  return v !== null && v !== undefined && typeof v === 'object' && !Array.isArray(v);
}

function objOf(o: JsonObj, k: string): JsonObj | null {
  const v: Object | undefined = o[k];
  return isObj(v) ? v as JsonObj : null;
}

function arrOf(o: JsonObj, k: string): Object[] | null {
  const v: Object | undefined = o[k];
  return v !== undefined && v !== null && Array.isArray(v) ? v as Object[] : null;
}

function strOf(o: JsonObj, k: string): string | null {
  const v: Object | undefined = o[k];
  if (v !== undefined && v !== null && typeof v === 'string') {
    const s = v as string;
    return s.trim().length > 0 ? s : null;
  }
  return null;
}

function numOf(o: JsonObj, k: string): number | null {
  const v: Object | undefined = o[k];
  if (v !== undefined && v !== null && typeof v === 'number') {
    const n = v as number;
    return isNaN(n) ? null : n;
  }
  return null;
}

function intOf(o: JsonObj, k: string): number | null {
  const n = numOf(o, k);
  return n !== null ? Math.trunc(n) : null;
}

/** 数字的显示：整数不带小数点。 */
export function fmtNum(d: number): string {
  if (d % 1 === 0 && Math.abs(d) < 1e15) {
    return d.toFixed(0);
  }
  return `${d}`;
}

/** 枚举值转成文字（字符串原样，数字、布尔转成文字）。 */
function scalarText(v: Object | null | undefined): string {
  if (v === null || v === undefined) {
    return 'null';
  }
  if (typeof v === 'string') {
    return v as string;
  }
  if (typeof v === 'number') {
    return fmtNum(v as number);
  }
  if (typeof v === 'boolean') {
    return (v as boolean) ? 'true' : 'false';
  }
  return JSON.stringify(v);
}

/** 枚举选项：`enum`（可带 `enumNames` 做显示名），或者 `oneOf` / `anyOf` 里的 `{const, title}`。都没有返回 null。 */
function parseChoices(o: JsonObj): FormChoice[] | null {
  const arr = arrOf(o, 'enum');
  if (arr !== null) {
    const names = arrOf(o, 'enumNames');
    const list: FormChoice[] = [];
    for (let i = 0; i < arr.length; i++) {
      const v = scalarText(arr[i]);
      let label = v;
      if (names !== null && i < names.length) {
        const n: Object | null | undefined = names[i];
        if (n !== null && n !== undefined && typeof n === 'string' && (n as string).trim().length > 0) {
          label = n as string;
        }
      }
      list.push(new FormChoice(v, label));
    }
    return list;
  }
  let alt = arrOf(o, 'oneOf');
  if (alt === null) {
    alt = arrOf(o, 'anyOf');
  }
  if (alt === null) {
    return null;
  }
  const list: FormChoice[] = [];
  for (const c of alt) {
    if (!isObj(c)) {
      continue;
    }
    const co = c as JsonObj;
    if (!Object.keys(co).includes('const')) {
      continue;
    }
    const v = scalarText(co['const']);
    const t = strOf(co, 'title');
    list.push(new FormChoice(v, t !== null ? t : v));
  }
  return list.length > 0 ? list : null;
}

function hasChoice(choices: FormChoice[], v: string): boolean {
  return choices.some((c: FormChoice) => c.value === v);
}

function parseField(name: string, o: JsonObj, required: boolean): FormField {
  const title = strOf(o, 'title');
  const f = new FormField(name, title !== null ? title : name, strOf(o, 'description'), FieldType.Unsupported, required);
  const def: Object | undefined = o['default'];
  const type = strOf(o, 'type');
  if (type === 'string') {
    const choices = parseChoices(o);
    if (choices !== null) {
      f.type = FieldType.Choice;
      f.choices = choices;
      if (def !== undefined && def !== null && typeof def === 'string' && hasChoice(choices, def as string)) {
        f.defaultText = def as string;
      }
    } else {
      f.type = FieldType.Text;
      f.format = strOf(o, 'format');
      f.minLength = intOf(o, 'minLength');
      f.maxLength = intOf(o, 'maxLength');
      if (def !== undefined && def !== null && typeof def === 'string') {
        f.defaultText = def as string;
      }
    }
  } else if (type === 'number' || type === 'integer') {
    f.type = type === 'integer' ? FieldType.Integer : FieldType.Number;
    f.min = numOf(o, 'minimum');
    f.max = numOf(o, 'maximum');
    if (def !== undefined && def !== null && typeof def === 'number') {
      f.defaultText = fmtNum(def as number);
    }
  } else if (type === 'boolean') {
    f.type = FieldType.Boolean;
    if (def !== undefined && def !== null && typeof def === 'boolean') {
      f.defaultBool = def as boolean;
    }
  } else if (type === 'array') {
    const items = objOf(o, 'items');
    const choices = items !== null ? parseChoices(items) : null;
    if (choices !== null) {
      const cs: FormChoice[] = choices;
      f.type = FieldType.Multi;
      f.choices = cs;
      f.minItems = intOf(o, 'minItems');
      f.maxItems = intOf(o, 'maxItems');
      const picked = arrOf(o, 'default');
      if (picked !== null) {
        f.defaultMulti = picked.map((v: Object) => scalarText(v)).filter((v: string) => hasChoice(cs, v));
      }
    }
  } else if (type === null) {
    // 没写 type、但给了枚举的，按单选处理
    const choices = parseChoices(o);
    if (choices !== null) {
      f.type = FieldType.Choice;
      f.choices = choices;
    }
  }
  return f;
}

/**
 * 解析平铺的受限 JSON Schema（type = object，properties 里每个字段是基本类型）。字段顺序照原文。
 * 整体解析不了返回 null（卡片只给拒绝、取消）。
 */
export function parseFormSchema(json: string | null | undefined): FormSchema | null {
  if (json === null || json === undefined || json.trim().length === 0) {
    return null;
  }
  let root: JsonObj;
  try {
    const parsed: Object | null = JSON.parse(json) as Object | null;
    if (!isObj(parsed)) {
      return null;
    }
    root = parsed as JsonObj;
  } catch (e) {
    return null;
  }
  const required = new Set<string>();
  const req = arrOf(root, 'required');
  if (req !== null) {
    for (const r of req) {
      if (r !== null && r !== undefined && typeof r === 'string') {
        required.add(r as string);
      }
    }
  }
  const fields: FormField[] = [];
  const props = objOf(root, 'properties');
  if (props !== null) {
    for (const k of Object.keys(props)) {
      const o = objOf(props, k);
      if (o !== null) {
        fields.push(parseField(k, o, required.has(k)));
      }
    }
  }
  return new FormSchema(strOf(root, 'title'), strOf(root, 'description'), fields);
}

// —— 提示和校验 ——

const EMAIL: RegExp = new RegExp('^[^@\\s]+@[^@\\s]+\\.[^@\\s]+$');
const URI_SCHEME: RegExp = new RegExp('^[A-Za-z][A-Za-z0-9+.\\-]*:\\S*$');
const DATE: RegExp = new RegExp('^(\\d{4})-(\\d{2})-(\\d{2})$');
const DATE_TIME: RegExp = new RegExp('^\\d{4}-\\d{2}-\\d{2}T\\d{2}:\\d{2}(:\\d{2}(\\.\\d+)?)?(Z|z|[+-]\\d{2}:\\d{2})$');
const INTEGER: RegExp = new RegExp('^[+-]?\\d+$');
const DECIMAL: RegExp = new RegExp('^[+-]?(\\d+\\.?\\d*|\\.\\d+)([eE][+-]?\\d+)?$');

export function formatHint(format: string | null): string | null {
  if (format === 'email') {
    return '邮箱，例如 name@example.com';
  }
  if (format === 'uri') {
    return '完整网址，例如 https://example.com';
  }
  if (format === 'date') {
    return '日期，例如 2026-12-10';
  }
  if (format === 'date-time') {
    return '带时区的日期时间，例如 2026-12-10T14:30:00+08:00';
  }
  return null;
}

export function rangeHint(f: FormField): string | null {
  if (f.type === FieldType.Number || f.type === FieldType.Integer) {
    let range: string | null = null;
    if (f.min !== null && f.max !== null) {
      range = `范围 ${fmtNum(f.min)}～${fmtNum(f.max)}`;
    } else if (f.min !== null) {
      range = `不小于 ${fmtNum(f.min)}`;
    } else if (f.max !== null) {
      range = `不大于 ${fmtNum(f.max)}`;
    }
    const parts: string[] = [];
    if (f.type === FieldType.Integer) {
      parts.push('整数');
    }
    if (range !== null) {
      parts.push(range);
    }
    return parts.length > 0 ? parts.join('，') : null;
  }
  if (f.type === FieldType.Text) {
    if (f.minLength !== null && f.maxLength !== null) {
      return `${f.minLength}～${f.maxLength} 个字`;
    }
    if (f.minLength !== null) {
      return `至少 ${f.minLength} 个字`;
    }
    if (f.maxLength !== null) {
      return `最多 ${f.maxLength} 个字`;
    }
    return null;
  }
  if (f.type === FieldType.Multi) {
    if (f.minItems !== null && f.maxItems !== null) {
      return `选 ${f.minItems}～${f.maxItems} 项`;
    }
    if (f.minItems !== null) {
      return `至少选 ${f.minItems} 项`;
    }
    if (f.maxItems !== null) {
      return `最多选 ${f.maxItems} 项`;
    }
    return '可以多选';
  }
  return null;
}

/** 输入框下面的小字：说明、格式、范围。 */
export function fieldHint(f: FormField): string | null {
  const parts: string[] = [];
  if (f.description !== null) {
    parts.push(f.description);
  }
  const fh = formatHint(f.format);
  if (fh !== null) {
    parts.push(fh);
  }
  const rh = rangeHint(f);
  if (rh !== null) {
    parts.push(rh);
  }
  return parts.length > 0 ? parts.join(' · ') : null;
}

/** 按 Unicode 码点数字数（同安卓 codePointCount）。 */
function codePoints(s: string): number {
  let n = 0;
  for (let i = 0; i < s.length; i++) {
    const c = s.charCodeAt(i);
    // 高位代理后面跟着低位代理：算一个字
    if (c >= 0xD800 && c <= 0xDBFF && i + 1 < s.length) {
      const d = s.charCodeAt(i + 1);
      if (d >= 0xDC00 && d <= 0xDFFF) {
        i++;
      }
    }
    n++;
  }
  return n;
}

function validDate(v: string): boolean {
  const m = DATE.exec(v);
  if (m === null) {
    return false;
  }
  const y = Number(m[1]);
  const mo = Number(m[2]);
  const d = Number(m[3]);
  if (mo < 1 || mo > 12 || d < 1) {
    return false;
  }
  const days = new Date(Date.UTC(y, mo, 0)).getUTCDate();
  return d <= days;
}

function validDateTime(v: string): boolean {
  if (!DATE_TIME.test(v)) {
    return false;
  }
  if (!validDate(v.substring(0, 10))) {
    return false;
  }
  return !isNaN(new Date(v).getTime());
}

function textError(f: FormField, v: string): string | null {
  const len = codePoints(v);
  if (f.minLength !== null && len < f.minLength) {
    return `至少 ${f.minLength} 个字`;
  }
  if (f.maxLength !== null && len > f.maxLength) {
    return `最多 ${f.maxLength} 个字`;
  }
  let ok = true;
  if (f.format === 'email') {
    ok = EMAIL.test(v);
  } else if (f.format === 'uri') {
    ok = URI_SCHEME.test(v);
  } else if (f.format === 'date') {
    ok = validDate(v);
  } else if (f.format === 'date-time') {
    ok = validDateTime(v);
  }
  if (ok) {
    return null;
  }
  const h = formatHint(f.format);
  return '格式不对：要' + (h !== null ? h : (f.format !== null ? f.format : ''));
}

/** 本地校验的结果：各字段的错误；合格时 json 是 contentJson，否则为 null（什么都不发）。 */
export class FormResult {
  errors: Map<string, string>;
  json: string | null;

  constructor(errors: Map<string, string>, json: string | null) {
    this.errors = errors;
    this.json = json;
  }
}

/**
 * 本地校验并组出 contentJson：一个对象，值只能是字符串、数字、布尔或字符串数组，键都在 schema 里。
 * 选填、没填的不放进去；布尔按用户眼前看到的开关值放。
 */
export function buildFormContent(schema: FormSchema, texts: Map<string, string>, bools: Map<string, boolean>,
  multis: Map<string, string[]>): FormResult {
  const errs = new Map<string, string>();
  const out: Record<string, Object> = {};
  for (const f of schema.fields) {
    if (f.type === FieldType.Text) {
      const raw = texts.get(f.name) ?? '';
      if (raw.trim().length === 0) {
        if (f.required) {
          errs.set(f.name, '必填');
        }
        continue;
      }
      // 有格式要求的去掉首尾空白再校验、再发；普通文字照原样
      const v = f.format !== null ? raw.trim() : raw;
      const e = textError(f, v);
      if (e !== null) {
        errs.set(f.name, e);
      } else {
        out[f.name] = v;
      }
    } else if (f.type === FieldType.Choice) {
      const v = texts.get(f.name) ?? '';
      if (v.length === 0) {
        if (f.required) {
          errs.set(f.name, '必选');
        }
      } else if (!hasChoice(f.choices, v)) {
        errs.set(f.name, '要从选项里选');
      } else {
        out[f.name] = v;
      }
    } else if (f.type === FieldType.Number || f.type === FieldType.Integer) {
      const s = (texts.get(f.name) ?? '').trim();
      if (s.length === 0) {
        if (f.required) {
          errs.set(f.name, '必填');
        }
        continue;
      }
      const isInt = f.type === FieldType.Integer;
      const okShape = isInt ? INTEGER.test(s) : DECIMAL.test(s);
      const n = okShape ? Number(s) : NaN;
      if (isNaN(n) || !isFinite(n) || (isInt && !Number.isSafeInteger(n))) {
        errs.set(f.name, isInt ? '要填整数' : '要填数字');
      } else if (f.min !== null && n < f.min) {
        errs.set(f.name, `不能小于 ${fmtNum(f.min)}`);
      } else if (f.max !== null && n > f.max) {
        errs.set(f.name, `不能大于 ${fmtNum(f.max)}`);
      } else {
        out[f.name] = n;
      }
    } else if (f.type === FieldType.Boolean) {
      const b = bools.get(f.name);
      out[f.name] = b !== undefined ? b : (f.defaultBool !== null ? f.defaultBool : false);
    } else if (f.type === FieldType.Multi) {
      const picked = (multis.get(f.name) ?? []).filter((v: string) => hasChoice(f.choices, v));
      if (picked.length === 0 && f.required) {
        errs.set(f.name, '至少选一项');
      } else if (picked.length === 0) {
        // 选填、一项没选：不放进去
      } else if (f.minItems !== null && picked.length < f.minItems) {
        errs.set(f.name, `至少选 ${f.minItems} 项`);
      } else if (f.maxItems !== null && picked.length > f.maxItems) {
        errs.set(f.name, `最多选 ${f.maxItems} 项`);
      } else {
        out[f.name] = picked;
      }
    } else {
      if (f.required) {
        errs.set(f.name, '这一项手机上填不了');
      }
    }
  }
  return new FormResult(errs, errs.size === 0 ? JSON.stringify(out) : null);
}

/** 一张表单的填写状态。字段按 schema 的默认值预填；用户改了某一项，那一项的错误先消掉。 */
export class RemoteFormState {
  schema: FormSchema | null;
  texts: Map<string, string> = new Map<string, string>();
  bools: Map<string, boolean> = new Map<string, boolean>();
  multis: Map<string, string[]> = new Map<string, string[]>();
  /** 上一次「提交」时本地校验出的错误：字段名 → 说明。 */
  errors: Map<string, string> = new Map<string, string>();

  constructor(schema: FormSchema | null) {
    this.schema = schema;
    if (schema !== null) {
      for (const f of schema.fields) {
        if (f.defaultText !== null) {
          this.texts.set(f.name, f.defaultText);
        }
        if (f.type === FieldType.Boolean) {
          this.bools.set(f.name, f.defaultBool !== null ? f.defaultBool : false);
        }
        if (f.defaultMulti !== null) {
          this.multis.set(f.name, f.defaultMulti.slice());
        }
      }
    }
  }

  /** 按提问建一份（form 模式解析 schema；别的模式 schema 为空）。 */
  static of(request: RemoteElicitationInfo): RemoteFormState {
    return new RemoteFormState(request.mode === MODE_FORM ? parseFormSchema(request.schemaJson) : null);
  }

  /** 本地校验：合格返回 contentJson；不合格把错误挂到各字段上，返回 null。 */
  submit(): string | null {
    const s = this.schema;
    if (s === null) {
      return null;
    }
    const r = buildFormContent(s, this.texts, this.bools, this.multis);
    this.errors = r.errors;
    return r.json;
  }

  clearError(name: string): void {
    this.errors.delete(name);
  }

  setText(name: string, v: string): void {
    this.texts.set(name, v);
    this.clearError(name);
  }

  setBool(name: string, v: boolean): void {
    this.bools.set(name, v);
  }

  /** 点了一个选项：单选再点一次已选的（选填时）就取消；多选按 schema 里的顺序增删。 */
  pick(f: FormField, value: string): void {
    if (f.type === FieldType.Multi) {
      const cur = this.multis.get(f.name) ?? [];
      const next = cur.includes(value) ? cur.filter((v: string) => v !== value) : cur.concat([value]);
      this.multis.set(f.name, f.choices.map((c: FormChoice) => c.value).filter((v: string) => next.includes(v)));
    } else if (this.texts.get(f.name) === value && !f.required) {
      this.texts.delete(f.name);
    } else {
      this.texts.set(f.name, value);
    }
    this.clearError(f.name);
  }

  picked(f: FormField, value: string): boolean {
    if (f.type === FieldType.Multi) {
      return (this.multis.get(f.name) ?? []).includes(value);
    }
    return this.texts.get(f.name) === value;
  }
}

// —— 网址提问（url 模式） ——

/** url 提问里的网址拆开来给用户看。 */
export class ElicitUrl {
  link: string;
  /** 主机名（照网址原样，可能有非英文字符）；看不出来是 null。 */
  host: string | null;
  /** 编码后的主机名（国际化域名转成 xn--…）；转不了是 null。 */
  asciiHost: string | null;
  /** 小写的协议名（https、http……）。 */
  scheme: string | null;
  /** 网址里带了「@」前面那一段（用户名密码）。 */
  hasUserInfo: boolean;

  constructor(link: string, host: string | null, asciiHost: string | null, scheme: string | null, hasUserInfo: boolean) {
    this.link = link;
    this.host = host;
    this.asciiHost = asciiHost;
    this.scheme = scheme;
    this.hasUserInfo = hasUserInfo;
  }

  /** 只打开 http(s) 网页。 */
  openable(): boolean {
    return (this.scheme === 'https' || this.scheme === 'http') && this.host !== null && this.host.trim().length > 0;
  }

  secure(): boolean {
    return this.scheme === 'https';
  }
}

/** 拆网址：协议、userinfo、主机名（去掉端口、IPv6 方括号保留）。只是文字处理，不联网、不预取。 */
export function parseElicitUrl(raw: string | null | undefined): ElicitUrl {
  const link = raw !== null && raw !== undefined ? raw.trim() : '';
  if (link.length === 0) {
    return new ElicitUrl(link, null, null, null, false);
  }
  const sep = link.indexOf('://');
  if (sep <= 0) {
    const colon = link.indexOf(':');
    return new ElicitUrl(link, null, null, colon > 0 ? link.substring(0, colon).toLowerCase() : null, false);
  }
  const scheme = link.substring(0, sep).toLowerCase();
  let rest = link.substring(sep + 3);
  let end = rest.length;
  const marks: string[] = ['/', '?', '#'];
  for (const m of marks) {
    const i = rest.indexOf(m);
    if (i >= 0 && i < end) {
      end = i;
    }
  }
  rest = rest.substring(0, end);
  const at = rest.lastIndexOf('@');
  const hasUserInfo = at >= 0;
  const hostPort = at >= 0 ? rest.substring(at + 1) : rest;
  let host = hostPort;
  if (hostPort.startsWith('[')) {
    const close = hostPort.indexOf(']');
    host = close > 0 ? hostPort.substring(0, close + 1) : hostPort;
  } else {
    const colon = hostPort.lastIndexOf(':');
    if (colon >= 0) {
      host = hostPort.substring(0, colon);
    }
  }
  const h: string | null = host.trim().length > 0 ? host : null;
  let ascii: string | null = null;
  if (h !== null) {
    try {
      ascii = url.URL.parseURL(link).hostname;
    } catch (e) {
      ascii = null;
    }
  }
  return new ElicitUrl(link, h, ascii, scheme, hasUserInfo);
}
