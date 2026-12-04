// src/agent/runtime-tail.mjs —— 上传报文「包尾」构建器（Harness 包尾改造）
//
// ★ 一次请求 = 正文 + 包尾，两段严格分开：
//   · 正文（在前）：静态系统提示（① 人设 ② 规则与工具说明 ③ 慢变索引）+ 规范排序的 tools[]
//     + 已落盘的对话历史（用户消息、助手回复、工具调用与结果）。
//     跨请求逐字节稳定、只追加 —— 这是前缀缓存能命中的全部前提。
//   · 包尾（在最后）：所有「只对这一次请求有意义、下一次会重新生成」的临时注入 ——
//     时间与运行态、记忆召回（ECHO / HMM 线索 / _hmmChain 回执）、问答状态、
//     步数与执行策略提醒、插话纠偏提示、换气重开提示、本轮背景素材……
//
// ★ 切除：包尾只在报文组装那一刻接到正文后面，同时记下包尾起点 tailStart（请求元数据）。
//   任何要把请求内容带进上下文的地方（会话历史 / 转录 / 压缩输入 / 落盘 / ECHO 入库），
//   一律按 tailStart 一次切片（cutRuntimeTail）—— 不做逐条字符串替换，也不靠正则去「洗」。
//   本仓库的会话历史本来就从帧重建，包尾从不写帧；切片口子留给需要「请求 → 上下文」的调用方。
//
// ★ 包尾为空时不发信封：没有临时注入就是纯正文请求。

export const RUNTIME_TAIL_OPEN = '<runtime_tail>';
export const RUNTIME_TAIL_CLOSE = '</runtime_tail>';
export const RUNTIME_TAIL_PREAMBLE =
  '以下是本次请求的运行时附注（时间与状态、记忆召回、提醒等）：只对这一次请求有效，'
  + '不是对话正文，不会写入历史，下一次请求会重新生成。';

/** 线上报文里的包尾位置元数据挂在这个 Symbol 上（不可枚举 → 不会被 JSON.stringify 发出去）。 */
export const RUNTIME_TAIL_META = Symbol.for('agent-soul.runtimeTail');

function cleanText(v) {
  return String(v == null ? '' : v).trim();
}

/**
 * 段内文本里出现信封标记时换成全角尖括号（如工具读到了本文件源码、记忆里存着一段旧报文、QQ 群友故意发的）：
 * 一个包尾里只有构建器生成的那一对信封，段内文本既不能提前闭合包尾、也不能伪造出一段「包尾之外」的正文。
 * ★ 切除从来不靠找信封（按 tailStart 切），这里只管模型读到的边界不被搅乱。
 * ★ 大小写、标签内空格的变体（如 `</RUNTIME_TAIL >`、`< runtime_tail>`）模型同样会当成标签读，一并换掉。
 */
const ENVELOPE_MARK_RE = /<\s*(\/?)\s*runtime_tail\s*>/gi;
function neutralizeEnvelope(s) {
  return s.replace(ENVELOPE_MARK_RE, (_m, slash) => '＜' + slash + 'runtime_tail＞');
}

/**
 * 归一包尾分段：丢掉空段、去掉完全重复的段，保持调用方给的顺序。
 * 段的形状：{ id, title?, text }；也接受纯字符串（当作一段无标题附注）。
 */
export function normalizeTailSections(sections) {
  const out = [];
  const seen = new Set();
  for (const raw of Array.isArray(sections) ? sections : []) {
    if (!raw) continue;
    const item = typeof raw === 'string' ? { id: 'note', text: raw } : raw;
    if (typeof item !== 'object') continue;
    const text = neutralizeEnvelope(cleanText(item.text));
    if (!text) continue;
    const id = cleanText(item.id) || ('section-' + out.length);
    const title = neutralizeEnvelope(cleanText(item.title));
    const key = id + '\u0000' + title + '\u0000' + text;
    if (seen.has(key)) continue;
    seen.add(key);
    out.push({ id, title, text });
  }
  return out;
}

/** 单段渲染：有标题就加「===== 标题 =====」行（段内文本自带标题的就不给 title）。 */
export function renderTailSection(section) {
  if (!section) return '';
  return section.title ? '===== ' + section.title + ' =====\n' + section.text : section.text;
}

/**
 * 包尾构建器 —— 全仓库唯一生成包尾的地方。
 * @param {Array<{id:string,title?:string,text:string}|string>} sections
 * @returns {null | { kind:'runtime-tail', text:string, chars:number, sections:Array<{id:string,chars:number}> }}
 *   全部为空时返回 null（不发信封）。
 */
