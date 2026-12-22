// src/companion/reply-parser.mjs —— 陪伴桌宠流式动作标签解析、思维泄漏剥离、去 Markdown 与短气泡切分
//
// 零第三方依赖，复刻并扩展 aurabot/src/chat/reply.js 的线上实测清洗逻辑，供桌宠与后端共用。

export const COMPANION_ACTIONS = Object.freeze([
  'idle',
  'happy',
  'think',
  'focus',
  'butterfly',
  'alert',
  'sleepy',
  'shy',
]);

const ACTION_ALIAS_MAP = Object.freeze({
  idle: { action: 'idle', shy: false },
  normal: { action: 'idle', shy: false },
  calm: { action: 'idle', shy: false },
  待机: { action: 'idle', shy: false },
  happy: { action: 'happy', shy: false },
  smile: { action: 'happy', shy: false },
  joy: { action: 'happy', shy: false },
  excited: { action: 'happy', shy: false },
  cheer: { action: 'happy', shy: false },
  开心: { action: 'happy', shy: false },
  高兴: { action: 'happy', shy: false },
  shy: { action: 'happy', shy: true },
  blush: { action: 'happy', shy: true },
  embarrassed: { action: 'happy', shy: true },
  害羞: { action: 'happy', shy: true },
  脸红: { action: 'happy', shy: true },
  think: { action: 'think', shy: false },
  thinking: { action: 'think', shy: false },
  curious: { action: 'think', shy: false },
  confused: { action: 'think', shy: false },
  思考: { action: 'think', shy: false },
  疑惑: { action: 'think', shy: false },
  focus: { action: 'focus', shy: false },
  listen: { action: 'focus', shy: false },
  listening: { action: 'focus', shy: false },
  serious: { action: 'focus', shy: false },
  专注: { action: 'focus', shy: false },
  倾听: { action: 'focus', shy: false },
  butterfly: { action: 'butterfly', shy: false },
  whale: { action: 'butterfly', shy: false },
  magic: { action: 'butterfly', shy: false },
  sparkle: { action: 'butterfly', shy: false },
  蝶讯: { action: 'butterfly', shy: false },
  鲸跃: { action: 'butterfly', shy: false },
  alert: { action: 'alert', shy: false },
  warn: { action: 'alert', shy: false },
  surprise: { action: 'alert', shy: false },
  surprised: { action: 'alert', shy: false },
  shock: { action: 'alert', shy: false },
  angry: { action: 'alert', shy: false },
  警觉: { action: 'alert', shy: false },
  惊讶: { action: 'alert', shy: false },
  sleepy: { action: 'sleepy', shy: false },
  tired: { action: 'sleepy', shy: false },
  sleep: { action: 'sleepy', shy: false },
  goodnight: { action: 'sleepy', shy: false },
  小憩: { action: 'sleepy', shy: false },
  困: { action: 'sleepy', shy: false },
});

const THINKING_TAGS = 'thinking|思考|reasoning|analysis|summary';
const MACHINE_SUMMARY_TAGS = 'compacted-summary|checkpoint';
const MACHINE_SUMMARY_PREFIX_RE = /^(?:<!--\s*compacted-summary\b[\s\S]*?-->\s*|\[compacted-summary\]|【compacted-summary】|【会话压缩摘要】|\[checkpoint\]|===\s*COMPACTED SUMMARY\s*===|This session is being continued from a previous conversation\b|Conversation compacted\b|Context checkpoint\s*:)/i;

// 支持 [act:happy] / 【act:happy】 / <act:happy>
const LEADING_ACTION_TAG_RE = /^\s*(?:\[|【|<)\s*(?:act|action|mood|emote)\s*[:：=]\s*([a-zA-Z_\u4e00-\u9fa5]{1,16})\s*(?:\]|】|>)\s*/i;
const INLINE_ACTION_TAG_RE = /(?:\[|【|<)\s*(?:act|action|mood|emote)\s*[:：=]\s*([a-zA-Z_\u4e00-\u9fa5]{1,16})\s*(?:\]|】|>)/gi;

/** 将任意动作名归一化为 Live2DAction 键名与害羞标志；不认识返回 null。 */
export function normalizeCompanionAction(raw) {
  const key = String(raw == null ? '' : raw).trim().toLowerCase();
  if (!key) return null;
  const hit = ACTION_ALIAS_MAP[key];
  return hit ? { action: hit.action, shy: Boolean(hit.shy) } : null;
}

