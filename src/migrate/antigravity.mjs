/**
 * Antigravity 会话 → agent-soul v4 帧适配器
 *
 * 读取两处一手数据（全程只读，绝不改 Antigravity 自己的库和日志）：
 *   1. <antigravityRoot>/conversation_summaries.db (SQLite: conversation_summaries + conversations_fts)
 *      —— 统一经 src/db/engine.mjs 的 openExternalReadonly 打开，遵守全仓 node:sqlite 单入口铁律；
 *   2. <antigravityRoot>/brain/<cid>/.system_generated/logs/transcript_full.jsonl（严格真源）
 *      及 <antigravityRoot>/conversations/<cid>.db（真源存在性与步数探测）；
 *      ★ 绝不把截断版 transcript.jsonl 当权威真源（除非调用方显式传 allowCompact: true）。
 */

import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { openExternalReadonly } from '../db/engine.mjs';

export function defaultAntigravityRoot() {
  return process.env.ANTIGRAVITY_HOME || path.join(os.homedir(), '.gemini', 'antigravity');
}

export function defaultAntigravityCliRoot() {
  return process.env.ANTIGRAVITY_CLI_HOME || path.join(os.homedir(), '.gemini', 'antigravity-cli');
}

export function defaultAntigravityRoots() {
  const roots = [defaultAntigravityRoot(), defaultAntigravityCliRoot()];
  return [...new Set(roots.map((r) => path.resolve(String(r))))];
}

function toStr(v) {
  if (v === null || v === undefined) return '';
  return typeof v === 'bigint' ? v.toString() : String(v);
}

/**
 * 从 conversation_summaries.db 读取会话清单。
 * 失败时返回空数组并附带 error 字段，不悄悄吞错。
 */
export function listAntigravityConversations(agyRoot = defaultAntigravityRoot()) {
  if (Array.isArray(agyRoot)) {
    const byId = new Map();
    const dbPaths = [];
    let anyOk = false;
    for (const root of agyRoot) {
      if (!root) continue;
      const r = listAntigravityConversations(root);
      if (r.ok) {
        anyOk = true;
        dbPaths.push(r.dbPath);
        for (const c of r.conversations) {
          const item = { ...c, agyRoot: root };
          const prev = byId.get(c.conversationId);
          if (!prev || String(item.lastModifiedTime || '') > String(prev.lastModifiedTime || '')) {
            byId.set(c.conversationId, item);
          }
        }
      }
    }
    const conversations = [...byId.values()].sort((a, b) =>
      String(b.lastModifiedTime || '').localeCompare(String(a.lastModifiedTime || ''))
    );
    return { ok: anyOk, dbPath: dbPaths[0] || '', dbPaths, conversations };
  }
  const dbPath = path.join(agyRoot, 'conversation_summaries.db');
  if (!fs.existsSync(dbPath)) {
    return { ok: false, dbPath, conversations: [], error: 'conversation_summaries.db 不存在' };
  }
  const db = openExternalReadonly(dbPath, { readBigInts: true });
  try {
    const rows = db.prepare(`
      SELECT conversation_id, title, preview, step_count, last_modified_time,
             workspace_uris, status, project_id, last_user_input_time
      FROM conversation_summaries
      ORDER BY last_modified_time DESC
    `).all();
    const conversations = rows.map((r) => ({
      conversationId: toStr(r.conversation_id),
      title: toStr(r.title),
      preview: toStr(r.preview),
      stepCount: Number(r.step_count || 0),
      lastModifiedTime: toStr(r.last_modified_time),
      workspaceUris: toStr(r.workspace_uris),
      status: toStr(r.status),
      projectId: toStr(r.project_id),
      lastUserInputTime: toStr(r.last_user_input_time),
    }));
    return { ok: true, dbPath, conversations };
  } finally {
    try { db.close(); } catch {}
  }
}

/**
 * 探测 conversations/<cid>.db 真源是否存在，并只读统计 steps 行数（不硬解 protobuf）。
 */
