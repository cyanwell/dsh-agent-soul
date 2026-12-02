// src/adapters/harnesses.mjs —— 五平台宿主统一兼容注册表
// ============================================================================
// 覆盖全部 5 个宿主平台：
//   1. dsh          (DeepSeek Harness)
//   2. antigravity  (Antigravity / Gemini Agent)
//   3. claude-code  (Claude Code CLI)
//   4. codex        (OpenAI Codex CLI)
//   5. zcode        (ZCode)
//
// 原则：
//   · 全程只读探测与只读会话扫描，绝不写任何外部宿主文件；
//   · 严禁硬编码任何真实用户名、绝对个人路径或密钥原文（路径统一经 redactHome 脱敏，凭据用占位符）；
//   · 为每个平台提供统一契约：detectInstalled / capabilities / readSessions / generateMcpConfig；
//   · 导出 getHarnessesOverview({ controlHub, config, port }) 供 HTTP API（GET /api/harnesses）直接挂载。

import fs from 'node:fs';
import fsPromises from 'node:fs/promises';
import os from 'node:os';
import path from 'node:path';
import { redactHome } from '../util/redact-home.mjs';
import {
  listAntigravityConversations,
  resolveTranscriptSource,
  readAntigravityTranscript,
  toAgyFrames,
  summarizeToolTrace,
} from '../migrate/antigravity.mjs';

export const HARNESS_IDS = Object.freeze([
  'dsh',
  'antigravity',
  'claude-code',
  'codex',
  'zcode',
]);

export const DETECT_CACHE_TTL_MS = 30 * 1000;
const DETECT_CACHE_MAX_ENTRIES = 128;

/** key -> { at: number, value: { installed, paths, redactedPaths, evidence } } */
const detectCache = new Map();
/** key -> Promise */
const detectInflight = new Map();

export function clearHarnessDetectCache() {
  detectCache.clear();
  detectInflight.clear();
}

function cloneDetected(val) {
  return {
    installed: Boolean(val.installed),
    paths: Array.isArray(val.paths) ? val.paths.slice() : [],
    redactedPaths: Array.isArray(val.redactedPaths) ? val.redactedPaths.slice() : [],
    evidence: Array.isArray(val.evidence) ? val.evidence.slice() : [],
  };
}

function setDetectCache(key, value, now = Date.now()) {
  if (detectCache.size >= DETECT_CACHE_MAX_ENTRIES && !detectCache.has(key)) {
    const oldestKey = detectCache.keys().next().value;
    if (oldestKey !== undefined) detectCache.delete(oldestKey);
  }
  detectCache.set(key, { at: now, value: cloneDetected(value) });
}

function safeStat(p) {
  if (!p) return null;
  try { return fs.statSync(p); } catch { return null; }
}

async function safeStatAsync(p) {
  if (!p) return null;
  try { return await fsPromises.stat(p); } catch { return null; }
}

function existsDir(p) {
  const st = safeStat(p);
  return Boolean(st && st.isDirectory());
}

function existsFile(p) {
  const st = safeStat(p);
  return Boolean(st && st.isFile());
}

function existsAny(p) {
  return Boolean(safeStat(p));
}

async function existsAnyAsync(p) {
  return Boolean(await safeStatAsync(p));
}

function buildDetectPlan(harnessId, opts = {}) {
  const homeDir = opts.homeDir || os.homedir();
  const env = opts.env || process.env;
  const config = opts.config || null;
  const workspaceDir = opts.workspaceDir || null;

  if (harnessId === 'dsh') {
    const cands = [
      env.DSH_HOME ? { p: path.resolve(env.DSH_HOME), tag: 'DSH_HOME' } : null,
      config && config.sync && config.sync.sourceRoot ? { p: path.resolve(config.sync.sourceRoot), tag: 'config.sync.sourceRoot' } : null,
      { p: path.join(homeDir, '.dsh'), tag: '~/.dsh' },
      env.LOCALAPPDATA ? { p: path.join(env.LOCALAPPDATA, 'Programs', 'DeepSeek Harness'), tag: 'LocalAppData' } : null,
    ].filter(Boolean);
    return {
      key: `dsh|${homeDir}|${env.DSH_HOME || ''}|${(config && config.sync && config.sync.sourceRoot) || ''}|${env.LOCALAPPDATA || ''}`,
      homeDir,
      cands,
      rootOverride: null,
    };
  }
  if (harnessId === 'antigravity') {
    const agyRoot = env.ANTIGRAVITY_HOME || path.join(homeDir, '.gemini', 'antigravity');
    return {
      key: `antigravity|${homeDir}|${agyRoot}`,
      homeDir,
      cands: [
        { p: path.join(agyRoot, 'conversation_summaries.db'), tag: 'conversation_summaries.db' },
        { p: path.join(agyRoot, 'mcp_config.json'), tag: 'mcp_config.json' },
        { p: path.join(agyRoot, 'brain'), tag: 'brain/' },
        { p: path.join(agyRoot, 'conversations'), tag: 'conversations/' },
      ],
      rootOverride: agyRoot,
    };
  }
  if (harnessId === 'claude-code') {
    const claudeDir = env.CLAUDE_CONFIG_DIR || path.join(homeDir, '.claude');
    return {
      key: `claude-code|${homeDir}|${claudeDir}`,
      homeDir,
      cands: [
        { p: path.join(claudeDir, 'projects'), tag: '.claude/projects' },
        { p: path.join(claudeDir, 'settings.json'), tag: '.claude/settings.json' },
        { p: path.join(homeDir, '.claude.json'), tag: '.claude.json' },
      ],
      rootOverride: claudeDir,
    };
  }
  if (harnessId === 'codex') {
    const codexDir = env.CODEX_HOME || path.join(homeDir, '.codex');
    return {
      key: `codex|${homeDir}|${codexDir}`,
      homeDir,
      cands: [
        { p: path.join(codexDir, 'sessions'), tag: '.codex/sessions' },
        { p: path.join(codexDir, 'config.toml'), tag: '.codex/config.toml' },
        { p: path.join(codexDir, 'auth.json'), tag: '.codex/auth.json' },
      ],
      rootOverride: codexDir,
    };
  }
  if (harnessId === 'zcode') {
    const cands = [
      env.ZCODE_HOME ? { p: path.resolve(env.ZCODE_HOME), tag: 'ZCODE_HOME' } : null,
      { p: path.join(homeDir, '.zcode'), tag: '~/.zcode' },
      { p: path.join(homeDir, '.config', 'zcode'), tag: '~/.config/zcode' },
      workspaceDir ? { p: path.join(path.resolve(workspaceDir), '.zcode'), tag: '<workspace>/.zcode' } : null,
    ].filter(Boolean);
    return {
      key: `zcode|${homeDir}|${env.ZCODE_HOME || ''}|${workspaceDir ? path.resolve(workspaceDir) : ''}`,
      homeDir,
      cands,
      rootOverride: null,
    };
  }
  return null;
}

