// src/db/echo-injection-guard.mjs —— ECHO v3.1 注入面与二手转录分类单一真相源
// ============================================================================
// 核心哲学（ECHO 第一性原理）：
//   1. 原话永不物理删除，一切污染治理均通过「分类面 + 可逆隔离」实现；
//   2. 严格区分三类文本，绝不一刀切：
//        - dialogue              ：真实对话原话（默认参与活跃召回）
//        - injection             ：系统注入块 / 记忆回灌块 / 群聊回复说明书（不属于任何人的经历，默认移出活跃召回）
//        - secondhand_transcript ：跨会话群聊/私聊合帧转录（二手的而非假的，默认不混入跨会话主召回，支持 includeTranscripts:true 显式打开）
//   3. isInjectedText() 与 injectedSqlWhere() 同源生成，杜绝两处口径漂移。

/**
 * 行首注入块前缀 —— 单一真相源（兼容 echo-windows.mjs 原有全部 6 条历史前缀 + v3.1 实测新增前缀）。
 */
export const INJECTED_PREFIXES = Object.freeze([
  // 既有历史前缀（与 echo-windows.mjs / organs/compaction.mjs / echo-content-class.mjs 完全兼容）
  '<system-reminder>',
  'Current runtime context.',
  'Current runtime context',
  'Instructions from:',
  'Image-gen workbench canvas:',
  '[MNEMON',
  'MNEMON RUNTIME MEMORY SNAPSHOT',
  '⛬ 压缩索引',
  'This is an automatically generated checkpoint',
  'background job ',
  '===== ECHO ',
  // v3.1 生产库实扫新增行首注入前缀
  '<system_reminder>',
  '<runtime_tail>',
  '<CONTEXT_SUMMARY>',
  '【系统提示',
  '=== 相关记忆',
  '以下记忆由系统自动注入',
  '你记得这些事，方括号里是什么时候的事',
  '（你记得这些事，方括号里是什么时候的事',
  '(你记得这些事，方括号里是什么时候的事',
  '[ECHO L0',
  '[ECHO L1',
  '[ECHO L2',
  // v3.2.0 Layer 0 收编补全的隐藏注入前缀（统一单一真相源）
  '【会话接续】',
  '[Plugin context',
  '<!-- memory-system:',
  'Time sampled',
  '<hindsight_knowledge>',
  '[EAC',
  '[既视感]',
  // v4.2.9 系统噪音净化补全
  'The following is a <SYSTEM_MESSAGE>',
  '<SYSTEM_MESSAGE>',
  '[TOOL_REF ',
  '> ⛬ 压缩索引',
  '> ⛬ 会话检查点',
  '> ⛬ 内嵌 Harness 检查点摘要',
]);

export const ECHO_CONTENT_CLASSES = Object.freeze(['dialogue', 'injection', 'other']);
export const ECHO_INJECTION_PREFIXES = INJECTED_PREFIXES;

const TOOL_OR_THINKING_LINE_RE = /^\s*\[(?:tool_calls|thinking)\][^\n]*$/gm;

/**
 * 统一内容面分类函数（收编自原 echo-content-class.mjs，单一真相源）。
 */
export function classifyEchoWordContent({ text, role, truncated } = {}) {
  const body = typeof text === 'string' ? text : '';
  const trimmed = body.trimStart();
  const lowerHead = trimmed.slice(0, 64).toLowerCase();
  if (INJECTED_PREFIXES.some((prefix) => trimmed.startsWith(prefix) || lowerHead.startsWith(prefix.toLowerCase()))) {
    return 'injection';
  }
  if (INJECTED_BODY_SUBSTRINGS.some((sub) => body.includes(sub))) {
    return 'injection';
  }
  if (truncated === true || truncated === 1) return 'other';
  if (role === 'assistant') {
    TOOL_OR_THINKING_LINE_RE.lastIndex = 0;
    if (TOOL_OR_THINKING_LINE_RE.test(body)) {
      const remaining = body.replace(TOOL_OR_THINKING_LINE_RE, '').trim();
      if (remaining.length < 10) return 'other';
    }
    return 'dialogue';
  }
  return role === 'user' ? 'dialogue' : 'other';
}