export function inspectConversationDb(cid, agyRoot = defaultAntigravityRoot()) {
  const dbPath = path.join(agyRoot, 'conversations', `${cid}.db`);
  if (!fs.existsSync(dbPath)) return { exists: false, dbPath, stepRows: 0 };
  let db = null;
  try {
    db = openExternalReadonly(dbPath, { readBigInts: true });
    const tbl = db.prepare("SELECT name FROM sqlite_master WHERE type='table' AND name='steps'").get();
    if (!tbl) return { exists: true, dbPath, stepRows: 0 };
    const r = db.prepare('SELECT COUNT(*) AS n FROM steps').get();
    return { exists: true, dbPath, stepRows: Number(r && r.n ? r.n : 0) };
  } catch {
    return { exists: true, dbPath, stepRows: 0 };
  } finally {
    if (db) { try { db.close(); } catch {} }
  }
}

/**
 * 解析 Antigravity 会话的真源路径与权威性：
 *   1. 严格优先 transcript_full.jsonl（authoritative: true）；
 *   2. 同时探测 conversations/<cid>.db（若无 transcript_full.jsonl，标记 conversations_db）；
 *   3. 截断版 transcript.jsonl 仅标记 truncatedOnly: true，绝不作为权威真源返回，
 *      除非调用方显式传 allowCompact: true。
 */
export function resolveTranscriptSource(cid, agyRoot = defaultAntigravityRoot(), overridePath = null, opts = {}) {
  if (Array.isArray(agyRoot)) {
    let fallback = null;
    for (const root of agyRoot) {
      if (!root) continue;
      const res = resolveTranscriptSource(cid, root, overridePath, opts);
      if (res.path && res.authoritative) return { ...res, agyRoot: root };
      if (!fallback || (res.path && !fallback.path) || (res.conversationsDbPath && !fallback.conversationsDbPath)) {
        fallback = { ...res, agyRoot: root };
      }
    }
    return fallback || { path: null, compactPath: null, kind: 'none', authoritative: false, truncatedOnly: false, conversationsDbPath: null };
  }
  const allowCompact = opts && opts.allowCompact === true;
  const convDbPath = path.join(agyRoot, 'conversations', `${cid}.db`);
  const hasConvDb = fs.existsSync(convDbPath);

  if (overridePath && fs.existsSync(overridePath)) {
    const base = path.basename(overridePath).toLowerCase();
    const fullSibling = path.join(path.dirname(overridePath), 'transcript_full.jsonl');
    if (fs.existsSync(fullSibling)) {
      return {
        path: fullSibling,
        kind: 'transcript_full',
        authoritative: true,
        truncatedOnly: false,
        conversationsDbPath: hasConvDb ? convDbPath : null,
      };
    }
    if (base === 'transcript.jsonl' && !allowCompact) {
      return {
        path: null,
        compactPath: overridePath,
        kind: hasConvDb ? 'conversations_db' : 'transcript_compact_skipped',
        authoritative: false,
        truncatedOnly: true,
        conversationsDbPath: hasConvDb ? convDbPath : null,
      };
    }
    return {
      path: overridePath,
      kind: base === 'transcript.jsonl' ? 'transcript_compact' : 'transcript_override',
      authoritative: base !== 'transcript.jsonl',
      truncatedOnly: base === 'transcript.jsonl',
      conversationsDbPath: hasConvDb ? convDbPath : null,
    };
  }

  const logsDir = path.join(agyRoot, 'brain', cid, '.system_generated', 'logs');
  const fullPath = path.join(logsDir, 'transcript_full.jsonl');
  if (fs.existsSync(fullPath)) {
    return {
      path: fullPath,
      kind: 'transcript_full',
      authoritative: true,
      truncatedOnly: false,
      conversationsDbPath: hasConvDb ? convDbPath : null,
    };
  }

  const compactPath = path.join(logsDir, 'transcript.jsonl');
  const hasCompact = fs.existsSync(compactPath);
  if (hasCompact && allowCompact) {
    return {
      path: compactPath,
      kind: 'transcript_compact',
      authoritative: false,
      truncatedOnly: true,
      conversationsDbPath: hasConvDb ? convDbPath : null,
    };
  }

  return {
    path: null,
    compactPath: hasCompact ? compactPath : null,
    kind: hasConvDb ? 'conversations_db' : (hasCompact ? 'transcript_compact_skipped' : 'none'),
    authoritative: false,
    truncatedOnly: hasCompact,
    conversationsDbPath: hasConvDb ? convDbPath : null,
  };
}

