// src/team/codex-sessions.mjs —— Codex 历史会话时间轴快速扫描器（头 64KB + 尾 64KB，全量脱敏，纯零依赖）

import fs from 'node:fs';
import path from 'node:path';
import os from 'node:os';

const MAX_SCAN_FILES = 300;
const CHUNK_BYTES = 65536;

const DEFAULT_SECRET_PATTERNS = [
  /\bsk-[A-Za-z0-9_-]{16,}\b/g,
  /\bgh[pousr]_[A-Za-z0-9]{20,}\b/g,
  /\bAIza[0-9A-Za-z\-_]{25,}\b/g,
  /(Bearer\s+)[A-Za-z0-9._\-]{20,}/gi,
  /((?:https?|socks5h?):\/\/[^:\s/@]+:)[^@\s/]+(@)/gi,
];

function defaultRedact(text) {
  if (!text) return '';
  return String(text)
    .replace(DEFAULT_SECRET_PATTERNS[0], '[REDACTED]')
    .replace(DEFAULT_SECRET_PATTERNS[1], '[REDACTED]')
    .replace(DEFAULT_SECRET_PATTERNS[2], '[REDACTED]')
    .replace(DEFAULT_SECRET_PATTERNS[3], '$1[REDACTED]')
    .replace(DEFAULT_SECRET_PATTERNS[4], '$1[REDACTED]$2');
}

function readHeadLines(filePath, maxBytes = CHUNK_BYTES, maxLines = 45) {
  const fd = fs.openSync(filePath, 'r');
  try {
    const buf = Buffer.allocUnsafe(maxBytes);
    const n = fs.readSync(fd, buf, 0, maxBytes, 0);
    if (n <= 0) return [];
    return buf.toString('utf8', 0, n).split('\n').slice(0, maxLines);
  } finally {
    fs.closeSync(fd);
  }
}

function readTailLines(filePath, maxBytes = CHUNK_BYTES) {
  const stat = fs.statSync(filePath);
  const toRead = Math.min(stat.size, maxBytes);
  if (toRead <= 0) return [];
  const fd = fs.openSync(filePath, 'r');
  try {
    const buf = Buffer.allocUnsafe(toRead);
    const n = fs.readSync(fd, buf, 0, toRead, Math.max(0, stat.size - toRead));
    return buf.toString('utf8', 0, n).split('\n');
  } finally {
    fs.closeSync(fd);
  }
}

function extractUserPromptText(ev) {
  if (!ev) return '';
  if (ev.type === 'event_msg' && ev.payload?.type === 'user_message') {
    const msg = ev.payload.message || ev.payload.text || '';
    return typeof msg === 'string' ? msg.trim() : '';
  }
  if (ev.type === 'response_item' && ev.payload?.type === 'message' && ev.payload?.role === 'user') {
    const content = ev.payload.content;
    if (typeof content === 'string') return content.trim();
    if (Array.isArray(content)) {
      return content
        .map((c) => (typeof c === 'string' ? c : c?.text || ''))
        .filter(Boolean)
        .join(' ')
        .trim();
    }
  }
  return '';
}

function extractSessionId(filePath) {
  const base = path.basename(filePath, '.jsonl');
  const m = base.match(/([0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12})$/i);
  return m ? m[1] : null;
}

/**
 * 扫描 ~/.codex/sessions/YYYY/MM/DD/rollout-*.jsonl（上限 300 文件），
 * 只读头 64KB + 尾 64KB 提取关键元数据并做全量脱敏。
 */