function finalizeDetectResult(plan, found, evidence) {
  if (plan.rootOverride) {
    return {
      installed: found.length > 0,
      paths: found.length ? [plan.rootOverride] : [],
      redactedPaths: found.length ? [redactHome(plan.rootOverride, plan.homeDir)] : [],
      evidence,
    };
  }
  return {
    installed: found.length > 0,
    paths: found,
    redactedPaths: found.map((p) => redactHome(p, plan.homeDir)),
    evidence,
  };
}

function runDetectPlanSync(plan) {
  const found = [];
  const evidence = [];
  for (const c of plan.cands) {
    if (existsAny(c.p)) {
      found.push(c.p);
      evidence.push(c.tag);
    }
  }
  return finalizeDetectResult(plan, found, evidence);
}

async function runDetectPlanAsync(plan) {
  const checks = await Promise.all(plan.cands.map(async (c) => ({ c, ok: await existsAnyAsync(c.p) })));
  const found = [];
  const evidence = [];
  for (const item of checks) {
    if (item.ok) {
      found.push(item.c.p);
      evidence.push(item.c.tag);
    }
  }
  return finalizeDetectResult(plan, found, evidence);
}

export async function detectHarnessInstalledAsync(harnessId, opts = {}) {
  const plan = buildDetectPlan(harnessId, opts);
  if (!plan) return { installed: false, paths: [], redactedPaths: [], evidence: [] };
  const ttlMs = Number.isFinite(Number(opts.ttlMs)) ? Math.max(0, Number(opts.ttlMs)) : DETECT_CACHE_TTL_MS;
  const fresh = opts.fresh === true;
  const now = Date.now();
  const cached = detectCache.get(plan.key);
  if (!fresh && cached && (now - cached.at) < ttlMs) {
    return cloneDetected(cached.value);
  }
  if (!fresh && detectInflight.has(plan.key)) {
    return cloneDetected(await detectInflight.get(plan.key));
  }
  const p = runDetectPlanAsync(plan)
    .then((val) => {
      setDetectCache(plan.key, val);
      detectInflight.delete(plan.key);
      return val;
    })
    .catch((err) => {
      detectInflight.delete(plan.key);
      throw err;
    });
  detectInflight.set(plan.key, p);
  return cloneDetected(await p);
}

function detectHarnessInstalledCachedSync(harnessId, opts = {}) {
  const plan = buildDetectPlan(harnessId, opts);
  if (!plan) return { installed: false, paths: [], redactedPaths: [], evidence: [] };
  const ttlMs = Number.isFinite(Number(opts.ttlMs)) ? Math.max(0, Number(opts.ttlMs)) : DETECT_CACHE_TTL_MS;
  const fresh = opts.fresh === true;
  const now = Date.now();
  const cached = detectCache.get(plan.key);
  if (!fresh && cached) {
    if ((now - cached.at) < ttlMs) {
      return cloneDetected(cached.value);
    }
    // Stale-while-revalidate: return cached value immediately and refresh asynchronously off the main thread.
    if (!detectInflight.has(plan.key)) {
      detectHarnessInstalledAsync(harnessId, { ...opts, fresh: true }).catch(() => {});
    }
    return cloneDetected(cached.value);
  }
  const val = runDetectPlanSync(plan);
  setDetectCache(plan.key, val, now);
  return cloneDetected(val);
}

export async function refreshAllHarnessesDetectionAsync(opts = {}) {
  const entries = await Promise.all(
    HARNESS_IDS.map(async (id) => [id, await detectHarnessInstalledAsync(id, { ...opts, fresh: true })]),
  );
  return Object.fromEntries(entries);
}

function truncateText(s, maxLen = 4000) {
  const str = String(s == null ? '' : s).trim();
  if (str.length <= maxLen) return str;
  return str.slice(0, maxLen) + '\n...(truncated, total ' + str.length + ' chars)';
}

function walkFiles(rootDir, predicate, { maxDepth = 5, maxFiles = 2000 } = {}) {
  const out = [];
  if (!existsDir(rootDir)) return out;
  const stack = [{ dir: rootDir, depth: 0 }];
  while (stack.length && out.length < maxFiles) {
    const { dir, depth } = stack.pop();
    let ents;
    try { ents = fs.readdirSync(dir, { withFileTypes: true }); } catch { continue; }
    for (const e of ents) {
      if (out.length >= maxFiles) break;
      const full = path.join(dir, e.name);
      if (e.isDirectory()) {
        if (depth < maxDepth && e.name !== 'node_modules' && e.name !== '.git') {
          stack.push({ dir: full, depth: depth + 1 });
        }
      } else if (e.isFile() && predicate(e.name, full)) {
        const st = safeStat(full);
        if (st) out.push({ path: full, name: e.name, mtimeMs: st.mtimeMs, size: st.size });
      }
    }
  }
  out.sort((a, b) => b.mtimeMs - a.mtimeMs);
  return out;
}