/**
 * 解析会话对应的权威 transcript 路径：
 * 严格优先 transcript_full.jsonl；绝不默认返回截断版 transcript.jsonl（除非 opts.allowCompact === true）。
 */
export function resolveTranscriptPath(cid, agyRoot = defaultAntigravityRoot(), overridePath = null, opts = {}) {
  return resolveTranscriptSource(cid, agyRoot, overridePath, opts).path;
}

/**
 * 读取 transcript JSONL，返回按 step_index 排序的记录。
 */
export function readAntigravityTranscript(filePath) {
  const raw = fs.readFileSync(filePath, 'utf8');
  const records = [];
  let badLines = 0;
  for (const line of raw.split('\n')) {
    const s = line.trim();
    if (!s) continue;
    try {
      records.push(JSON.parse(s));
    } catch {
      badLines++;
    }
  }
  records.sort((a, b) => (Number(a.step_index) || 0) - (Number(b.step_index) || 0));
  return { records, badLines };
}

function truncateText(s, maxLen) {
  const str = String(s || '').trim();
  if (str.length <= maxLen) return str;
  return str.slice(0, maxLen) + '\n...(truncated, total ' + str.length + ' chars)';
}

/**
 * 对超大单条 tool trace 做长度截断与头尾摘要，防止单行撑爆帧容器与全文索引。
 */
export function summarizeToolTrace(raw, maxLen = 1200) {
  const str = typeof raw === 'string' ? raw.trim() : (() => {
    try { return JSON.stringify(raw); } catch { return String(raw || ''); }
  })().trim();
  if (!str) return '';
  if (str.length <= maxLen) return str;
  const headLen = Math.max(200, Math.floor(maxLen * 0.7));
  const tailLen = Math.max(80, Math.min(240, maxLen - headLen - 64));
  const lines = str.split(/\r?\n/).length;
  return str.slice(0, headLen)
    + `\n...[tool trace truncated: ${str.length} chars, ${lines} lines]...\n`
    + str.slice(str.length - tailLen);
}

/**
 * 去掉 Antigravity USER_INPUT 外层系统包装标签，保留用户真实请求正文。
 */
function cleanUserContent(content) {
  const s = String(content || '');
  const m = s.match(/<USER_REQUEST>\s*([\s\S]*?)\s*<\/USER_REQUEST>/);
  if (m) return m[1].trim();
  return s.trim();
}

/**
 * 把 Antigravity transcript 记录转为 agent-soul soul_index 可接收的帧。
 * 统一写入 host: 'antigravity' 命名空间（同时保留 harness: 'antigravity' 兼容既有字段）。
 */
