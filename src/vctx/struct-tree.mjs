// src/vctx/struct-tree.mjs —— VCTX-100M 零 LLM 脱值路标结构树（静态 L3 槽③ + 动态 4,096 页分区骨架）。
//
// 核心契约：
//   1. 脱值路标硬规则：L1–L3 路标文本严禁写入具体配置数值、版本号、端口号、IP、百分比等，
//      只保留主题、文件名、符号名与精确 corpus:<id>#p=00001 门牌（从物理上根治看摘要瞎编）；
//   2. 双模式零 LLM 建树：
//      - 代码库模式：目录 + 轻量正则符号抽取毫秒级建树；
//      - 纯文本模式：< 5s 零 LLM 切 L1 页，按 content_hash 懒生成并缓存 L2/L3；
//   3. 静/动态 Prefix Cache 显式分离：
//      - 静态只读挂载（p_mut = 0）：L3 脱值骨架常驻槽 ③ index；
//      - 动态可变语料（p_mut <= 1/4096）：槽 ③ 仅放 4,096 页分区骨架，动态 L0/摘要一律入槽 ⑤ <runtime_tail>。

import crypto from 'node:crypto';
import fs from 'node:fs';
import path from 'node:path';
import { estimateSegmentedTokens } from '../llm/token-estimate.mjs';
import { fail, CODES } from '../db/errors.mjs';
import { assertValidCorpusId, makeCorpusPagePtr } from './corpus-ptr.mjs';
import { L0_PAGE_BYTES, redactCorpusText } from './corpus-pager.mjs';

export const L1_GROUP_PAGES = 16;          // 每 16 个 L0 页（32 KiB）归并为一个 L1 文本段
export const L2_MAX_CHILDREN = 16;         // 每个 L2 分支最多挂 16 个 L1 节点
export const L3_MAX_BRANCHES = 13;         // 顶层 L3 骨架最多 13 个主题分支
export const PARTITION_PAGES = 4096;       // 动态可变语料分区粒度：4,096 页（p_mut <= 1/4096）
export const TITLE_TIER_MAX_TOKENS = 50;   // 标题档上界
export const EXPAND_TIER_MAX_TOKENS = 200; // 展开档上界
export const MACRO_SINGLE_CAP_TOKENS = 2650;
export const MACRO_DUAL_CAP_TOKENS = 3450;

export const DEFAULT_INDEX_SCHEMA = 'vctx-struct-v1';
export const DEFAULT_MODEL_KEY = 'zero-llm';
export const DEFAULT_PRIVACY_POLICY_VERSION = 'vctx-privacy-v1';

/**
 * A8 统一复合缓存键：corpusId + contentHash + indexSchema + modelKey + frameContentHash + privacyPolicyVersion。
 */
export function buildVctxCacheKey({
  corpusId,
  contentHash = '',
  indexSchema = DEFAULT_INDEX_SCHEMA,
  modelKey = DEFAULT_MODEL_KEY,
  frameContentHash = '',
  privacyPolicyVersion = DEFAULT_PRIVACY_POLICY_VERSION,
} = {}) {
  const id = assertValidCorpusId(corpusId);
  const parts = {
    corpusId: id,
    contentHash: String(contentHash || ''),
    indexSchema: String(indexSchema || DEFAULT_INDEX_SCHEMA),
    modelKey: String(modelKey || DEFAULT_MODEL_KEY),
    frameContentHash: String(frameContentHash || ''),
    privacyPolicyVersion: String(privacyPolicyVersion || DEFAULT_PRIVACY_POLICY_VERSION),
  };
  // P1-1：使用规范 JSON 数组序列化替代 '|' 拼接，彻底消除跨字段分隔符碰撞
  const key = JSON.stringify([
    parts.corpusId,
    parts.contentHash,
    parts.indexSchema,
    parts.modelKey,
    parts.frameContentHash,
    parts.privacyPolicyVersion,
  ]);
  const keyHash = crypto.createHash('sha256').update(key, 'utf8').digest('hex').slice(0, 24);
  return { key, keyHash, parts };
}

/**
 * A8 L1–L3 结构化字段白名单：防止额外旁注、原始配置值或未审核字段混入路标节点。
 */
export const WAYPOINT_FIELD_WHITELIST = Object.freeze({
  1: Object.freeze(['id', 'level', 'groupKey', 'filePath', 'title', 'expand', 'symbols', 'symbolPtrs', 'topics', 'startPage', 'endPage', 'ptr']),
  2: Object.freeze(['id', 'level', 'title', 'topics', 'symbols', 'startPage', 'endPage', 'ptr', 'childIndices']),
  3: Object.freeze(['id', 'level', 'title', 'startPage', 'endPage', 'ptr', 'l2Indices']),
});

export function enforceWaypointFieldWhitelist(node) {
  if (!node || typeof node !== 'object') return node;
  const allow = WAYPOINT_FIELD_WHITELIST[node.level];
  if (!allow) return node;
  const out = {};
  for (const field of allow) {
    if (Object.prototype.hasOwnProperty.call(node, field)) {
      out[field] = node[field];
    }
  }
  return out;
}

const CODE_EXTENSIONS = new Set([
  '.js', '.mjs', '.cjs', '.ts', '.tsx', '.jsx',
  '.py', '.rs', '.go', '.java', '.kt', '.c', '.cc', '.cpp', '.h', '.hpp',
  '.cs', '.rb', '.php', '.swift', '.sh', '.sql', '.json', '.toml', '.yaml', '.yml',
]);

// ── 脱值路标净化器与硬断言检查 ──────────────────────────────────────────────────

// 合法的 corpus: 门牌片段在整体文本校验时允许存在（仅用于剥离门牌后检测正文是否泄露具体数值）
const CORPUS_PTR_TOKEN_RE = /\bcorpus:[A-Za-z0-9][A-Za-z0-9._-]{0,127}#(?:p=\d{1,8}|result=[a-f0-9]{8,64})\b/g;

