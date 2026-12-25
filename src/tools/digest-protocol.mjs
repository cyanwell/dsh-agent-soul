// AgentSoul 统一工具摘要与上下文折叠协议（Design v1.5 §§4-8）
//
// 职责边界（严守 Rust-First 原则）：
//   - 纯确定性注册期契约校验（validateDigestSpec，零 LLM 成本）；
//   - 11 类预设确定性摘要模板 + auto / custom 提取器；
//   - 出参与入参同构的动态指针长度阈值判定（无魔法字符阈值）；
//   - 字段级原地入参折叠 + 防模型模仿误写单调哨兵守卫；
//   - Domain 5 Rust Kernel 极薄代理 + 纯 Node 单测极简内存 Mock 桩。

import { getActiveKernel } from '../native/kernel-client.mjs';
import { makeToolPtr, parseToolPtr, tryParseToolPtr, isToolPtr } from '../db/ptr.mjs';
import { computeExecKey } from '../harness/tool-executor.mjs';

export const DIGEST_KINDS = Object.freeze([
  'file-read',
  'file-edit',
  'search',
  'command',
  'web',
  'json',
  'text',
  'ptc-script',
  'batch-result',
  'swarm-dispatch',
  'custom',
  'auto',
]);

export const FOLD_POLICIES = Object.freeze([
  'turn-end',
  'lifecycle',
  'immediate',
  'never',
]);

export const LIFECYCLE_SCOPES = Object.freeze(['args', 'result', 'both']);

export const TOOL_DIGEST_CONTRACT_ERROR = 'TOOL_DIGEST_CONTRACT_ERROR';