export function buildRuntimeTail(sections) {
  const list = normalizeTailSections(sections);
  if (!list.length) return null;
  const rendered = list.map(renderTailSection);
  const text = RUNTIME_TAIL_OPEN + '\n' + RUNTIME_TAIL_PREAMBLE + '\n\n' + rendered.join('\n\n') + '\n' + RUNTIME_TAIL_CLOSE;
  return Object.freeze({
    kind: 'runtime-tail',
    text,
    chars: text.length,
    sections: Object.freeze(list.map((s, i) => Object.freeze({ id: s.id, chars: rendered[i].length }))),
  });
}

/**
 * 把调用方给的包尾统一成 buildRuntimeTail 的形状。
 * 接受：buildRuntimeTail 的返回值 / 分段数组 / 纯字符串（已带信封的原样用，否则包一层信封）。
 */
export function resolveRuntimeTail(raw) {
  if (!raw) return null;
  if (Array.isArray(raw)) return buildRuntimeTail(raw);
  if (typeof raw === 'string') {
    const s = raw.trim();
    if (!s) return null;
    if (s.startsWith(RUNTIME_TAIL_OPEN) && s.endsWith(RUNTIME_TAIL_CLOSE)) {
      return Object.freeze({ kind: 'runtime-tail', text: s, chars: s.length, sections: Object.freeze([]) });
    }
    return buildRuntimeTail([{ id: 'note', text: s }]);
  }
  if (typeof raw === 'object' && typeof raw.text === 'string' && raw.text.trim()) {
    if (raw.kind === 'runtime-tail' && Array.isArray(raw.sections) && Number.isFinite(raw.chars)) return raw;
    return resolveRuntimeTail(raw.text);
  }
  return null;
}

/**
 * 组装请求：正文原样在前，包尾作为最后一条 user 消息接在后面，并记下包尾起点。
 * ★ 不改动传入的正文数组与其中任何消息对象。
 * @returns {{ messages: Array, tailStart: number, tail: object|null }}
 *   tailStart = 包尾第一条消息的下标；没有包尾时为 -1（messages 就是正文本身）。
 */
export function attachRuntimeTail(bodyMessages, tail) {
  const body = Array.isArray(bodyMessages) ? bodyMessages : [];
  const t = resolveRuntimeTail(tail);
  if (!t) return { messages: body, tailStart: -1, tail: null };
  return {
    messages: [...body, { role: 'user', content: t.text }],
    tailStart: body.length,
    tail: t,
  };
}

/**
 * 切除包尾：按记录下的包尾起点一次切片，得到纯正文。
 * tailStart < 0（没有包尾）时原样返回一份浅拷贝。
 */
export function cutRuntimeTail(messages, tailStart) {
  const list = Array.isArray(messages) ? messages : [];
  const n = Number(tailStart);
  if (!Number.isInteger(n) || n < 0 || n > list.length) return list.slice();
  return list.slice(0, n);
}

/** 在线上报文对象上记下包尾位置（不可枚举，不会随报文发出）。 */
export function markRuntimeTail(target, meta) {
  if (!target || typeof target !== 'object' || !meta) return target;
  try {
    Object.defineProperty(target, RUNTIME_TAIL_META, {
      value: Object.freeze({ ...meta }),
      enumerable: false,
      configurable: true,
    });
  } catch { /* 冻结对象等极端情况：放弃记元数据，不影响报文本身 */ }
  return target;
}

/** 读线上报文的包尾位置元数据；没有包尾返回 null。 */
export function readRuntimeTailMeta(target) {
  return (target && typeof target === 'object' && target[RUNTIME_TAIL_META]) || null;
}

/**
 * 残留检查（测试与审计用）：任意值里是否还带着包尾信封。
 * ★ 这只是「查」，不是「洗」—— 切除只能靠 tailStart 一次切片。
 */
export function hasRuntimeTailResidue(value, depth = 0) {
  if (value == null || depth > 12) return false;
  if (typeof value === 'string') {
    return value.includes(RUNTIME_TAIL_OPEN) || value.includes(RUNTIME_TAIL_CLOSE) || value.includes(RUNTIME_TAIL_PREAMBLE);
  }
  if (Array.isArray(value)) return value.some((v) => hasRuntimeTailResidue(v, depth + 1));
  if (typeof value === 'object') {
    for (const v of Object.values(value)) {
      if (hasRuntimeTailResidue(v, depth + 1)) return true;
    }
  }
  return false;
}

export default {
  RUNTIME_TAIL_OPEN,
  RUNTIME_TAIL_CLOSE,
  RUNTIME_TAIL_PREAMBLE,
  RUNTIME_TAIL_META,
  normalizeTailSections,
  renderTailSection,
  buildRuntimeTail,
  resolveRuntimeTail,
  attachRuntimeTail,
  cutRuntimeTail,
  markRuntimeTail,
  readRuntimeTailMeta,
  hasRuntimeTailResidue,
};
