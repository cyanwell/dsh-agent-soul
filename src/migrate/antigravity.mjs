/**
 * Antigravity 会话 → agent-soul v4 帧适配器
 *
 * 读取两处一手数据（全程只读，绝不改 Antigravity 自己的库和日志）：
 *   1. <antigravityRoot>/conversation_summaries.db (SQLite: conversation_summaries + conversations_fts)
 *   2. <antigravityRoot>/brain/<cid>/.system_generated/logs/transcript_full.jsonl（回退 transcript.jsonl）
 *
 * 注：conversations/<cid>.db 的 steps 表存的是 protobuf 二进制，不在此硬解；
 *     元信息走 SQLite，逐轮正文走 transcript_full.jsonl / transcript.jsonl。
 */

import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { DatabaseSync } from 'node:sqlite';

export function defaultAntigravityRoot() {
  return process.env.ANTIGRAVITY_HOME || path.join(os.homedir(), '.gemini', 'antigravity');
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
  const dbPath = path.join(agyRoot, 'conversation_summaries.db');
  if (!fs.existsSync(dbPath)) {
    return { ok: false, dbPath, conversations: [], error: 'conversation_summaries.db 不存在' };
  }
  const db = new DatabaseSync(dbPath, { readOnly: true, readBigInts: true });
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
 * 解析会话对应的 transcript 路径（优先 transcript_full.jsonl，其次 transcript.jsonl）。
 */
export function resolveTranscriptPath(cid, agyRoot = defaultAntigravityRoot(), overridePath = null) {
  if (overridePath && fs.existsSync(overridePath)) {
    const full = path.join(path.dirname(overridePath), 'transcript_full.jsonl');
    return fs.existsSync(full) ? full : overridePath;
  }
  const logsDir = path.join(agyRoot, 'brain', cid, '.system_generated', 'logs');
  const fullPath = path.join(logsDir, 'transcript_full.jsonl');
  if (fs.existsSync(fullPath)) return fullPath;
  const compactPath = path.join(logsDir, 'transcript.jsonl');
  if (fs.existsSync(compactPath)) return compactPath;
  return null;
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
 * 注意：src/session/frame.mjs 的 extractText() 只从 user / assistant / system / event
 *       读 frame.text，因此工具回执以 type='event' 落盘，确保全文进 index.jsonl 可检索。
 */
export function toAgyFrames(records, opts = {}) {
  const sinceStep = Number.isFinite(opts.sinceStepIndex) ? Number(opts.sinceStepIndex) : -1;
  const maxStepLen = Number(opts.maxStepLen) > 0 ? Number(opts.maxStepLen) : 4000;
  const frames = [];
  let maxStepIndex = sinceStep;

  for (const r of records || []) {
    const idx = Number(r.step_index);
    if (!Number.isFinite(idx) || idx <= sinceStep) continue;
    if (idx > maxStepIndex) maxStepIndex = idx;

    const baseMeta = {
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
      const parts = [];
      if (r.content && String(r.content).trim()) {
        parts.push(String(r.content).trim());
      }
      if (Array.isArray(r.tool_calls) && r.tool_calls.length) {
        const names = r.tool_calls.map((tc) => tc && tc.name).filter(Boolean);
        if (names.length) parts.push('[tool_calls] ' + names.join(', '));
      }
      if (!parts.length && r.thinking && String(r.thinking).trim()) {
        parts.push('[thinking] ' + String(r.thinking).trim());
      }
      const text = parts.join('\n');
      if (!text) continue;
      frames.push({
        type: 'assistant',
        text: truncateText(text, maxStepLen),
        meta: { ...baseMeta, ...(r.model ? { model: r.model } : {}) },
      });
      continue;
    }

    if (r.type === 'SYSTEM_MESSAGE' || r.type === 'GENERIC') {
      const text = String(r.content || '').trim();
      if (!text || text === 'OK') continue;
      // 跳过 update_focus / update_steps 的纯时间戳回执噪音
      if (/^Created At:.*\nCompleted At:.*\nOK$/s.test(text)) continue;
      const clean = text.replace(/^Created At:[^\n]*\n(?:Completed At:[^\n]*\n)*/m, '').trim();
      if (!clean) continue;
      const frameType = r.type === 'SYSTEM_MESSAGE' ? 'system' : 'event';
      frames.push({
        type: frameType,
        text: truncateText(clean, Math.min(maxStepLen, 2000)),
        meta: baseMeta,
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
  const db = new DatabaseSync(dbPath, { readOnly: true, readBigInts: true });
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
      if (u) out.push({ type: 'user', text: u, meta: { harness: 'antigravity', ftsChunk: idx } });
      if (a) out.push({ type: 'assistant', text: a, meta: { harness: 'antigravity', ftsChunk: idx } });
    }
    return out;
  } finally {
    try { db.close(); } catch {}
  }
}