/** 剥离模型偶尔泄漏到正文中的思维/分析标签及机器压缩摘要。 */
export function stripThinking(text) {
  let s = String(text == null ? '' : text);
  if (!s) return '';

  const codeBlocks = [];
  s = s.replace(/```[\s\S]*?```/g, (m) => {
    const idx = codeBlocks.length;
    codeBlocks.push(m);
    return `\uE000CODEBLOCK_${idx}\uE001`;
  });

  const pairedRe = new RegExp(
    `<(?:${THINKING_TAGS}|${MACHINE_SUMMARY_TAGS})(?:\\s[^>]*)?>[\\s\\S]*?<\\/(?:${THINKING_TAGS}|${MACHINE_SUMMARY_TAGS})\\s*>`,
    'gi'
  );
  const exactPairedRe = new RegExp(
    `<(${THINKING_TAGS}|${MACHINE_SUMMARY_TAGS})(?:\\s[^>]*)?>[\\s\\S]*?<\\/\\1\\s*>`,
    'gi'
  );
  let prev;
  do {
    prev = s;
    s = s.replace(exactPairedRe, '');
  } while (s !== prev);

  const closeOnlyRe = new RegExp(`^[\\s\\S]*?<\\/(?:${THINKING_TAGS}|${MACHINE_SUMMARY_TAGS})\\s*>`, 'i');
  while (closeOnlyRe.test(s)) {
    s = s.replace(closeOnlyRe, '');
  }

  const openOnlyRe = new RegExp(`<(?:${THINKING_TAGS}|${MACHINE_SUMMARY_TAGS})(?:\\s[^>]*)?>[\\s\\S]*$`, 'i');
  s = s.replace(openOnlyRe, '');

  if (pairedRe.test(s)) s = s.replace(pairedRe, '');

  const trimmed = s.trim();
  if (MACHINE_SUMMARY_PREFIX_RE.test(trimmed)) {
    s = '';
  }

  s = s.replace(/\uE000CODEBLOCK_(\d+)\uE001/g, (_, i) => codeBlocks[Number(i)] ?? '');
  return s.trim();
}

