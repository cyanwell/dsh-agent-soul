// 会话来源分类 & Harness 自动起标题引擎
//
// 职责：
//   1. 区分 AgentSoul 原生会话（isNative=true）与跨端同步外部平台会话（agy / aurabot / dsh / wb / claude / codex / cursor ...）
//   2. 识别占位标题（空 / 新会话 / Untitled / 会话 xxx / 裸 ID），避免满屏无意义 ID
//   3. 零阻塞高质量启发式起标题（清洗代码块/路径/URL/Markdown/系统前缀，按视觉宽度优雅截断）
//   4. 可选后台异步轻量 LLM 精炼标题（6-18 字，超时 8s，失败静默保留启发式标题，绝不打断对话）

import fs from 'node:fs';

const NATIVE_SOURCES = new Set(['native', 'soul', 'desktop', 'web', 'v4', 'agentsoul']);

const EXTERNAL_PREFIX_RULES = [
  { re: /^(?:agy|antigravity)[-_:\.]/i, source: 'agy' },
  { re: /^(?:ab|aurabot|qq)[-_:\.]/i, source: 'aurabot' },
  { re: /^dsh[-_:\.]/i, source: 'dsh' },
  { re: /^(?:wb|workbuddy)[-_:\.]/i, source: 'wb' },
  { re: /^(?:claude|cc)[-_:\.]/i, source: 'claude' },
  { re: /^codex[-_:\.]/i, source: 'codex' },
  { re: /^cursor[-_:\.]/i, source: 'cursor' },
  { re: /^gemini[-_:\.]/i, source: 'gemini' },
  { re: /^windsurf[-_:\.]/i, source: 'windsurf' },
  { re: /^cline[-_:\.]/i, source: 'cline' },
  { re: /^opencode[-_:\.]/i, source: 'opencode' },
  { re: /^(?:ext|external|mirror|sync)[-_:\.]/i, source: 'external' },
];

const PLACEHOLDER_TITLES = new Set([
  '新会话',
  '新建会话',
  '新对话',
  '未命名',
  '未命名会话',
  'untitled',
  'untitled chat',
  'new chat',
  'new session',
  'default',
]);

/** 规范化来源名（全小写简洁标识）。 */
function normalizeSourceName(raw) {
  const s = String(raw == null ? '' : raw).trim().toLowerCase();
  if (!s) return '';
  if (s === 'antigravity') return 'agy';
  if (s === 'ab' || s === 'qq') return 'aurabot';
  if (s === 'workbuddy') return 'wb';
  if (NATIVE_SOURCES.has(s)) return 'native';
  return s.replace(/[^a-z0-9_-]/g, '').slice(0, 24) || 'external';
}

/** 仅按 sessionId 前缀推断外部平台来源（未命中返回 null）。 */
export function inferExternalSourceFromId(sessionId) {
  const sid = String(sessionId == null ? '' : sessionId).trim();
  if (!sid) return null;
  for (const rule of EXTERNAL_PREFIX_RULES) {
    if (rule.re.test(sid)) return rule.source;
  }
  return null;
}

/**
 * 分类会话来源：
 * - 返回 `{ source: string, isNative: boolean }`
 * - 兼容只传 sessionId 字符串或完整 session meta 对象。
 */
export function classifySessionSource(metaOrId) {
  const meta = (metaOrId && typeof metaOrId === 'object') ? metaOrId : { id: String(metaOrId || '') };
  const sid = String(meta.id || meta.sessionId || '').trim();
  const explicitSource = normalizeSourceName(meta.source);
  const inferredExt = inferExternalSourceFromId(sid);

  if (meta.external === true) {
    return {
      source: (explicitSource && explicitSource !== 'native') ? explicitSource : (inferredExt || 'external'),
      isNative: false,
    };
  }
  if (explicitSource && explicitSource !== 'native') {
    return { source: explicitSource, isNative: false };
  }
  if (inferredExt) {
    return { source: inferredExt, isNative: false };
  }
  if (meta.isNative === false) {
    return { source: explicitSource || 'external', isNative: false };
  }
  return { source: 'native', isNative: true };
}