export const FOLDED_ARG_SENTINEL_RE = /^\s*\[FOLDED_ARG(?:_ARRAY|_OBJECT)?:/;

export const DEFAULT_SINGLE_FOLD_MARGIN = 32;

// ── Dynamic Adaptive Folding v4.0 三档工具分级（Tier 0 / Tier 1 / Tier 2）──
export const TOOL_FOLD_TIERS = Object.freeze({
  TIER_0: 0, // 永不折叠 / 强豁免
  TIER_1: 1, // 工作集延迟折叠（绿灯不折，黄/红分批折，同文件 supersede）
  TIER_2: 2, // 一次性大噪声优先折叠（抬高最小门槛）
});

export const DEFAULT_MIN_FOLD_CHARS_BY_TIER = Object.freeze({
  0: Infinity,
  1: 3200,
  2: 1800,
});

export const TIER_0_TOOLS = new Set([
  'tool_log_read',
  'soul_echo_open',
  'soul_frame',
  'soul_query',
  'todo_write',
  'todo_read',
  'edit_file',
  'patch_file',
  'apply_patch',
  'multi_edit',
  'write_file',
  'harness_list_subtasks',
  'ask_user',
]);

export const TIER_1_TOOLS = new Set([
  'read_file',
  'read_file_range',
  'grep_files',
  'grep',
  'glob_files',
  'glob',
  'list_dir',
  'find_files',
  'soul_echo_search',
  'soul_echo_semantic_search',
  'soul_echo_window_search',
  'soul_echo_graph',
  'soul_recall',
  'soul_grep',
  'soul_file',
]);

/**
 * 判定工具的折叠保护分级（0 = 永不折, 1 = 工作集延迟折, 2 = 一次性大噪声优先折）。
 */
export function resolveToolFoldTier(toolName, opts = {}) {
  if (opts && (opts.ok === false || opts.isFailed === true || opts.isPinned === true || opts.isAutoHot === true || opts.foldPolicy === 'never')) {
    return TOOL_FOLD_TIERS.TIER_0;
  }
  const name = String(toolName || '').trim();
  if (!name) return TOOL_FOLD_TIERS.TIER_2;
  if (TIER_0_TOOLS.has(name) || name.startsWith('todo_')) {
    return TOOL_FOLD_TIERS.TIER_0;
  }
  if (TIER_1_TOOLS.has(name)) {
    return TOOL_FOLD_TIERS.TIER_1;
  }
  return TOOL_FOLD_TIERS.TIER_2;
}

const FILE_SYMBOL_HEADER_RE = /^\s*(?:export\s+(?:default\s+)?)?(?:async\s+)?(?:function|class|def|fn|const|let)\s+([A-Za-z_$][\w$]*)/gm;

/**
 * 轻量代码符号提取：从 read_file / read_file_range 文本提取前 maxSymbols 个头部符号名。
 */
export function extractFileReadSymbols(text, maxSymbols = 6) {
  const s = String(text || '');
  if (!s) return [];
  const cap = Math.max(1, Math.min(12, Math.floor(Number(maxSymbols) || 6)));
  const seen = new Set();
  const out = [];
  FILE_SYMBOL_HEADER_RE.lastIndex = 0;
  let m;
  while ((m = FILE_SYMBOL_HEADER_RE.exec(s)) !== null) {
    const sym = m[1];
    if (!sym || seen.has(sym)) continue;
    seen.add(sym);
    out.push(sym);
    if (out.length >= cap) break;
  }
  return out;
}

const DIGEST_KIND_SET = new Set(DIGEST_KINDS);
const FOLD_POLICY_SET = new Set(FOLD_POLICIES);
const LIFECYCLE_SCOPE_SET = new Set(LIFECYCLE_SCOPES);

const DEFAULT_SENTINEL_WHITELIST = Object.freeze(['tool_log_read']);

function contractError(toolName, detail) {
  const err = new Error(
    `[${TOOL_DIGEST_CONTRACT_ERROR}] 工具 "${toolName || '<unknown>'}" 的 digest 声明不合法: ${detail}`
  );
  err.code = TOOL_DIGEST_CONTRACT_ERROR;
  err.toolName = String(toolName || '');
  return err;
}

/**
 * 注册期一步到位强校验（Design §4.1）。
 * 缺省或违规直接抛出 TOOL_DIGEST_CONTRACT_ERROR。
 */
export function validateDigestSpec(toolName, digest) {
  const name = String(toolName || '').trim();
  if (!digest || typeof digest !== 'object' || Array.isArray(digest)) {
    throw contractError(name, '缺少必填的 digest 对象声明');
  }
  const kind = String(digest.kind || '').trim();
  if (!DIGEST_KIND_SET.has(kind)) {
    throw contractError(name, `无效 kind="${kind}"，允许值: ${DIGEST_KINDS.join(', ')}`);
  }
  if (!Array.isArray(digest.targetArgs)) {
    throw contractError(name, 'targetArgs 必须为字符串数组（可为空数组 []）');
  }
  const targetArgs = [];
  for (const k of digest.targetArgs) {
    if (typeof k !== 'string' || !k.trim()) {
      throw contractError(name, 'targetArgs 每一项必须为非空字符串');
    }
    targetArgs.push(k.trim());
  }

  const foldPolicy = digest.foldPolicy == null ? 'turn-end' : String(digest.foldPolicy).trim();
  if (!FOLD_POLICY_SET.has(foldPolicy)) {
    throw contractError(name, `无效 foldPolicy="${foldPolicy}"，允许值: ${FOLD_POLICIES.join(', ')}`);
  }

  if (kind === 'custom' && typeof digest.extract !== 'function') {
    throw contractError(name, 'kind="custom" 时必须提供 extract(args, rawResult, meta) 函数');
  }
  if (digest.extract !== undefined && typeof digest.extract !== 'function') {
    throw contractError(name, 'extract 必须是函数');
  }
  if (digest.summarizeArg !== undefined && typeof digest.summarizeArg !== 'function') {
    throw contractError(name, 'summarizeArg 必须是函数');
  }
  if (
    digest.supersedeKey !== undefined &&
    digest.supersedeKey !== null &&
    typeof digest.supersedeKey !== 'function' &&
    typeof digest.supersedeKey !== 'string'
  ) {
    throw contractError(name, 'supersedeKey 必须是字符串或函数');
  }

  let lifecycle = null;
  if (foldPolicy === 'lifecycle' || digest.lifecycle != null) {
    const lc = digest.lifecycle;
    if (!lc || typeof lc !== 'object' || Array.isArray(lc)) {
      throw contractError(name, 'foldPolicy="lifecycle" 时必须提供 lifecycle 对象');
    }
    if (typeof lc.key !== 'function' && (typeof lc.key !== 'string' || !lc.key.trim())) {
      throw contractError(name, 'lifecycle.key 必须是非空字符串或函数');
    }
    const scope = lc.scope == null ? 'args' : String(lc.scope).trim();
    if (!LIFECYCLE_SCOPE_SET.has(scope)) {
      throw contractError(name, `无效 lifecycle.scope="${scope}"，允许值: ${LIFECYCLE_SCOPES.join(', ')}`);
    }
    let lockedArgKeys = [];
    if (lc.lockedArgKeys !== undefined) {
      if (!Array.isArray(lc.lockedArgKeys) || !lc.lockedArgKeys.every((k) => typeof k === 'string' && k.trim())) {
        throw contractError(name, 'lifecycle.lockedArgKeys 必须是非空字符串数组');
      }
      lockedArgKeys = lc.lockedArgKeys.map((k) => k.trim());
    }
    lifecycle = { scope, key: lc.key, lockedArgKeys };
  }

  return {
    kind,
    targetArgs,
    foldPolicy,
    lifecycle,
    supersedeKey: digest.supersedeKey ?? null,
    extract: digest.extract ?? null,
    summarizeArg: digest.summarizeArg ?? null,
  };
}

// ── 通用文本与体积工具函数 ────────────────────────────────────────────

export function countLines(text) {
  const s = String(text ?? '');
  if (!s) return 0;
  let n = 1;
  for (let i = 0; i < s.length; i++) {
    if (s.charCodeAt(i) === 10) n++;
  }
  if (s.endsWith('\n')) n = Math.max(1, n - 1);
  return n;
}

export function formatBytesCompact(bytes) {
  const n = Math.max(0, Number(bytes) || 0);
  if (n < 1024) return `${Math.round(n)}B`;
  if (n < 1024 * 1024) return `${(n / 1024).toFixed(1)}KB`;
  return `${(n / (1024 * 1024)).toFixed(2)}MB`;
}

function compactOneLine(s, maxLen = 140) {
  const cleaned = String(s ?? '').replace(/\s+/g, ' ').trim();
  if (cleaned.length <= maxLen) return cleaned;
  return cleaned.slice(0, Math.max(8, maxLen - 3)) + '...';
}

function safeParseJson(text) {
  if (typeof text !== 'string') return null;
  const trimmed = text.trim();
  if (!trimmed || (trimmed[0] !== '{' && trimmed[0] !== '[')) return null;
  try {
    return JSON.parse(trimmed);
  } catch {
    return null;
  }
}

function isPointerArg(key, val) {
  if (String(key || '').trim().toLowerCase() === 'ptr') return true;
  if (typeof val === 'string') {
    const t = val.trim();
    if (t.startsWith('tool:') || t.startsWith('v4log:') || t.startsWith('idx:')) return true;
  }
  return false;
}

function formatScalarArg(val, maxLen = 64) {
  if (typeof val === 'string') {
    const cleaned = val.replace(/\s+/g, ' ').trim();
    const one = (maxLen === Infinity || cleaned.length <= maxLen)
      ? cleaned
      : (cleaned.slice(0, Math.max(8, maxLen - 3)) + '...');
    return `"${one.replace(/"/g, "'")}"`;
  }
  if (typeof val === 'number' || typeof val === 'boolean') return String(val);
  if (Array.isArray(val)) return `[${val.length} items]`;
  if (val && typeof val === 'object') return `{${Object.keys(val).slice(0, 3).join(',')}}`;
  return String(val);
}

export function formatTargetArgs(args, targetArgs = [], kind = 'text') {
  if (!args || typeof args !== 'object' || Array.isArray(args)) return '';
  const pairs = [];
  if (Array.isArray(targetArgs) && targetArgs.length > 0) {
    for (const k of targetArgs) {
      if (args[k] === undefined || args[k] === null || args[k] === '') continue;
      const limit = isPointerArg(k, args[k]) ? Infinity : 64;
      pairs.push(`${k}=${formatScalarArg(args[k], limit)}`);
    }
  } else if (kind === 'auto') {
    for (const [k, v] of Object.entries(args)) {
      if (pairs.length >= 2) break;
      if (v === undefined || v === null || v === '') continue;
      if (typeof v === 'string') {
        if (isPointerArg(k, v)) {
          pairs.push(`${k}=${formatScalarArg(v, Infinity)}`);
        } else if (v.length <= 80) {
          pairs.push(`${k}=${formatScalarArg(v, 56)}`);
        }
      } else if (typeof v === 'number' || typeof v === 'boolean') {
        pairs.push(`${k}=${String(v)}`);
      }
    }
  }
  return pairs.join(', ');
}

const ERROR_LINE_RE = /(?:^|\b)(?:error|err|fail(?:ed|ure)?|exception|traceback|assertionerror|typeerror|referenceerror|syntaxerror|enoent|eacces|panic|\[失败\])/i;

export function extractErrorHead(rawResult, content, errorMsg = '') {
  if (errorMsg) return compactOneLine(errorMsg, 160);
  if (rawResult && typeof rawResult === 'object') {
    const direct = rawResult.error || rawResult.reason || rawResult.message;
    if (typeof direct === 'string' && direct.trim()) return compactOneLine(direct, 160);
  }
  const text = String(content ?? '');
  if (!text) return '';
  const lines = text.split(/\r?\n/);
  for (const line of lines) {
    const t = line.trim();
    if (!t) continue;
    if (ERROR_LINE_RE.test(t)) return compactOneLine(t, 160);
  }
  return '';
}

// ── 防模型模仿误写单调哨兵守卫（Design §5.2） ────────────────────────

/**
 * 深度扫描参数树，检测是否误传入折叠入参哨兵占位符。
 */
export function detectFoldedArgSentinel(value, pathPrefix = 'args', depth = 0) {
  if (depth > 24 || value == null) return { found: false };
  if (typeof value === 'string') {
    if (FOLDED_ARG_SENTINEL_RE.test(value)) {
      return { found: true, path: pathPrefix, sample: compactOneLine(value, 96) };
    }
    return { found: false };
  }
  if (Array.isArray(value)) {
    for (let i = 0; i < value.length; i++) {
      const hit = detectFoldedArgSentinel(value[i], `${pathPrefix}[${i}]`, depth + 1);
      if (hit.found) return hit;
    }
    return { found: false };
  }
  if (typeof value === 'object') {
    for (const [k, v] of Object.entries(value)) {
      const hit = detectFoldedArgSentinel(v, `${pathPrefix}.${k}`, depth + 1);
      if (hit.found) return hit;
    }
  }
  return { found: false };
}

/**
 * 生成可挂载至 ToolRegistry.guard() 的单调守卫函数。
 */
export function createFoldedArgSentinelGuard(extraWhitelist = []) {
  const whitelist = new Set([...DEFAULT_SENTINEL_WHITELIST, ...extraWhitelist]);
  return function foldedArgSentinelGuard(exec) {
    if (!exec || whitelist.has(exec.name)) return undefined;
    const hit = detectFoldedArgSentinel(exec.args, 'args');
    if (hit.found) {
      return (
        `检测到历史入参折叠占位符（${hit.path}），禁止直接作为真实参数写入；` +
        '请传入完整内容或先用 tool_log_read 按 ref 读回原文'
      );
    }
    return undefined;
  };
}

// ── 11 类确定性摘要提取器 + auto / custom（Design §4.2） ──────────────

function extractFileRead(args, raw, content) {
  const obj = raw && typeof raw === 'object' ? raw : safeParseJson(content);
  const filePath = (obj && obj.path) || (args && args.path) || '';
  const bodyForSyms = (obj && typeof obj.content === 'string') ? obj.content : String(content || '');
  const syms = extractFileReadSymbols(bodyForSyms, 6);
  const symNote = syms.length ? ` | syms=[${syms.join(', ')}]` : '';
  if (obj && typeof obj === 'object' && ('totalLines' in obj || 'startLine' in obj)) {
    const s = obj.startLine ?? 1;
    const e = obj.endLine ?? s;
    const total = obj.totalLines ?? countLines(obj.content ?? content);
    const trunc = obj.truncated ? ` (truncated${obj.nextStartLine ? `, next=L${obj.nextStartLine}` : ''})` : '';
    return {
      summary: `${filePath || 'file'} L${s}-${e}/${total}${trunc}${symNote}`,
      metrics: { startLine: s, endLine: e, totalLines: total, truncated: Boolean(obj.truncated), symbols: syms },
      highlights: [],
    };
  }
  const lines = countLines(content);
  const start = args && (args.startLine || args.offset) ? Number(args.startLine || args.offset) : 1;
  const end = start + Math.max(0, lines - 1);
  return {
    summary: `${filePath || 'file'} L${start}-${end} (${lines}L, ${formatBytesCompact(Buffer.byteLength(content, 'utf8'))})${symNote}`,
    metrics: { startLine: start, endLine: end, lines, symbols: syms },
    highlights: [],
  };
}

function extractFileEdit(args, raw, content, meta) {
  const obj = raw && typeof raw === 'object' ? raw : safeParseJson(content);
  const filePath = (obj && obj.path) || (args && args.path) || '';
  if (meta && meta.ok === false) {
    return {
      summary: `${filePath || 'file'} 编辑失败: ${extractErrorHead(raw, content, meta.error)}`,
      metrics: { ok: false },
      highlights: [],
    };
  }
  if (obj && obj.hunk) {
    const add = Number(obj.hunk.addedLines) || 0;
    const rem = Number(obj.hunk.removedLines) || 0;
    const rep = Number(obj.replaced) || 1;
    return {
      summary: `${filePath} +${add}/-${rem} lines (replaced ${rep})`,
      metrics: { added: add, removed: rem, replaced: rep },
      highlights: [],
    };
  }
  if (obj && typeof obj.replaced === 'number') {
    const at = obj.atLine ? ` @L${obj.atLine}` : '';
    return {
      summary: `${filePath} replaced ${obj.replaced}${at} (${formatBytesCompact(obj.bytes || 0)})`,
      metrics: { replaced: obj.replaced, atLine: obj.atLine || null },
      highlights: [],
    };
  }
  if (args && typeof args.content === 'string') {
    const l = countLines(args.content);
    const b = Buffer.byteLength(args.content, 'utf8');
    return {
      summary: `wrote ${filePath} (${l}L, ${formatBytesCompact(b)})`,
      metrics: { lines: l, bytes: b },
      highlights: [],
    };
  }
  return {
    summary: compactOneLine(content || `${filePath} updated`, 140),
    metrics: {},
    highlights: [],
  };
}

function extractSearch(args, raw, content) {
  const obj = raw && typeof raw === 'object' ? raw : safeParseJson(content);
  if (obj && typeof obj === 'object') {
    if (Array.isArray(obj.matches)) {
      const fileCounts = new Map();
      for (const m of obj.matches) {
        const f = String((m && (m.file || m.path)) || '?');
        fileCounts.set(f, (fileCounts.get(f) || 0) + 1);
      }
      const topFiles = [...fileCounts.entries()]
        .sort((a, b) => b[1] - a[1])
        .slice(0, 3)
        .map(([f, c]) => `${f}(${c})`);
      const total = obj.totalMatches ?? obj.matches.length;
      return {
        summary: `命中 ${total} 处（${fileCounts.size} 文件${obj.truncated ? ', truncated' : ''}）${topFiles.length ? ': ' + topFiles.join('、') : ''}`,
        metrics: { total, files: fileCounts.size, truncated: Boolean(obj.truncated) },
        highlights: [],
      };
    }
    if (Array.isArray(obj.files)) {
      const total = obj.count ?? obj.files.length;
      const top = obj.files.slice(0, 5).join(', ');
      return {
        summary: `匹配 ${total} 个文件${obj.truncated ? ' (truncated)' : ''}${top ? ': ' + compactOneLine(top, 110) : ''}`,
        metrics: { count: total, truncated: Boolean(obj.truncated) },
        highlights: [],
      };
    }
    const arrKey = ['hits', 'results', 'items', 'sessions', 'entries', 'cards', 'nodes', 'windows', 'matches'].find(
      (k) => Array.isArray(obj[k])
    );
    if (arrKey) {
      const arr = obj[arrKey];
      const total = obj.total ?? obj.count ?? arr.length;
      const topIds = arr
        .slice(0, 3)
        .map((it) => {
          if (typeof it === 'string') return compactOneLine(it, 36);
          if (!it || typeof it !== 'object') return String(it);
          return compactOneLine(it.ptr || it.path || it.file || it.sessionId || it.id || it.title || it.name || '', 42);
        })
        .filter(Boolean);
      return {
        summary: `命中 ${total} 条${arrKey !== 'hits' ? ` (${arrKey})` : ''}${topIds.length ? ': ' + topIds.join(' | ') : ''}`,
        metrics: { total, returned: arr.length },
        highlights: [],
      };
    }
    return extractJson(args, obj, content);
  }

  const lines = String(content || '').split(/\r?\n/).map((l) => l.trim()).filter(Boolean);
  if (!lines.length) return { summary: '0 hits', metrics: { total: 0 }, highlights: [] };
  const last = lines[lines.length - 1];
  const hasFooter = /^（共\s*\d+/.test(last);
  const items = hasFooter ? lines.slice(0, -1) : lines;
  const top = items.slice(0, 3).map((l) => compactOneLine(l, 48)).join(' | ');
  return {
    summary: `${items.length} items${top ? ': ' + top : ''}`,
    metrics: { total: items.length },
    highlights: [],
  };
}

function extractCommand(args, raw, content, meta) {
  const obj = raw && typeof raw === 'object' ? raw : safeParseJson(content);
  let exitCode = null;
  let body = String(content || '');
  let cmdHead = compactOneLine((args && args.command) || (obj && obj.command) || '', 60);

  if (obj && typeof obj === 'object') {
    if (typeof obj.exitCode === 'number') exitCode = obj.exitCode;
    body = [obj.stdout || '', obj.stderr ? '[stderr]\n' + obj.stderr : ''].filter(Boolean).join('\n');
    if (!body && obj.error) body = String(obj.error);
  } else {
    const m = body.match(/\[exit\s+(-?\d+|\?)\]\s*$/);
    if (m) {
      exitCode = m[1] === '?' ? -1 : Number(m[1]);
      body = body.slice(0, m.index).trimEnd();
    }
  }

  const lines = body ? body.split(/\r?\n/).map((l) => l.trim()).filter(Boolean) : [];
  const failed = (meta && meta.ok === false) || (exitCode !== null && exitCode !== 0);

  if (failed) {
    const errLines = lines.filter((l) => ERROR_LINE_RE.test(l));
    const headErr = errLines[0] || (meta && meta.error) || lines[0] || 'command failed';
    const tailErr = errLines.length > 1 ? errLines[errLines.length - 1] : (lines.length > 1 ? lines[lines.length - 1] : '');
    const highlights = [];
    if (tailErr && tailErr !== headErr) highlights.push(compactOneLine(tailErr, 120));
    return {
      summary: `exit=${exitCode ?? 'err'} (${lines.length}L) ${compactOneLine(headErr, 110)}`,
      metrics: { exitCode, lines: lines.length, failed: true, cmd: cmdHead },
      highlights,
    };
  }

  const tail = lines.length ? compactOneLine(lines[lines.length - 1], 110) : '(no output)';
  return {
    summary: `exit=${exitCode ?? 0} (${lines.length}L) ${tail}`,
    metrics: { exitCode: exitCode ?? 0, lines: lines.length, failed: false, cmd: cmdHead },
    highlights: [],
  };
}

function extractWeb(args, raw, content) {
  const obj = raw && typeof raw === 'object' ? raw : safeParseJson(content);
  const rawUrl = (obj && obj.url) || (args && args.url) || '';
  let hostPath = rawUrl;
  try {
    const u = new URL(rawUrl);
    hostPath = u.hostname + (u.pathname && u.pathname !== '/' ? u.pathname.slice(0, 40) : '');
  } catch { /* keep rawUrl */ }

  const status = obj && obj.status != null ? obj.status : '';
  const body = (obj && typeof obj.text === 'string') ? obj.text : String(content || '');
  const cleanLines = body
    .split(/\r?\n/)
    .map((l) => l.trim())
    .filter((l) => l && !l.startsWith('【外部数据') && !/^—+$/.test(l));
  const title = cleanLines[0] ? compactOneLine(cleanLines[0], 80) : '';
  const chars = (obj && obj.chars) || body.length;
  return {
    summary: `${hostPath || 'web'}${status ? ` HTTP ${status}` : ''} (${formatBytesCompact(chars)})${title ? ' · ' + title : ''}`,
    metrics: { status: status || null, chars, truncated: Boolean(obj && obj.truncated) },
    highlights: [],
  };
}

function extractJson(args, raw, content) {
  const obj = raw && typeof raw === 'object' ? raw : safeParseJson(content);
  if (!obj || typeof obj !== 'object') return extractText(args, raw, content);
  if (Array.isArray(obj)) {
    const sample = obj.slice(0, 3).map((it) =>
      (it && typeof it === 'object')
        ? compactOneLine(it.id || it.name || it.title || it.ptr || Object.keys(it).slice(0, 3).join(','), 36)
        : compactOneLine(it, 36)
    );
    return {
      summary: `array[${obj.length}]${sample.length ? ': ' + sample.join(', ') : ''}`,
      metrics: { length: obj.length },
      highlights: [],
    };
  }

  const parts = [];
  if (typeof obj.ok === 'boolean') parts.push(`ok=${obj.ok}`);
  if (obj.status !== undefined && typeof obj.status !== 'object') parts.push(`status=${obj.status}`);
  if (obj.phase !== undefined && typeof obj.phase !== 'object') parts.push(`phase=${obj.phase}`);
  if (obj.stage !== undefined && typeof obj.stage !== 'object') parts.push(`stage=${obj.stage}`);
  if (obj.delivered !== undefined) parts.push(`delivered=${obj.delivered}`);
  if (obj.error) parts.push(`err=${compactOneLine(obj.error, 80)}`);

  const numKeys = ['count', 'total', 'totalMatches', 'activeCount', 'hits'].filter((k) => typeof obj[k] === 'number');
  for (const k of numKeys.slice(0, 2)) parts.push(`${k}=${obj[k]}`);

  let primaryArrInfo = '';
  for (const [k, v] of Object.entries(obj)) {
    if (Array.isArray(v)) {
      const top = v.slice(0, 3).map((it) => {
        if (it && typeof it === 'object') {
          return compactOneLine(it.id || it.name || it.callId || it.ptr || it.title || it.status || '', 32);
        }
        return compactOneLine(it, 32);
      }).filter(Boolean);
      primaryArrInfo = `${k}[${v.length}]${top.length ? '(' + top.join(', ') + ')' : ''}`;
      break;
    }
  }
  if (primaryArrInfo) parts.push(primaryArrInfo);

  const keys = Object.keys(obj);
  if (!parts.length) {
    parts.push(`keys=[${keys.slice(0, 8).join(', ')}${keys.length > 8 ? ', ...' : ''}]`);
  }
  return {
    summary: compactOneLine(parts.join(' | '), 160),
    metrics: { keyCount: keys.length },
    highlights: [],
  };
}

function extractText(_args, _raw, content, meta) {
  const s = String(content || '');
  const lines = s.split(/\r?\n/).map((l) => l.trim()).filter(Boolean);
  if (!lines.length) {
    return { summary: meta && meta.error ? compactOneLine(meta.error, 120) : '(empty)', metrics: { lines: 0 }, highlights: [] };
  }
  const errLine = lines.find((l) => ERROR_LINE_RE.test(l));
  if (meta && meta.ok === false && errLine) {
    return { summary: compactOneLine(errLine, 140), metrics: { lines: lines.length }, highlights: [] };
  }
  const heading = lines.find((l) => /^#{1,3}\s+/.test(l));
  const first = heading || lines[0];
  const last = lines.length > 1 ? lines[lines.length - 1] : '';
  const summary = last && last !== first && (first.length + last.length) < 120
    ? `${compactOneLine(first, 64)} ... ${compactOneLine(last, 56)}`
    : compactOneLine(first, 140);
  return { summary, metrics: { lines: lines.length, chars: s.length }, highlights: [] };
}

function extractPtcScript(args, raw, content, meta) {
  const script = String((args && (args.script || args.code)) || '');
  const scriptLines = script ? script.split(/\r?\n/) : [];
  const calledTools = new Set();
  const phases = [];
  for (const m of script.matchAll(/\bcall_tool\s*\(\s*['"]([^'"]+)['"]/g)) calledTools.add(m[1]);
  for (const m of script.matchAll(/\bphase\s*\(\s*['"]([^'"]+)['"]/g)) phases.push(m[1]);
  const agentCalls = (script.match(/\bagent\s*\(/g) || []).length;

  const obj = raw && typeof raw === 'object' ? raw : safeParseJson(content);
  const retKeys = obj && typeof obj === 'object' && !Array.isArray(obj) ? Object.keys(obj).slice(0, 6) : [];
  const highlights = [];

  if (meta && meta.ok === false) {
    const errText = extractErrorHead(raw, content, meta.error);
    const lineMatch = String((meta && meta.error) || content || '').match(/line\s+(\d+)/i);
    if (lineMatch && scriptLines.length) {
      const ln = Math.max(1, Math.min(scriptLines.length, Number(lineMatch[1])));
      const s = Math.max(1, ln - 3);
      const e = Math.min(scriptLines.length, ln + 3);
      const snippet = scriptLines.slice(s - 1, e).map((l, i) => `L${s + i}: ${l}`).join(' ; ');
      highlights.push(compactOneLine(snippet, 180));
    }
    return {
      summary: `PTC failed (${scriptLines.length}L): ${errText}`,
      metrics: { scriptLines: scriptLines.length, tools: [...calledTools], agentCalls, ok: false },
      highlights,
    };
  }

  const bits = [`script ${scriptLines.length}L`];
  if (calledTools.size) bits.push(`tools=[${[...calledTools].slice(0, 6).join(',')}]`);
  if (agentCalls) bits.push(`agents=${agentCalls}`);
  if (phases.length) bits.push(`phases=[${phases.slice(0, 4).join('>')}]`);
  if (retKeys.length) bits.push(`return={${retKeys.join(',')}}`);
  return {
    summary: compactOneLine(bits.join(' | '), 160),
    metrics: { scriptLines: scriptLines.length, tools: [...calledTools], agentCalls, retKeys },
    highlights,
  };
}

function extractBatchResult(args, raw, content) {
  const obj = raw && typeof raw === 'object' ? raw : safeParseJson(content);
  let items = null;
  if (Array.isArray(obj)) {
    items = obj;
  } else if (obj && typeof obj === 'object') {
    const k = ['results', 'items', 'tasks', 'children', 'outputs'].find((key) => Array.isArray(obj[key]));
    if (k) items = obj[k];
  }

  if (items) {
    let okCount = 0;
    const failedItems = [];
    const okSamples = [];
    for (let i = 0; i < items.length; i++) {
      const it = items[i];
      const isFail = it === null || it === undefined || (typeof it === 'object' && (it.ok === false || it.status === 'failed' || it.status === 'error' || Boolean(it.error)));
      if (isFail) {
        const label = (it && typeof it === 'object' && (it.id || it.name || it.callId || it.toolName)) || `#${i}`;
        const reason = it == null ? 'null/empty' : compactOneLine(it.error || it.reason || it.status || 'failed', 64);
        failedItems.push(`${label}: ${reason}`);
      } else {
        okCount++;
        if (okSamples.length < 2) {
          okSamples.push(
            typeof it === 'object'
              ? compactOneLine(it.id || it.name || it.path || Object.keys(it).slice(0, 3).join(','), 36)
              : compactOneLine(it, 36)
          );
        }
      }
    }
    const highlights = failedItems.slice(0, 3).map((f) => `FAIL ${f}`);
    const head = failedItems.length > 0
      ? `FAILED ${failedItems.length}/${items.length} (${failedItems.slice(0, 2).join('; ')}) | ok=${okCount}`
      : `total=${items.length}, ok=${okCount}, failed=0${okSamples.length ? ' | sample=' + okSamples.join(', ') : ''}`;
    return {
      summary: compactOneLine(head, 160),
      metrics: { total: items.length, ok: okCount, failed: failedItems.length },
      highlights,
    };
  }

  // delegate single-subtask object shape
  if (obj && typeof obj === 'object' && ('answer' in obj || 'pointer' in obj)) {
    const ansHead = compactOneLine(obj.answer || obj.error || '', 96);
    const ptr = obj.pointer ? ` | ${obj.pointer}` : '';
    return {
      summary: `${obj.ok === false ? 'FAILED' : 'ok'} (${obj.steps ?? '?'} steps)${ptr}${ansHead ? ' · ' + ansHead : ''}`,
      metrics: { ok: obj.ok !== false, steps: obj.steps ?? null },
      highlights: [],
    };
  }

  return extractJson(args, raw, content);
}

function extractSwarmDispatch(args, raw, content) {
  const obj = raw && typeof raw === 'object' ? raw : safeParseJson(content);
  const swarmId = (obj && (obj.swarmId || obj.id || (obj.swarm && obj.swarm.id))) || (args && args.swarmId) || '';
  const committeeId = (obj && obj.committeeId) || (args && args.committeeId) || '';
  const idPart = swarmId ? `swarm=${swarmId}` : (committeeId ? `committee=${committeeId}` : '');

  const parts = [];
  if (idPart) parts.push(idPart);
  if (args && args.title) parts.push(`title="${compactOneLine(args.title, 40)}"`);
  if (args && args.topic) parts.push(`topic="${compactOneLine(args.topic, 40)}"`);
  if (args && args.name) {
    const briefHead = args.brief ? compactOneLine(args.brief, 40) : (args.role || '');
    parts.push(`${args.name}->${briefHead || 'dispatched'}`);
  }
  if (args && Array.isArray(args.members)) {
    const mStr = args.members.slice(0, 5).map((m) => `${m.id || m.name}(${compactOneLine(m.role || m.focus || '', 20)})`).join(', ');
    parts.push(`members=[${mStr}]`);
  }
  if (args && Array.isArray(args.nodes)) {
    const nStr = args.nodes.slice(0, 5).map((n) => `${n.id}:${compactOneLine(n.title || '', 24)}`).join(', ');
    parts.push(`nodes[${args.nodes.length}]=[${nStr}]`);
  }
  if (args && args.nodeId) parts.push(`node=${args.nodeId}`);
  if (args && args.workspace) parts.push(`ws=${args.workspace}`);
  if (obj && obj.status && typeof obj.status === 'string') parts.push(`status=${obj.status}`);
  if (obj && obj.ok === false) parts.push(`err=${compactOneLine(obj.error || 'failed', 64)}`);

  return {
    summary: compactOneLine(parts.join(' | ') || extractJson(args, obj, content).summary, 160),
    metrics: { swarmId: swarmId || null, committeeId: committeeId || null },
    highlights: [],
  };
}

/**
 * 在 rawResult 拍扁前提取结构化确定性摘要（Design §4.2）。
 */
export function extractToolDigest(def, args, rawResult, content, meta = {}) {
  const spec = def && def.digest ? def.digest : { kind: 'auto', targetArgs: [], foldPolicy: 'turn-end' };
  const textContent = typeof content === 'string'
    ? content
    : (typeof rawResult === 'string' ? rawResult : JSON.stringify(rawResult ?? null));

  let res = null;
  if (spec.kind === 'custom' && typeof spec.extract === 'function') {
    try {
      const effectiveRaw = (rawResult !== null && rawResult !== undefined)
        ? rawResult
        : (safeParseJson(textContent) ?? textContent);
      res = spec.extract(args || {}, effectiveRaw, meta);
    } catch {
      res = null;
    }
  }
  if (!res || typeof res !== 'object' || typeof res.summary !== 'string') {
    switch (spec.kind) {
      case 'file-read': res = extractFileRead(args, rawResult, textContent); break;
      case 'file-edit': res = extractFileEdit(args, rawResult, textContent, meta); break;
      case 'search': res = extractSearch(args, rawResult, textContent); break;
      case 'command': res = extractCommand(args, rawResult, textContent, meta); break;
      case 'web': res = extractWeb(args, rawResult, textContent); break;
      case 'json': res = extractJson(args, rawResult, textContent); break;
      case 'ptc-script': res = extractPtcScript(args, rawResult, textContent, meta); break;
      case 'batch-result': res = extractBatchResult(args, rawResult, textContent); break;
      case 'swarm-dispatch': res = extractSwarmDispatch(args, rawResult, textContent); break;
      case 'text': res = extractText(args, rawResult, textContent, meta); break;
      case 'auto':
      default: {
        const parsed = (rawResult && typeof rawResult === 'object') ? rawResult : safeParseJson(textContent);
        res = parsed ? extractJson(args, parsed, textContent) : extractText(args, rawResult, textContent, meta);
        break;
      }
    }
  }

  const targetLine = formatTargetArgs(args, spec.targetArgs, spec.kind);
  const highlights = Array.isArray(res.highlights)
    ? res.highlights.map((h) => compactOneLine(h, 140)).filter(Boolean).slice(0, 3)
    : [];

  return {
    summary: compactOneLine(res.summary || '', 180),
    metrics: (res.metrics && typeof res.metrics === 'object') ? res.metrics : {},
    highlights,
    targetLine,
    errorHead: meta.ok === false ? extractErrorHead(rawResult, textContent, meta.error) : '',
  };
}

// ── 指针渲染与动态长度阈值判定（Design §§4.3-4.4） ──────────────────

export function renderToolPointer({
  ptr,
  toolName,
  ok = true,
  origBytes = 0,
  origLines = 0,
  durationMs = null,
  targetLine = '',
  summary = '',
  highlights = [],
  compact = false,
}) {
  const statusStr = ok ? 'ok' : 'err';
  const sizeStr = `${formatBytesCompact(origBytes)}/${origLines}L`;
  const durStr = Number.isFinite(Number(durationMs)) && Number(durationMs) >= 1
    ? ` | ${Math.round(Number(durationMs))}ms`
    : '';

  if (compact && ok && (!highlights || highlights.length === 0)) {
    const hasPtrTarget = /(?:tool:|v4log:|idx:)/.test(String(targetLine || ''));
    const body = hasPtrTarget
      ? [String(targetLine || '').trim(), compactOneLine(summary, 96)].filter(Boolean).join(' · ')
      : compactOneLine([targetLine, summary].filter(Boolean).join(' · '), 140);
    return `[TOOL_REF ${ptr} | ${toolName} | ${statusStr} | ${sizeStr}]${body ? ' ' + body : ''}`;
  }

  const lines = [`[TOOL_REF ${ptr} | ${toolName} | ${statusStr} | ${sizeStr}${durStr}]`];
  if (targetLine) lines.push(`target: ${targetLine}`);
  const hlSuffix = highlights && highlights.length ? ` | ${highlights.join(' ; ')}` : '';
  if (summary || hlSuffix) lines.push(`digest: ${summary}${hlSuffix}`);
  return lines.join('\n');
}

export function renderSupersededPointer({ supersededByCallId, ptr, toolName, summary = '' }) {
  const brief = summary ? ` | ${compactOneLine(summary, 96)}` : '';
  return `[TOOL_SUPERSEDED by=${supersededByCallId} | ${ptr} | ${toolName}${brief}]`;
}

/**
 * 动态指针长度阈值判定（无魔法字符阈值，Design §4.3）。
 */
export function shouldFoldToolOutput(
  rawContent,
  pointerText,
  { foldPolicy = 'turn-end', batchSize = 1, singleMargin = DEFAULT_SINGLE_FOLD_MARGIN, tier = null, minMaskChars = null } = {}
) {
  if (foldPolicy === 'never') return false;
  if (tier === TOOL_FOLD_TIERS.TIER_0) return false;
  const rawLen = String(rawContent ?? '').length;
  const effectiveMin = (minMaskChars !== null && minMaskChars !== undefined && Number.isFinite(Number(minMaskChars)))
    ? Math.max(0, Number(minMaskChars))
    : (tier !== null && tier !== undefined && DEFAULT_MIN_FOLD_CHARS_BY_TIER[tier] !== undefined
      ? DEFAULT_MIN_FOLD_CHARS_BY_TIER[tier]
      : 0);
  if (rawLen < effectiveMin) return false;
  const ptrLen = String(pointerText ?? '').length;
  if (batchSize >= 3) return rawLen > ptrLen;
  return rawLen > ptrLen + Math.max(0, Number(singleMargin) || 0);
}

// ── 字段级原地入参折叠（Design §5.1） ────────────────────────────────

function buildArgPlaceholder(key, value, allArgs, def, basePtr) {
  const ref = `${basePtr}:args.${key}`;
  let customNote = '';
  if (def && def.digest && typeof def.digest.summarizeArg === 'function') {
    try {
      const s = def.digest.summarizeArg(key, value, allArgs);
      if (typeof s === 'string' && s.trim()) customNote = compactOneLine(s, 72);
    } catch { /* ignore */ }
  }

  if (typeof value === 'string') {
    const chars = value.length.toLocaleString('en-US');
    const lines = countLines(value);
    if (customNote) {
      return `[FOLDED_ARG: ${chars} chars / ${lines} lines | ${customNote} | ref=${ref}]`;
    }
    const head = compactOneLine(value, 32).replace(/'/g, '"');
    return `[FOLDED_ARG: ${chars} chars / ${lines} lines | head: '${head}' | ref=${ref}]`;
  }

  if (Array.isArray(value)) {
    const bytes = Buffer.byteLength(JSON.stringify(value), 'utf8');
    const firstObj = value.find((it) => it && typeof it === 'object' && !Array.isArray(it));
    const itemKeys = firstObj ? ` | itemKeys=[${Object.keys(firstObj).slice(0, 5).join(', ')}]` : '';
    const extra = customNote ? ` | ${customNote}` : itemKeys;
    return `[FOLDED_ARG_ARRAY: ${value.length} items / ${formatBytesCompact(bytes)}${extra} | ref=${ref}]`;
  }

  if (value && typeof value === 'object') {
    const bytes = Buffer.byteLength(JSON.stringify(value), 'utf8');
    const keys = Object.keys(value).slice(0, 6).join(', ');
    const extra = customNote ? ` | ${customNote}` : '';
    return `[FOLDED_ARG_OBJECT: keys=[${keys}] / ${formatBytesCompact(bytes)}${extra} | ref=${ref}]`;
  }

  return null;
}

/**
 * 字段级原地折叠：外层保持合法 JSON Object，仅对满足 rawFieldJson.length > foldedJson.length 的顶层字段折叠。
 */
export function foldToolCallArgs(args, def, basePtr, { lockedArgKeys = [], forceLockAll = false } = {}) {
  if (!args || typeof args !== 'object' || Array.isArray(args)) {
    return { foldedArgs: args, didFold: false, foldedKeys: [], savedChars: 0 };
  }
  if (forceLockAll) {
    return { foldedArgs: { ...args }, didFold: false, foldedKeys: [], savedChars: 0 };
  }

  const lockedSet = new Set(Array.isArray(lockedArgKeys) ? lockedArgKeys : []);
  const out = {};
  const foldedKeys = [];
  let savedChars = 0;

  for (const [k, v] of Object.entries(args)) {
    if (lockedSet.has(k) || v === null || v === undefined || typeof v === 'number' || typeof v === 'boolean') {
      out[k] = v;
      continue;
    }
    const rawJson = JSON.stringify(v);
    const placeholder = buildArgPlaceholder(k, v, args, def, basePtr);
    if (!placeholder) {
      out[k] = v;
      continue;
    }
    const foldedJson = JSON.stringify(placeholder);
    if (rawJson.length > foldedJson.length) {
      out[k] = placeholder;
      foldedKeys.push(k);
      savedChars += rawJson.length - foldedJson.length;
    } else {
      out[k] = v;
    }
  }

  return { foldedArgs: out, didFold: foldedKeys.length > 0, foldedKeys, savedChars };
}

// ── Lifecycle & Supersede Key 计算 ───────────────────────────────────

export function resolveLifecycleMeta(def, args, rawResult, ctx = {}) {
  const spec = def && def.digest;
  if (!spec || spec.foldPolicy !== 'lifecycle' || !spec.lifecycle) return null;
  const parsedRaw = typeof rawResult === 'string' ? (safeParseJson(rawResult) ?? rawResult) : rawResult;
  let key = '';
  try {
    key = typeof spec.lifecycle.key === 'function'
      ? String(spec.lifecycle.key(args || {}, parsedRaw, ctx) || '').trim()
      : String(spec.lifecycle.key || '').trim();
  } catch {
    key = '';
  }
  if (!key || key.endsWith(':undefined') || key.endsWith(':null') || key.endsWith(':')) return null;
  return {
    key,
    scope: spec.lifecycle.scope || 'args',
    lockedArgKeys: Array.isArray(spec.lifecycle.lockedArgKeys) ? [...spec.lifecycle.lockedArgKeys] : [],
  };
}

export function resolveSupersedeKey(def, args, rawResult) {
  const spec = def && def.digest;
  if (!spec || !spec.supersedeKey) return null;
  const parsedRaw = typeof rawResult === 'string' ? (safeParseJson(rawResult) ?? rawResult) : rawResult;
  try {
    const val = typeof spec.supersedeKey === 'function'
      ? spec.supersedeKey(args || {}, parsedRaw)
      : spec.supersedeKey;
    const s = String(val || '').trim();
    return s || null;
  } catch {
    return null;
  }
}

// ── 常用自定义入参摘要器（供 builtin / coder-tools 复用） ────────────

export function summarizeWriteFileArg(key, value) {
  if (key !== 'content' || typeof value !== 'string') return '';
  const exports = [];
  for (const m of value.matchAll(/^\s*export\s+(?:async\s+)?(?:function|class|const|let)\s+([A-Za-z_$][\w$]*)/gm)) {
    exports.push(m[1]);
    if (exports.length >= 4) break;
  }
  return exports.length ? `exports=[${exports.join(', ')}]` : `${countLines(value)} lines`;
}

export function summarizeEditDeltaArg(oldKey, newKey) {
  return (key, value, allArgs) => {
    if (typeof value !== 'string') return '';
    if (key === newKey && allArgs && typeof allArgs[oldKey] === 'string') {
      const delta = countLines(value) - countLines(allArgs[oldKey]);
      return `delta: ${delta >= 0 ? '+' : ''}${delta} lines`;
    }
    return '';
  };
}

// ── 全量存量灵魂/插件工具标准 Digest 声明映射表（Design §§8.3-8.4） ──

const SEARCH_SOUL_TOOLS = new Set([
  'soul_echo_search',
  'soul_echo_semantic_search',
  'soul_echo_window_search',
  'soul_echo_graph',
  'soul_recall',
  'soul_grep',
  'soul_file',
  'soul_sessions',
  'soul_ledger',
  'soul_ledger_trace',
]);

const TEXT_SOUL_TOOLS = new Set(['soul_echo_open', 'soul_frame', 'soul_query']);

const SUPERSEDE_STATUS_TOOLS = new Set([
  'soul_health',
  'soul_echo_stats',
  'qq_status',
  'soul_federation_peers',
  'dejavu_status',
  'dejavu_continuity_status',
  'dualcore_status',
]);

/**
 * 为灵魂 MCP 桥接工具、内建插件（soul-swarm / agent-committee / dejavu）与第三方 MCP 签发权威 digest 声明。
 */
export function resolveBuiltinToolDigest(toolName, _pluginId = '') {
  const name = String(toolName || '').trim();

  // ── Swarm 插件工具（Design §8.4）──
  if (name === 'swarm_create' || name === 'swarm_add') {
    return {
      kind: 'swarm-dispatch',
      targetArgs: ['swarmId', 'name', 'title'],
      foldPolicy: 'lifecycle',
      lifecycle: {
        scope: 'both',
        key: (args, raw) => {
          const id = (args && args.swarmId) || (raw && (raw.swarmId || raw.id || (raw.swarm && raw.swarm.id))) || '';
          return id ? `swarm:${id}` : '';
        },
        lockedArgKeys: ['brief', 'tasks', 'title', 'role', 'workspace'],
      },
    };
  }
  if (name === 'swarm_status') {
    return {
      kind: 'json',
      targetArgs: ['swarmId'],
      foldPolicy: 'turn-end',
      supersedeKey: (args) => `swarm_status:${(args && args.swarmId) || '*'}`,
    };
  }
  if (name === 'swarm_read') {
    return {
      kind: 'custom',
      targetArgs: ['swarmId', 'channel', 'agent'],
      foldPolicy: 'turn-end',
      extract: (args, raw, meta) => {
        const obj = raw && typeof raw === 'object' ? raw : null;
        const posts = obj && Array.isArray(obj.posts || obj.entries || obj.messages)
          ? (obj.posts || obj.entries || obj.messages)
          : [];
        const alerts = posts
          .filter((p) => p && (p.kind === 'alert' || /blocked|error|失败|阻塞|完成|done/i.test(String(p.text || ''))))
          .slice(0, 3)
          .map((p) => `#${p.seq ?? '?'} ${p.agent || '?'}: ${compactOneLine(p.text, 64)}`);
        return {
          summary: `swarm=${(args && args.swarmId) || '?'} posts=${posts.length}${alerts.length ? ' (alerts/done prioritized)' : ''}`,
          metrics: { count: posts.length, alertCount: alerts.length, ok: meta.ok !== false },
          highlights: alerts,
        };
      },
    };
  }
  if (name.startsWith('swarm_')) {
    return { kind: 'json', targetArgs: ['swarmId', 'name', 'channel'], foldPolicy: 'turn-end' };
  }

  // ── 委员会 & DAG 插件工具（Design §8.4）──
  if (name === 'committee_convene' || name === 'committee_plan_dag' || name === 'dag_dispatch_node') {
    return {
      kind: 'swarm-dispatch',
      targetArgs: ['committeeId', 'nodeId', 'topic'],
      foldPolicy: 'lifecycle',
      lifecycle: {
        scope: 'both',
        key: (args, raw) => {
          const id = (args && args.committeeId) || (raw && raw.committeeId) || '';
          return id ? `committee:${id}` : '';
        },
        lockedArgKeys: ['topic', 'question', 'nodes', 'extraInstructions'],
      },
    };
  }
  if (name === 'committee_status') {
    return {
      kind: 'json',
      targetArgs: ['committeeId'],
      foldPolicy: 'turn-end',
      supersedeKey: (args) => `committee_status:${(args && args.committeeId) || '*'}`,
    };
  }
  if (name.startsWith('committee_') || name.startsWith('dag_')) {
    return { kind: 'json', targetArgs: ['committeeId', 'nodeId', 'memberId'], foldPolicy: 'turn-end' };
  }

  // ── 既视感插件工具（Design §8.4）──
  if (name === 'dejavu_recall' || name === 'dejavu_cards') {
    return { kind: 'search', targetArgs: ['text', 'status', 'sessionId'], foldPolicy: 'turn-end' };
  }
  if (name.startsWith('dejavu_')) {
    return {
      kind: 'json',
      targetArgs: ['mode', 'sessionId'],
      foldPolicy: 'turn-end',
      ...(SUPERSEDE_STATUS_TOOLS.has(name) ? { supersedeKey: name } : {}),
    };
  }

  // ── 灵魂 MCP 工具（Design §8.3 / v4.0 Tier 0 豁免）──
  if (TEXT_SOUL_TOOLS.has(name)) {
    return { kind: 'text', targetArgs: ['ptr', 'sessionId', 'seq', 'query'], foldPolicy: 'never', tier: TOOL_FOLD_TIERS.TIER_0 };
  }
  if (SEARCH_SOUL_TOOLS.has(name)) {
    const tier = TIER_1_TOOLS.has(name) ? TOOL_FOLD_TIERS.TIER_1 : TOOL_FOLD_TIERS.TIER_2;
    return { kind: 'search', targetArgs: ['query', 'terms', 'ptr', 'sessionId'], foldPolicy: 'turn-end', tier };
  }
  if (name.startsWith('qq_') || name.startsWith('soul_federation_')) {
    return {
      kind: 'json',
      targetArgs: ['groupId', 'peer', 'limit'],
      foldPolicy: 'turn-end',
      ...(SUPERSEDE_STATUS_TOOLS.has(name) ? { supersedeKey: name } : {}),
    };
  }
  if (name.startsWith('soul_') || name.startsWith('dualcore_')) {
    return {
      kind: 'json',
      targetArgs: ['action', 'name', 'path', 'peerId'],
      foldPolicy: 'turn-end',
      ...(SUPERSEDE_STATUS_TOOLS.has(name) ? { supersedeKey: name } : {}),
    };
  }

  // ── 外部第三方 MCP / 插件兜底 ──
  return { kind: 'auto', targetArgs: [], foldPolicy: 'turn-end' };
}

/**
 * 统一解析任意存量工具名（含核心内建工具 + 插件/灵魂 MCP 工具）的确定性 digest 契约。
 * 供老帧运行期虚拟折叠（context-manager.mjs）与离线瘦身迁移工具共用单一真相源。
 */
export function resolveKnownToolDigest(toolName) {
  const name = String(toolName || '').trim();
  switch (name) {
    case 'read_file':
      return { kind: 'file-read', targetArgs: ['path', 'offset', 'limit'], foldPolicy: 'turn-end', tier: TOOL_FOLD_TIERS.TIER_1 };
    case 'read_file_range':
      return { kind: 'file-read', targetArgs: ['path', 'startLine', 'endLine', 'offset', 'limit'], foldPolicy: 'turn-end', tier: TOOL_FOLD_TIERS.TIER_1 };
    case 'write_file':
      return { kind: 'file-edit', targetArgs: ['path'], foldPolicy: 'turn-end', tier: TOOL_FOLD_TIERS.TIER_0, summarizeArg: summarizeWriteFileArg };
    case 'edit_file':
    case 'patch_file':
    case 'apply_patch':
    case 'multi_edit':
      return { kind: 'file-edit', targetArgs: ['path'], foldPolicy: 'turn-end', tier: TOOL_FOLD_TIERS.TIER_0, summarizeArg: summarizeEditDeltaArg };
    case 'harness_list_subtasks':
      return {
        kind: 'custom',
        targetArgs: ['status', 'parentSessionId'],
        foldPolicy: 'never',
        tier: TOOL_FOLD_TIERS.TIER_0,
        extract: (_args, raw) => {
          const obj = raw && typeof raw === 'object' ? raw : safeParseJson(String(raw || ''));
          const subtasks = obj && Array.isArray(obj.subtasks) ? obj.subtasks : [];
          const items = subtasks.slice(0, 6).map((s) => `${s.id || s.sessionId || '?'}:${s.status || '?'}`).join(', ');
          const activeTurns = obj && Array.isArray(obj.activeTurns) ? obj.activeTurns.length : 0;
          return {
            summary: `subtasks[${subtasks.length}]${items ? '(' + items + ')' : ''}${activeTurns ? ` | activeTurns=${activeTurns}` : ''}`,
            metrics: { subtasks: subtasks.length, activeTurns },
            highlights: [],
          };
        },
      };
    case 'list_dir':
    case 'glob':
    case 'glob_files':
    case 'grep':
    case 'grep_files':
    case 'find_files':
      return { kind: 'search', targetArgs: ['pattern', 'path', 'query'], foldPolicy: 'turn-end', tier: TOOL_FOLD_TIERS.TIER_1 };
    case 'run_shell':
    case 'exec_command':
    case 'run_command':
      return { kind: 'command', targetArgs: ['command', 'cwd'], foldPolicy: 'turn-end', tier: TOOL_FOLD_TIERS.TIER_2 };
    case 'web_search':
    case 'web_fetch':
      return { kind: 'web', targetArgs: ['query', 'url'], foldPolicy: 'turn-end', tier: TOOL_FOLD_TIERS.TIER_2 };
    case 'ask_user':
      return { kind: 'text', targetArgs: ['question'], foldPolicy: 'never', tier: TOOL_FOLD_TIERS.TIER_0 };
    case 'todo_write':
      return { kind: 'json', targetArgs: [], foldPolicy: 'never', tier: TOOL_FOLD_TIERS.TIER_0, supersedeKey: 'todo' };
    case 'todo_read':
      return { kind: 'json', targetArgs: [], foldPolicy: 'never', tier: TOOL_FOLD_TIERS.TIER_0, supersedeKey: 'todo_read' };
    case 'job_start':
      return { kind: 'command', targetArgs: ['command', 'label'], foldPolicy: 'turn-end', tier: TOOL_FOLD_TIERS.TIER_2 };
    case 'job_status':
      return { kind: 'json', targetArgs: ['id'], foldPolicy: 'turn-end', tier: TOOL_FOLD_TIERS.TIER_2, supersedeKey: (a) => `job_status:${(a && a.id) || '*'}` };
    case 'job_list':
      return { kind: 'json', targetArgs: [], foldPolicy: 'turn-end', tier: TOOL_FOLD_TIERS.TIER_2, supersedeKey: 'job_list' };
    case 'job_output':
    case 'job_wait':
    case 'job_stop':
      return { kind: 'command', targetArgs: ['id'], foldPolicy: 'turn-end', tier: TOOL_FOLD_TIERS.TIER_2 };
    case 'batch_read':
      return { kind: 'batch-result', targetArgs: ['paths'], foldPolicy: 'turn-end', tier: TOOL_FOLD_TIERS.TIER_1 };
    case 'code_exec':
    case 'ptc_run':
      return { kind: 'ptc-script', targetArgs: ['language'], foldPolicy: 'turn-end', tier: TOOL_FOLD_TIERS.TIER_2 };
    case 'delegate':
      return { kind: 'swarm-dispatch', targetArgs: ['task', 'role'], foldPolicy: 'turn-end', tier: TOOL_FOLD_TIERS.TIER_2 };
    case 'tool_log_read':
      return { kind: 'text', targetArgs: ['ptr', 'mode', 'pattern'], foldPolicy: 'never', tier: TOOL_FOLD_TIERS.TIER_0 };
    default: {
      if (name.startsWith('todo_')) {
        return { kind: 'json', targetArgs: [], foldPolicy: 'never', tier: TOOL_FOLD_TIERS.TIER_0 };
      }
      return resolveBuiltinToolDigest(name);
    }
  }
}

// ── Domain 5 极薄客户端代理 + 纯 Node 单测内存 Mock 桩（Design §2.5） ──

function currentMockShardId() {
  const d = new Date();
  const y = d.getUTCFullYear();
  const m = String(d.getUTCMonth() + 1).padStart(2, '0');
  return `${y}${m}p1`;
}

const STABLE_CALL_SUFFIX_RE = /~[0-9a-f]{12}(?:~s\d+)?$/;

function sanitizeToolPtrCallSegment(raw) {
  return String(raw || '')
    .trim()
    .replace(/:args\./g, '_args_')
    .replace(/#child=/g, '_child_')
    .replace(/[^A-Za-z0-9._~:-]/g, '_')
    .replace(/\.\./g, '__');
}

function appendCallSuffixBounded(base, suffix) {
  const maxBaseLen = Math.max(1, 128 - suffix.length);
  const safeBase = sanitizeToolPtrCallSegment(base).slice(0, maxBaseLen) || 'call';
  return `${safeBase}${suffix}`;
}

/**
 * Audit Fix #3：为工具日志存储构造稳定复合键（合并 runId / turnId / step / callOrdinal / attempt），
 * 防止跨轮或跨步复用相同 provider callId（如每轮都叫 call_1）时覆盖历史工具日志。
 * 生成的键严格满足 TOOL_CALL_RE，与 tool:<shard>:<session>#call=<id>[:args.<k>|#child=<n>] 100% 兼容。
 */
export function buildStableToolLogCallId(rec = {}) {
  const rawCallId = String(rec && rec.callId != null ? rec.callId : '').trim();
  if (!rawCallId) return '';
  if (STABLE_CALL_SUFFIX_RE.test(rawCallId)) {
    return sanitizeToolPtrCallSegment(rawCallId).slice(0, 128);
  }
  const hasScope = Boolean(
    rec.execKey
    || rec.turnId
    || (rec.step !== undefined && rec.step !== null && rec.step !== '')
    || (rec.stepId !== undefined && rec.stepId !== null && rec.stepId !== '')
    || (rec.callOrdinal !== undefined && rec.callOrdinal !== null && rec.callOrdinal !== '')
    || (Number.isInteger(rec.attempt) && rec.attempt > 1)
  );
  if (!hasScope) {
    return sanitizeToolPtrCallSegment(rawCallId).slice(0, 128);
  }
  const execHex = rec.execKey
    ? String(rec.execKey).replace(/[^0-9a-fA-F]/g, '').slice(0, 12).toLowerCase()
    : computeExecKey({
        runId: rec.runId || rec.sessionId || '',
        turnId: rec.turnId || '',
        step: rec.step !== undefined && rec.step !== null && rec.step !== ''
          ? rec.step
          : (rec.stepId ?? ''),
        callId: (rec.callOrdinal !== undefined && rec.callOrdinal !== null && rec.callOrdinal !== '')
          ? `${rawCallId}#${rec.callOrdinal}`
          : rawCallId,
        attempt: Number.isInteger(rec.attempt) && rec.attempt > 0 ? rec.attempt : 1,
      }).slice(0, 12);
  const suffix = `~${execHex || computeExecKey({ callId: rawCallId, turnId: String(rec.turnId || '') }).slice(0, 12)}`;
  return appendCallSuffixBounded(rawCallId, suffix);
}

/**
 * 极简内存 Mock 桩（仅在无 Rust 内核的纯 Node 单测中生效，不写盘、不实现双轨持久化引擎）。
 * 显式声明 durable:false（DS7 W6-J），并确保重复 callId 跨轮/跨步写入 0 覆盖、100% 无损历史回查。
 */
export function createInMemoryToolLogStub() {
  const byPtr = new Map();
  const bySessionCall = new Map();
  const prunedShards = new Set();
  let collisionSeq = 0;

  return {
    backend: 'memory-stub',
    durable: false,
    async put(rec) {
      const shardId = (rec.pinShardId && /^\d{6}p[1-9]\d*$/.test(rec.pinShardId))
        ? rec.pinShardId
        : currentMockShardId();
      const providerCallId = String(rec.providerCallId || rec.callId || '');
      let storageCallId = buildStableToolLogCallId(rec) || providerCallId;
      let ptr = makeToolPtr(shardId, rec.sessionId, storageCallId);
      // 终极防覆写兜底：即便调用方多次传入完全相同的无作用域 callId，也绝不覆写已有历史记录
      while (byPtr.has(ptr)) {
        collisionSeq += 1;
        storageCallId = appendCallSuffixBounded(storageCallId, `~s${collisionSeq}`);
        ptr = makeToolPtr(shardId, rec.sessionId, storageCallId);
      }
      const rawArgsJson = String(rec.rawArgsJson || '{}');
      const rawOutput = String(rec.rawOutput || '');
      const row = {
        ptr,
        shardId,
        sessionId: String(rec.sessionId),
        runId: rec.runId || null,
        turnId: rec.turnId || null,
        step: rec.step ?? rec.stepId ?? null,
        callId: String(rec.callId),
        providerCallId,
        storageCallId,
        execKey: rec.execKey || null,
        parentCallId: rec.parentCallId || null,
        parentStorageCallId: rec.parentStorageCallId || null,
        childSeq: rec.childSeq ?? null,
        frameSeq: rec.frameSeq ?? null,
        toolName: String(rec.toolName || ''),
        ok: rec.ok !== false,
        status: String(rec.status || (rec.ok === false ? 'error' : 'ok')),
        durationMs: Number(rec.durationMs) || 0,
        createdAt: rec.createdAt || new Date().toISOString(),
        targetArgs: String(rec.targetArgs || ''),
        digestText: String(rec.digestText || ''),
        errorHead: String(rec.errorHead || ''),
        rawArgsJson,
        rawArgsBytes: Buffer.byteLength(rawArgsJson, 'utf8'),
        rawOutput,
        rawOutBytes: Buffer.byteLength(rawOutput, 'utf8'),
        rawOutLines: countLines(rawOutput),
      };
      byPtr.set(ptr, row);
      bySessionCall.set(`${row.sessionId}\0${storageCallId}`, row);
      if (providerCallId) {
        bySessionCall.set(`${row.sessionId}\0${providerCallId}`, row);
      }
      return {
        ok: true,
        durable: false,
        ptr,
        shardId,
        sessionId: row.sessionId,
        callId: row.callId,
        providerCallId,
        storageCallId,
        rawArgsBytes: row.rawArgsBytes,
        rawOutBytes: row.rawOutBytes,
        rawOutLines: row.rawOutLines,
        argsCodec: 'plain',
        outCodec: 'plain',
        rolledNewShard: false,
      };
    },
    async get({ ptr, sessionId, callId } = {}) {
      if (ptr) {
        const parsed = tryParseToolPtr(ptr);
        if (!parsed) return { ok: false, code: 'INVALID_TOOL_PTR', error: 'invalid tool ptr' };
        if (prunedShards.has(parsed.shardId)) {
          return {
            ok: false,
            code: 'TOOL_SHARD_PRUNED',
            shardId: parsed.shardId,
            note: '该分卷已超期清理，请以对话内折叠摘要为准',
          };
        }
        const rec = byPtr.get(parsed.basePtr) || bySessionCall.get(`${parsed.sessionId}\0${parsed.callId}`);
        return rec ? { ok: true, record: rec } : { ok: false, code: 'NOT_FOUND', error: 'tool record not found' };
      }
      const rec = bySessionCall.get(`${sessionId}\0${callId}`);
      return rec ? { ok: true, record: rec } : { ok: false, code: 'NOT_FOUND', error: 'tool record not found' };
    },
    async slice(ptr, { startLine = 1, limit = 100, maxBytes = 16384 } = {}) {
      const g = await this.get({ ptr });
      if (!g.ok) return g;
      const rec = g.record;
      const allLines = rec.rawOutput ? rec.rawOutput.split(/\r?\n/) : [];
      const s = Math.max(1, Number(startLine) || 1);
      const lim = Math.max(1, Math.min(200, Number(limit) || 100));
      const cap = Math.max(256, Math.min(65536, Number(maxBytes) || 16384));
      const out = [];
      let used = 0;
      let truncated = false;
      for (let ln = s; ln <= allLines.length && out.length < lim; ln++) {
        const line = `${ln}: ${allLines[ln - 1]}`;
        const b = Buffer.byteLength(line + '\n', 'utf8');
        if (out.length > 0 && used + b > cap) { truncated = true; break; }
        out.push(line);
        used += b;
      }
      const endLine = out.length ? s + out.length - 1 : s - 1;
      if (endLine < allLines.length) truncated = true;
      return {
        ok: true,
        ptr: rec.ptr,
        toolName: rec.toolName,
        startLine: s,
        endLine,
        totalLines: allLines.length,
        totalBytes: rec.rawOutBytes,
        truncated,
        text: out.join('\n'),
      };
    },
    async grep(ptr, { pattern = '', contextLines = 2, maxHits = 50 } = {}) {
      const g = await this.get({ ptr });
      if (!g.ok) return g;
      const rec = g.record;
      const allLines = rec.rawOutput ? rec.rawOutput.split(/\r?\n/) : [];
      const needle = String(pattern || '').toLowerCase();
      const ctx = Math.max(0, Math.min(10, Number(contextLines) || 0));
      const lim = Math.max(1, Math.min(100, Number(maxHits) || 50));
      const hits = [];
      let totalHits = 0;
      for (let i = 0; i < allLines.length; i++) {
        if (!allLines[i].toLowerCase().includes(needle)) continue;
        totalHits++;
        if (hits.length < lim) {
          hits.push({
            line: i + 1,
            text: allLines[i],
            before: allLines.slice(Math.max(0, i - ctx), i),
            after: allLines.slice(i + 1, i + 1 + ctx),
          });
        }
      }
      return {
        ok: true,
        ptr: rec.ptr,
        toolName: rec.toolName,
        pattern,
        totalLines: allLines.length,
        totalHits,
        truncated: totalHits > hits.length,
        hits,
      };
    },
    async children(ptr, { onlyFailed = false } = {}) {
      const parsed = tryParseToolPtr(ptr);
      if (!parsed) return { ok: false, code: 'INVALID_TOOL_PTR', error: 'invalid tool ptr' };
      const parentRow = byPtr.get(parsed.basePtr) || null;
      const list = [...byPtr.values()]
        .filter((r) => {
          if (r.sessionId !== parsed.sessionId) return false;
          if (onlyFailed && r.ok) return false;
          if (r.parentCallId === parsed.callId || r.parentStorageCallId === parsed.callId) return true;
          if (parentRow && r.parentCallId && r.parentCallId === parentRow.providerCallId) {
            if (!parentRow.turnId || !r.turnId || r.turnId === parentRow.turnId) return true;
          }
          return false;
        })
        .sort((a, b) => (a.childSeq ?? 0) - (b.childSeq ?? 0));
      return { ok: true, count: list.length, children: list };
    },
    async search({ query = '', sessionId = null, toolName = null, onlyFailed = false, limit = 20 } = {}) {
      const q = String(query || '').toLowerCase().trim();
      const hits = [...byPtr.values()]
        .reverse()
        .filter((r) => {
          if (sessionId && r.sessionId !== sessionId) return false;
          if (toolName && r.toolName !== toolName) return false;
          if (onlyFailed && r.ok) return false;
          if (!q) return true;
          const hay = `${r.toolName} ${r.targetArgs} ${r.digestText} ${r.errorHead}`.toLowerCase();
          return hay.includes(q);
        })
        .slice(0, Math.max(1, Number(limit) || 20));
      return { ok: true, query, shardsScanned: 1, hits, tookMs: 0.1 };
    },
    async quota() {
      return { ok: true, mode: 'prune', evictedShards: [], freedBytes: 0, remainingTotalBytes: 0, remainingShards: 1, tookMs: 0.1 };
    },
    async stats() {
      let totalBytes = 0;
      for (const r of byPtr.values()) totalBytes += r.rawArgsBytes + r.rawOutBytes;
      return {
        ok: true,
        durable: false,
        backend: 'memory-stub',
        rootDir: ':memory:',
        activeShardId: currentMockShardId(),
        totalShards: 1,
        sealedShards: 0,
        totalRecords: byPtr.size,
        totalBytes,
        maxShardBytes: 256 * 1024 * 1024,
        prunedShardsCount: prunedShards.size,
        archivedShardsCount: 0,
        shards: [],
      };
    },
    // 测试辅助：模拟指定分卷被配额淘汰
    _markShardPruned(shardId) {
      prunedShards.add(String(shardId));
    },
  };
}

let _activeToolLogClient = null;

/**
 * 创建 Domain 5 客户端：优先直连 Rust agent-soul-kernel HTTP；仅在无内核时回退到单测内存桩。
 */
export function createToolLogClient({ getKernel = getActiveKernel, fallbackStub = null } = {}) {
  const stub = fallbackStub || createInMemoryToolLogStub();
  const resolveKernel = () => {
    try {
      const k = typeof getKernel === 'function' ? getKernel() : getKernel;
      const isUp = typeof k?.isReady === 'function' ? k.isReady() : (k?.ready !== false);
      return (k && typeof k.toolLogsPut === 'function' && isUp) ? k : null;
    } catch {
      return null;
    }
  };

  return {
    get isNative() { return Boolean(resolveKernel()); },
    get durable() { return Boolean(resolveKernel()); },
    async put(rec) {
      const k = resolveKernel();
      if (k) {
        const providerCallId = String((rec && (rec.providerCallId || rec.callId)) || '');
        const storageCallId = buildStableToolLogCallId(rec) || String((rec && rec.callId) || '');
        const kernelRec = {
          ...rec,
          ...(storageCallId ? { callId: storageCallId } : {}),
          ...(providerCallId ? { providerCallId } : {}),
        };
        const res = await k.toolLogsPut(kernelRec);
        if (res && res.ok) {
          return {
            durable: true,
            storageCallId,
            providerCallId: providerCallId || null,
            ...res,
          };
        }
        if (res && res.code) return res;
      }
      return stub.put(rec);
    },
    async get(query) {
      const k = resolveKernel();
      if (k) {
        const res = await k.toolLogsGet(query);
        if (res) return res;
      }
      return stub.get(query);
    },
    async slice(ptr, opts) {
      const k = resolveKernel();
      if (k) {
        const res = await k.toolLogsSlice({ ptr, ...(opts || {}) });
        if (res) return res;
      }
      return stub.slice(ptr, opts);
    },
    async grep(ptr, opts) {
      const k = resolveKernel();
      if (k) {
        const res = await k.toolLogsGrep({ ptr, ...(opts || {}) });
        if (res) return res;
      }
      return stub.grep(ptr, opts);
    },
    async children(ptr, opts) {
      const k = resolveKernel();
      if (k) {
        const res = await k.toolLogsChildren({ ptr, ...(opts || {}) });
        if (res) return res;
      }
      return stub.children(ptr, opts);
    },
    async search(query) {
      const k = resolveKernel();
      if (k) {
        const res = await k.toolLogsSearch(query);
        if (res) return res;
      }
      return stub.search(query);
    },
    async quota(policy) {
      const k = resolveKernel();
      if (k) {
        const res = await k.toolLogsQuota(policy);
        if (res) return res;
      }
      return stub.quota(policy);
    },
    async stats() {
      const k = resolveKernel();
      if (k) {
        const res = await k.toolLogsStats();
        if (res) return res;
      }
      return stub.stats();
    },
    _stub: stub,
  };
}

export function setActiveToolLogClient(client) {
  _activeToolLogClient = client || null;
}

export function getActiveToolLogClient() {
  if (!_activeToolLogClient) {
    _activeToolLogClient = createToolLogClient();
  }
  return _activeToolLogClient;
}

export { makeToolPtr, parseToolPtr, tryParseToolPtr, isToolPtr };