function extractTextFromBlocks(content, maxToolTraceLen = 1200) {
  if (typeof content === 'string') return content.trim();
  if (!Array.isArray(content)) {
    if (content && typeof content === 'object') {
      if (typeof content.text === 'string') return content.text.trim();
      if (typeof content.content === 'string') return content.content.trim();
    }
    return '';
  }
  const parts = [];
  for (const b of content) {
    if (!b) continue;
    if (typeof b === 'string') {
      if (b.trim()) parts.push(b.trim());
      continue;
    }
    if ((b.type === 'text' || b.type === 'input_text' || b.type === 'output_text') && typeof b.text === 'string' && b.text.trim()) {
      parts.push(b.text.trim());
    } else if (b.type === 'thinking' && typeof b.thinking === 'string' && b.thinking.trim()) {
      parts.push('[thinking] ' + summarizeToolTrace(b.thinking, maxToolTraceLen));
    } else if (b.type === 'tool_use' && b.name) {
      parts.push('[tool_use] ' + String(b.name));
    } else if (b.type === 'tool_result') {
      const body = extractTextFromBlocks(b.content, maxToolTraceLen);
      if (body) parts.push('[tool_result] ' + summarizeToolTrace(body, maxToolTraceLen));
    }
  }
  return parts.join('\n').trim();
}

function deriveTitle(frames, fallback = '') {
  for (const f of frames) {
    if (f.type === 'user' && f.text) {
      const firstLine = f.text.split(/\r?\n/)[0].trim();
      if (firstLine) return firstLine.slice(0, 80);
    }
  }
  return String(fallback || '').slice(0, 80);
}

// ── 只读 JSONL 解析器（Claude Code / Codex / ZCode）──────────────────────────

/**
 * 解析 Claude Code 会话 JSONL（~/.claude/projects/<project>/<session>.jsonl）。
 */
export function parseClaudeCodeJsonl(rawText, opts = {}) {
  const maxTextLen = Number(opts.maxTextLen) > 0 ? Number(opts.maxTextLen) : 4000;
  const maxToolTraceLen = Number(opts.maxToolTraceLen) > 0 ? Number(opts.maxToolTraceLen) : 1200;
  const maxFrames = Number(opts.maxFrames) > 0 ? Number(opts.maxFrames) : 500;
  const frames = [];
  let badLines = 0;
  let sessionId = null;
  let cwd = null;
  let summaryTitle = '';
  let updatedAt = null;
  let seq = 0;

  for (const line of String(rawText || '').split(/\r?\n/)) {
    const s = line.trim();
    if (!s) continue;
    let rec;
    try { rec = JSON.parse(s); } catch { badLines++; continue; }
    if (!rec || typeof rec !== 'object') continue;

    if (!sessionId && rec.sessionId) sessionId = String(rec.sessionId);
    if (!cwd && rec.cwd) cwd = String(rec.cwd);
    if (rec.timestamp) updatedAt = String(rec.timestamp);

    if (rec.type === 'summary' && rec.summary) {
      summaryTitle = String(rec.summary).trim();
      continue;
    }

    const role = (rec.message && rec.message.role) || rec.role || rec.type || '';
    let frameType = null;
    if (role === 'user') frameType = 'user';
    else if (role === 'assistant') frameType = 'assistant';
    else if (role === 'system') frameType = 'system';
    else if (rec.type === 'tool_result' || rec.type === 'event') frameType = 'event';
    else continue;

    const rawContent = rec.message ? rec.message.content : (rec.content ?? rec.text ?? '');
    const text = extractTextFromBlocks(rawContent, maxToolTraceLen);
    if (!text) continue;

    seq += 1;
    frames.push({
      type: frameType,
      text: truncateText(text, maxTextLen),
      t: rec.timestamp || null,
      meta: {
        host: 'claude-code',
        harness: 'claude-code',
        seq,
        ...(rec.uuid ? { uuid: String(rec.uuid) } : {}),
        ...(rec.isSidechain ? { isSidechain: true } : {}),
        ...(rec.message && rec.message.model ? { model: String(rec.message.model) } : {}),
      },
    });
  }

  return {
    sessionId,
    cwd,
    title: summaryTitle || deriveTitle(frames),
    updatedAt,
    badLines,
    totalFrames: frames.length,
    frames: frames.slice(-maxFrames),
  };
}

/**
 * 解析 Codex CLI 会话 JSONL（~/.codex/sessions/YYYY/MM/DD/rollout-*.jsonl）。
 * 兼容新版 { type: 'session_meta'|'response_item'|'event_msg', payload } 与旧版平铺 { role, content }。
 */