/**
 * 文中强注入指纹（无论出现在行首或正文中部，均明确属于系统注入面而非人类经历）。
 * 注意：故意不包含裸 "<system_reminder>"，对其做「整块 vs 附注」精细区分，避免误杀末尾带少量附注的真实人话。
 */
export const INJECTED_BODY_SUBSTRINGS = Object.freeze([
  '你记得这些事，方括号里是什么时候的事',
  '把这一段当成整体来回',
  '大多数时候直接说就行。只有想专门接其中某一条',
  '<reply:编号>',
  '<at:QQ号>',
  '<runtime_tail>',
  '以下记忆由系统自动注入',
  '=== 相关记忆',
  '<CONTEXT_SUMMARY>',
  '<!-- memory-system:',
  '<hindsight_knowledge>',
  'The following is a <SYSTEM_MESSAGE>',
  '[tool trace truncated:',
]);

const escapeRe = (s) => String(s).replace(/[.*+?^$()|[\]\\]/g, (m) => String.fromCharCode(92) + m);
const INJECTED_PREFIX_RE = new RegExp('^(' + INJECTED_PREFIXES.map(escapeRe).join('|') + ')');

// 带方括号的 ECHO 系统注入头（不会误杀聊天中用中文书名号「ECHO L1 ...」讨论该机制的真实原话）
const ECHO_INJECTION_BLOCK_RE = /\[ECHO\s+L[012](?:\s+(?:神经召回|脊髓反射|弱相关门牌线索|认知盲区自检)|[\s·：:\]])/;
const SYSTEM_HINT_LINE_RE = /^\s*【系统提示/m;

// <system_reminder> / <system-reminder> / <runtime_tail> / <hindsight_knowledge> / <!-- memory-system: --> 块剥离正则
const SYSTEM_REMINDER_BLOCK_RE = /<system[_-]reminder>[\s\S]*?(?:<\/system[_-]reminder>|$)/gi;
const RUNTIME_TAIL_BLOCK_RE = /<runtime_tail>[\s\S]*?(?:<\/runtime_tail>|$)/gi;
const HINDSIGHT_BLOCK_RE = /<hindsight_knowledge>[\s\S]*?(?:<\/hindsight_knowledge>|$)/gi;
const MEMORY_SYSTEM_COMMENT_RE = /<!--\s*memory-system:[\s\S]*?(?:-->|$)/gi;
const WRAPPER_LINE_RE = /^\s*(?:【会话接续】[^\n]*|\[Plugin context[^\n]*|\[EAC[^\n]*|\[既视感\][^\n]*|Time sampled[^\n]*)$/gm;

// 二手跨会话群聊 / 私聊合帧转录特征
const SECONDHAND_GROUP_HEADER_RE = /(?:^|\n)\s*(?:\[[^\]\n]{1,40}\]\s*)?【(?:群聊|私聊)[^】\n]{1,80}】(?:刚才新说的|之前在聊|新消息)/;
const SECONDHAND_TAIL_TAG_RE = /(?:^|\n)[^\n]{0,100}】(?:刚才新说的|之前在聊)/;

// 剥壳用正则（与原 echo-kernel.mjs 兼容并增强）
const GROUP_WRAPPER_INSTRUCTION_RE = /(?:把这一段当成整体来回[:：]?|大多数时候直接说就行。只有想专门接其中某一条|才在那句话开头写\s*<reply:编号>|要\s*@\s*某个人（对方会收到提醒），写\s*<at:QQ号>|<runtime_tail>)/;
const GROUP_WRAPPER_HEADER_LINE_RE = /^\s*(?:\[[^\]\n]{1,40}\]\s*)?【(?:群聊|私聊)[^】\n]{1,80}】(?:刚才新说的|之前在聊|新消息)[^\n]*$/gm;

function stripSystemReminderBlocks(text) {
  return String(text || '')
    .replace(SYSTEM_REMINDER_BLOCK_RE, ' ')
    .replace(/<\/system[_-]reminder>/gi, ' ')
    .replace(/[\s\u3000.,!?;:，。！？；：、\-—_()（）[\]【】<>]/g, '')
    .trim();
}

/**
 * 判断文本是否属于二手跨会话群聊/私聊合帧转录。
 */