export function toAgyFrames(records, opts = {}) {
  const sinceStep = Number.isFinite(opts.sinceStepIndex) ? Number(opts.sinceStepIndex) : -1;
  const maxStepLen = Number(opts.maxStepLen) > 0 ? Number(opts.maxStepLen) : 4000;
  const maxToolTraceLen = Number(opts.maxToolTraceLen) > 0 ? Number(opts.maxToolTraceLen) : 1200;
  const frames = [];
  let maxStepIndex = sinceStep;

  for (const r of records || []) {
    const idx = Number(r.step_index);
    if (!Number.isFinite(idx) || idx <= sinceStep) continue;
    if (idx > maxStepIndex) maxStepIndex = idx;

    const baseMeta = {
      host: 'antigravity',
      harness: 'antigravity',
      stepIndex: idx,
      t: r.created_at || null,
      agyType: r.type || null,
      ...(opts.title ? { title: opts.title } : {}),
    };

    if (r.type === 'USER_INPUT') {
      const text = cleanUserContent(r.content);
      if (!text) continue;
      frames.push({ type: 'user', text: truncateText(text, maxStepLen), meta: baseMeta });
      continue;
    }

    if (r.type === 'PLANNER_RESPONSE') {
      const hasNaturalContent = Boolean(r.content && String(r.content).trim());
      const parts = [];
      if (hasNaturalContent) {
        parts.push(String(r.content).trim());
      }
      if (Array.isArray(r.tool_calls) && r.tool_calls.length) {
        const names = r.tool_calls.map((tc) => tc && tc.name).filter(Boolean);
        if (names.length) {
          const callSummary = names.length > 16
            ? names.slice(0, 16).join(', ') + ` ...(+${names.length - 16} calls)`
            : names.join(', ');
          parts.push('[tool_calls] ' + callSummary);
        }
      }
      if (!parts.length && r.thinking && String(r.thinking).trim()) {
        parts.push('[thinking] ' + summarizeToolTrace(r.thinking, maxToolTraceLen));
      }
      const text = parts.join('\n');
      if (!text) continue;
      frames.push({
        type: hasNaturalContent ? 'assistant' : 'event',
        text: truncateText(text, maxStepLen),
        meta: { ...baseMeta, ...(r.model ? { model: r.model } : {}) },
      });
      continue;
    }

    if (r.type === 'SYSTEM_MESSAGE' || r.type === 'GENERIC' || r.type === 'TOOL_RESULT') {
      const text = String(r.content || '').trim();
      if (!text || text === 'OK') continue;
      // 跳过 update_focus / update_steps 的纯时间戳回执噪音
      if (/^Created At:.*\nCompleted At:.*\nOK$/s.test(text)) continue;
      const clean = text.replace(/^Created At:[^\n]*\n(?:Completed At:[^\n]*\n)*/m, '').trim();
      if (!clean) continue;
      const frameType = r.type === 'SYSTEM_MESSAGE' ? 'system' : 'event';
      const summarized = summarizeToolTrace(clean, Math.min(maxStepLen, maxToolTraceLen));
      frames.push({
        type: frameType,
        text: summarized,
        meta: {
          ...baseMeta,
          ...(clean.length > Math.min(maxStepLen, maxToolTraceLen) ? { truncated: true, originalChars: clean.length } : {}),
        },
      });
    }
  }

  return { frames, maxStepIndex };
}

/**
 * 兜底：若某个会话没有 transcript 文件，从 conversations_fts 读取汇总片段。
 */
export function readAntigravityFtsFallback(cid, agyRoot = defaultAntigravityRoot()) {
  const dbPath = path.join(agyRoot, 'conversation_summaries.db');
  if (!fs.existsSync(dbPath)) return [];
  const db = openExternalReadonly(dbPath, { readBigInts: true });
  try {
    const rows = db.prepare(`
      SELECT chunk_index, chunk_first_step, chunk_last_step, title, user_body, agent_body
      FROM conversations_fts
      WHERE conversation_id = ?
      ORDER BY chunk_index ASC
    `).all(cid);
    const out = [];
    for (const row of rows) {
      const idx = Number(row.chunk_index);
      const u = toStr(row.user_body).trim();
      const a = toStr(row.agent_body).trim();
      if (u) out.push({ type: 'user', text: u, meta: { host: 'antigravity', harness: 'antigravity', ftsChunk: idx } });
      if (a) out.push({ type: 'assistant', text: a, meta: { host: 'antigravity', harness: 'antigravity', ftsChunk: idx } });
    }
    return out;
  } finally {
    try { db.close(); } catch {}
  }
}
