// src/db/echo-tool-compact.mjs —— Layer 0 工具输出确定性压缩器 & 强符号轻量副表（0 LLM，只追加零删除）
// =================================================================================================
// 设计铁律：
//   1. 原始工具帧 100% 原样保留在 echo_words，绝不 DELETE / UPDATE；
//   2. 确定性识别并压缩 4 大工具族（shell / read_file / search_grep / web_http），保留 toolPtr 供随时原样回读；
//   3. 向量化管线跳过工具帧（不占对话句窗向量空间），改为向轻量副表 tool_symbol_index 写入强符号索引，
//      检索强符号且对话帧稀缺时，可沿 tool_symbol_index 回溯同会话后 12 帧（seq+1..seq+12）真实对话讨论！

import path from 'node:path';
import { createHash } from 'node:crypto';
import { makePtr } from './ptr.mjs';

export const TOOL_FAMILIES = Object.freeze({
  SHELL: 'shell',
  READ_FILE: 'read_file',
  SEARCH_GREP: 'search_grep',
  WEB_HTTP: 'web_http',
  GENERIC: 'generic_tool',
});

const TOOL_ROLES = new Set(['tool', 'tool_result', 'tool_call', 'function', 'function_response']);
const TOOL_KINDS = new Set(['tool', 'tool_result', 'tool_call', 'tool_output', 'command_output']);