export function parseCodexJsonl(rawText, opts = {}) {
  const maxTextLen = Number(opts.maxTextLen) > 0 ? Number(opts.maxTextLen) : 4000;
  const maxToolTraceLen = Number(opts.maxToolTraceLen) > 0 ? Number(opts.maxToolTraceLen) : 1200;
  const maxFrames = Number(opts.maxFrames) > 0 ? Number(opts.maxFrames) : 500;
  const frames = [];
  let badLines = 0;
  let sessionId = null;
  let cwd = null;
  let updatedAt = null;
  let seq = 0;

  for (const line of String(rawText || '').split(/\r?\n/)) {
    const s = line.trim();
    if (!s) continue;
    let rec;
    try { rec = JSON.parse(s); } catch { badLines++; continue; }
    if (!rec || typeof rec !== 'object') continue;

    const ts = rec.timestamp || (rec.payload && rec.payload.timestamp) || null;
    if (ts) updatedAt = String(ts);

    if (rec.type === 'session_meta' && rec.payload) {
      if (rec.payload.id) sessionId = String(rec.payload.id);
      if (rec.payload.cwd) cwd = String(rec.payload.cwd);
      continue;
    }

    if (rec.type === 'response_item' && rec.payload) {
      const p = rec.payload;
      if (p.type === 'message') {
        const r = String(p.role || '').toLowerCase();
        const frameType = r === 'user' ? 'user' : (r === 'assistant' ? 'assistant' : (r === 'system' || r === 'developer' ? 'system' : null));
        if (!frameType) continue;
        const text = extractTextFromBlocks(p.content, maxToolTraceLen);
        if (!text) continue;
        seq += 1;
        frames.push({
          type: frameType,
          text: truncateText(text, maxTextLen),
          t: ts,
          meta: { host: 'codex', harness: 'codex', seq, itemType: p.type },
        });
      } else if (p.type === 'function_call' && p.name) {
        seq += 1;
        const argSummary = p.arguments ? summarizeToolTrace(p.arguments, Math.min(400, maxToolTraceLen)) : '';
        frames.push({
          type: 'event',
          text: '[function_call] ' + String(p.name) + (argSummary ? ' ' + argSummary : ''),
          t: ts,
          meta: { host: 'codex', harness: 'codex', seq, itemType: p.type, callId: p.call_id || null },
        });
      } else if (p.type === 'function_call_output') {
        const out = summarizeToolTrace(p.output || '', maxToolTraceLen);
        if (!out) continue;
        seq += 1;
        frames.push({
          type: 'event',
          text: '[function_call_output] ' + out,
          t: ts,
          meta: { host: 'codex', harness: 'codex', seq, itemType: p.type, callId: p.call_id || null },
        });
      }
      continue;
    }

    if (rec.type === 'event_msg' && rec.payload) {
      const p = rec.payload;
      if (p.type === 'user_message' && p.message) {
        seq += 1;
        frames.push({
          type: 'user',
          text: truncateText(String(p.message), maxTextLen),
          t: ts,
          meta: { host: 'codex', harness: 'codex', seq, eventType: p.type },
        });
      } else if (p.type === 'agent_message' && p.message) {
        seq += 1;
        frames.push({
          type: 'assistant',
          text: truncateText(String(p.message), maxTextLen),
          t: ts,
          meta: { host: 'codex', harness: 'codex', seq, eventType: p.type },
        });
      }
      continue;
    }

    // 兼容平铺格式 { role, content }
    if (rec.role) {
      const r = String(rec.role).toLowerCase();
      const frameType = r === 'user' ? 'user' : (r === 'assistant' ? 'assistant' : (r === 'system' ? 'system' : null));
      if (!frameType) continue;
      const text = extractTextFromBlocks(rec.content ?? rec.text ?? '', maxToolTraceLen);
      if (!text) continue;
      seq += 1;
      frames.push({
        type: frameType,
        text: truncateText(text, maxTextLen),
        t: ts,
        meta: { host: 'codex', harness: 'codex', seq },
      });
    }
  }

  return {
    sessionId,
    cwd,
    title: deriveTitle(frames),
    updatedAt,
    badLines,
    totalFrames: frames.length,
    frames: frames.slice(-maxFrames),
  };
}

// 解析 ZCode 会话 JSONL（~/.zcode/sessions/<subdir>/*.jsonl 或工作区 .zcode/sessions/<subdir>/*.jsonl）。
export function parseZCodeJsonl(rawText, opts = {}) {
  const maxTextLen = Number(opts.maxTextLen) > 0 ? Number(opts.maxTextLen) : 4000;
  const maxToolTraceLen = Number(opts.maxToolTraceLen) > 0 ? Number(opts.maxToolTraceLen) : 1200;
  const maxFrames = Number(opts.maxFrames) > 0 ? Number(opts.maxFrames) : 500;
  const frames = [];
  let badLines = 0;
  let sessionId = null;
  let cwd = null;
  let title = '';
  let updatedAt = null;
  let seq = 0;

  for (const line of String(rawText || '').split(/\r?\n/)) {
    const s = line.trim();
    if (!s) continue;
    let rec;
    try { rec = JSON.parse(s); } catch { badLines++; continue; }
    if (!rec || typeof rec !== 'object') continue;

    if (!sessionId && (rec.sessionId || rec.session_id || rec.id)) {
      if (rec.type === 'session' || rec.type === 'meta' || rec.sessionId || rec.session_id) {
        sessionId = String(rec.sessionId || rec.session_id || rec.id);
      }
    }
    if (!cwd && (rec.cwd || rec.workspace)) cwd = String(rec.cwd || rec.workspace);
    if (!title && rec.title) title = String(rec.title).trim();
    const ts = rec.timestamp || rec.t || rec.createdAt || null;
    if (ts) updatedAt = String(ts);

    if (rec.type === 'session' || rec.type === 'meta') continue;

    const rawRole = String(rec.role || rec.type || '').toLowerCase();
    let frameType = null;
    if (rawRole === 'user' || rawRole === 'human') frameType = 'user';
    else if (rawRole === 'assistant' || rawRole === 'model' || rawRole === 'ai') frameType = 'assistant';
    else if (rawRole === 'system') frameType = 'system';
    else if (rawRole === 'tool' || rawRole === 'tool_result' || rawRole === 'event') frameType = 'event';
    else continue;

    const text = extractTextFromBlocks(rec.content ?? rec.text ?? rec.message ?? '', maxToolTraceLen);
    if (!text) continue;
    seq += 1;
    frames.push({
      type: frameType,
      text: truncateText(text, maxTextLen),
      t: ts ? String(ts) : null,
      meta: {
        host: 'zcode',
        harness: 'zcode',
        seq: Number.isFinite(Number(rec.seq)) ? Number(rec.seq) : seq,
        ...(rec.model ? { model: String(rec.model) } : {}),
      },
    });
  }

  return {
    sessionId,
    cwd,
    title: title || deriveTitle(frames),
    updatedAt,
    badLines,
    totalFrames: frames.length,
    frames: frames.slice(-maxFrames),
  };
}