/**
 * 判断一个标题是否为无意义占位符（需要自动起标题覆盖）。
 */
export function isPlaceholderTitle(title, sessionId = '') {
  const t = String(title == null ? '' : title).trim();
  if (!t) return true;
  const low = t.toLowerCase();
  if (PLACEHOLDER_TITLES.has(low)) return true;

  const sid = String(sessionId == null ? '' : sessionId).trim();
  const sidLow = sid.toLowerCase();
  if (sidLow && (low === sidLow || (low.length >= 6 && sidLow.startsWith(low)))) {
    return true;
  }
  if (/^新会话\s*[\(（][^\)\）]{3,}[\)）]$/.test(t)) return true;
  if (/^(?:会话|对话|session|chat)\s+[\w.:-]{4,}$/i.test(t)) return true;
  if (/^[a-z]{1,6}[-_][0-9a-f]{6,}$/i.test(t)) return true;
  return false;
}

/** 字符视觉宽度（中文/全角记 1.0，ASCII 记 0.55）。 */
function visualWidthOfChar(ch) {
  const code = ch.codePointAt(0) || 0;
  if (code <= 0x007f) return 0.55;
  return 1.0;
}

/** 按视觉宽度优雅截断字符串（不切碎 surrogate pair，尽量在英文词边界收尾）。 */
function clipByVisualWidth(text, maxUnits = 18) {
  const chars = Array.from(String(text || ''));
  let units = 0;
  let cutIdx = chars.length;
  for (let i = 0; i < chars.length; i += 1) {
    const w = visualWidthOfChar(chars[i]);
    if (units + w > maxUnits) {
      cutIdx = i;
      break;
    }
    units += w;
  }
  if (cutIdx >= chars.length) return chars.join('').trim();
  let sliced = chars.slice(0, cutIdx).join('');
  // 若截在英文单词中间且前面有空格，退回上一个空格处
  if (/[a-zA-Z0-9]$/.test(sliced) && chars[cutIdx] && /[a-zA-Z0-9]/.test(chars[cutIdx])) {
    const sp = sliced.lastIndexOf(' ');
    if (sp >= Math.floor(sliced.length * 0.55)) {
      sliced = sliced.slice(0, sp);
    }
  }
  return sliced.replace(/[\s,，、:：;；\-_/|]+$/u, '').trim() + '…';
}