export const TOOL_REF_RE = /^\[TOOL_REF\s+/;

const SHELL_MARKER_RE = /(?:^|\n)\s*(?:Command exited with code\s+-?\d+|Exit code:\s*-?\d+|PS\s+[A-Za-z]:\\|\$\s+\w+|Running command:|stderr:|stdout:|Command output:|\[exit=\d+\])/i;
const READ_FILE_MARKER_RE = /(?:^|\n)\s*(?:Showing lines\s+\d+-\d+\s+of\s+\d+|File:\s+[^\n]+\.(?:mjs|cjs|js|ts|tsx|py|rs|json|md|sql|toml|yaml|yml)|^\s*1:\s+.+\n\s*2:\s+.+\n\s*3:\s+)/im;
const SEARCH_GREP_MARKER_RE = /(?:^|\n)\s*(?:Found\s+\d+\s+results?|Showing\s+\d+\s+matches?|Matching files:|The following files were found|[A-Za-z0-9_./-]+\.[a-z]{1,5}:\d+:\s*[^\n]+\n[A-Za-z0-9_./-]+\.[a-z]{1,5}:\d+:)/im;
const WEB_HTTP_MARKER_RE = /(?:^|\n)\s*(?:HTTP\/[12](?:\.\d)?\s+[1-5]\d{2}|Status:\s*[1-5]\d{2}|Content-Type:\s*(?:application\/json|text\/html)|<!DOCTYPE\s+html|<html[\s>]|"statusCode"\s*:\s*[1-5]\d{2})/i;

const SYMBOL_EXTRACTORS = [
  /\bE(?:CONNREFUSED|TIMEDOUT|NOENT|ADDRINUSE|PIPE|RESET|ACCESS|ACCES|PERM|BUSY|EXIST|AGAIN|NOTFOUND|HOSTUNREACH|CONNRESET|AI_AGAIN|[A-Z]{4,})\b/g,
  /\b[A-Z][A-Z0-9]*(?:_[A-Z0-9]+)+\b/g,
  /\/api\/[A-Za-z0-9/_-]+/g,
  /\b[A-Za-z0-9._-]+\.(?:mjs|cjs|js|ts|tsx|jsx|json|sqlite|sql|md|rs|py|toml|yaml|yml|html|css|sh|ps1)\b/gi,
  /\bv\d+(?:\.\d+){1,3}(?:-[A-Za-z0-9._-]+)?\b/gi,
  /\b[a-z][a-z0-9]*(?:_[a-z0-9]+)+\b/g,
  /\b(?:[a-z]+[A-Z][A-Za-z0-9]{2,}|[A-Z][a-z]+[A-Z][A-Za-z0-9]{2,})\b/g,
];

const IGNORE_TOOL_SYMBOLS = new Set([
  'undefined', 'null', 'true', 'false', 'object', 'string', 'number', 'boolean',
  'function', 'return', 'const', 'async', 'await', 'error', 'stderr', 'stdout',
  'content_type', 'user_agent', 'cache_control', 'node_modules', 'package.json',
]);

function normalizeLine(line) {
  return String(line || '').replace(/\s+/g, ' ').trim();
}

function tableExists(db, tableName) {
  if (!db) return false;
  try {
    const row = db
      .prepare("SELECT name FROM sqlite_master WHERE type = 'table' AND name = ?")
      .get(tableName);
    return Boolean(row && row.name === tableName);
  } catch {
    return false;
  }
}

/**
 * 判断一条 echo_words 行或文本是否属于工具帧（用于向量化跳过与压缩索引）。
 */
export function isToolFrame(rowOrText) {
  if (!rowOrText) return false;
  if (typeof rowOrText === 'object') {
    const role = String(rowOrText.role || '').trim().toLowerCase();
    const kind = String(rowOrText.kind || '').trim().toLowerCase();
    if (TOOL_ROLES.has(role) || TOOL_KINDS.has(kind)) return true;
    if (role === 'system' || kind === 'system') return true;
    const text = String(rowOrText.text || '');
    if (TOOL_REF_RE.test(text.trimStart())) return true;
    if (text.length < 180) return false;
    return detectToolFamily(text, rowOrText.toolName) !== null;
  }
  const text = String(rowOrText);
  if (TOOL_REF_RE.test(text.trimStart())) return true;
  if (text.length < 180) return false;
  return detectToolFamily(text, null) !== null;
}

/**
 * 统一非对话噪音帧判定（供建窗/建图复用）：
 *   覆盖 content_class 非 dialogue、系统/工具帧、[TOOL_REF 指针占位行与工具调用轨迹。
 */
export function isNonDialogueNoiseFrame(rowOrText) {
  if (!rowOrText) return false;
  if (typeof rowOrText === 'object') {
    const cc = String(rowOrText.content_class || rowOrText.contentClass || '').trim().toLowerCase();
    if (cc && cc !== 'dialogue') return true;
    const role = String(rowOrText.role || '').trim().toLowerCase();
    const kind = String(rowOrText.kind || '').trim().toLowerCase();
    if (role === 'system' || kind === 'system' || kind === 'event') return true;
  }
  return isToolFrame(rowOrText);
}

/**
 * 确定性识别 4 大工具族（shell / read_file / search_grep / web_http）。
 */
export function detectToolFamily(text, toolName = null) {
  const tn = String(toolName || '').trim().toLowerCase();
  if (tn) {
    if (/(?:shell|cmd|bash|exec|terminal|command|run_command|powershell)/.test(tn)) return TOOL_FAMILIES.SHELL;
    if (/(?:read_file|view_file|cat|open_file|read_doc)/.test(tn)) return TOOL_FAMILIES.READ_FILE;
    if (/(?:grep|search|find_by_name|list_dir|ripgrep|glob)/.test(tn)) return TOOL_FAMILIES.SEARCH_GREP;
    if (/(?:http|fetch|curl|web|browser|url|api_call)/.test(tn)) return TOOL_FAMILIES.WEB_HTTP;
  }
  const raw = String(text || '');
  if (!raw.trim()) return null;
  if (SHELL_MARKER_RE.test(raw)) return TOOL_FAMILIES.SHELL;
  if (READ_FILE_MARKER_RE.test(raw)) return TOOL_FAMILIES.READ_FILE;
  if (SEARCH_GREP_MARKER_RE.test(raw)) return TOOL_FAMILIES.SEARCH_GREP;
  if (WEB_HTTP_MARKER_RE.test(raw)) return TOOL_FAMILIES.WEB_HTTP;
  // 大块 JSON 响应兜底识别为 web_http
  const trimmed = raw.trim();
  if (trimmed.length >= 400 && ((trimmed.startsWith('{') && trimmed.endsWith('}')) || (trimmed.startsWith('[') && trimmed.endsWith(']')))) {
    return TOOL_FAMILIES.WEB_HTTP;
  }
  return null;
}

/**
 * 从工具输出中确定性提取高信号强符号（上限 maxSymbols 个，小写归一去重）。
 */
export function extractToolSymbols(text, { maxSymbols = 24 } = {}) {
  const raw = String(text || '');
  if (!raw) return [];
  const capText = raw.length > 12000 ? (raw.slice(0, 8000) + '\n' + raw.slice(-4000)) : raw;
  const out = [];
  const seen = new Set();
  for (const re of SYMBOL_EXTRACTORS) {
    re.lastIndex = 0;
    let m;
    while ((m = re.exec(capText)) !== null) {
      const val = String(m[0] || '').trim();
      const low = val.toLowerCase();
      if (val.length < 3 || val.length > 80 || IGNORE_TOOL_SYMBOLS.has(low) || seen.has(low)) continue;
      seen.add(low);
      out.push(low);
      if (out.length >= maxSymbols) return out;
    }
  }
  return out;
}

/**
 * Layer 0 确定性工具输出压缩器（0 LLM，零删除）：
 *   针对 4 大工具族提炼结构化摘要，并始终保留 toolPtr 供随时回读原始完整输出。
 */
export function compactToolOutput(input, { toolPtr = null, toolName = null, maxChars = 240 } = {}) {
  const raw = typeof input === 'string' ? input : String((input && input.text) || '');
  const resolvedPtr = toolPtr || (input && input.ptr) || null;
  const resolvedToolName = toolName || (input && (input.toolName || input.kind)) || null;
  const family = detectToolFamily(raw, resolvedToolName) || TOOL_FAMILIES.GENERIC;
  const lines = raw.split(/\r?\n/).map(normalizeLine).filter(Boolean);
  const symbols = extractToolSymbols(raw, { maxSymbols: 24 });

  let summaryBody = '';
  if (family === TOOL_FAMILIES.SHELL) {
    const exitMatch = raw.match(/(?:Command exited with code|Exit code:?|exit=)\s*(-?\d+)/i);
    const exitStr = exitMatch ? `exit=${exitMatch[1]}` : 'exit=?';
    const errLine = lines.find((l) => /(?:error|exception|failed|fatal|traceback|enoent|eaddrinuse|econnrefused|typeerror|syntaxerror)/i.test(l));
    const headLine = lines.find((l) => !/^Command exited/i.test(l) && !/^Command output:?$/i.test(l)) || '';
    const tailLine = lines.length > 1 ? lines[lines.length - 1] : '';
    const parts = [`[tool:shell ${exitStr} lines=${lines.length}]`];
    if (errLine) parts.push(`err=${errLine.slice(0, 120)}`);
    else if (headLine) parts.push(headLine.slice(0, 100));
    if (tailLine && tailLine !== errLine && tailLine !== headLine) parts.push(`tail=${tailLine.slice(0, 80)}`);
    summaryBody = parts.join(' | ');
  } else if (family === TOOL_FAMILIES.READ_FILE) {
    const rangeMatch = raw.match(/Showing lines\s+(\d+-\d+)\s+of\s+(\d+)/i);
    const fileMatch = raw.match(/([A-Za-z0-9_./\\-]+\.(?:mjs|cjs|js|ts|tsx|jsx|json|sqlite|sql|md|rs|py|toml|yaml|yml))/i);
    const parts = ['[tool:read_file'];
    if (fileMatch) parts.push(path.basename(fileMatch[1]));
    if (rangeMatch) parts.push(`L${rangeMatch[1]}/${rangeMatch[2]}`);
    else parts.push(`lines=${lines.length}`);
    summaryBody = parts.join(' ') + ']';
    if (symbols.length > 0) summaryBody += ` syms=${symbols.slice(0, 6).join(',')}`;
  } else if (family === TOOL_FAMILIES.SEARCH_GREP) {
    const fileSet = new Set();
    for (const ln of lines) {
      const m = /^([A-Za-z0-9_./\\-]+\.[a-z]{1,6}):\d+:/.exec(ln);
      if (m) fileSet.add(path.basename(m[1]));
    }
    const firstMatch = lines.find((l) => /:\d+:/.test(l)) || lines[0] || '';
    summaryBody = `[tool:search_grep matches=${lines.length} files=${fileSet.size}] ${firstMatch.slice(0, 130)}`;
  } else if (family === TOOL_FAMILIES.WEB_HTTP) {
    const statusMatch = raw.match(/(?:HTTP\/[12](?:\.\d)?\s+|Status:\s*|"statusCode"\s*:\s*)([1-5]\d{2})/i);
    const urlMatch = raw.match(/https?:\/\/[^\s"'<>]+/i);
    const statusStr = statusMatch ? `HTTP ${statusMatch[1]}` : 'HTTP/JSON';
    const hostStr = urlMatch ? urlMatch[0].replace(/\?.*$/, '').slice(0, 72) : '';
    const firstSnippet = (lines[0] || '').slice(0, 110);
    summaryBody = `[tool:web_http ${statusStr}${hostStr ? ' ' + hostStr : ''} chars=${raw.length}] ${firstSnippet}`;
  } else {
    summaryBody = `[tool:output lines=${lines.length} chars=${raw.length}] ${(lines[0] || '').slice(0, 120)}`;
  }

  const ptrTag = resolvedPtr ? ` (ref=${resolvedPtr})` : '';
  const budget = Math.max(80, Number(maxChars) || 240);
  const compactText = (summaryBody.length + ptrTag.length > budget)
    ? summaryBody.slice(0, Math.max(40, budget - ptrTag.length - 1)) + '…' + ptrTag
    : summaryBody + ptrTag;

  return {
    family,
    compactText,
    toolPtr: resolvedPtr,
    originalChars: raw.length,
    compactedChars: compactText.length,
    compressionRatio: raw.length > 0 ? Number((compactText.length / raw.length).toFixed(4)) : 1,
    symbols,
  };
}

/**
 * 创建/确保轻量工具强符号副表 tool_symbol_index（零触碰 echo_words 原表）。
 */
export function ensureToolSymbolIndexTable(db) {
  if (!db) return false;
  db.exec([
    'CREATE TABLE IF NOT EXISTS tool_symbol_index (',
    '  echo_source_id TEXT NOT NULL,',
    '  symbol TEXT NOT NULL,',
    '  session TEXT NOT NULL,',
    '  tool_seq INTEGER NOT NULL,',
    '  word_ord INTEGER NOT NULL,',
    '  tool_family TEXT NOT NULL,',
    '  tool_ptr TEXT NOT NULL,',
    '  compact_summary TEXT NOT NULL,',
    '  t TEXT,',
    '  PRIMARY KEY (echo_source_id, symbol, word_ord)',
    ');',
    'CREATE INDEX IF NOT EXISTS idx_tool_symbol_lookup ON tool_symbol_index(symbol, echo_source_id, session, tool_seq);',
  ].join('\n'));
  return true;
}

/**
 * 将一批工具帧的强符号写入 tool_symbol_index（幂等 UPSERT）。
 */
export function indexToolFrames(db, echoSourceId, namespace, toolRows = []) {
  if (!db || !Array.isArray(toolRows) || toolRows.length === 0) return { framesIndexed: 0, symbolsWritten: 0 };
  ensureToolSymbolIndexTable(db);
  const ns = String(namespace || 'log');
  const stmt = db.prepare([
    'INSERT INTO tool_symbol_index (echo_source_id, symbol, session, tool_seq, word_ord, tool_family, tool_ptr, compact_summary, t)',
    'VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?)',
    'ON CONFLICT(echo_source_id, symbol, word_ord) DO UPDATE SET',
    '  tool_family = excluded.tool_family,',
    '  compact_summary = excluded.compact_summary,',
    '  t = excluded.t',
  ].join(' '));

  let framesIndexed = 0;
  let symbolsWritten = 0;
  db.exec('BEGIN IMMEDIATE');
  try {
    for (const row of toolRows) {
      const ptr = makePtr(ns, row.session, Number(row.seq));
      const compacted = compactToolOutput(row, { toolPtr: ptr });
      if (!compacted.symbols.length) continue;
      framesIndexed += 1;
      for (const sym of compacted.symbols) {
        stmt.run(
          echoSourceId,
          sym,
          String(row.session || ''),
          Number(row.seq),
          Number(row.word_ord),
          compacted.family,
          ptr,
          compacted.compactText,
          row.t || null,
        );
        symbolsWritten += 1;
      }
    }
    db.exec('COMMIT');
  } catch (err) {
    try { db.exec('ROLLBACK'); } catch {}
    throw err;
  }
  return { framesIndexed, symbolsWritten };
}

/**
 * 强符号兜底回溯：查 tool_symbol_index 命中工具帧后，回溯同会话后 12 帧（seq+1..seq+12）真实对话！
 * 只读安全：表不存在时返回空数组。
 */
export function lookupToolSymbolFollowupDialogue(db, symbols, {
  echoSourceId = null,
  windowFrames = 12,
  limit = 8,
} = {}) {
  if (!db || !Array.isArray(symbols) || symbols.length === 0) return [];
  if (!tableExists(db, 'tool_symbol_index') || !tableExists(db, 'echo_words')) return [];

  const cleanSyms = Array.from(new Set(symbols.map((s) => String(s || '').trim().toLowerCase()).filter((s) => s.length >= 3))).slice(0, 12);
  if (cleanSyms.length === 0) return [];

  const ph = cleanSyms.map(() => '?').join(',');
  const where = [`symbol IN (${ph})`];
  const params = [...cleanSyms];
  if (echoSourceId) {
    where.push('echo_source_id = ?');
    params.push(echoSourceId);
  }

  let toolHits = [];
  try {
    toolHits = db.prepare([
      'SELECT echo_source_id, symbol, session, tool_seq, word_ord, tool_family, tool_ptr, compact_summary, t',
      'FROM tool_symbol_index',
      'WHERE ' + where.join(' AND '),
      'ORDER BY tool_seq DESC',
      'LIMIT 16',
    ].join(' ')).all(...params);
  } catch {
    return [];
  }
  if (toolHits.length === 0) return [];

  const nsMap = new Map();
  try {
    for (const s of db.prepare("SELECT echo_source_id, namespace FROM echo_index_sources WHERE state='committed'").all()) {
      nsMap.set(String(s.echo_source_id), String(s.namespace || 'log'));
    }
  } catch {}

  const followupStmt = db.prepare([
    'SELECT echo_source_id, word_ord, session, seq, t, role, kind, content_class, text',
    'FROM echo_words',
    'WHERE echo_source_id = ? AND session = ? AND seq > ? AND seq <= ?',
    "  AND (content_class IS NULL OR content_class = 'dialogue')",
    'ORDER BY seq ASC LIMIT 6',
  ].join(' '));

  const out = [];
  const seenWordKeys = new Set();
  for (const hit of toolHits) {
    const sid = String(hit.echo_source_id);
    const ns = nsMap.get(sid) || 'log';
    let rows = [];
    try {
      rows = followupStmt.all(sid, hit.session, Number(hit.tool_seq), Number(hit.tool_seq) + windowFrames);
    } catch {
      continue;
    }
    for (const r of rows) {
      if (isToolFrame(r)) continue;
      const key = `w:${sid}:${Number(r.word_ord)}`;
      if (seenWordKeys.has(key)) continue;
      seenWordKeys.add(key);
      out.push({
        key,
        echoSourceId: sid,
        namespace: ns,
        ptr: makePtr(ns, r.session, Number(r.seq)),
        wordOrd: Number(r.word_ord),
        session: r.session,
        seq: Number(r.seq),
        t: r.t || null,
        role: r.role || null,
        text: String(r.text || ''),
        viaToolPtr: hit.tool_ptr,
        viaToolSymbol: hit.symbol,
        viaToolFamily: hit.tool_family,
        viaToolSummary: hit.compact_summary,
      });
      if (out.length >= limit) return out;
    }
  }
  return out;
}

// ── Layer 0 批量子智能体模板零硬编码检测（seq <= 25 前 65 字归一化跨 >= 3 会话碰撞）──

const BATCH_TEMPLATE_MAX_SEQ = 25;
const BATCH_TEMPLATE_HEAD_CHARS = 65;
const BATCH_TEMPLATE_MIN_SESSIONS = 3;

/**
 * 归一化前 65 字：小写、去空白与标点、数字归 #，长度不足 12 字符返回 null（避免短客套如"好的"误杀）。
 */
export function normalizeBatchTemplateHead65(text) {
  const raw = String(text || '').trim();
  if (!raw) return null;
  const head = raw.slice(0, BATCH_TEMPLATE_HEAD_CHARS);
  const norm = head
    .toLowerCase()
    .replace(/\d+/g, '#')
    .replace(/[\s\u3000`*_~>#|[\]()（）「」『』【】""''.,!?;:，。！？；：、\-—/\\]+/g, '');
  if (norm.length < 12) return null;
  return norm;
}

export function batchTemplateSignatureOf(text) {
  const norm = normalizeBatchTemplateHead65(text);
  if (!norm) return null;
  return createHash('sha256').update(norm, 'utf8').digest('hex').slice(0, 16);
}

export function ensureBatchTemplatesTable(db) {
  if (!db) return false;
  db.exec([
    'CREATE TABLE IF NOT EXISTS echo_batch_templates (',
    '  prefix_sig TEXT PRIMARY KEY,',
    '  session_count INTEGER NOT NULL,',
    '  sample_preview TEXT,',
    '  detected_at TEXT NOT NULL',
    ');',
  ].join('\n'));
  return true;
}

/**
 * 零硬编码扫描 echo_words（seq <= 25），找出前 65 字归一化跨 >= 3 个不同 session 碰撞的批量子智能体模板。
 * persist=true 时写入旁路表 echo_batch_templates（只追加/更新，零删除）。
 */
export function detectBatchTemplates(db, {
  echoSourceId = null,
  persist = false,
  minSessions = BATCH_TEMPLATE_MIN_SESSIONS,
  maxSeq = BATCH_TEMPLATE_MAX_SEQ,
} = {}) {
  if (!db || !tableExists(db, 'echo_words')) {
    return { signatures: new Set(), templates: [] };
  }
  const where = ['seq <= ?'];
  const params = [Math.max(1, Number(maxSeq) || BATCH_TEMPLATE_MAX_SEQ)];
  if (echoSourceId) {
    where.push('echo_source_id = ?');
    params.push(echoSourceId);
  }
  const rows = db.prepare(
    'SELECT session, text FROM echo_words WHERE ' + where.join(' AND '),
  ).all(...params);

  const bySig = new Map();
  for (const r of rows) {
    const sig = batchTemplateSignatureOf(r.text);
    if (!sig) continue;
    let rec = bySig.get(sig);
    if (!rec) {
      rec = { sessions: new Set(), preview: String(r.text || '').replace(/\s+/g, ' ').slice(0, 80) };
      bySig.set(sig, rec);
    }
    rec.sessions.add(String(r.session || ''));
  }

  const threshold = Math.max(2, Number(minSessions) || BATCH_TEMPLATE_MIN_SESSIONS);
  const templates = [];
  const signatures = new Set();
  const now = new Date().toISOString();
  for (const [sig, rec] of bySig.entries()) {
    if (rec.sessions.size >= threshold) {
      signatures.add(sig);
      templates.push({
        prefixSig: sig,
        sessionCount: rec.sessions.size,
        samplePreview: rec.preview,
        detectedAt: now,
      });
    }
  }

  if (persist && templates.length > 0) {
    ensureBatchTemplatesTable(db);
    const ins = db.prepare([
      'INSERT INTO echo_batch_templates (prefix_sig, session_count, sample_preview, detected_at)',
      'VALUES (?, ?, ?, ?)',
      'ON CONFLICT(prefix_sig) DO UPDATE SET',
      '  session_count = MAX(echo_batch_templates.session_count, excluded.session_count),',
      '  sample_preview = excluded.sample_preview,',
      '  detected_at = excluded.detected_at',
    ].join(' '));
    db.exec('BEGIN IMMEDIATE');
    try {
      for (const tpl of templates) {
        ins.run(tpl.prefixSig, tpl.sessionCount, tpl.samplePreview, tpl.detectedAt);
      }
      db.exec('COMMIT');
    } catch (err) {
      try { db.exec('ROLLBACK'); } catch {}
      throw err;
    }
  }

  return { signatures, templates };
}

const _batchTemplateCache = new WeakMap();
const BATCH_TEMPLATE_CACHE_TTL_MS = 15_000;

/**
 * 检索期只读加载批量模板指纹集合（WeakMap 15s 缓存，热查询 0 SQL 开销，绝不写盘）。
 */
export function loadBatchTemplateSignatures(db, { echoSourceId = null, bypassCache = false } = {}) {
  const sigs = new Set();
  if (!db) return sigs;
  const cacheKey = String(echoSourceId || '*');
  if (!bypassCache && typeof db === 'object') {
    const byKey = _batchTemplateCache.get(db);
    const hit = byKey && byKey.get(cacheKey);
    if (hit && Date.now() - hit.at < BATCH_TEMPLATE_CACHE_TTL_MS) {
      return hit.sigs;
    }
  }
  const storeCache = (setVal) => {
    if (typeof db === 'object') {
      let byKey = _batchTemplateCache.get(db);
      if (!byKey) { byKey = new Map(); _batchTemplateCache.set(db, byKey); }
      byKey.set(cacheKey, { at: Date.now(), sigs: setVal });
    }
    return setVal;
  };
  if (tableExists(db, 'echo_batch_templates')) {
    try {
      const rows = db.prepare('SELECT prefix_sig FROM echo_batch_templates').all();
      for (const r of rows) {
        if (r && r.prefix_sig) sigs.add(String(r.prefix_sig));
      }
      if (sigs.size > 0) return storeCache(sigs);
    } catch { /* fall through */ }
  }
  // 旁路表未建或为空时，针对中小库动态只读检测（大库跳过全扫，靠向量化阶段预写表）
  if (tableExists(db, 'echo_words')) {
    try {
      const cntRow = db.prepare('SELECT COUNT(*) AS n FROM echo_words WHERE seq <= 25').get();
      if (cntRow && Number(cntRow.n) > 0 && Number(cntRow.n) <= 4000) {
        return storeCache(detectBatchTemplates(db, { echoSourceId, persist: false }).signatures);
      }
    } catch { /* ignore */ }
  }
  return storeCache(sigs);
}

export function isBatchTemplateItem(item, templateSignatures) {
  if (!item || !templateSignatures || templateSignatures.size === 0) return false;
  if (item.kind === 'mo_ledger') return false;
  const seq = item.seq !== undefined && item.seq !== null ? Number(item.seq) : null;
  if (seq !== null && seq > BATCH_TEMPLATE_MAX_SEQ) return false;
  const sig = batchTemplateSignatureOf(item.text || item.snippet || '');
  return Boolean(sig && templateSignatures.has(sig));
}

export default {
  TOOL_FAMILIES,
  TOOL_REF_RE,
  isToolFrame,
  isNonDialogueNoiseFrame,
  detectToolFamily,
  extractToolSymbols,
  compactToolOutput,
  ensureToolSymbolIndexTable,
  indexToolFrames,
  lookupToolSymbolFollowupDialogue,
  normalizeBatchTemplateHead65,
  batchTemplateSignatureOf,
  ensureBatchTemplatesTable,
  detectBatchTemplates,
  loadBatchTemplateSignatures,
  isBatchTemplateItem,
};