// ── MCP 配置构造辅助 ──────────────────────────────────────────────────────────

function normalizeMcpUrls({ baseUrl = 'http://127.0.0.1:7310', mcpPath = '/mcp' } = {}) {
  const cleanBase = String(baseUrl || 'http://127.0.0.1:7310').replace(/\/+$/, '');
  const cleanPath = String(mcpPath || '/mcp').startsWith('/') ? String(mcpPath || '/mcp') : '/' + String(mcpPath);
  return {
    baseUrl: cleanBase,
    mcpPath: cleanPath,
    httpUrl: cleanBase + cleanPath,
  };
}

// ── 五平台注册表定义 ──────────────────────────────────────────────────────────

const DSH_HARNESS = {
  id: 'dsh',
  name: 'DeepSeek Harness (DSH)',
  vendor: 'DSH',
  description: '完整控制通道 + 实时会话增量同步 + 上下文手术 + 主动唤醒的原生宿主。',
  capabilities: Object.freeze({
    mcp: true,
    sessionSync: true,
    controlChannel: true,
    activeWake: true,
    contextSurgery: true,
    hostStatus: true,
  }),
  detectInstalled(opts = {}) {
    return detectHarnessInstalledCachedSync('dsh', opts);
  },
  detectInstalledAsync(opts = {}) {
    return detectHarnessInstalledAsync('dsh', opts);
  },
  readSessions({ root = null, homeDir = os.homedir(), env = process.env, limit = 50 } = {}) {
    const sessRoot = root
      || (env.DSH_HOME ? path.join(env.DSH_HOME, 'sessions') : null)
      || path.join(homeDir, '.dsh', 'sessions');
    if (!existsDir(sessRoot)) {
      return { ok: true, harness: 'dsh', root: redactHome(sessRoot, homeDir), sessions: [], note: 'DSH sessions 目录不存在' };
    }
    const files = walkFiles(sessRoot, (name) => name === 'session.v4.jsonl.zstd', { maxDepth: 4, maxFiles: Math.max(limit * 4, 200) });
    const sessions = files.slice(0, limit).map((f) => {
      const rawId = path.basename(path.dirname(f.path));
      return {
        id: rawId,
        rawId,
        host: 'dsh',
        title: rawId,
        cwd: null,
        updatedAt: new Date(f.mtimeMs).toISOString(),
        sizeBytes: f.size,
        filePath: redactHome(f.path, homeDir),
        frameCount: null,
      };
    });
    return { ok: true, harness: 'dsh', root: redactHome(sessRoot, homeDir), sessions };
  },
  generateMcpConfig(opts = {}) {
    const { httpUrl } = normalizeMcpUrls(opts);
    const entry = opts.entryPath || '<AgentSoulDir>/src/adapters/mcp.mjs';
    const serversSnippet = {
      'agent-soul': {
        transport: 'stdio',
        command: opts.nodePath || 'node',
        args: [entry],
      },
      'agent-soul-http': {
        transport: 'streamable-http',
        url: httpUrl,
        headers: { 'x-soul-token': '<TOKEN_FROM_data/token.txt>' },
      },
    };
    return {
      harness: 'dsh',
      format: 'json',
      targetFile: '~/.dsh/mcp-hub/servers.json',
      snippet: JSON.stringify(serversSnippet, null, 2),
      pluginGuide: '启用 plugins/dsh-agent-soul-bridge 与 plugins/dsh-mcp-hub 即可获得完整控制通道与 MCP 工具。',
    };
  },
};

const ANTIGRAVITY_HARNESS = {
  id: 'antigravity',
  name: 'Antigravity',
  vendor: 'Google',
  description: '支持 MCP 全工具 + SQLite/transcript_full.jsonl 真源只读同步 + 只读状态桥接（不启用主动唤醒与上下文手术）。',
  capabilities: Object.freeze({
    mcp: true,
    sessionSync: true,
    controlChannel: true,
    activeWake: false,
    contextSurgery: false,
    hostStatus: true,
  }),
  detectInstalled(opts = {}) {
    return detectHarnessInstalledCachedSync('antigravity', opts);
  },
  detectInstalledAsync(opts = {}) {
    return detectHarnessInstalledAsync('antigravity', opts);
  },
  readSessions({ root = null, homeDir = os.homedir(), env = process.env, limit = 50, includeFrames = false, maxFramesPerSession = 200 } = {}) {
    const agyRoot = root || env.ANTIGRAVITY_HOME || path.join(homeDir, '.gemini', 'antigravity');
    const listRes = listAntigravityConversations(agyRoot);
    if (!listRes.ok) {
      return { ok: true, harness: 'antigravity', root: redactHome(agyRoot, homeDir), sessions: [], note: listRes.error };
    }
    const sessions = listRes.conversations.slice(0, limit).map((c) => {
      const src = resolveTranscriptSource(c.conversationId, agyRoot, null, { allowCompact: false });
      const item = {
        id: 'agy-' + c.conversationId,
        rawId: c.conversationId,
        host: 'antigravity',
        title: c.title || c.preview || c.conversationId,
        cwd: c.workspaceUris || null,
        updatedAt: c.lastModifiedTime || null,
        stepCount: c.stepCount,
        sourceKind: src.kind,
        authoritative: src.authoritative,
        filePath: src.path ? redactHome(src.path, homeDir) : null,
      };
      if (includeFrames && src.path) {
        try {
          const { records } = readAntigravityTranscript(src.path);
          const { frames } = toAgyFrames(records, { title: item.title });
          item.frameCount = frames.length;
          item.frames = frames.slice(-maxFramesPerSession);
        } catch {
          item.frameCount = 0;
          item.frames = [];
        }
      }
      return item;
    });
    return { ok: true, harness: 'antigravity', root: redactHome(agyRoot, homeDir), sessions };
  },
  generateMcpConfig(opts = {}) {
    const { httpUrl } = normalizeMcpUrls(opts);
    const entry = opts.entryPath || '<AgentSoulDir>/src/adapters/mcp.mjs';
    const cfg = {
      mcpServers: {
        'agent-soul': {
          serverUrl: httpUrl,
          headers: {
            'x-soul-token': '<TOKEN_FROM_data/token.txt>',
          },
        },
        'agent-soul-stdio': {
          command: opts.nodePath || 'node',
          args: [entry],
        },
      },
    };
    return {
      harness: 'antigravity',
      format: 'json',
      targetFile: '~/.gemini/antigravity/mcp_config.json',
      snippet: JSON.stringify(cfg, null, 2),
      note: '将 agent-soul 段合并入 ~/.gemini/antigravity/mcp_config.json（优先 HTTP，备选 stdio）。',
    };
  },
};