export function isSecondhandTranscript(text) {
  const raw = String(text || '');
  if (!raw.trim()) return false;
  return SECONDHAND_GROUP_HEADER_RE.test(raw) || SECONDHAND_TAIL_TAG_RE.test(raw);
}

/**
 * 内部注入面详细分类：命中返回匹配到的模式名，未命中返回 null。
 */
function matchInjectionPattern(text) {
  const raw = String(text || '');
  const trimmed = raw.trimStart();
  if (!trimmed) return null;

  // 1. 行首强注入前缀
  const pfxMatch = INJECTED_PREFIX_RE.exec(trimmed);
  if (pfxMatch) {
    return 'prefix:' + pfxMatch[1];
  }

  // 2. 文中强注入指纹（记忆回灌 / 群聊回复说明书 / runtime_tail / CONTEXT_SUMMARY）
  for (const sub of INJECTED_BODY_SUBSTRINGS) {
    if (raw.includes(sub)) {
      return 'body:' + sub;
    }
  }

  // 3. [ECHO L0/L1/L2 ...] 注入块与独立行【系统提示
  if (ECHO_INJECTION_BLOCK_RE.test(raw)) {
    return 'body:[ECHO L0/L1/L2]';
  }
  if (SYSTEM_HINT_LINE_RE.test(raw)) {
    return 'line:【系统提示';
  }

  // 4. <system_reminder> / <system-reminder> 审慎判定：
  //    行首已在第 1 步拦截；若出现在文中，仅当剥离 reminder 块后剩余有效字符 < 12 才归为 injection，
  //    避免误杀正常含少量尾部附注的用户原话。
  if (/<system[_-]reminder>/i.test(raw)) {
    const remaining = stripSystemReminderBlocks(raw);
    if (remaining.length < 12) {
      return 'block:<system_reminder>';
    }
  }

  return null;
}

/**
 * 对单条 ECHO 文本进行三面分类：
 *   - injection             ：系统注入块（不属于任何人的经历）
 *   - secondhand_transcript ：二手跨会话群聊/私聊转录（二手的，不是假的）
 *   - dialogue              ：真实对话原话
 *
 * @param {string} text
 * @returns {{ kind: 'dialogue' | 'injection' | 'secondhand_transcript', pattern: string | null }}
 */
export function classifyEchoText(text) {
  const raw = String(text || '');
  if (!raw.trim()) {
    return { kind: 'dialogue', pattern: null };
  }

  const injPattern = matchInjectionPattern(raw);
  if (injPattern) {
    return { kind: 'injection', pattern: injPattern };
  }

  if (SECONDHAND_GROUP_HEADER_RE.test(raw)) {
    return { kind: 'secondhand_transcript', pattern: 'transcript:group_or_private_frame' };
  }
  if (SECONDHAND_TAIL_TAG_RE.test(raw)) {
    return { kind: 'secondhand_transcript', pattern: 'transcript:recent_or_prev_chat' };
  }

  return { kind: 'dialogue', pattern: null };
}

/**
 * 统一注入判定函数（兼容 echo-windows.mjs 原有全部导出与下游调用）。
 */
export function isInjectedText(text) {
  return matchInjectionPattern(text) !== null;
}

const META_INSTRUCTION_BRACKET_RE = /(?:RP|测试|扮演|简洁|生动|字以内|不要调用|文件|shell|工具|系统提示|指令|规则|模式|新会话|第\s*\d+\s*轮|日常闲聊|第二天|又过了|过了一天|过了\d+天)/i;

/**
 * 剥离行首连续出现的元指令/测试/人设 `【...】` 包装头（仅用于 forQuery 查询提纯）。
 * 严禁误剥真实实体（如 `【旧盐仓】在哪里`、`【AgentSoul】怎么部署`）或剥离后剩余过短的文本。
 */
function stripLeadingMetaBracketsForQuery(text) {
  let s = String(text || '').trim();
  while (s.startsWith('【')) {
    const closeIdx = s.indexOf('】');
    if (closeIdx < 3 || closeIdx > 161) break;
    const inner = s.slice(1, closeIdx);
    if (inner.includes('\n') || inner.includes('\r')) break;
    if (!META_INSTRUCTION_BRACKET_RE.test(inner)) break;
    const rest = s.slice(closeIdx + 1).replace(/^[\s:：,，;；·\-—]+/, '').trim();
    if (rest.length < 2) break;
    s = rest;
  }
  return s;
}