/** 清洗并校验任意候选标题（用于手动重命名或 LLM 输出）。 */
export function sanitizeTitleCandidate(rawTitle, sessionId = '', maxUnits = 24) {
  let s = String(rawTitle == null ? '' : rawTitle);
  // 剥离 <think>...</think> 或类似思考包裹
  s = s.replace(/<think[\s\S]*?<\/think>/gi, ' ');
  s = s.replace(/```[\s\S]*?```/g, ' ');
  s = s.replace(/\r?\n+/g, ' ').replace(/\s+/g, ' ').trim();
  // 剥离常见 LLM 客套前缀
  s = s.replace(/^(?:标题|会话标题|题目|主题|title)\s*[:：\-—]\s*/i, '').trim();
  // 剥离包裹引号/书名号
  s = s.replace(/^["'“”‘’「」『』《》【】\[\]\(（]+/, '').replace(/["'“”‘’「」『』《》【】\[\]\）\)]+$/, '').trim();
  // 去掉末尾句号/感叹号等
  s = s.replace(/[。．.!！;；,，:：]+$/, '').trim();
  if (!s) return null;
  if (isPlaceholderTitle(s, sessionId)) return null;
  const clipped = clipByVisualWidth(s, maxUnits);
  return clipped && !isPlaceholderTitle(clipped, sessionId) ? clipped : null;
}

/**
 * 启发式高质量标题提取：
 * - 清洗代码块、系统前缀、XML/HTML 标签、URL、长文件路径、Markdown 符号与客套开场白
 * - 提炼首句核心语义，控制在约 18 汉字宽（英文约 32-36 字符）
 * - 若无法提取有效语义，返回 null（绝不回退成 "会话 xxx" 或裸 ID）
 */
export function deriveHeuristicTitle(rawText, opts = {}) {
  const maxUnits = Number(opts.maxUnits) > 4 ? Number(opts.maxUnits) : 18;
  const sessionId = opts.sessionId || '';
  let src = String(rawText == null ? '' : rawText).replace(/\r\n/g, '\n').trim();
  if (!src) return null;

  // 提取代码块外正文；若整条消息都是代码块，则从代码首行提炼
  const withoutCodeBlocks = src.replace(/```[a-zA-Z0-9_+-]*\n?[\s\S]*?```/g, ' ').trim();
  if (withoutCodeBlocks) {
    src = withoutCodeBlocks;
  } else {
    const codeMatch = src.match(/```([a-zA-Z0-9_+-]*)\n?([\s\S]*?)```/);
    const lang = (codeMatch && codeMatch[1] ? codeMatch[1].trim() : '');
    const codeLines = String((codeMatch && codeMatch[2]) || '')
      .split('\n')
      .map((l) => l.trim())
      .filter((l) => l && !/^(\/\/|#|\/\*|\*|--)/.test(l));
    src = codeLines[0] ? (lang ? `${lang}: ${codeLines[0]}` : codeLines[0]) : (lang ? `${lang} 代码片段` : '');
  }

  // 清除系统注入与 XML/HTML 标签
  src = src
    .replace(/<SYSTEM_MESSAGE>[\s\S]*?<\/SYSTEM_MESSAGE>/gi, ' ')
    .replace(/<[^>]{1,60}>/g, ' ')
    .replace(/^\s*\[(?:system|系统|context|上下文|auto|自动|reminder|提醒)[^\]]*\]\s*/i, '');

  // Markdown 链接保留文字，移除裸 URL
  src = src
    .replace(/\[([^\]]+)\]\((https?:\/\/[^)\s]+)\)/g, '$1')
    .replace(/https?:\/\/[^\s)）\]>]+/gi, ' ');

  // 替换本机绝对路径为文件名（防止把长目录路径直接当标题）
  src = src
    .replace(/(?:[A-Za-z]:\\|\/(?:Users|home|var|etc|opt|tmp)\/)[^\s"'`<>|]+/g, (m) => {
      const base = m.split(/[\\/]/).filter(Boolean).pop() || '';
      return base.length <= 28 ? base : '';
    });

  // 选出第一个有实质内容的行
  const lines = src
    .split('\n')
    .map((line) => line
      .replace(/^\s*(?:#{1,6}\s+|>\s*|[-*+•]\s+|\d+[.)、]\s+)/, '')
      .replace(/`([^`]+)`/g, '$1')
      .replace(/\*\*([^*]+)\*\*/g, '$1')
      .replace(/__([^_]+)__/g, '$1')
      .replace(/\*([^*\n]+)\*/g, '$1')
      .replace(/\s+/g, ' ')
      .trim())
    .filter((line) => line.length >= 2);

  if (!lines.length) return null;
  let candidate = lines[0];

  // 取首句（中文句号/问号/感叹号/分号，或英文句末标点+空格）
  const sentenceParts = candidate.split(/(?:[。！？!?；;]|(?<=\S)\.\s+)/);
  for (const part of sentenceParts) {
    const cleanPart = part.trim();
    if (cleanPart.length >= 3) {
      candidate = cleanPart;
      break;
    }
  }

  // 轻度剥离客套寒暄（剥离后若剩余 >= 4 个字符则采用）
  const stripped = candidate
    .replace(/^(?:你好|您好|嗨|哈喽|hello|hi|hey|助手)[，,！!。\s]+/i, '')
    .replace(/^(?:请|麻烦|麻烦你|能否|可以|能不能)?(?:帮我|给我|帮忙|协助我|请帮我|请问一下|请问)\s*/i, '')
    .trim();
  if (stripped.length >= 4) {
    candidate = stripped;
  }

  // 清理残余引号与标点
  candidate = candidate
    .replace(/^["'“”‘’「」『』,，:：\-—\s]+/, '')
    .replace(/[。．.,，!！?？;；:：\-—\s]+$/, '')
    .trim();

  if (!candidate || isPlaceholderTitle(candidate, sessionId)) return null;
  return clipByVisualWidth(candidate, maxUnits);
}

/**
 * 轻量读取 frames.jsonl 头部（最多 maxScanBytes，默认 64KB），提取首条非空 user 消息文本。
 * 绝不整读几百 MB 的大文件。
 */
export function extractFirstUserMessage(framesFilePath, maxScanBytes = 65536) {
  let fd;
  try {
    fd = fs.openSync(framesFilePath, 'r');
    const buf = Buffer.allocUnsafe(maxScanBytes);
    const n = fs.readSync(fd, buf, 0, maxScanBytes, 0);
    if (n <= 0) return null;
    const text = buf.subarray(0, n).toString('utf8');
    const lines = text.split('\n');
    // 若刚好读满上限，最后一行可能被截断，忽略之
    const limit = n === maxScanBytes ? Math.max(0, lines.length - 1) : lines.length;
    for (let i = 0; i < limit; i += 1) {
      const line = lines[i].trim();
      if (!line) continue;
      try {
        const frame = JSON.parse(line);
        if (frame && frame.type === 'user' && typeof frame.text === 'string' && frame.text.trim()) {
          return frame.text.trim();
        }
      } catch { /* skip malformed line */ }
    }
    return null;
  } catch {
    return null;
  } finally {
    if (fd !== undefined) {
      try { fs.closeSync(fd); } catch {}
    }
  }
}

const inflightLlmTitleIds = new Set();

/**
 * 后台非阻塞异步 LLM 精炼标题（6-16 字）。
 * - 任何错误、未配置 LLM、或超时均静默降级，绝不打断主对话流程。
 * - 返回 Promise<string|null>，调用方可 fire-and-forget。
 */
export function scheduleLlmTitleRefinement({
  sessionId,
  userText,
  assistantText = '',
  llm,
  onTitle,
  timeoutMs = 8000,
} = {}) {
  const sid = String(sessionId || '').trim();
  const promptText = String(userText || '').trim();
  if (!sid || !promptText) return Promise.resolve(null);
  if (inflightLlmTitleIds.has(sid)) return Promise.resolve(null);

  const canCallLlm = Boolean(
    llm
    && typeof llm.chat === 'function'
    && (typeof llm.ready !== 'function' || llm.ready()),
  );
  if (!canCallLlm) return Promise.resolve(null);

  inflightLlmTitleIds.add(sid);

  const run = (async () => {
    let timer = null;
    try {
      const snippet = promptText.slice(0, 400);
      const replyHint = String(assistantText || '').trim().slice(0, 200);
      const userContent = replyHint
        ? `用户首条消息：\n${snippet}\n\n助手回复摘录：\n${replyHint}`
        : `用户首条消息：\n${snippet}`;

      const messages = [
        {
          role: 'system',
          content: '你是会话标题生成器。请将对话核心主题提炼成一个简洁精准的标题（中文 6-16 字，英文不超过 6 个词）。直接输出标题本身，不要引号、书名号、序号、前缀或解释。',
        },
        {
          role: 'user',
          content: userContent,
        },
      ];

      const timeoutPromise = new Promise((_, reject) => {
        timer = setTimeout(() => reject(new Error('LLM_TITLE_TIMEOUT')), Math.max(1500, Number(timeoutMs) || 8000));
        if (timer && typeof timer.unref === 'function') timer.unref();
      });

      const resp = await Promise.race([
        llm.chat(messages, [], null, {
          maxTokens: 40,
          temperature: 0.2,
          reasoningEffort: 'off',
        }),
        timeoutPromise,
      ]);

      const raw = typeof resp === 'string'
        ? resp
        : (resp && (resp.text || resp.content || (resp.message && resp.message.content))) || '';
      const clean = sanitizeTitleCandidate(raw, sid, 18);
      if (clean && typeof onTitle === 'function') {
        await onTitle(clean);
      }
      return clean || null;
    } catch {
      return null;
    } finally {
      if (timer) clearTimeout(timer);
      inflightLlmTitleIds.delete(sid);
    }
  })();

  return run;
}