/** 去掉不适合桌宠气泡显示的 Markdown 痕迹，保留自然口语文本。 */
export function stripMarkdown(text) {
  return String(text == null ? '' : text)
    .replace(/```[a-zA-Z0-9_-]*\n?([\s\S]*?)```/g, '$1')
    .replace(/`([^`\n]+)`/g, '$1')
    .replace(/\*\*([^*\n]+)\*\*/g, '$1')
    .replace(/__([^_\n]+)__/g, '$1')
    .replace(/(^|[^*])\*([^*\n]+)\*(?!\*)/g, '$1$2')
    .replace(/^#{1,6}\s+/gm, '')
    .replace(/^\s*[-*+]\s+/gm, '')
    .replace(/^\s*>\s?/gm, '')
    .replace(/\[([^\]\n]+)\]\((https?:\/\/[^)\s]+)\)/g, '$1')
    .replace(/[ \t]+$/gm, '')
    .replace(/\n{3,}/g, '\n\n')
    .trim();
}

/** 提取正文开头的 [act:xxx] 动作标签，并清理正文内偶发残留标签。 */
export function extractLeadingActionTag(text) {
  const s = String(text == null ? '' : text);
  const m = LEADING_ACTION_TAG_RE.exec(s);
  if (m) {
    const norm = normalizeCompanionAction(m[1]);
    const rest = s.slice(m[0].length).replace(INLINE_ACTION_TAG_RE, '').trim();
    if (norm) {
      return {
        found: true,
        action: norm.action,
        shy: norm.shy,
        rawTag: m[0].trim(),
        rest,
      };
    }
    return {
      found: false,
      action: null,
      shy: false,
      rawTag: m[0].trim(),
      rest,
    };
  }
  return {
    found: false,
    action: null,
    shy: false,
    rawTag: '',
    rest: s.replace(INLINE_ACTION_TAG_RE, '').trim(),
  };
}

/** 当模型漏吐动作标签时，按轻量口语关键词与标点做本地零延迟兜底推断。 */
export function inferFallbackAction(text) {
  const t = String(text == null ? '' : text).trim();
  if (!t) return { action: 'idle', shy: false };
  if (/害羞|脸红|讨厌啦|谁要你夸|别盯着我看|哼\s*[,，~～!]?|怪不好意思/.test(t)) {
    return { action: 'happy', shy: true };
  }
  if (/晚安|好困|困了|睡觉|打哈欠|歇会儿|早点睡|午安|小憩/.test(t)) {
    return { action: 'sleepy', shy: false };
  }
  if (/警告|注意|小心|出错|报错|异常|糟糕|危险|赶紧/.test(t)) {
    return { action: 'alert', shy: false };
  }
  if (/想起来了|记得|记忆|线索|灵光一闪/.test(t)) {
    return { action: 'butterfly', shy: false };
  }
  if (/[？?]$|吗[？?]?$|怎么|为什么|让我想|嗯…|唔…/.test(t)) {
    return { action: 'think', shy: false };
  }
  if (/好耶|哈哈|嘻嘻|太好了|开心|棒|厉害|爱你|喜欢|贴贴|抱抱|加油|[!！~～]$/.test(t)) {
    return { action: 'happy', shy: false };
  }
  return { action: 'idle', shy: false };
}

/**
 * 流式首字动作标签拦截器：
 * - 仅在前 28 字符内检查开头 `[act:xxx]` / `<act:xxx>`；
 * - 若首个非空字符不是开括号，立即 0 延迟直通放行；
 * - 命中合法标签立即回调 `onAction` 并吃掉标签，不进入正文流。
 */
export function createStreamingActionTagFilter(onAction) {
  const MAX_PROBE_CHARS = 28;
  let decided = false;
  let buf = '';
  let emittedAction = null;

  function emitAction(info) {
    emittedAction = info;
    if (typeof onAction === 'function') {
      try { onAction(info); } catch { /* 回调异常不影响正文流 */ }
    }
  }

  return {
    push(delta) {
      const s = String(delta == null ? '' : delta);
      if (!s) return '';
      if (decided) return s;

      buf += s;
      const trimmedLeft = buf.replace(/^\s+/, '');
      if (!trimmedLeft) {
        if (buf.length >= MAX_PROBE_CHARS) {
          decided = true;
          const out = buf;
          buf = '';
          return out;
        }
        return '';
      }

      const first = trimmedLeft[0];
      if (first !== '[' && first !== '【' && first !== '<') {
        decided = true;
        const out = buf;
        buf = '';
        return out;
      }

      const m = LEADING_ACTION_TAG_RE.exec(buf);
      if (m) {
        decided = true;
        const norm = normalizeCompanionAction(m[1]);
        const rest = buf.slice(m[0].length);
        buf = '';
        if (norm) {
          emitAction({
            action: norm.action,
            shy: norm.shy,
            source: 'tag',
            rawTag: m[0].trim(),
          });
        }
        return rest;
      }

      // 已经出现闭合括号但不符合格式，或超过探测上限：原样放行避免卡字
      if (/[\]】>]/.test(trimmedLeft) || buf.length >= MAX_PROBE_CHARS) {
        decided = true;
        const out = buf;
        buf = '';
        return out;
      }
      return '';
    },

    flush() {
      if (decided) return '';
      decided = true;
      const out = buf;
      buf = '';
      if (!out) return '';
      const parsed = extractLeadingActionTag(out);
      if (parsed.found) {
        emitAction({
          action: parsed.action,
          shy: parsed.shy,
          source: 'tag',
          rawTag: parsed.rawTag,
        });
        return parsed.rest;
      }
      return out;
    },

    getAction() {
      return emittedAction;
    },
  };
}

/**
 * 将一轮完整陪伴回复清洗并拆分为适合桌宠气泡显示的短条列表。
 */
export function parseCompanionReply(rawText, { maxBubbles = 3, maxBubbleChars = 120 } = {}) {
  const noThink = stripThinking(rawText);
  const tagInfo = extractLeadingActionTag(noThink);
  const cleanFull = stripMarkdown(tagInfo.rest);
  const actionInfo = tagInfo.found
    ? { action: tagInfo.action, shy: tagInfo.shy, source: 'tag' }
    : { ...inferFallbackAction(cleanFull), source: 'fallback' };

  if (!cleanFull) {
    return {
      ...actionInfo,
      bubbles: [],
      cleanText: '',
      fullText: '',
      truncated: false,
    };
  }

  let parts = cleanFull
    .split('|||')
    .map((x) => x.trim())
    .filter(Boolean);

  if (parts.length === 1 && parts[0].includes('\n') && parts[0].length <= 200) {
    const lines = parts[0].split(/\n+/).map((x) => x.trim()).filter(Boolean);
    if (lines.length > 1) parts = lines;
  }

  const limit = Math.max(1, Math.min(5, Number(maxBubbles) || 3));
  let truncated = false;
  if (parts.length > limit) {
    parts = parts.slice(0, limit);
    truncated = true;
  }

  const bubbles = [];
  let charBudget = Math.max(40, Number(maxBubbleChars) || 120);
  for (const part of parts) {
    if (charBudget <= 0) {
      truncated = true;
      break;
    }
    const chars = [...part];
    if (chars.length > charBudget) {
      bubbles.push(chars.slice(0, charBudget).join('').trim() + '…');
      charBudget = 0;
      truncated = true;
    } else {
      bubbles.push(part);
      charBudget -= chars.length;
    }
  }

  return {
    ...actionInfo,
    bubbles,
    cleanText: cleanFull,
    fullText: cleanFull,
    truncated,
  };
}