/**
 * 剥离 AuraBot 群聊合帧包装头、尾部系统说明书与内嵌系统附注，还原纯粹人类语义。
 * 原话落盘永不删，本函数仅用于查询提纯、重合度判定与洁净展示。
 */
export function stripPromptWrappers(text, { forQuery = false } = {}) {
  let s = String(text || '').trim();
  if (!s) return '';

  // 1. 截断尾部系统说明书（从首个指令句起往后均为合帧包装模板）
  const cutMatch = s.match(GROUP_WRAPPER_INSTRUCTION_RE);
  if (cutMatch && Number.isInteger(cutMatch.index)) {
    s = s.slice(0, cutMatch.index).trim();
  }

  // 2. 剥离内嵌 <runtime_tail> / <system_reminder> / <hindsight_knowledge> / <!-- memory-system: --> 块与包装行
  s = s
    .replace(RUNTIME_TAIL_BLOCK_RE, '')
    .replace(SYSTEM_REMINDER_BLOCK_RE, '')
    .replace(HINDSIGHT_BLOCK_RE, '')
    .replace(MEMORY_SYSTEM_COMMENT_RE, '')
    .replace(WRAPPER_LINE_RE, '')
    .trim();

  // 3. 剥离群聊/私聊合帧标头行（支持带 "[昵称] " 前缀）
  s = s.replace(GROUP_WRAPPER_HEADER_LINE_RE, '').trim();

  // 4. 查询语义提纯：去掉行首元指令包装头与 "[1] 昵称(123456)@了你：" 之类转写前缀，避免模板共振
  if (forQuery && s) {
    const cleanedLines = s
      .split(/\r?\n/)
      .map((ln) => ln
        .replace(/^\s*(?:\[\d+\]\s*)?[^:\n：]{1,40}\(\d{5,13}\)(?:@了你)?\s*[:：]\s*/, '')
        .replace(/^\s*@[^\s，,：:]{1,24}\s+/, '')
        .trim())
      .filter(Boolean);
    if (cleanedLines.length > 0) {
      s = cleanedLines.join('\n');
    }
    s = stripLeadingMetaBracketsForQuery(s);
  }
  return s.trim();
}

function sqlEscapeLikeLiteral(str) {
  return String(str).replace(/'/g, "''");
}

/**
 * 与 isInjectedText() 同源生成的 SQL 谓词（供 echo-windows.mjs 与 hygiene SQL 扫描使用）。
 * 对结果取 NOT 即「非注入行」。
 *
 * 注意：保留所有行首前缀与强注入指纹；故意不把文中裸 "<system_reminder>" 放入 %LIKE%，
 * 以防 SQL 误跳过末尾带少量 <system_reminder> 附注的真实人话。
 */
export function injectedSqlWhere(col = 'text') {
  const c = String(col);
  const trimmed = `LTRIM(${c}, char(9)||char(10)||char(13)||char(32))`;
  const clauses = [];
  for (const pfx of INJECTED_PREFIXES) {
    clauses.push(`${trimmed} LIKE '${sqlEscapeLikeLiteral(pfx)}%'`);
  }
  for (const sub of INJECTED_BODY_SUBSTRINGS) {
    clauses.push(`${c} LIKE '%${sqlEscapeLikeLiteral(sub)}%'`);
  }
  return clauses.join(' OR ');
}

/**
 * 供 echo-hygiene.mjs 使用的二手群聊/私聊合帧转录 SQL 快速预筛谓词。
 */
export function secondhandTranscriptSqlWhere(col = 'text') {
  const c = String(col);
  return `${c} LIKE '%】刚才新说的%' OR ${c} LIKE '%】之前在聊%'`;
}

export default {
  INJECTED_PREFIXES,
  ECHO_INJECTION_PREFIXES,
  ECHO_CONTENT_CLASSES,
  INJECTED_BODY_SUBSTRINGS,
  classifyEchoText,
  classifyEchoWordContent,
  isInjectedText,
  isSecondhandTranscript,
  stripPromptWrappers,
  injectedSqlWhere,
  secondhandTranscriptSqlWhere,
};