const CLAUDE_CODE_HARNESS = {
  id: 'claude-code',
  name: 'Claude Code',
  vendor: 'Anthropic',
  description: '通过标准 MCP 接入记忆工具，并支持只读扫描 ~/.claude/projects/**/*.jsonl 会话记录。',
  capabilities: Object.freeze({
    mcp: true,
    sessionSync: true,
    controlChannel: false,
    activeWake: false,
    contextSurgery: false,
    hostStatus: false,
  }),
  detectInstalled(opts = {}) {
    return detectHarnessInstalledCachedSync('claude-code', opts);
  },
  detectInstalledAsync(opts = {}) {
    return detectHarnessInstalledAsync('claude-code', opts);
  },
  readSessions({ root = null, homeDir = os.homedir(), env = process.env, limit = 50, includeFrames = false, maxFramesPerSession = 200, maxTextLen = 4000 } = {}) {
    const claudeDir = env.CLAUDE_CONFIG_DIR || path.join(homeDir, '.claude');
    const projectsRoot = root || path.join(claudeDir, 'projects');
    if (!existsDir(projectsRoot)) {
      return { ok: true, harness: 'claude-code', root: redactHome(projectsRoot, homeDir), sessions: [], note: 'Claude Code projects 目录不存在' };
    }
    const files = walkFiles(projectsRoot, (name) => name.endsWith('.jsonl'), { maxDepth: 4, maxFiles: Math.max(limit * 4, 200) });
    const sessions = [];
    for (const f of files.slice(0, limit)) {
      try {
        const raw = fs.readFileSync(f.path, 'utf8');
        const parsed = parseClaudeCodeJsonl(raw, { maxFrames: maxFramesPerSession, maxTextLen });
        const rawId = parsed.sessionId || path.basename(f.name, '.jsonl');
        const item = {
          id: 'claude-' + rawId,
          rawId,
          host: 'claude-code',
          title: parsed.title || rawId,
          cwd: parsed.cwd ? redactHome(parsed.cwd, homeDir) : null,
          updatedAt: parsed.updatedAt || new Date(f.mtimeMs).toISOString(),
          filePath: redactHome(f.path, homeDir),
          frameCount: parsed.totalFrames,
          badLines: parsed.badLines,
        };
        if (includeFrames) item.frames = parsed.frames;
        sessions.push(item);
      } catch { /* 单文件损坏不拖垮整批 */ }
    }
    return { ok: true, harness: 'claude-code', root: redactHome(projectsRoot, homeDir), sessions };
  },
  generateMcpConfig(opts = {}) {
    const { httpUrl } = normalizeMcpUrls(opts);
    const entry = opts.entryPath || '<AgentSoulDir>/src/adapters/mcp.mjs';
    const mcpJson = {
      mcpServers: {
        'agent-soul': {
          type: 'http',
          url: httpUrl,
          headers: {
            'x-soul-token': '<TOKEN_FROM_data/token.txt>',
          },
        },
      },
    };
    const cliCommand = `claude mcp add --transport http agent-soul ${httpUrl} --header "x-soul-token: <TOKEN_FROM_data/token.txt>"`;
    const cliStdioCommand = `claude mcp add agent-soul -- ${opts.nodePath || 'node'} "${entry}"`;
    return {
      harness: 'claude-code',
      format: 'json',
      targetFile: '.mcp.json',
      snippet: JSON.stringify(mcpJson, null, 2),
      cliCommand,
      cliStdioCommand,
    };
  },
};