// 具体数值检测模式（版本号、IP、端口、日期、时间、十六进制、配置值、百分比、独立数值与非 ASCII Unicode 数字）
const CONCRETE_VALUE_PATTERNS = [
  { name: 'version', re: /\bv?\d+\.\d+(?:\.\d+)?(?:-[A-Za-z0-9.]+)?\b/ },
  { name: 'ip_addr', re: /\b\d{1,3}(?:\.\d{1,3}){3}\b/ },
  { name: 'port_literal', re: /(?:\bport\s*[:=]?\s*\d{2,5}\b|:\d{2,5}\b)/i },
  { name: 'iso_date_or_time', re: /\b\d{4}[-/]\d{1,2}[-/]\d{1,2}\b|\b\d{1,2}:\d{2}(?::\d{2})?\b/ },
  { name: 'hex_literal', re: /\b0x[0-9a-fA-F]+\b/ },
  { name: 'config_assignment', re: /\b(?:port|timeout|limit|max|min|size|ttl|threshold|rate|ratio|version|interval|delay|budget|cap|retries|workers|threads|memory|disk|quota)\s*[:=]\s*["']?[^\s,;'"()]+["']?/i },
  { name: 'numeric_with_unit', re: /\b\d+(?:\.\d+)?\s*(?:%|ms|us|ns|sec|s|min|hr|h|bytes|B|KB|KiB|MB|MiB|GB|GiB|TB|tok|tokens|px|Hz|fps|rpm)\b/i },
  { name: 'standalone_number', re: /(?<![A-Za-z_])\d+(?:\.\d+)?(?![A-Za-z_])/ },
  { name: 'unicode_numeric', re: /(?:[\uFF10-\uFF19]|(?![0-9])[\p{Nd}\p{No}])/u },
];

/**
 * 将全角数字、全角标点与 Unicode 兼容字符折叠为标准形态，防止全角 ８０８０ / v２.３ 绕过脱值检测。
 */
function normalizeNumericFormsForCheck(text) {
  return String(text || '')
    .normalize('NFKC')
    .replace(/[\uFF10-\uFF19]/g, (ch) => String.fromCharCode(ch.charCodeAt(0) - 0xfee0))
    .replace(/\uFF0E/g, '.')
    .replace(/\uFF1A/g, ':')
    .replace(/\uFF1D/g, '=')
    .replace(/\uFF05/g, '%');
}

/**
 * 剥离文本中的合法 corpus: 门牌，仅保留路标描述正文供脱值检测。
 */
export function stripCorpusPtrs(text) {
  return String(text || '').replace(CORPUS_PTR_TOKEN_RE, ' ');
}

/**
 * 检查路标正文是否泄露了具体数值、版本号、端口号、IP、全角数字或配置字面值。
 * @param {string} text
 * @returns {{ clean: boolean, violations: Array<{ name: string, match: string }> }}
 */
export function inspectWaypointValueLeak(text) {
  const rawBody = stripCorpusPtrs(text);
  const body = normalizeNumericFormsForCheck(rawBody);
  const violations = [];
  for (const p of CONCRETE_VALUE_PATTERNS) {
    const target = p.name === 'unicode_numeric' ? rawBody : body;
    const m = p.re.exec(target);
    if (m) {
      violations.push({ name: p.name, match: m[0] });
    }
  }
  return {
    clean: violations.length === 0,
    violations,
  };
}

export function containsConcreteValue(text) {
  return !inspectWaypointValueLeak(text).clean;
}

export function assertDevaluedWaypoint(text) {
  const check = inspectWaypointValueLeak(text);
  if (!check.clean) {
    fail(
      CODES.INVALID_INPUT,
      'waypoint text leaks concrete numeric/config value: ' + check.violations.map((v) => v.name).join(', '),
      { violations: check.violations }
    );
  }
  return text;
}

/**
 * 脱值路标净化器：彻底剥离具体配置数值、版本号、端口号、IP、时间戳与独立数字，
 * 仅保留主题、模块名、文件名或符号名骨架。
 */
export function sanitizeWaypointLabel(rawText, { maxChars = 96, fallback = 'topic-section' } = {}) {
  let s = normalizeNumericFormsForCheck(redactCorpusText(String(rawText == null ? '' : rawText)).text);
  // 先去掉引号内配置字面量与 URL
  s = s
    .replace(/https?:\/\/\S+/gi, ' ')
    .replace(/\b(?:port|timeout|limit|max|min|size|ttl|threshold|rate|ratio|version|ver|interval|delay|budget|cap|retries|workers|threads|memory|disk|quota|host|endpoint)\s*[:=]\s*["']?[^\s,;'"()]+["']?/gi, ' ')
    .replace(/\bv?\d+\.\d+(?:\.\d+)?(?:-[A-Za-z0-9.]+)?\b/g, ' ')
    .replace(/\b\d{1,3}(?:\.\d{1,3}){3}(?::\d{1,5})?\b/g, ' ')
    .replace(/\b\d{4}[-/]\d{1,2}[-/]\d{1,2}(?:[T ]\d{1,2}:\d{2}(?::\d{2})?(?:\.\d+)?Z?)?\b/g, ' ')
    .replace(/\b\d{1,2}:\d{2}(?::\d{2})?\b/g, ' ')
    .replace(/:\d{2,5}\b/g, ' ')
    .replace(/\b0x[0-9a-fA-F]+\b/g, ' ')
    .replace(/\b\d+(?:\.\d+)?\s*(?:%|ms|us|ns|sec|s|min|hr|h|bytes|B|KB|KiB|MB|MiB|GB|GiB|TB|tok|tokens|px|Hz|fps|rpm)\b/gi, ' ')
    .replace(/(?<![A-Za-z_])\d+(?:\.\d+)?(?![A-Za-z_])/g, ' ')
    .replace(/(?:[\uFF10-\uFF19]|(?![0-9])[\p{Nd}\p{No}])+/gu, '')
    .replace(/["'`]/g, ' ')
    .replace(/[\r\n\t]+/g, ' ')
    .replace(/[|#*]+/g, ' ')
    .replace(/\s{2,}/g, ' ')
    .trim();

  // 兜底：若清理后仍有任何违规模式（例如紧贴符号的数字或兼容数字），再做一次兜底数字剥离
  if (containsConcreteValue(s)) {
    s = s.replace(/[\d\p{Nd}\p{No}]+/gu, '').replace(/\s{2,}/g, ' ').trim();
  }

  if (!s) return fallback;
  if (s.length > maxChars) {
    s = s.slice(0, maxChars).trim();
  }
  return s || fallback;
}

/**
 * 清洗文件名/相对路径用于路标展示：保留目录与主干名称，去除可能被视作版本号的纯数字段落。
 */
function sanitizePathForWaypoint(relPath) {
  const norm = String(relPath || '').replace(/\\/g, '/');
  if (!containsConcreteValue(norm)) return norm;
  const parts = norm.split('/').map((seg) => {
    const cleaned = seg
      .replace(/v?\d+\.\d+(?:\.\d+)?/gi, '')
      .replace(/(?<![A-Za-z_])\d+(?![A-Za-z_])/g, '')
      .replace(/[-_.]{2,}/g, '-')
      .replace(/^[-_.]+|[-_.]+$/g, '');
    return cleaned || 'segment';
  });
  const joined = parts.join('/');
  return containsConcreteValue(joined) ? sanitizeWaypointLabel(joined, { fallback: 'file-module' }) : joined;
}

function sanitizeSymbolName(name) {
  const raw = String(name || '').trim();
  if (!raw) return '';
  if (!containsConcreteValue(raw)) return raw;
  return sanitizeWaypointLabel(raw, { maxChars: 64, fallback: '' });
}

function trimToTokenBudget(text, maxTokens) {
  const s = String(text || '');
  if (estimateSegmentedTokens(s) <= maxTokens) return s;
  let lo = 0;
  let hi = s.length;
  while (lo < hi) {
    const mid = (lo + hi + 1) >> 1;
    if (estimateSegmentedTokens(s.slice(0, mid)) <= maxTokens) lo = mid;
    else hi = mid - 1;
  }
  return s.slice(0, lo).trim();
}

// ── 轻量正则符号抽取（零 LLM）────────────────────────────────────────────────────

const CODE_SYMBOL_PATTERNS = [
  /^\s*(?:export\s+(?:default\s+)?)?(?:async\s+)?function\s+([A-Za-z_$][A-Za-z0-9_$]*)/gm,
  /^\s*(?:export\s+(?:default\s+)?)?class\s+([A-Za-z_$][A-Za-z0-9_$]*)/gm,
  /^\s*export\s+(?:const|let|var)\s+([A-Za-z_$][A-Za-z0-9_$]*)/gm,
  /^\s*(?:export\s+)?(?:interface|type|enum)\s+([A-Za-z_$][A-Za-z0-9_$]*)/gm,
  /^\s*(?:async\s+)?def\s+([A-Za-z_][A-Za-z0-9_]*)\s*\(/gm,
  /^\s*(?:pub(?:\([^)]*\))?\s+)?(?:async\s+)?(?:fn|struct|enum|trait|mod)\s+([A-Za-z_][A-Za-z0-9_]*)/gm,
  /^\s*func\s+(?:\([^)]*\)\s+)?([A-Za-z_][A-Za-z0-9_]*)\s*\(/gm,
];

const MARKDOWN_HEADING_RE = /^\s{0,3}#{1,3}\s+(.{1,120})$/gm;
const STOP_WORDS = new Set([
  'the', 'and', 'for', 'with', 'from', 'that', 'this', 'into', 'when', 'where', 'which', 'will',
  'have', 'has', 'had', 'were', 'was', 'are', 'not', 'but', 'all', 'any', 'can', 'out', 'use',
  'true', 'false', 'null', 'undefined', 'return', 'const', 'let', 'var', 'function', 'async',
  'await', 'import', 'export', 'default', 'info', 'warn', 'debug', 'trace', 'line', 'log',
]);

function extractSymbolsFromCode(text, maxSymbols = 12) {
  const found = [];
  const seen = new Set();
  for (const re of CODE_SYMBOL_PATTERNS) {
    re.lastIndex = 0;
    let m;
    while ((m = re.exec(text)) !== null) {
      const sym = sanitizeSymbolName(m[1]);
      if (sym && !seen.has(sym)) {
        seen.add(sym);
        found.push({ name: sym, charOffset: m.index });
        if (found.length >= maxSymbols) return found;
      }
    }
  }
  return found;
}

function extractTopicsFromText(sampleText, maxTopics = 5) {
  const safe = sanitizeWaypointLabel(sampleText, { maxChars: 600, fallback: '' });
  // 1. 优先取 Markdown 标题或方括号模块标签 [module]
  const headings = [];
  MARKDOWN_HEADING_RE.lastIndex = 0;
  let m;
  while ((m = MARKDOWN_HEADING_RE.exec(sampleText)) !== null && headings.length < 2) {
    const clean = sanitizeWaypointLabel(m[1], { maxChars: 48, fallback: '' });
    if (clean) headings.push(clean);
  }
  if (headings.length > 0) return headings;

  // 2. 提取高频词作为零 LLM 主题词（英文词 + 中文词段）
  const freq = new Map();
  const tokens = safe.match(/[A-Za-z][A-Za-z_-]{2,24}|[\u4e00-\u9fff]{2,8}/g) || [];
  for (const tok of tokens) {
    const low = tok.toLowerCase();
    if (STOP_WORDS.has(low)) continue;
    if (containsConcreteValue(tok)) continue;
    freq.set(tok, (freq.get(tok) || 0) + 1);
  }
  const ranked = Array.from(freq.entries())
    .sort((a, b) => b[1] - a[1] || a[0].localeCompare(b[0]))
    .slice(0, maxTopics)
    .map(([w]) => w);

  return ranked.length > 0 ? ranked : ['text-segment'];
}

// ── 内容哈希（P1-1：全字节流式 SHA-256，任意 >8 MiB 文件 1 字节改写 100% 失效缓存）────

function computeCorpusContentHash(entry) {
  const h = crypto.createHash('sha256');
  h.update(`corpus:${entry.corpusId}|bytes:${entry.totalBytes}|pages:${entry.totalPages}\n`);

  const buf = Buffer.allocUnsafe(256 * 1024);
  for (const f of entry.files) {
    h.update(`file:${f.relPath}|${f.size}\n`);
    if (f.size <= 0) continue;
    const fd = fs.openSync(f.absPath, 'r');
    try {
      let pos = 0;
      while (pos < f.size) {
        const n = fs.readSync(fd, buf, 0, Math.min(buf.length, f.size - pos), pos);
        if (n <= 0) break;
        h.update(buf.subarray(0, n));
        pos += n;
      }
    } finally {
      fs.closeSync(fd);
    }
  }
  return h.digest('hex').slice(0, 32);
}

// ── 检测代码库模式 vs 纯文本模式 ─────────────────────────────────────────────────

function detectCorpusMode(entry, explicitMode) {
  if (explicitMode === 'code' || explicitMode === 'text') return explicitMode;
  if (!entry.files.length) return 'text';
  let codeCount = 0;
  for (const f of entry.files) {
    const ext = path.extname(f.relPath).toLowerCase();
    if (CODE_EXTENSIONS.has(ext)) codeCount += 1;
  }
  return (codeCount / entry.files.length) >= 0.5 ? 'code' : 'text';
}

// ── 懒缓存（内存 + 可选磁盘）────────────────────────────────────────────────────

const MEMORY_UPPER_CACHE = new Map();

function computeUpperCacheDigest(cacheKey, l2, l3) {
  return crypto
    .createHash('sha256')
    .update(JSON.stringify({ cacheKey, l2, l3 }), 'utf8')
    .digest('hex');
}

function validateLoadedUpperNodes(nodes, expectedLevel) {
  if (!Array.isArray(nodes)) return false;
  for (const n of nodes) {
    if (!n || typeof n !== 'object' || n.level !== expectedLevel) return false;
    if (typeof n.title !== 'string' || !inspectWaypointValueLeak(n.title).clean) return false;
    if (Array.isArray(n.topics)) {
      for (const t of n.topics) {
        if (typeof t !== 'string' || !inspectWaypointValueLeak(t).clean) return false;
      }
    }
    if (Array.isArray(n.symbols)) {
      for (const s of n.symbols) {
        if (typeof s !== 'string' || !inspectWaypointValueLeak(s).clean) return false;
      }
    }
  }
  return true;
}

function readUpperCache(cacheDir, corpusId, cacheKeyObj) {
  const key = cacheKeyObj.key;
  if (MEMORY_UPPER_CACHE.has(key)) {
    return { hit: true, source: 'memory', data: MEMORY_UPPER_CACHE.get(key), corruptCacheRejected: false };
  }
  if (cacheDir) {
    const file = path.join(cacheDir, `${corpusId}-${cacheKeyObj.keyHash}.tree.json`);
    if (fs.existsSync(file)) {
      try {
        const data = JSON.parse(fs.readFileSync(file, 'utf8'));
        const expectedHex = typeof data?.integritySha256 === 'string' ? data.integritySha256 : '';
        if (
          data
          && data.cacheKey === key
          && /^[a-f0-9]{64}$/.test(expectedHex)
        ) {
          const actualHex = computeUpperCacheDigest(data.cacheKey, data.l2, data.l3);
          const digestMatch = crypto.timingSafeEqual(
            Buffer.from(expectedHex, 'hex'),
            Buffer.from(actualHex, 'hex')
          );
          if (
            digestMatch
            && validateLoadedUpperNodes(data.l2, 2)
            && validateLoadedUpperNodes(data.l3, 3)
          ) {
            MEMORY_UPPER_CACHE.set(key, data);
            return { hit: true, source: 'disk', data, corruptCacheRejected: false };
          }
        }
        // P1-4 fail-closed：摘要不匹配或脱值检验未通过，立即丢弃并删除损坏缓存文件
        try { fs.rmSync(file, { force: true }); } catch {}
        return { hit: false, source: null, data: null, corruptCacheRejected: true };
      } catch {
        try { fs.rmSync(file, { force: true }); } catch {}
        return { hit: false, source: null, data: null, corruptCacheRejected: true };
      }
    }
  }
  return { hit: false, source: null, data: null, corruptCacheRejected: false };
}

function writeUpperCache(cacheDir, corpusId, cacheKeyObj, data) {
  const key = cacheKeyObj.key;
  const payload = {
    ...data,
    integritySha256: computeUpperCacheDigest(key, data.l2, data.l3),
  };
  MEMORY_UPPER_CACHE.set(key, payload);
  if (cacheDir) {
    fs.mkdirSync(cacheDir, { recursive: true });
    const file = path.join(cacheDir, `${corpusId}-${cacheKeyObj.keyHash}.tree.json`);
    const tmp = `${file}.${process.pid}.${crypto.randomBytes(3).toString('hex')}.tmp`;
    fs.writeFileSync(tmp, JSON.stringify(payload), 'utf8');
    fs.renameSync(tmp, file);
  }
}

export function clearStructTreeCache() {
  MEMORY_UPPER_CACHE.clear();
}

// ── L1 构建：代码模式 / 纯文本模式 ───────────────────────────────────────────────

function buildCodeL1Nodes(entry) {
  const nodes = [];
  const MAX_READ_PER_FILE = 64 * 1024;
  for (let i = 0; i < entry.files.length; i++) {
    const f = entry.files[i];
    const startPage = Math.floor(f.byteStart / entry.pageSize) + 1;
    const endPage = Math.max(startPage, Math.ceil(Math.max(f.byteEnd, f.byteStart + 1) / entry.pageSize));
    let symbols = [];
    let topics = [];
    if (f.size > 0) {
      const fd = fs.openSync(f.absPath, 'r');
      try {
        const readLen = Math.min(f.size, MAX_READ_PER_FILE);
        const buf = Buffer.allocUnsafe(readLen);
        const n = fs.readSync(fd, buf, 0, readLen, 0);
        const text = redactCorpusText(buf.subarray(0, n).toString('utf8')).text;
        symbols = extractSymbolsFromCode(text, 10).map((s) => ({
          name: s.name,
          ptr: makeCorpusPagePtr(entry.corpusId, Math.floor((f.byteStart + s.charOffset) / entry.pageSize) + 1),
        }));
        if (symbols.length === 0) {
          topics = extractTopicsFromText(text, 4);
        }
      } finally {
        fs.closeSync(fd);
      }
    }

    const safeRel = sanitizePathForWaypoint(f.relPath);
    const dirName = path.posix.dirname(safeRel);
    const groupKey = dirName === '.' ? 'root' : dirName.split('/')[0];
    const titleBase = symbols.length > 0
      ? `${safeRel} [${symbols.slice(0, 4).map((s) => s.name).join(', ')}]`
      : `${safeRel} [${(topics.length ? topics : ['module']).slice(0, 3).join(', ')}]`;
    const title = trimToTokenBudget(sanitizeWaypointLabel(titleBase, { maxChars: 120, fallback: 'code-module' }), TITLE_TIER_MAX_TOKENS);
    const expandBase = symbols.length > 0
      ? `module ${safeRel} symbols: ${symbols.map((s) => s.name).join(', ')}`
      : `module ${safeRel} topics: ${(topics.length ? topics : ['source']).join(', ')}`;
    const expand = trimToTokenBudget(sanitizeWaypointLabel(expandBase, { maxChars: 360, fallback: 'code-module' }), EXPAND_TIER_MAX_TOKENS);

    nodes.push({
      id: `L1-${i + 1}`,
      level: 1,
      groupKey: sanitizeWaypointLabel(groupKey, { maxChars: 48, fallback: 'root' }),
      filePath: safeRel,
      title,
      expand,
      symbols: symbols.map((s) => s.name),
      symbolPtrs: symbols,
      topics,
      startPage,
      endPage,
      ptr: makeCorpusPagePtr(entry.corpusId, startPage),
    });
  }
  return nodes;
}

function buildTextL1Nodes(entry, groupPages = L1_GROUP_PAGES) {
  const nodes = [];
  if (entry.totalPages === 0 || entry.files.length === 0) return nodes;

  const spanPages = Math.max(1, Math.floor(Number(groupPages) || L1_GROUP_PAGES));
  const totalL1 = Math.ceil(entry.totalPages / spanPages);
  // 打开所有文件句柄映射（单文件仅 1 次 open），对每个 L1 段仅采样前 512 B 抽取脱值主题词（100 MiB < 60 ms）
  const sampleBuf = Buffer.allocUnsafe(512);
  const fds = entry.files.map((f) => fs.openSync(f.absPath, 'r'));

  try {
    let fileIdx = 0;
    for (let seg = 0; seg < totalL1; seg++) {
      const startPage = seg * spanPages + 1;
      const endPage = Math.min(entry.totalPages, startPage + spanPages - 1);
      const byteOffset = (startPage - 1) * entry.pageSize;

      while (fileIdx + 1 < entry.files.length && entry.files[fileIdx].byteEnd <= byteOffset) {
        fileIdx += 1;
      }
      const f = entry.files[fileIdx];
      const localOffset = Math.max(0, byteOffset - f.byteStart);
      const toRead = Math.min(sampleBuf.length, Math.max(0, f.size - localOffset));
      let sampleText = '';
      if (toRead > 0) {
        const n = fs.readSync(fds[fileIdx], sampleBuf, 0, toRead, localOffset);
        sampleText = sampleBuf.subarray(0, n).toString('utf8');
      }

      const topics = extractTopicsFromText(sampleText, 4);
      const safeFile = sanitizePathForWaypoint(f.relPath);
      const groupKey = topics[0] || safeFile;
      const title = trimToTokenBudget(
        sanitizeWaypointLabel(`${safeFile} · ${topics.join(' / ')}`, { maxChars: 110, fallback: 'text-section' }),
        TITLE_TIER_MAX_TOKENS
      );
      const expand = trimToTokenBudget(
        sanitizeWaypointLabel(`section ${safeFile} topics: ${topics.join(', ')}`, { maxChars: 320, fallback: 'text-section' }),
        EXPAND_TIER_MAX_TOKENS
      );

      nodes.push({
        id: `L1-${seg + 1}`,
        level: 1,
        groupKey: sanitizeWaypointLabel(groupKey, { maxChars: 48, fallback: 'section' }),
        filePath: safeFile,
        title,
        expand,
        symbols: [],
        symbolPtrs: [],
        topics,
        startPage,
        endPage,
        ptr: makeCorpusPagePtr(entry.corpusId, startPage),
      });
    }
  } finally {
    for (const fd of fds) {
      try { fs.closeSync(fd); } catch {}
    }
  }
  return nodes;
}

// ── 由 L1 聚合生成脱值 L2 / L3（零 LLM）──────────────────────────────────────────

function buildUpperLevelsFromL1(corpusId, l1Nodes) {
  if (!l1Nodes.length) {
    return { l2: [], l3: [] };
  }

  // L2：每最多 16 个 L1 聚合为一个 L2 节点，总数控在 200 以内
  const targetGroupSize = Math.max(L2_MAX_CHILDREN, Math.ceil(l1Nodes.length / 200));
  const l2 = [];
  for (let i = 0; i < l1Nodes.length; i += targetGroupSize) {
    const chunk = l1Nodes.slice(i, i + targetGroupSize);
    const topicFreq = new Map();
    const symbolSample = [];
    for (const n of chunk) {
      for (const t of (n.topics || [])) topicFreq.set(t, (topicFreq.get(t) || 0) + 1);
      for (const sym of (n.symbols || [])) {
        if (symbolSample.length < 6 && !symbolSample.includes(sym)) symbolSample.push(sym);
      }
    }
    const topTopics = Array.from(topicFreq.entries())
      .sort((a, b) => b[1] - a[1] || a[0].localeCompare(b[0]))
      .slice(0, 4)
      .map(([k]) => k);
    const labelParts = symbolSample.length > 0
      ? [chunk[0].groupKey, ...symbolSample.slice(0, 4)]
      : [chunk[0].groupKey, ...topTopics];
    const title = trimToTokenBudget(
      sanitizeWaypointLabel(labelParts.filter(Boolean).join(' · '), { maxChars: 110, fallback: 'branch-group' }),
      TITLE_TIER_MAX_TOKENS
    );
    l2.push({
      id: `L2-${l2.length + 1}`,
      level: 2,
      title,
      topics: topTopics,
      symbols: symbolSample,
      startPage: chunk[0].startPage,
      endPage: chunk[chunk.length - 1].endPage,
      ptr: makeCorpusPagePtr(corpusId, chunk[0].startPage),
      childIndices: chunk.map((_, idx) => i + idx),
    });
  }

  // L3：最多 13 个顶层分支（每分支挂 <= 16 个 L2）
  const l3BranchSize = Math.max(1, Math.ceil(l2.length / L3_MAX_BRANCHES));
  const l3 = [];
  for (let i = 0; i < l2.length; i += l3BranchSize) {
    const chunk = l2.slice(i, i + l3BranchSize);
    const keywords = [];
    for (const n of chunk) {
      for (const s of [...(n.symbols || []), ...(n.topics || [])]) {
        if (keywords.length < 5 && !keywords.includes(s)) keywords.push(s);
      }
    }
    const title = trimToTokenBudget(
      sanitizeWaypointLabel(keywords.join(' · ') || chunk[0].title, { maxChars: 96, fallback: 'root-branch' }),
      TITLE_TIER_MAX_TOKENS
    );
    l3.push({
      id: `L3-${l3.length + 1}`,
      level: 3,
      title,
      startPage: chunk[0].startPage,
      endPage: chunk[chunk.length - 1].endPage,
      ptr: makeCorpusPagePtr(corpusId, chunk[0].startPage),
      l2Indices: chunk.map((_, idx) => i + idx),
    });
  }

  return {
    l2: l2.map(enforceWaypointFieldWhitelist),
    l3: l3.map(enforceWaypointFieldWhitelist),
  };
}

// ── StructTree 主类 ────────────────────────────────────────────────────────────

export class CorpusStructTree {
  constructor({
    corpusId,
    mode,
    mutability = 'static',
    contentHash,
    indexSchema = DEFAULT_INDEX_SCHEMA,
    modelKey = DEFAULT_MODEL_KEY,
    frameContentHash = '',
    privacyPolicyVersion = DEFAULT_PRIVACY_POLICY_VERSION,
    totalPages,
    pageSize = L0_PAGE_BYTES,
    l1Nodes = [],
    cacheDir = null,
    buildMs = 0,
    lazyUpperLevels = true,
  }) {
    this.corpusId = assertValidCorpusId(corpusId);
    this.mode = mode;
    this.mutability = mutability === 'dynamic' ? 'dynamic' : 'static';
    this.contentHash = String(contentHash || '');
    this.indexSchema = String(indexSchema || DEFAULT_INDEX_SCHEMA);
    this.modelKey = String(modelKey || DEFAULT_MODEL_KEY);
    this.frameContentHash = String(frameContentHash || '');
    this.privacyPolicyVersion = String(privacyPolicyVersion || DEFAULT_PRIVACY_POLICY_VERSION);
    this._cacheKeyObj = buildVctxCacheKey({
      corpusId: this.corpusId,
      contentHash: this.contentHash,
      indexSchema: this.indexSchema,
      modelKey: this.modelKey,
      frameContentHash: this.frameContentHash,
      privacyPolicyVersion: this.privacyPolicyVersion,
    });
    this.cacheKey = this._cacheKeyObj.key;
    this.cacheKeyHash = this._cacheKeyObj.keyHash;
    this.totalPages = Math.max(0, Math.floor(Number(totalPages) || 0));
    this.pageSize = pageSize;
    this.l1 = l1Nodes.map(enforceWaypointFieldWhitelist);
    this.cacheDir = cacheDir;
    this.buildMs = buildMs;

    this._l2 = null;
    this._l3 = null;
    this._upperBuildCount = 0;
    this._upperCacheHits = 0;
    this._corruptCacheRejected = 0;
    this._dynamicTailItems = [];
    this._partitionCount = Math.max(1, Math.ceil(Math.max(1, this.totalPages) / PARTITION_PAGES));
    this._slot3Mutations = 0;

    if (!lazyUpperLevels || this.mode === 'code') {
      this._ensureUpperLevels();
    }
  }

  get hasUpperLevelsBuilt() {
    return this._l2 !== null && this._l3 !== null;
  }

  get upperBuildCount() {
    return this._upperBuildCount;
  }

  get upperCacheHits() {
    return this._upperCacheHits;
  }

  get corruptCacheRejected() {
    return this._corruptCacheRejected;
  }

  _ensureUpperLevels() {
    if (this._l2 !== null && this._l3 !== null) {
      this._upperCacheHits += 1;
      return { cacheHit: true, source: 'instance', cacheKey: this.cacheKey, corruptCacheRejected: false };
    }
    const cached = readUpperCache(this.cacheDir, this.corpusId, this._cacheKeyObj);
    if (cached.corruptCacheRejected) {
      this._corruptCacheRejected += 1;
    }
    if (cached.hit && cached.data) {
      this._l2 = (cached.data.l2 || []).map(enforceWaypointFieldWhitelist);
      this._l3 = (cached.data.l3 || []).map(enforceWaypointFieldWhitelist);
      this._upperCacheHits += 1;
      return { cacheHit: true, source: cached.source, cacheKey: this.cacheKey, corruptCacheRejected: false };
    }
    const built = buildUpperLevelsFromL1(this.corpusId, this.l1);
    this._l2 = built.l2;
    this._l3 = built.l3;
    this._upperBuildCount += 1;
    writeUpperCache(this.cacheDir, this.corpusId, this._cacheKeyObj, {
      corpusId: this.corpusId,
      contentHash: this.contentHash,
      cacheKey: this.cacheKey,
      cacheKeyParts: this._cacheKeyObj.parts,
      l2: this._l2,
      l3: this._l3,
    });
    return {
      cacheHit: false,
      source: 'computed',
      cacheKey: this.cacheKey,
      corruptCacheRejected: Boolean(cached.corruptCacheRejected),
    };
  }

  getL1() {
    return this.l1;
  }

  getL2() {
    const meta = this._ensureUpperLevels();
    return { nodes: this._l2, ...meta };
  }

  getL3() {
    const meta = this._ensureUpperLevels();
    return { nodes: this._l3, ...meta };
  }

  /**
   * 生成放进槽 ③ index 的脱值骨架：
   * - 静态只读挂载：常驻 L3 骨架（p_mut = 0）；
   * - 动态可变语料：仅放 4,096 页分区骨架（p_mut <= 1/4096），避免高频破坏 Prefix Cache。
   */
  getSlot3Skeleton() {
    if (this.mutability === 'static') {
      this._ensureUpperLevels();
      const lines = this._l3.map((n) => `- ${n.title} [${n.ptr}]`);
      const text = lines.join('\n');
      const hash = crypto.createHash('sha256').update(text, 'utf8').digest('hex').slice(0, 16);
      return {
        slot: 3,
        kind: 'static_l3',
        mutability: 'static',
        pMut: 0,
        skeletonHash: hash,
        tokens: estimateSegmentedTokens(text),
        nodes: this._l3,
        text,
      };
    }

    const partitions = [];
    for (let i = 0; i < this._partitionCount; i++) {
      const startPage = i * PARTITION_PAGES + 1;
      const ptr = makeCorpusPagePtr(this.corpusId, startPage);
      partitions.push({
        partitionIndex: i,
        label: 'partition-segment',
        ptr,
      });
    }
    const text = partitions.map((p) => `- ${p.label} [${p.ptr}]`).join('\n');
    const hash = crypto.createHash('sha256').update(text, 'utf8').digest('hex').slice(0, 16);
    return {
      slot: 3,
      kind: 'dynamic_partition_skeleton',
      mutability: 'dynamic',
      partitionPages: PARTITION_PAGES,
      partitionCount: this._partitionCount,
      pMut: 1 / PARTITION_PAGES,
      slot3Mutations: this._slot3Mutations,
      skeletonHash: hash,
      tokens: estimateSegmentedTokens(text),
      partitions,
      text,
    };
  }

  /**
   * 动态语料追加页写入：
   * - 任何动态摘要与换入 L0 一律落槽 ⑤ `<runtime_tail>`（slot: 5）；
   * - 槽 ③ 分区骨架仅当跨过 4,096 页分区边界时才发生变更（p_mut <= 1/4096）。
   */
  recordDynamicAppend(addedPages = 1, rawTopic = 'dynamic-update') {
    const delta = Math.max(1, Math.floor(Number(addedPages) || 1));
    const prevPartitions = this._partitionCount;
    const prevTotal = this.totalPages;
    this.totalPages += delta;
    this._partitionCount = Math.max(1, Math.ceil(Math.max(1, this.totalPages) / PARTITION_PAGES));
    const slot3Changed = this._partitionCount !== prevPartitions;
    if (slot3Changed) this._slot3Mutations += 1;

    const tailEntry = {
      slot: 5,
      container: '<runtime_tail>',
      topic: sanitizeWaypointLabel(rawTopic, { maxChars: 80, fallback: 'dynamic-update' }),
      ptr: makeCorpusPagePtr(this.corpusId, prevTotal + 1),
      slot3Changed,
    };
    this._dynamicTailItems.push(tailEntry);
    return tailEntry;
  }

  getDynamicRuntimeTail() {
    return {
      slot: 5,
      container: '<runtime_tail>',
      items: this._dynamicTailItems.slice(),
    };
  }

  /**
   * 宏观提问单轮打包脱值路标（标题档 <= 50 tok + 最多 2 个展开档 <= 200 tok）。
   * 单分支上界 <= 2,650 tok；跨双分支上界 <= 3,450 tok。
   */
  packMacroNavigation(query, { branches = 1 } = {}) {
    const upperMeta = this._ensureUpperLevels();
    const wantBranches = branches >= 2 ? 2 : 1;
    const capTokens = wantBranches === 2 ? MACRO_DUAL_CAP_TOKENS : MACRO_SINGLE_CAP_TOKENS;
    const qTerms = sanitizeWaypointLabel(query, { maxChars: 160, fallback: '' })
      .toLowerCase()
      .split(/\s+/)
      .filter((w) => w.length >= 2);

    const scoreNode = (node) => {
      if (!qTerms.length) return 1;
      const hay = `${node.title} ${(node.symbols || []).join(' ')} ${(node.topics || []).join(' ')}`.toLowerCase();
      let score = 0;
      for (const term of qTerms) {
        if (hay.includes(term)) score += 1;
      }
      return score;
    };

    const rankedL3 = this._l3
      .map((n, idx) => ({ node: n, idx, score: scoreNode(n) }))
      .sort((a, b) => b.score - a.score || a.idx - b.idx);

    const chosenL3 = rankedL3.slice(0, wantBranches).map((x) => x.node);
    const selectedL2 = [];
    const selectedL1 = [];

    for (const l3Node of chosenL3) {
      const l2Candidates = (l3Node.l2Indices || [])
        .map((i) => this._l2[i])
        .filter(Boolean)
        .slice(0, L2_MAX_CHILDREN);
      for (const n2 of l2Candidates) selectedL2.push(n2);
      const bestL2 = l2Candidates
        .map((n, idx) => ({ node: n, idx, score: scoreNode(n) }))
        .sort((a, b) => b.score - a.score || a.idx - b.idx)[0];
      if (bestL2) {
        const l1Candidates = (bestL2.node.childIndices || [])
          .map((i) => this.l1[i])
          .filter(Boolean)
          .slice(0, L2_MAX_CHILDREN);
        for (const n1 of l1Candidates) selectedL1.push(n1);
      }
    }

    const expandedL1 = selectedL1
      .map((n, idx) => ({ node: n, idx, score: scoreNode(n) }))
      .sort((a, b) => b.score - a.score || a.idx - b.idx)
      .slice(0, 2)
      .map((x) => x.node);

    const lines = [];
    for (const n of this._l3) lines.push(`[L3] ${n.title} (${n.ptr})`);
    for (const n of selectedL2) lines.push(`[L2] ${n.title} (${n.ptr})`);
    for (const n of selectedL1) lines.push(`[L1] ${n.title} (${n.ptr})`);
    for (const n of expandedL1) lines.push(`[L1-EXPAND] ${n.expand} (${n.ptr})`);

    // 严格遵守单/双分支导航 token 上界
    const packedLines = [];
    let usedTokens = 0;
    for (const ln of lines) {
      const t = estimateSegmentedTokens(ln);
      if (usedTokens + t > capTokens) break;
      packedLines.push(ln);
      usedTokens += t;
    }

    const text = packedLines.join('\n');
    // 硬校验：除 corpus: 门牌外绝不泄露具体数值
    assertDevaluedWaypoint(text);

    return {
      slot: 5,
      branches: wantBranches,
      capTokens,
      tokens: estimateSegmentedTokens(text),
      cacheHit: upperMeta.cacheHit,
      l3Count: this._l3.length,
      l2Count: selectedL2.length,
      l1Count: selectedL1.length,
      expandedCount: expandedL1.length,
      text,
    };
  }
}

/**
 * 零 LLM 构建结构树入口：
 * - 代码库：目录 + 轻量正则符号抽取毫秒级建树；
 * - 纯文本：< 5s 切 L1 页并按 content_hash 懒缓存 L2/L3。
 */
export function buildStructTree(pager, corpusId, opts = {}) {
  const id = assertValidCorpusId(corpusId);
  const entry = pager && typeof pager.getCorpus === 'function' ? pager.getCorpus(id) : null;
  if (!entry) {
    fail(CODES.INVALID_INPUT, 'corpus must be mounted in pager before building struct tree: ' + id, { corpusId: id });
  }
  const t0 = performance.now();
  const mode = detectCorpusMode(entry, opts.mode);
  const contentHash = computeCorpusContentHash(entry);
  const l1Nodes = mode === 'code'
    ? buildCodeL1Nodes(entry)
    : buildTextL1Nodes(entry, opts.l1GroupPages ?? L1_GROUP_PAGES);
  const buildMs = Math.round((performance.now() - t0) * 100) / 100;

  return new CorpusStructTree({
    corpusId: id,
    mode,
    mutability: opts.mutability || 'static',
    contentHash,
    indexSchema: opts.indexSchema || DEFAULT_INDEX_SCHEMA,
    modelKey: opts.modelKey || DEFAULT_MODEL_KEY,
    frameContentHash: opts.frameContentHash || '',
    privacyPolicyVersion: opts.privacyPolicyVersion || DEFAULT_PRIVACY_POLICY_VERSION,
    totalPages: entry.totalPages,
    pageSize: entry.pageSize,
    l1Nodes,
    cacheDir: opts.cacheDir || null,
    buildMs,
    lazyUpperLevels: opts.lazyUpperLevels !== undefined ? Boolean(opts.lazyUpperLevels) : (mode === 'text'),
  });
}

export default {
  L1_GROUP_PAGES,
  L2_MAX_CHILDREN,
  L3_MAX_BRANCHES,
  PARTITION_PAGES,
  TITLE_TIER_MAX_TOKENS,
  EXPAND_TIER_MAX_TOKENS,
  MACRO_SINGLE_CAP_TOKENS,
  MACRO_DUAL_CAP_TOKENS,
  DEFAULT_INDEX_SCHEMA,
  DEFAULT_MODEL_KEY,
  DEFAULT_PRIVACY_POLICY_VERSION,
  WAYPOINT_FIELD_WHITELIST,
  buildVctxCacheKey,
  enforceWaypointFieldWhitelist,
  stripCorpusPtrs,
  inspectWaypointValueLeak,
  containsConcreteValue,
  assertDevaluedWaypoint,
  sanitizeWaypointLabel,
  clearStructTreeCache,
  CorpusStructTree,
  buildStructTree,
};