export function scanCodexSessions({
  days = 14,
  limit = 50,
  cwdFilter = '',
  query = '',
  redactFn = null,
  sessionsDir = null,
} = {}) {
  const base = sessionsDir ? path.resolve(sessionsDir) : path.join(os.homedir(), '.codex', 'sessions');
  if (!fs.existsSync(base)) return [];

  const applyRedact = (s) => {
    const step1 = defaultRedact(s);
    return typeof redactFn === 'function' ? redactFn(step1) : step1;
  };

  const candidates = [];
  const now = Date.now();
  const safeDays = Math.max(1, Math.min(60, Number(days) || 14));

  for (let delta = 0; delta < safeDays; delta++) {
    const d = new Date(now - delta * 86400 * 1000);
    const yyyy = String(d.getFullYear());
    const mm = String(d.getMonth() + 1).padStart(2, '0');
    const dd = String(d.getDate()).padStart(2, '0');
    const dir = path.join(base, yyyy, mm, dd);
    if (!fs.existsSync(dir)) continue;
    try {
      for (const name of fs.readdirSync(dir)) {
        if (!name.startsWith('rollout-') || !name.endsWith('.jsonl')) continue;
        const full = path.join(dir, name);
        try {
          const st = fs.statSync(full);
          if (st.size < 32) continue;
          candidates.push({ file: full, mtimeMs: st.mtimeMs, size: st.size });
        } catch {}
      }
    } catch {}
  }

  candidates.sort((a, b) => b.mtimeMs - a.mtimeMs);
  const normCwd = cwdFilter ? String(cwdFilter).trim().toLowerCase() : '';
  const normQuery = query ? String(query).trim().toLowerCase() : '';
  const maxItems = Math.max(1, Math.min(100, Number(limit) || 50));
  const results = [];

  for (const cand of candidates.slice(0, MAX_SCAN_FILES)) {
    if (results.length >= maxItems) break;
    try {
      const head = readHeadLines(cand.file, CHUNK_BYTES, 45);
      if (head.length === 0) continue;

      let meta = null;
      let model = null;
      let firstPrompt = '';
      for (const line of head) {
        if (!line.trim()) continue;
        let ev;
        try {
          ev = JSON.parse(line);
        } catch {
          continue;
        }
        if (!ev || typeof ev !== 'object') continue;
        if (!meta && ev.type === 'session_meta' && ev.payload && typeof ev.payload === 'object') {
          meta = ev.payload;
          if (!meta._ts && ev.timestamp) meta._ts = Date.parse(ev.timestamp);
        } else if (!model && ev.type === 'turn_context' && ev.payload?.model) {
          model = ev.payload.model;
        }
        if (!firstPrompt) {
          const txt = extractUserPromptText(ev);
          if (txt && !txt.startsWith('<environment_context>') && !txt.startsWith('# AGENTS.md')) {
            firstPrompt = txt;
          }
        }
      }

      if (!meta) continue;
      const cwd = typeof meta.cwd === 'string' ? meta.cwd : '';
      if (normCwd && !cwd.toLowerCase().includes(normCwd)) continue;

      const sessionId = meta.session_id || meta.id || extractSessionId(cand.file);
      if (!sessionId) continue;

      const tail = readTailLines(cand.file, CHUNK_BYTES);
      let outputTokens = 0;
      let totalTokens = 0;
      let lastMessage = '';
      for (let i = tail.length - 1; i >= 0; i--) {
        const l = tail[i].trim();
        if (!l) continue;
        let ev;
        try {
          ev = JSON.parse(l);
        } catch {
          continue;
        }
        if (!ev || typeof ev !== 'object') continue;
        if (!model && ev.type === 'turn_context' && ev.payload?.model) {
          model = ev.payload.model;
        }
        if (!totalTokens && ev.type === 'event_msg' && ev.payload?.type === 'token_count' && ev.payload.info?.total_token_usage) {
          const u = ev.payload.info.total_token_usage;
          outputTokens = Number(u.output_tokens) || 0;
          totalTokens = Number(u.total_tokens) || 0;
        }
        if (!lastMessage && ev.type === 'event_msg' && ev.payload?.type === 'task_complete' && ev.payload.last_agent_message) {
          lastMessage = String(ev.payload.last_agent_message).trim();
        }
        if (totalTokens && lastMessage && model) break;
      }

      const providerGuess =
        meta.model_provider === 'ssll_deepseek' || (model && /deepseek/i.test(model))
          ? 'deepseek'
          : meta.model_provider === 'ssll'
          ? 'ssll'
          : 'official';

      const safeFirstPrompt = applyRedact(firstPrompt).replace(/\s+/g, ' ').slice(0, 240);
      const safeLastMessage = applyRedact(lastMessage).replace(/\s+/g, ' ').slice(0, 320);

      if (normQuery) {
        const hay = `${sessionId} ${cwd} ${model || ''} ${providerGuess} ${safeFirstPrompt} ${safeLastMessage}`.toLowerCase();
        if (!hay.includes(normQuery)) continue;
      }

      results.push({
        sessionId: String(sessionId),
        cwd,
        model: model || 'unknown',
        providerGuess,
        firstPrompt: safeFirstPrompt,
        lastMessage: safeLastMessage,
        totalTokens,
        outputTokens,
        updatedAt: cand.mtimeMs,
        startedAt: Number.isFinite(meta._ts) ? meta._ts : cand.mtimeMs,
        sizeBytes: cand.size,
        source: meta.originator || meta.source || 'codex',
        filePath: cand.file,
      });
    } catch {}
  }

  return results;
}