const CODEX_HARNESS = {
  id: 'codex',
  name: 'OpenAI Codex CLI',
  vendor: 'OpenAI',
  description: '通过 ~/.codex/config.toml 接入 MCP，并支持只读扫描 ~/.codex/sessions/**/*.jsonl 会话。',
  capabilities: Object.freeze({
    mcp: true,
    sessionSync: true,
    controlChannel: false,
    activeWake: false,
    contextSurgery: false,
    hostStatus: false,
  }),
  detectInstalled(opts = {}) {
    return detectHarnessInstalledCachedSync('codex', opts);
  },
  detectInstalledAsync(opts = {}) {
    return detectHarnessInstalledAsync('codex', opts);
  },
  readSessions({ root = null, homeDir = os.homedir(), env = process.env, limit = 50, includeFrames = false, maxFramesPerSession = 200, maxTextLen = 4000 } = {}) {
    const codexDir = env.CODEX_HOME || path.join(homeDir, '.codex');
    const sessRoot = root || path.join(codexDir, 'sessions');
    if (!existsDir(sessRoot)) {
      return { ok: true, harness: 'codex', root: redactHome(sessRoot, homeDir), sessions: [], note: 'Codex sessions 目录不存在' };
    }
    const files = walkFiles(sessRoot, (name) => name.endsWith('.jsonl'), { maxDepth: 5, maxFiles: Math.max(limit * 4, 200) });
    const sessions = [];
    for (const f of files.slice(0, limit)) {
      try {
        const raw = fs.readFileSync(f.path, 'utf8');
        const parsed = parseCodexJsonl(raw, { maxFrames: maxFramesPerSession, maxTextLen });
        const rawId = parsed.sessionId || path.basename(f.name, '.jsonl');
        const item = {
          id: 'codex-' + rawId,
          rawId,
          host: 'codex',
          title: parsed.title || rawId,
          cwd: parsed.cwd ? redactHome(parsed.cwd, homeDir) : null,
          updatedAt: parsed.updatedAt || new Date(f.mtimeMs).toISOString(),
          filePath: redactHome(f.path, homeDir),
          frameCount: parsed.totalFrames,
          badLines: parsed.badLines,
        };
        if (includeFrames) item.frames = parsed.frames;
        sessions.push(item);
      } catch {}
    }
    return { ok: true, harness: 'codex', root: redactHome(sessRoot, homeDir), sessions };
  },
  generateMcpConfig(opts = {}) {
    const { httpUrl } = normalizeMcpUrls(opts);
    const entry = opts.entryPath || '<AgentSoulDir>/src/adapters/mcp.mjs';
    const nodeBin = opts.nodePath || 'node';
    const toml = [
      '# 加入 ~/.codex/config.toml',
      '[mcp_servers.agent_soul]',
      `url = "${httpUrl}"`,
      '',
      '[mcp_servers.agent_soul.http_headers]',
      'x-soul-token = "<TOKEN_FROM_data/token.txt>"',
      '',
      '# 或使用 stdio 传输：',
      '# [mcp_servers.agent_soul_stdio]',
      `# command = "${nodeBin}"`,
      `# args = ["${entry}"]`,
    ].join('\n');
    return {
      harness: 'codex',
      format: 'toml',
      targetFile: '~/.codex/config.toml',
      snippet: toml,
    };
  },
};

const ZCODE_HARNESS = {
  id: 'zcode',
  name: 'ZCode',
  vendor: 'ZCode',
  description: '支持标准 MCP JSON 配置接入，并支持只读扫描全局 ~/.zcode 或工作区 .zcode 标准 JSONL 会话。',
  capabilities: Object.freeze({
    mcp: true,
    sessionSync: true,
    controlChannel: false,
    activeWake: false,
    contextSurgery: false,
    hostStatus: false,
  }),
  detectInstalled(opts = {}) {
    return detectHarnessInstalledCachedSync('zcode', opts);
  },
  detectInstalledAsync(opts = {}) {
    return detectHarnessInstalledAsync('zcode', opts);
  },
  readSessions({ root = null, homeDir = os.homedir(), env = process.env, workspaceDir = null, limit = 50, includeFrames = false, maxFramesPerSession = 200, maxTextLen = 4000 } = {}) {
    const candidateRoots = [
      root,
      env.ZCODE_HOME ? path.join(env.ZCODE_HOME, 'sessions') : null,
      workspaceDir ? path.join(path.resolve(workspaceDir), '.zcode', 'sessions') : null,
      path.join(homeDir, '.zcode', 'sessions'),
      path.join(homeDir, '.config', 'zcode', 'sessions'),
    ].filter(Boolean);

    const activeRoot = candidateRoots.find((r) => existsDir(r)) || candidateRoots[0];
    if (!activeRoot || !existsDir(activeRoot)) {
      return { ok: true, harness: 'zcode', root: activeRoot ? redactHome(activeRoot, homeDir) : null, sessions: [], note: 'ZCode sessions 目录不存在' };
    }

    const files = walkFiles(activeRoot, (name) => name.endsWith('.jsonl'), { maxDepth: 4, maxFiles: Math.max(limit * 4, 200) });
    const sessions = [];
    for (const f of files.slice(0, limit)) {
      try {
        const raw = fs.readFileSync(f.path, 'utf8');
        const parsed = parseZCodeJsonl(raw, { maxFrames: maxFramesPerSession, maxTextLen });
        const rawId = parsed.sessionId || path.basename(f.name, '.jsonl');
        const item = {
          id: 'zcode-' + rawId,
          rawId,
          host: 'zcode',
          title: parsed.title || rawId,
          cwd: parsed.cwd ? redactHome(parsed.cwd, homeDir) : null,
          updatedAt: parsed.updatedAt || new Date(f.mtimeMs).toISOString(),
          filePath: redactHome(f.path, homeDir),
          frameCount: parsed.totalFrames,
          badLines: parsed.badLines,
        };
        if (includeFrames) item.frames = parsed.frames;
        sessions.push(item);
      } catch {}
    }

    // 兼容可选的 sessions.json 清单文件（仅在尚未由 jsonl 覆盖时补充元信息）
    const manifestPath = path.join(activeRoot, 'sessions.json');
    if (existsFile(manifestPath) && sessions.length < limit) {
      try {
        const manifest = JSON.parse(fs.readFileSync(manifestPath, 'utf8'));
        const rows = Array.isArray(manifest) ? manifest : (Array.isArray(manifest && manifest.sessions) ? manifest.sessions : []);
        const seen = new Set(sessions.map((s) => s.rawId));
        for (const row of rows) {
          if (sessions.length >= limit) break;
          const rawId = String((row && (row.id || row.sessionId)) || '').trim();
          if (!rawId || seen.has(rawId)) continue;
          seen.add(rawId);
          sessions.push({
            id: 'zcode-' + rawId,
            rawId,
            host: 'zcode',
            title: String((row && row.title) || rawId).slice(0, 80),
            cwd: row && row.cwd ? redactHome(String(row.cwd), homeDir) : null,
            updatedAt: (row && (row.updatedAt || row.updated_at)) || null,
            filePath: redactHome(manifestPath, homeDir),
            frameCount: Number.isFinite(Number(row && row.frameCount)) ? Number(row.frameCount) : 0,
          });
        }
      } catch {}
    }

    return { ok: true, harness: 'zcode', root: redactHome(activeRoot, homeDir), sessions };
  },
  generateMcpConfig(opts = {}) {
    const { httpUrl } = normalizeMcpUrls(opts);
    const entry = opts.entryPath || '<AgentSoulDir>/src/adapters/mcp.mjs';
    const cfg = {
      mcpServers: {
        'agent-soul': {
          transport: 'http',
          url: httpUrl,
          headers: {
            'x-soul-token': '<TOKEN_FROM_data/token.txt>',
          },
        },
        'agent-soul-stdio': {
          transport: 'stdio',
          command: opts.nodePath || 'node',
          args: [entry],
        },
      },
    };
    return {
      harness: 'zcode',
      format: 'json',
      targetFile: '~/.zcode/mcp.json',
      snippet: JSON.stringify(cfg, null, 2),
    };
  },
};

export const HARNESS_REGISTRY = Object.freeze({
  dsh: DSH_HARNESS,
  antigravity: ANTIGRAVITY_HARNESS,
  'claude-code': CLAUDE_CODE_HARNESS,
  codex: CODEX_HARNESS,
  zcode: ZCODE_HARNESS,
});

export function listHarnesses() {
  return HARNESS_IDS.map((id) => HARNESS_REGISTRY[id]);
}

export function getHarness(id) {
  const key = String(id || '').trim().toLowerCase();
  if (key === 'claude' || key === 'claudecode') return HARNESS_REGISTRY['claude-code'];
  if (key === 'agy') return HARNESS_REGISTRY.antigravity;
  return HARNESS_REGISTRY[key] || null;
}

function matchLiveConnections(harnessId, liveHosts) {
  if (!Array.isArray(liveHosts) || !liveHosts.length) return [];
  const norm = (s) => String(s || '').trim().toLowerCase();
  return liveHosts.filter((h) => {
    const name = norm(h && h.host);
    if (!name) return false;
    if (harnessId === 'dsh') return name === 'dsh' || name.startsWith('dsh-');
    if (harnessId === 'antigravity') return name === 'antigravity' || name === 'agy' || name.startsWith('antigravity-');
    return name === harnessId || name.startsWith(harnessId + '-');
  });
}

/**
 * 供 GET /api/harnesses 直接调用的五平台总览（全程只读、零隐私泄漏）。
 *
 * @param {{
 *   controlHub?: { snapshot?: () => any[] },
 *   config?: object,
 *   port?: number,
 *   host?: string,
 *   mcpPath?: string,
 *   homeDir?: string,
 *   env?: object,
 *   workspaceDir?: string,
 * }} [opts]
 */
export function getHarnessesOverview(opts = {}) {
  const o = opts || {};
  const cfg = o.config || {};
  const port = Number(o.port || cfg.port) || 7310;
  const host = String(o.host || cfg.host || '127.0.0.1');
  const displayHost = host === '0.0.0.0' || host === '::' ? '127.0.0.1' : host;
  const baseUrl = `http://${displayHost}:${port}`;
  const mcpPath = o.mcpPath || '/mcp';
  const homeDir = o.homeDir || os.homedir();
  const env = o.env || process.env;
  const workspaceDir = o.workspaceDir || cfg.workspace || null;

  let liveHosts = [];
  try {
    if (o.controlHub && typeof o.controlHub.snapshot === 'function') {
      liveHosts = o.controlHub.snapshot() || [];
    }
  } catch { liveHosts = []; }

  const harnesses = listHarnesses().map((h) => {
    const detected = h.detectInstalled({ homeDir, env, config: cfg, workspaceDir });
    const conns = matchLiveConnections(h.id, liveHosts);
    const liveCapabilities = conns.length && conns[0].capabilities ? conns[0].capabilities : null;
    const mcpConfig = h.generateMcpConfig({
      baseUrl,
      mcpPath,
      dataDir: cfg.dataDir ? redactHome(cfg.dataDir, homeDir) : 'data',
    });
    return {
      id: h.id,
      name: h.name,
      vendor: h.vendor,
      description: h.description,
      installed: detected.installed,
      detectedPaths: detected.redactedPaths,
      evidence: detected.evidence,
      connected: conns.length > 0,
      connections: conns.map((c) => ({
        id: c.id,
        host: c.host,
        transport: c.transport,
        caps: c.caps,
        capabilities: c.capabilities || null,
        calls: c.calls,
        failures: c.failures,
        connectedAt: c.connectedAt,
      })),
      capabilities: liveCapabilities ? { ...h.capabilities, ...liveCapabilities } : { ...h.capabilities },
      mcpConfig,
    };
  });

  return {
    ok: true,
    generatedAt: new Date().toISOString(),
    endpoint: { baseUrl, mcpUrl: baseUrl + mcpPath },
    total: harnesses.length,
    installedCount: harnesses.filter((x) => x.installed).length,
    connectedCount: harnesses.filter((x) => x.connected).length,
    harnesses,
  };
}
