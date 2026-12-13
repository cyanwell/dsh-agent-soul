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

export const PRIMARY_HARNESS_IDS = Object.freeze([
  'codex',
  'claude-code',
  'antigravity',
  'opencode',
  'generic-mcp',
]);

export const LEGACY_HARNESS_IDS = Object.freeze([
  'dsh',
  'zcode',
]);

export const ALL_HARNESS_IDS = Object.freeze([
  ...PRIMARY_HARNESS_IDS,
  ...LEGACY_HARNESS_IDS,
]);

export const LINK_STATES = Object.freeze({
  NOT_INSTALLED: 'not_installed',
  INSTALLED_UNLINKED: 'installed_unlinked',
  MCP_ONLY: 'mcp_only',
  FULL_LINKED: 'full_linked',
});

export const EVIDENCE_TTLS_MS = Object.freeze({
  CONTROL_HEARTBEAT_MS: 15 * 1000,
  CONTROL_STALE_MS: 45 * 1000,
  MCP_MS: 10 * 60 * 1000,
  ECHO_MS: 15 * 60 * 1000,
});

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
        headers: { 'x-soul-token': '${AGENT_SOUL_TOKEN}' },
      },
    };
    return {
      harness: 'dsh',
      format: 'json',
      targetFile: '~/.dsh/mcp-hub/servers.json',
      credentialMode: 'env_or_helper_ref',
      snippet: JSON.stringify(serversSnippet, null, 2),
      pluginGuide: '启用 plugins/dsh-agent-soul-bridge 与 plugins/dsh-mcp-hub 即可获得完整控制通道与 MCP 工具。',
      securityNote: '请通过环境变量 AGENT_SOUL_TOKEN、受信任的本地 header helper 或 stdio 中继注入凭据，切勿将明文令牌复制到聊天或配置文件。',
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
            'x-soul-token': '${AGENT_SOUL_TOKEN}',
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
      credentialMode: 'env_or_helper_ref',
      snippet: JSON.stringify(cfg, null, 2),
      note: '将 agent-soul 段合并入 ~/.gemini/antigravity/mcp_config.json（优先 HTTP 环境变量引用，无法安全引用时使用本地 stdio 中继）。',
      securityNote: '禁止复制明文令牌值到配置文件或对话中；若客户端不支持环境变量展开，请改用 agent-soul-stdio 本地受信任中继。',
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
            'x-soul-token': '${AGENT_SOUL_TOKEN}',
          },
        },
      },
    };
    const cliCommand = `claude mcp add --transport http agent-soul ${httpUrl} --header "x-soul-token: \${AGENT_SOUL_TOKEN}"`;
    const cliStdioCommand = `claude mcp add agent-soul -- ${opts.nodePath || 'node'} "${entry}"`;
    return {
      harness: 'claude-code',
      format: 'json',
      targetFile: '.mcp.json',
      credentialMode: 'env_or_helper_ref',
      snippet: JSON.stringify(mcpJson, null, 2),
      cliCommand,
      cliStdioCommand,
      securityNote: '仅通过受信任环境变量 ${AGENT_SOUL_TOKEN} 或本地 stdio 中继注入凭据，切勿将明文令牌写入仓库或聊天记录。',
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
      '# 加入 ~/.codex/config.toml（仅合并 agent_soul 段，勿改其他配置）',
      '[mcp_servers.agent_soul]',
      `url = "${httpUrl}"`,
      '',
      '# 安全凭据引用：从受信任进程环境变量 AGENT_SOUL_TOKEN 注入请求头（切勿写入明文令牌）',
      '[mcp_servers.agent_soul.env_http_headers]',
      'x-soul-token = "AGENT_SOUL_TOKEN"',
      '',
      '# 若当前版本不支持 env_http_headers，请改用本地受信任 stdio 中继：',
      '# [mcp_servers.agent_soul_stdio]',
      `# command = "${nodeBin}"`,
      `# args = ["${entry}"]`,
    ].join('\n');
    return {
      harness: 'codex',
      format: 'toml',
      targetFile: '~/.codex/config.toml',
      credentialMode: 'env_or_helper_ref',
      snippet: toml,
      securityNote: '使用 env_http_headers 引用环境变量 AGENT_SOUL_TOKEN 或本地受信任 stdio 中继，禁止复制明文令牌。',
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
            'x-soul-token': '${AGENT_SOUL_TOKEN}',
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
      credentialMode: 'env_or_helper_ref',
      snippet: JSON.stringify(cfg, null, 2),
      securityNote: '请使用环境变量 ${AGENT_SOUL_TOKEN} 或本地受信任 stdio 中继，严禁明文粘贴令牌。',
    };
  },
};

const OPENCODE_HARNESS = {
  id: 'opencode',
  name: 'OpenCode',
  vendor: 'OpenCode',
  description: '通过 OpenCode MCP 配置接入记忆与工具，并支持按版本校验只读会话导出与反向控制桥。',
  capabilities: Object.freeze({
    mcp: true,
    sessionSync: true,
    controlChannel: true,
    activeWake: false,
    contextSurgery: false,
    hostStatus: true,
  }),
  detectInstalled(opts = {}) {
    const det = detectHarnessV2('opencode', opts);
    return {
      installed: det.installed,
      paths: det.paths,
      redactedPaths: det.redactedPaths,
      evidence: det.evidence,
    };
  },
  async detectInstalledAsync(opts = {}) {
    return this.detectInstalled(opts);
  },
  readSessions({ root = null, homeDir = os.homedir(), env = process.env } = {}) {
    const dataRoot = root
      || env.OPENCODE_DATA_DIR
      || path.join(homeDir, '.local', 'share', 'opencode');
    return {
      ok: true,
      harness: 'opencode',
      root: redactHome(dataRoot, homeDir),
      sessions: [],
      note: 'OpenCode 会话同步仅消费经版本验证的只读导出或适配器，不直接猜测未知存储表结构。',
    };
  },
  generateMcpConfig(opts = {}) {
    const { httpUrl } = normalizeMcpUrls(opts);
    const entry = opts.entryPath || '<AgentSoulDir>/src/adapters/mcp.mjs';
    const cfg = {
      $schema: 'https://opencode.ai/config.json',
      mcp: {
        'agent-soul': {
          type: 'remote',
          url: httpUrl,
          enabled: true,
          headers: {
            'x-soul-token': '{env:AGENT_SOUL_TOKEN}',
          },
        },
        'agent-soul-stdio': {
          type: 'local',
          enabled: false,
          command: [opts.nodePath || 'node', entry],
        },
      },
    };
    return {
      harness: 'opencode',
      format: 'json',
      targetFile: '~/.config/opencode/opencode.json',
      credentialMode: 'env_or_helper_ref',
      snippet: JSON.stringify(cfg, null, 2),
      note: '按当前 OpenCode 版本 schema 合并 mcp.agent-soul 段（使用 {env:AGENT_SOUL_TOKEN} 引用环境变量，无法安全引用时启用本地 stdio 中继）。',
      securityNote: '严禁将明文令牌写入 opencode.json 或贴入对话。',
    };
  },
};

const GENERIC_MCP_HARNESS = {
  id: 'generic-mcp',
  name: 'Generic MCP Client',
  vendor: 'MCP Standard',
  description: '面向任意标准 MCP 客户端的显式登记入口，首选 Streamable HTTP 凭据引用或受信任本地 stdio-to-HTTP 中继。',
  capabilities: Object.freeze({
    mcp: true,
    sessionSync: false,
    controlChannel: false,
    activeWake: false,
    contextSurgery: false,
    hostStatus: false,
  }),
  detectInstalled(opts = {}) {
    const det = detectHarnessV2('generic-mcp', opts);
    return {
      installed: det.installed,
      paths: det.paths,
      redactedPaths: det.redactedPaths,
      evidence: det.evidence,
    };
  },
  async detectInstalledAsync(opts = {}) {
    return this.detectInstalled(opts);
  },
  readSessions() {
    return {
      ok: true,
      harness: 'generic-mcp',
      root: null,
      sessions: [],
      note: '通用 MCP 客户端无统一本地会话目录，需在登记后提供受支持的只读会话来源。',
    };
  },
  generateMcpConfig(opts = {}) {
    const { httpUrl } = normalizeMcpUrls(opts);
    const entry = opts.entryPath || '<AgentSoulDir>/src/adapters/mcp.mjs';
    const cfg = {
      mcpServers: {
        'agent-soul': {
          transport: 'streamable-http',
          url: httpUrl,
          headers: {
            'x-soul-token': '${AGENT_SOUL_TOKEN}',
          },
        },
        'agent-soul-stdio-relay': {
          transport: 'stdio',
          command: opts.nodePath || 'node',
          args: [entry],
        },
      },
    };
    return {
      harness: 'generic-mcp',
      format: 'json',
      targetFile: '<client-mcp-config>.json',
      credentialMode: 'env_or_helper_ref',
      snippet: JSON.stringify(cfg, null, 2),
      note: '首选 Streamable HTTP 并通过环境变量 AGENT_SOUL_TOKEN 注入请求头；不支持安全头引用时改用受信任本地 stdio 中继。',
      securityNote: '切勿在聊天或配置文件中写入明文令牌。',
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

export const ALL_HARNESS_REGISTRY = Object.freeze({
  codex: CODEX_HARNESS,
  'claude-code': CLAUDE_CODE_HARNESS,
  antigravity: ANTIGRAVITY_HARNESS,
  opencode: OPENCODE_HARNESS,
  'generic-mcp': GENERIC_MCP_HARNESS,
  dsh: DSH_HARNESS,
  zcode: ZCODE_HARNESS,
});

export function listHarnesses() {
  return HARNESS_IDS.map((id) => HARNESS_REGISTRY[id]);
}

export function listAllHarnesses() {
  return ALL_HARNESS_IDS.map((id) => ALL_HARNESS_REGISTRY[id]);
}

export function normalizeHarnessId(id) {
  const key = String(id || '').trim().toLowerCase();
  if (key === 'claude' || key === 'claudecode' || key === 'claude_code') return 'claude-code';
  if (key === 'agy') return 'antigravity';
  if (key === 'open-code' || key === 'open_code') return 'opencode';
  if (key === 'generic' || key === 'generic_mcp' || key === 'mcp') return 'generic-mcp';
  return ALL_HARNESS_REGISTRY[key] ? key : null;
}

export function getHarness(id) {
  const norm = normalizeHarnessId(id);
  return norm ? ALL_HARNESS_REGISTRY[norm] : null;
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

// ── Wave 7 只读探测与四态实测证据引擎 ───────────────────────────────────────

function collectTrustedBinDirs(homeDir, env, opts = {}) {
  const dirs = [];
  if (Array.isArray(opts.trustedBinDirs)) {
    for (const d of opts.trustedBinDirs) {
      if (d && typeof d === 'string') dirs.push(d);
    }
  } else {
    const pathEnv = String((env && (env.PATH || env.Path)) || '');
    if (pathEnv) {
      for (const seg of pathEnv.split(path.delimiter)) {
        const s = seg.trim();
        if (s) dirs.push(s);
      }
    }
    if (env && env.APPDATA) dirs.push(path.join(env.APPDATA, 'npm'));
    if (env && env.LOCALAPPDATA) dirs.push(path.join(env.LOCALAPPDATA, 'Programs'));
    if (homeDir) {
      dirs.push(path.join(homeDir, '.local', 'bin'));
      dirs.push(path.join(homeDir, '.npm-global', 'bin'));
      dirs.push(path.join(homeDir, '.opencode', 'bin'));
    }
  }
  return [...new Set(dirs)];
}

function findBinariesReadOnly(names, binDirs) {
  const exts = process.platform === 'win32' ? ['.exe', '.cmd', ''] : ['', '.exe', '.cmd'];
  const found = [];
  for (const dir of binDirs) {
    if (!dir) continue;
    for (const base of names) {
      for (const ext of exts) {
        const full = path.join(dir, base + ext);
        if (existsFile(full)) {
          found.push(full);
          break;
        }
      }
    }
  }
  return [...new Set(found)];
}

function extractRegisteredGenericClients(opts = {}) {
  const out = [];
  const pushItem = (item) => {
    if (!item || typeof item !== 'object') return;
    const plat = normalizeHarnessId(item.platformId || item.harnessId || item.platform || 'generic-mcp');
    if (plat !== 'generic-mcp') return;
    const hid = String(item.hostInstanceId || item.instanceId || item.id || '').trim();
    if (!hid) return;
    if (item.revoked === true || item.status === 'revoked') return;
    out.push({
      hostInstanceId: hid,
      label: String(item.label || item.name || hid),
      registeredAt: item.registeredAt || null,
    });
  };
  if (Array.isArray(opts.registeredClients)) {
    for (const c of opts.registeredClients) pushItem(c);
  }
  if (opts.config && Array.isArray(opts.config.genericMcpClients)) {
    for (const c of opts.config.genericMcpClients) pushItem(c);
  }
  return out;
}

/**
 * Wave 7 增强只读探测：
 *   · 零 shell / 零子进程执行；
 *   · 绝不读取 auth.json，也不因 auth.json 单独判安装或连通；
 *   · Codex 明确区分 Desktop 与 CLI；
 *   · Generic MCP 仅靠显式登记确认存在。
 */
export function detectHarnessV2(harnessId, opts = {}) {
  const normId = normalizeHarnessId(harnessId);
  const homeDir = opts.homeDir || os.homedir();
  const env = opts.env || process.env;
  const config = opts.config || null;
  const workspaceDir = opts.workspaceDir || null;
  const binDirs = collectTrustedBinDirs(homeDir, env, opts);

  const mk = ({
    installed = false,
    paths = [],
    evidence = [],
    locationHints = [],
    variants = [],
    residualOnly = false,
    reasonCodes = [],
  }) => {
    const uniqPaths = [...new Set(paths)];
    return {
      platformId: normId || String(harnessId || ''),
      installed: Boolean(installed),
      paths: uniqPaths,
      redactedPaths: uniqPaths.map((p) => redactHome(p, homeDir)),
      evidence: [...new Set(evidence)],
      locationHints: [...new Set(locationHints)],
      variants: [...new Set(variants)],
      residualOnly: Boolean(residualOnly),
      reasonCodes: [...new Set(reasonCodes)],
    };
  };

  if (!normId) {
    return mk({ installed: false, reasonCodes: ['unknown_harness'] });
  }

  if (normId === 'codex') {
    const codexDir = (env && env.CODEX_HOME) ? path.resolve(env.CODEX_HOME) : path.join(homeDir, '.codex');
    const paths = [];
    const evidence = [];
    const locationHints = [];
    const variants = [];
    const reasonCodes = [];

    // 1. Codex Desktop 只读应用安装位置检测
    const desktopCands = Array.isArray(opts.desktopInstallPaths)
      ? opts.desktopInstallPaths
      : [
        env && env.LOCALAPPDATA ? path.join(env.LOCALAPPDATA, 'Programs', 'Codex') : null,
        env && env.LOCALAPPDATA ? path.join(env.LOCALAPPDATA, 'Codex') : null,
        process.platform === 'darwin' ? '/Applications/Codex.app' : null,
      ].filter(Boolean);
    for (const p of desktopCands) {
      if (existsAny(p)) {
        paths.push(p);
        evidence.push('codex_desktop_app');
        variants.push('desktop');
      }
    }

    // 2. Codex CLI 可信安装目录可执行文件只读检测（不调用 shell）
    const cliBins = findBinariesReadOnly(['codex'], binDirs);
    for (const b of cliBins) {
      paths.push(b);
      evidence.push('codex_cli_binary');
      variants.push('cli');
    }

    // 3. 配置与会话目录仅作定位线索（绝不读取 auth.json）
    const cfgToml = path.join(codexDir, 'config.toml');
    const sessDir = path.join(codexDir, 'sessions');
    const authFile = path.join(codexDir, 'auth.json');
    if (existsFile(cfgToml)) {
      locationHints.push(redactHome(cfgToml, homeDir));
      evidence.push('codex_config_hint');
      paths.push(codexDir);
    }
    if (existsDir(sessDir)) {
      locationHints.push(redactHome(sessDir, homeDir));
      evidence.push('codex_sessions_hint');
      paths.push(codexDir);
    }

    const hasInstallOrConfig = variants.length > 0 || locationHints.length > 0;
    if (!hasInstallOrConfig && existsFile(authFile)) {
      // 仅残留 auth.json：绝不读取其内容，也绝不判为已安装或已连通！
      reasonCodes.push('codex_auth_residual_only');
      return mk({
        installed: false,
        paths: [],
        evidence: [],
        locationHints: [],
        variants: [],
        residualOnly: true,
        reasonCodes,
      });
    }

    if (!hasInstallOrConfig) reasonCodes.push('not_detected');
    return mk({
      installed: hasInstallOrConfig,
      paths,
      evidence,
      locationHints,
      variants,
      residualOnly: false,
      reasonCodes,
    });
  }

  if (normId === 'claude-code') {
    const claudeDir = (env && env.CLAUDE_CONFIG_DIR) ? path.resolve(env.CLAUDE_CONFIG_DIR) : path.join(homeDir, '.claude');
    const paths = [];
    const evidence = [];
    const locationHints = [];
    const variants = [];

    const cliBins = findBinariesReadOnly(['claude'], binDirs);
    for (const b of cliBins) {
      paths.push(b);
      evidence.push('claude_code_binary');
      variants.push('cli');
    }
    const hintSpecs = [
      { p: path.join(claudeDir, 'projects'), tag: 'claude_projects_hint', isDir: true },
      { p: path.join(claudeDir, 'settings.json'), tag: 'claude_settings_hint', isDir: false },
      { p: path.join(homeDir, '.claude.json'), tag: 'claude_user_config_hint', isDir: false },
    ];
    for (const h of hintSpecs) {
      if (h.isDir ? existsDir(h.p) : existsFile(h.p)) {
        locationHints.push(redactHome(h.p, homeDir));
        evidence.push(h.tag);
        paths.push(claudeDir);
      }
    }
    const installed = variants.length > 0 || locationHints.length > 0;
    return mk({
      installed,
      paths,
      evidence,
      locationHints,
      variants,
      reasonCodes: installed ? [] : ['not_detected'],
    });
  }

  if (normId === 'antigravity') {
    const agyRoot = (env && env.ANTIGRAVITY_HOME)
      ? path.resolve(env.ANTIGRAVITY_HOME)
      : path.join(homeDir, '.gemini', 'antigravity');
    const paths = [];
    const evidence = [];
    const locationHints = [];
    const variants = [];

    const appCands = Array.isArray(opts.desktopInstallPaths)
      ? opts.desktopInstallPaths
      : [
        env && env.LOCALAPPDATA ? path.join(env.LOCALAPPDATA, 'Programs', 'Antigravity') : null,
        process.platform === 'darwin' ? '/Applications/Antigravity.app' : null,
      ].filter(Boolean);
    for (const p of appCands) {
      if (existsAny(p)) {
        paths.push(p);
        evidence.push('antigravity_app');
        variants.push('desktop');
      }
    }
    const hintSpecs = [
      { p: path.join(agyRoot, 'conversation_summaries.db'), tag: 'antigravity_db_hint' },
      { p: path.join(agyRoot, 'mcp_config.json'), tag: 'antigravity_mcp_config_hint' },
      { p: path.join(agyRoot, 'brain'), tag: 'antigravity_brain_hint' },
      { p: path.join(agyRoot, 'conversations'), tag: 'antigravity_conversations_hint' },
    ];
    for (const h of hintSpecs) {
      if (existsAny(h.p)) {
        locationHints.push(redactHome(h.p, homeDir));
        evidence.push(h.tag);
        paths.push(agyRoot);
      }
    }
    const installed = variants.length > 0 || locationHints.length > 0;
    return mk({
      installed,
      paths,
      evidence,
      locationHints,
      variants,
      reasonCodes: installed ? [] : ['not_detected'],
    });
  }

  if (normId === 'opencode') {
    const cfgDir = (env && env.OPENCODE_CONFIG_DIR)
      ? path.resolve(env.OPENCODE_CONFIG_DIR)
      : path.join(homeDir, '.config', 'opencode');
    const dataDir = (env && env.OPENCODE_DATA_DIR)
      ? path.resolve(env.OPENCODE_DATA_DIR)
      : path.join(homeDir, '.local', 'share', 'opencode');
    const paths = [];
    const evidence = [];
    const locationHints = [];
    const variants = [];

    const cliBins = findBinariesReadOnly(['opencode'], binDirs);
    for (const b of cliBins) {
      paths.push(b);
      evidence.push('opencode_binary');
      variants.push('cli');
    }
    const hintSpecs = [
      { p: path.join(cfgDir, 'opencode.json'), tag: 'opencode_config_hint' },
      { p: path.join(cfgDir, 'config.json'), tag: 'opencode_legacy_config_hint' },
      { p: dataDir, tag: 'opencode_data_dir_hint' },
      workspaceDir ? { p: path.join(path.resolve(workspaceDir), 'opencode.json'), tag: 'opencode_workspace_config_hint' } : null,
    ].filter(Boolean);
    for (const h of hintSpecs) {
      if (existsAny(h.p)) {
        locationHints.push(redactHome(h.p, homeDir));
        evidence.push(h.tag);
        paths.push(h.p);
      }
    }
    const installed = variants.length > 0 || locationHints.length > 0;
    return mk({
      installed,
      paths,
      evidence,
      locationHints,
      variants,
      reasonCodes: installed ? [] : ['not_detected'],
    });
  }

  if (normId === 'generic-mcp') {
    const registered = extractRegisteredGenericClients(opts);
    const hasReg = registered.length > 0;
    return mk({
      installed: hasReg,
      paths: [],
      evidence: hasReg ? ['explicit_client_registration'] : [],
      locationHints: [],
      variants: hasReg ? ['registered'] : [],
      reasonCodes: hasReg ? [] : ['generic_client_not_registered'],
    });
  }

  // Legacy hosts: dsh / zcode（复用只读路径探测，但仍由 v2 四态引擎严格验真）
  const legacyDet = runDetectPlanSync(buildDetectPlan(normId, { homeDir, env, config, workspaceDir }));
  return mk({
    installed: legacyDet.installed,
    paths: legacyDet.paths,
    evidence: legacyDet.evidence,
    locationHints: legacyDet.redactedPaths,
    variants: legacyDet.installed ? ['legacy'] : [],
    reasonCodes: legacyDet.installed ? [] : ['not_detected'],
  });
}

function toTimestampMs(v) {
  if (v == null) return null;
  if (typeof v === 'number' && Number.isFinite(v)) return v;
  const parsed = Date.parse(String(v));
  return Number.isFinite(parsed) ? parsed : null;
}

function readRecordsFromStore(storeOrList, arg = undefined) {
  if (!storeOrList) return [];
  if (Array.isArray(storeOrList)) return storeOrList;
  if (storeOrList instanceof Map) return [...storeOrList.values()];
  if (typeof storeOrList === 'function') {
    try {
      const r = storeOrList(arg);
      return Array.isArray(r) ? r : [];
    } catch { return []; }
  }
  for (const method of ['list', 'listAll', 'snapshot', 'getAll', 'entries']) {
    if (typeof storeOrList[method] === 'function') {
      try {
        const r = storeOrList[method](arg);
        if (Array.isArray(r)) return r;
        if (r && typeof r[Symbol.iterator] === 'function') return [...r];
      } catch {}
    }
  }
  return [];
}

const LINK_STATE_RANK = Object.freeze({
  [LINK_STATES.NOT_INSTALLED]: 0,
  [LINK_STATES.INSTALLED_UNLINKED]: 1,
  [LINK_STATES.MCP_ONLY]: 2,
  [LINK_STATES.FULL_LINKED]: 3,
});

function evaluatePairingEvidence(rec, now, coreInstanceId) {
  if (!rec) {
    return { valid: false, status: 'unpaired', keyId: null, keyFingerprint: null, verifiedAt: null, reasonCodes: ['pairing_missing'] };
  }
  if (rec.coreInstanceId && coreInstanceId && String(rec.coreInstanceId) !== String(coreInstanceId)) {
    return { valid: false, status: 'core_mismatch', keyId: rec.keyId || null, keyFingerprint: rec.keyFingerprint || null, verifiedAt: null, reasonCodes: ['pairing_core_mismatch'] };
  }
  const revoked = rec.revoked === true || rec.status === 'revoked';
  if (revoked) {
    return {
      valid: false,
      revoked: true,
      status: 'revoked',
      keyId: rec.keyId || null,
      keyFingerprint: rec.keyFingerprint || null,
      revokedAt: toTimestampMs(rec.revokedAt),
      verifiedAt: toTimestampMs(rec.verifiedAt || rec.confirmedAt),
      reasonCodes: ['pairing_key_revoked'],
    };
  }
  const exp = toTimestampMs(rec.expiresAt);
  if (exp !== null && now > exp) {
    return {
      valid: false,
      status: 'expired',
      keyId: rec.keyId || null,
      keyFingerprint: rec.keyFingerprint || null,
      expiresAt: exp,
      verifiedAt: toTimestampMs(rec.verifiedAt || rec.confirmedAt),
      reasonCodes: ['pairing_key_expired'],
    };
  }
  const active = rec.status === 'active' || rec.status === 'paired' || rec.active === true;
  const pop = rec.proofOfPossession === true || rec.popVerified === true;
  if (!active || !pop) {
    return {
      valid: false,
      status: rec.status || 'pending',
      keyId: rec.keyId || null,
      keyFingerprint: rec.keyFingerprint || null,
      verifiedAt: toTimestampMs(rec.verifiedAt || rec.confirmedAt),
      reasonCodes: [!active ? 'pairing_not_active' : 'pairing_pop_unverified'],
    };
  }
  const rotatedAt = toTimestampMs(rec.rotatedAt);
  const activatedAt = toTimestampMs(rec.activatedAt);
  const verifiedAt = toTimestampMs(rec.verifiedAt || rec.confirmedAt) || now;
  const boundAt = rotatedAt ?? activatedAt ?? verifiedAt;
  return {
    valid: true,
    revoked: false,
    status: 'active',
    keyId: rec.keyId || null,
    keyFingerprint: rec.keyFingerprint || null,
    verifiedAt,
    rotatedAt,
    boundAt,
    expiresAt: exp,
    reasonCodes: [],
  };
}

function checkActiveBinding(rec, verifiedAt, prefix, binding = null) {
  if (!binding) return null;
  const { activeKeyId, activeKeyBoundAt, activeEpoch, activeEpochBoundAt } = binding;
  const recKeyId = rec && rec.keyId != null ? String(rec.keyId).trim() : '';
  const recEpoch = (rec && rec.connectionEpoch !== undefined && rec.connectionEpoch !== null)
    ? Number(rec.connectionEpoch)
    : null;

  if (activeKeyId) {
    if (recKeyId && recKeyId !== String(activeKeyId)) {
      return `${prefix}_key_mismatch`;
    }
    if (!recKeyId && activeKeyBoundAt !== null && verifiedAt !== null && verifiedAt < activeKeyBoundAt) {
      return `${prefix}_stale_for_active_key`;
    }
  }
  if (activeEpoch !== null && activeEpoch !== undefined) {
    if (recEpoch !== null && recEpoch !== Number(activeEpoch)) {
      return `${prefix}_epoch_mismatch`;
    }
    if (recEpoch === null && activeEpochBoundAt !== null && verifiedAt !== null && verifiedAt < activeEpochBoundAt) {
      return `${prefix}_stale_for_active_epoch`;
    }
  }
  return null;
}

function evaluateMcpEvidence(rec, now, coreInstanceId, ttlMs, revoked, binding = null) {
  if (revoked) {
    return { valid: false, verifiedAt: null, expiresAt: null, protocolVersion: null, keyId: null, connectionEpoch: null, reasonCodes: ['key_revoked'] };
  }
  if (!rec) {
    return { valid: false, verifiedAt: null, expiresAt: null, protocolVersion: null, keyId: null, connectionEpoch: null, reasonCodes: ['mcp_evidence_missing'] };
  }
  const recKeyId = rec.keyId || null;
  const recEpoch = rec.connectionEpoch ?? null;
  if (rec.invalidated === true) {
    return { valid: false, verifiedAt: toTimestampMs(rec.verifiedAt), expiresAt: null, protocolVersion: rec.protocolVersion || null, keyId: recKeyId, connectionEpoch: recEpoch, reasonCodes: [rec.invalidatedReason || 'mcp_invalidated'] };
  }
  if (rec.coreInstanceId && coreInstanceId && String(rec.coreInstanceId) !== String(coreInstanceId)) {
    return { valid: false, verifiedAt: null, expiresAt: null, protocolVersion: rec.protocolVersion || null, keyId: recKeyId, connectionEpoch: recEpoch, reasonCodes: ['mcp_core_mismatch'] };
  }
  // 严格拒绝假绿：必须同时完成受支持版本的 initialize + tools/list + 带一次性挑战的只读 tools/call
  const initOk = rec.initializeOk === true;
  const listOk = rec.toolsListOk === true;
  const challengeOk = rec.challengeCallOk === true;
  if (!initOk || !listOk || !challengeOk) {
    const reasons = [];
    if (!initOk) reasons.push('mcp_initialize_unverified');
    if (!listOk) reasons.push('mcp_tools_list_unverified');
    if (!challengeOk) reasons.push('mcp_challenge_call_unverified');
    return {
      valid: false,
      verifiedAt: toTimestampMs(rec.verifiedAt),
      expiresAt: null,
      protocolVersion: rec.protocolVersion || null,
      keyId: recKeyId,
      connectionEpoch: recEpoch,
      reasonCodes: reasons,
    };
  }
  const verifiedAt = toTimestampMs(rec.verifiedAt);
  if (verifiedAt === null) {
    return { valid: false, verifiedAt: null, expiresAt: null, protocolVersion: rec.protocolVersion || null, keyId: recKeyId, connectionEpoch: recEpoch, reasonCodes: ['mcp_timestamp_missing'] };
  }
  const expiresAt = verifiedAt + ttlMs;
  if (now > expiresAt) {
    return { valid: false, verifiedAt, expiresAt, protocolVersion: rec.protocolVersion || null, keyId: recKeyId, connectionEpoch: recEpoch, reasonCodes: ['mcp_evidence_expired'] };
  }
  const bindErr = checkActiveBinding(rec, verifiedAt, 'mcp', binding);
  if (bindErr) {
    return { valid: false, verifiedAt, expiresAt, protocolVersion: rec.protocolVersion || null, keyId: recKeyId, connectionEpoch: recEpoch, reasonCodes: [bindErr] };
  }
  return {
    valid: true,
    verifiedAt,
    expiresAt,
    protocolVersion: rec.protocolVersion || null,
    keyId: recKeyId,
    connectionEpoch: recEpoch,
    reasonCodes: [],
  };
}

function evaluateControlEvidence(rec, now, coreInstanceId, staleMs, revoked, binding = null) {
  if (revoked) {
    return { valid: false, protocolVersion: null, connectionEpoch: null, keyId: null, lastHeartbeatAt: null, leaseExpiresAt: null, reasonCodes: ['key_revoked'] };
  }
  if (!rec) {
    return { valid: false, protocolVersion: null, connectionEpoch: null, keyId: null, lastHeartbeatAt: null, leaseExpiresAt: null, reasonCodes: ['control_disconnected'] };
  }
  const recKeyId = rec.keyId || null;
  if (rec.protocolVersion !== 'control-v2') {
    return {
      valid: false,
      protocolVersion: rec.protocolVersion || 'legacy',
      connectionEpoch: rec.connectionEpoch ?? null,
      keyId: recKeyId,
      lastHeartbeatAt: toTimestampMs(rec.lastAppHeartbeatAt ?? rec.lastHeartbeatAt),
      leaseExpiresAt: toTimestampMs(rec.leaseExpiresAt),
      reasonCodes: ['control_legacy_unverified'],
    };
  }
  if (rec.coreInstanceId && coreInstanceId && String(rec.coreInstanceId) !== String(coreInstanceId)) {
    return {
      valid: false,
      protocolVersion: rec.protocolVersion,
      connectionEpoch: rec.connectionEpoch ?? null,
      keyId: recKeyId,
      lastHeartbeatAt: toTimestampMs(rec.lastAppHeartbeatAt ?? rec.lastHeartbeatAt),
      leaseExpiresAt: toTimestampMs(rec.leaseExpiresAt),
      reasonCodes: ['control_core_mismatch'],
    };
  }
  if (rec.verifiedControl !== true) {
    return {
      valid: false,
      protocolVersion: rec.protocolVersion,
      connectionEpoch: rec.connectionEpoch ?? null,
      keyId: recKeyId,
      lastHeartbeatAt: toTimestampMs(rec.lastAppHeartbeatAt ?? rec.lastHeartbeatAt),
      leaseExpiresAt: toTimestampMs(rec.leaseExpiresAt),
      reasonCodes: ['control_unauthenticated'],
    };
  }
  const authAt = toTimestampMs(rec.authenticatedAt);
  if (binding && binding.activeKeyId) {
    if (!recKeyId) {
      return {
        valid: false,
        protocolVersion: rec.protocolVersion,
        connectionEpoch: rec.connectionEpoch ?? null,
        keyId: null,
        lastHeartbeatAt: toTimestampMs(rec.lastAppHeartbeatAt ?? rec.lastHeartbeatAt),
        leaseExpiresAt: toTimestampMs(rec.leaseExpiresAt),
        authenticatedAt: authAt,
        reasonCodes: ['control_key_missing'],
      };
    }
    if (String(recKeyId) !== String(binding.activeKeyId)) {
      return {
        valid: false,
        protocolVersion: rec.protocolVersion,
        connectionEpoch: rec.connectionEpoch ?? null,
        keyId: recKeyId,
        lastHeartbeatAt: toTimestampMs(rec.lastAppHeartbeatAt ?? rec.lastHeartbeatAt),
        leaseExpiresAt: toTimestampMs(rec.leaseExpiresAt),
        authenticatedAt: authAt,
        reasonCodes: ['control_key_mismatch'],
      };
    }
    if (binding.keyRotatedAt !== null && authAt !== null && authAt < binding.keyRotatedAt) {
      return {
        valid: false,
        protocolVersion: rec.protocolVersion,
        connectionEpoch: rec.connectionEpoch ?? null,
        keyId: recKeyId,
        lastHeartbeatAt: toTimestampMs(rec.lastAppHeartbeatAt ?? rec.lastHeartbeatAt),
        leaseExpiresAt: toTimestampMs(rec.leaseExpiresAt),
        authenticatedAt: authAt,
        reasonCodes: ['control_stale_for_active_key'],
      };
    }
  }
  // P1-4：优先采信应用层心跳 lastAppHeartbeatAt，不将协议层 WS pong 当作控制租约
  const lastHb = toTimestampMs(rec.lastAppHeartbeatAt ?? rec.lastHeartbeatAt ?? rec.authenticatedAt);
  const leaseExp = toTimestampMs(rec.leaseExpiresAt) ?? (lastHb !== null ? lastHb + staleMs : null);
  if (lastHb === null || (now - lastHb) > staleMs || (leaseExp !== null && now > leaseExp)) {
    return {
      valid: false,
      protocolVersion: rec.protocolVersion,
      connectionEpoch: rec.connectionEpoch ?? null,
      keyId: recKeyId,
      lastHeartbeatAt: lastHb,
      leaseExpiresAt: leaseExp,
      authenticatedAt: authAt,
      reasonCodes: ['control_heartbeat_expired'],
    };
  }
  return {
    valid: true,
    protocolVersion: rec.protocolVersion,
    connectionEpoch: rec.connectionEpoch ?? null,
    keyId: recKeyId,
    lastHeartbeatAt: lastHb,
    leaseExpiresAt: leaseExp,
    authenticatedAt: authAt,
    reasonCodes: [],
  };
}

function evaluateEchoEvidence(rec, now, coreInstanceId, ttlMs, revoked, binding = null) {
  if (revoked) {
    return { valid: false, verifiedAt: null, expiresAt: null, lastCommitFrameId: null, commitEpoch: null, keyId: null, connectionEpoch: null, reasonCodes: ['key_revoked'] };
  }
  if (!rec) {
    return { valid: false, verifiedAt: null, expiresAt: null, lastCommitFrameId: null, commitEpoch: null, keyId: null, connectionEpoch: null, reasonCodes: ['echo_evidence_missing'] };
  }
  const recKeyId = rec.keyId || null;
  const recEpoch = rec.connectionEpoch ?? null;
  if (rec.invalidated === true) {
    return { valid: false, verifiedAt: toTimestampMs(rec.verifiedAt), expiresAt: null, lastCommitFrameId: rec.lastCommitFrameId || null, commitEpoch: rec.commitEpoch ?? null, keyId: recKeyId, connectionEpoch: recEpoch, reasonCodes: [rec.invalidatedReason || 'echo_invalidated'] };
  }
  if (rec.coreInstanceId && coreInstanceId && String(rec.coreInstanceId) !== String(coreInstanceId)) {
    return { valid: false, verifiedAt: null, expiresAt: null, lastCommitFrameId: rec.lastCommitFrameId || null, commitEpoch: rec.commitEpoch ?? null, keyId: recKeyId, connectionEpoch: recEpoch, reasonCodes: ['echo_core_mismatch'] };
  }
  if (rec.sameEchoDb === false) {
    return { valid: false, verifiedAt: null, expiresAt: null, lastCommitFrameId: rec.lastCommitFrameId || null, commitEpoch: rec.commitEpoch ?? null, keyId: recKeyId, connectionEpoch: recEpoch, reasonCodes: ['echo_db_mismatch'] };
  }
  const hasCommit = Boolean(rec.lastCommitFrameId) || (Number(rec.committedFrames) > 0);
  if (!hasCommit) {
    return { valid: false, verifiedAt: null, expiresAt: null, lastCommitFrameId: null, commitEpoch: rec.commitEpoch ?? null, keyId: recKeyId, connectionEpoch: recEpoch, reasonCodes: ['echo_no_committed_frame'] };
  }
  const commitVerifiedAt = toTimestampMs(rec.lastCommitVerifiedAt ?? rec.verifiedAt ?? rec.lastCommitAt);
  const workerHbAt = toTimestampMs(rec.workerHeartbeatAt);
  // 支持无新聊天时通过「前次合格提交回查 + Worker 新鲜心跳」续期
  const effectiveAt = (commitVerifiedAt !== null && workerHbAt !== null)
    ? Math.min(Math.max(commitVerifiedAt, workerHbAt), Math.min(commitVerifiedAt, workerHbAt) + ttlMs)
    : commitVerifiedAt;
  if (effectiveAt === null) {
    return { valid: false, verifiedAt: null, expiresAt: null, lastCommitFrameId: rec.lastCommitFrameId || null, commitEpoch: rec.commitEpoch ?? null, keyId: recKeyId, connectionEpoch: recEpoch, reasonCodes: ['echo_timestamp_missing'] };
  }
  const expiresAt = effectiveAt + ttlMs;
  if (now > expiresAt) {
    return { valid: false, verifiedAt: effectiveAt, expiresAt, lastCommitFrameId: rec.lastCommitFrameId || null, commitEpoch: rec.commitEpoch ?? null, keyId: recKeyId, connectionEpoch: recEpoch, reasonCodes: ['echo_evidence_expired'] };
  }
  const bindErr = checkActiveBinding(rec, effectiveAt, 'echo', binding);
  if (bindErr) {
    return { valid: false, verifiedAt: effectiveAt, expiresAt, lastCommitFrameId: rec.lastCommitFrameId || null, commitEpoch: rec.commitEpoch ?? null, keyId: recKeyId, connectionEpoch: recEpoch, reasonCodes: [bindErr] };
  }
  return {
    valid: true,
    verifiedAt: effectiveAt,
    expiresAt,
    lastCommitFrameId: rec.lastCommitFrameId || null,
    commitEpoch: rec.commitEpoch ?? null,
    keyId: recKeyId,
    connectionEpoch: recEpoch,
    committedFrames: Number.isFinite(Number(rec.committedFrames)) ? Number(rec.committedFrames) : 1,
    reasonCodes: [],
  };
}

function evaluateVerificationEvidence(rec, now, coreInstanceId, revoked, binding = null) {
  const emptyCap = (reason) => ({ valid: false, verifiedAt: null, reasonCodes: [reason] });
  if (revoked) {
    return {
      isolatedDraft: emptyCap('key_revoked'),
      scopedExecute: emptyCap('key_revoked'),
      targetedCancel: emptyCap('key_revoked'),
      receiptVerified: emptyCap('key_revoked'),
    };
  }
  if (!rec) {
    return {
      isolatedDraft: emptyCap('isolated_draft_unverified'),
      scopedExecute: emptyCap('scoped_execute_unverified'),
      targetedCancel: emptyCap('targeted_cancel_unverified'),
      receiptVerified: emptyCap('receipt_loop_unverified'),
    };
  }
  if (rec.coreInstanceId && coreInstanceId && String(rec.coreInstanceId) !== String(coreInstanceId)) {
    return {
      isolatedDraft: emptyCap('verification_core_mismatch'),
      scopedExecute: emptyCap('verification_core_mismatch'),
      targetedCancel: emptyCap('verification_core_mismatch'),
      receiptVerified: emptyCap('verification_core_mismatch'),
    };
  }
  const topBindErr = binding ? (
    (binding.activeKeyId && rec.keyId && String(rec.keyId) !== String(binding.activeKeyId) ? 'verification_key_mismatch' : null)
    || (binding.activeEpoch != null && rec.connectionEpoch != null && Number(rec.connectionEpoch) !== Number(binding.activeEpoch) ? 'verification_epoch_mismatch' : null)
  ) : null;
  if (topBindErr) {
    return {
      isolatedDraft: emptyCap(topBindErr),
      scopedExecute: emptyCap(topBindErr),
      targetedCancel: emptyCap(topBindErr),
      receiptVerified: emptyCap(topBindErr),
    };
  }

  const evalStep = (step, missingReason) => {
    if (!step || step.passed !== true || step.invalidated === true) {
      return emptyCap((step && step.reason) || missingReason);
    }
    const exp = toTimestampMs(step.expiresAt);
    if (exp !== null && now > exp) {
      return emptyCap(missingReason + '_expired');
    }
    const stepVerifiedAt = toTimestampMs(step.verifiedAt) || now;
    if (binding && binding.keyRotatedAt !== null && stepVerifiedAt < binding.keyRotatedAt) {
      return emptyCap(missingReason + '_stale_for_active_key');
    }
    return {
      valid: true,
      verifiedAt: stepVerifiedAt,
      expiresAt: exp,
      reasonCodes: [],
    };
  };

  const receipt = rec.receiptVerified || rec.receipt || null;
  let receiptEval;
  if (!receipt || receipt.passed !== true || receipt.invalidated === true) {
    receiptEval = emptyCap((receipt && receipt.reason) || 'receipt_loop_unverified');
  } else {
    const exp = toTimestampMs(receipt.expiresAt);
    const receiptVerifiedAt = toTimestampMs(receipt.verifiedAt) || now;
    const exact9 = receipt.receiptBytes === 9
      && receipt.receiptExact === true
      && receipt.hasBom !== true
      && receipt.hasNewline !== true
      && receipt.extraArtifacts !== true;
    if (exp !== null && now > exp) {
      receiptEval = emptyCap('receipt_loop_expired');
    } else if (binding && binding.keyRotatedAt !== null && receiptVerifiedAt < binding.keyRotatedAt) {
      receiptEval = emptyCap('receipt_loop_stale_for_active_key');
    } else if (!exact9) {
      receiptEval = emptyCap('receipt_format_invalid');
    } else {
      receiptEval = {
        valid: true,
        verifiedAt: receiptVerifiedAt,
        expiresAt: exp,
        approvalId: receipt.approvalId || null,
        revisionHash: receipt.revisionHash || null,
        runId: receipt.runId || null,
        fileDigest: receipt.fileDigest || null,
        reasonCodes: [],
      };
    }
  }

  return {
    isolatedDraft: evalStep(rec.isolatedDraft, 'isolated_draft_unverified'),
    scopedExecute: evalStep(rec.scopedExecute, 'scoped_execute_unverified'),
    targetedCancel: evalStep(rec.targetedCancel, 'targeted_cancel_unverified'),
    receiptVerified: receiptEval,
  };
}

/**
 * Wave 7 新版七项总览与四态诚实证据视图（GET /api/harnesses?apiVersion=2）。
 *
 * 铁律：
 *   · 区分 primary (5) 与 legacy (2)；
 *   · 严格按 (coreInstanceId, platformId, hostInstanceId, protocolVersion, connectionEpoch) 关联单实例证据；
 *   · 绝不把多个实例的证据拼成绿灯，绝不把 auth.json 或配置文件存在当作 mcp_only / full_linked；
 *   · 心跳 45s、MCP 10min、ECHO 15min 过期即降级，断线/吊销即时废止。
 */
export function getHarnessesOverviewV2(opts = {}) {
  const o = opts || {};
  const cfg = o.config || {};
  const now = Number.isFinite(Number(o.now)) ? Number(o.now) : Date.now();
  const port = Number(o.port || cfg.port) || 7310;
  const host = String(o.host || cfg.host || '127.0.0.1');
  const displayHost = host === '0.0.0.0' || host === '::' ? '127.0.0.1' : host;
  const baseUrl = `http://${displayHost}:${port}`;
  const mcpPath = o.mcpPath || '/mcp';
  const controlUrl = `ws://${displayHost}:${port}/control`;
  const homeDir = o.homeDir || os.homedir();
  const env = o.env || process.env;
  const workspaceDir = o.workspaceDir || cfg.workspace || null;
  const coreInstanceId = String(
    o.coreInstanceId
    || (o.controlHub && o.controlHub.coreInstanceId)
    || cfg.coreInstanceId
    || 'core-local',
  );

  const controlStaleMs = Number.isFinite(Number(o.controlStaleMs)) ? Number(o.controlStaleMs) : EVIDENCE_TTLS_MS.CONTROL_STALE_MS;
  const mcpTtlMs = Number.isFinite(Number(o.mcpTtlMs)) ? Number(o.mcpTtlMs) : EVIDENCE_TTLS_MS.MCP_MS;
  const echoTtlMs = Number.isFinite(Number(o.echoTtlMs)) ? Number(o.echoTtlMs) : EVIDENCE_TTLS_MS.ECHO_MS;

  // 收集各维度原始证据，并严格按 (platformId, hostInstanceId) 分桶
  const rawControl = [];
  try {
    if (o.controlHub && typeof o.controlHub.getVerifiedInstances === 'function') {
      rawControl.push(...o.controlHub.getVerifiedInstances({ now }));
    } else if (o.controlHub && typeof o.controlHub.snapshot === 'function') {
      rawControl.push(...(o.controlHub.snapshot() || []));
    }
  } catch {}
  if (Array.isArray(o.controlEvidence)) rawControl.push(...o.controlEvidence);

  const rawPairing = [
    ...readRecordsFromStore(o.pairingStore, { now }),
    ...readRecordsFromStore(o.pairingRecords, { now }),
  ];
  const rawMcp = [
    ...readRecordsFromStore(o.mcpEvidenceProvider, { now }),
    ...readRecordsFromStore(o.mcpEvidence, { now }),
  ];
  const rawEcho = [
    ...readRecordsFromStore(o.echoEvidenceProvider, { now }),
    ...readRecordsFromStore(o.echoEvidence, { now }),
  ];
  const rawVerif = [
    ...readRecordsFromStore(o.verificationStore, { now }),
    ...readRecordsFromStore(o.verificationRecords, { now }),
  ];
  const registeredGeneric = extractRegisteredGenericClients(o);

  const byPlatform = new Map();
  for (const id of ALL_HARNESS_IDS) byPlatform.set(id, new Map());

  const ensureBucket = (platformRaw, hostInstanceIdRaw) => {
    const plat = normalizeHarnessId(platformRaw);
    const hid = String(hostInstanceIdRaw || '').trim();
    if (!plat || !hid) return null;
    const platMap = byPlatform.get(plat);
    if (!platMap.has(hid)) {
      platMap.set(hid, {
        platformId: plat,
        hostInstanceId: hid,
        variant: null,
        protocolVersion: null,
        connectionEpoch: null,
        control: null,
        pairing: null,
        mcp: null,
        echo: null,
        verification: null,
        registered: false,
      });
    }
    return platMap.get(hid);
  };

  for (const c of registeredGeneric) {
    const b = ensureBucket('generic-mcp', c.hostInstanceId);
    if (b) b.registered = true;
  }

  for (const r of rawControl) {
    if (!r || typeof r !== 'object') continue;
    const plat = normalizeHarnessId(r.platformId || r.host);
    const hid = r.hostInstanceId || (r.protocolVersion === 'legacy' ? null : r.id);
    if (!plat || !hid) continue;
    const b = ensureBucket(plat, hid);
    if (!b) continue;
    // 同一 hostInstanceId 若有更新代次连接，取最新 connectionEpoch
    if (!b.control || Number(r.connectionEpoch || 0) >= Number(b.control.connectionEpoch || 0)) {
      b.control = r;
      b.protocolVersion = r.protocolVersion || b.protocolVersion;
      b.connectionEpoch = r.connectionEpoch ?? b.connectionEpoch;
      if (r.meta && r.meta.variant) b.variant = String(r.meta.variant);
    }
  }

  for (const r of rawPairing) {
    if (!r || typeof r !== 'object') continue;
    const b = ensureBucket(r.platformId || r.harnessId || r.host, r.hostInstanceId || r.instanceId);
    if (!b) continue;
    const prev = b.pairing;
    if (!prev) {
      b.pairing = r;
    } else {
      const prevRevoked = prev.revoked === true || prev.status === 'revoked';
      const nextRevoked = r.revoked === true || r.status === 'revoked';
      const prevTs = toTimestampMs(prev.rotatedAt ?? prev.revokedAt ?? prev.verifiedAt ?? prev.confirmedAt) || 0;
      const nextTs = toTimestampMs(r.rotatedAt ?? r.revokedAt ?? r.verifiedAt ?? r.confirmedAt) || 0;
      const sameKey = prev.keyId && r.keyId && String(prev.keyId) === String(r.keyId);
      if (sameKey && nextRevoked) {
        b.pairing = r;
      } else if (!nextRevoked && prevRevoked && nextTs >= prevTs) {
        // 轮换后的新活跃密钥取代已吊销的旧密钥
        b.pairing = r;
      } else if (nextTs >= prevTs) {
        b.pairing = r;
      }
    }
    if (r.variant) b.variant = String(r.variant);
  }

  for (const r of rawMcp) {
    if (!r || typeof r !== 'object') continue;
    const b = ensureBucket(r.platformId || r.harnessId || r.host, r.hostInstanceId || r.instanceId);
    if (!b) continue;
    const prevT = toTimestampMs(b.mcp && b.mcp.verifiedAt) || 0;
    const nextT = toTimestampMs(r.verifiedAt) || 0;
    if (!b.mcp || nextT >= prevT) {
      b.mcp = r;
      if (!b.protocolVersion && r.protocolVersion) b.protocolVersion = r.protocolVersion;
      if (r.variant) b.variant = String(r.variant);
    }
  }

  for (const r of rawEcho) {
    if (!r || typeof r !== 'object') continue;
    const b = ensureBucket(r.platformId || r.harnessId || r.host, r.hostInstanceId || r.instanceId);
    if (!b) continue;
    const prevT = toTimestampMs(b.echo && (b.echo.lastCommitVerifiedAt || b.echo.verifiedAt)) || 0;
    const nextT = toTimestampMs(r.lastCommitVerifiedAt || r.verifiedAt) || 0;
    if (!b.echo || nextT >= prevT) {
      b.echo = r;
      if (r.variant) b.variant = String(r.variant);
    }
  }

  for (const r of rawVerif) {
    if (!r || typeof r !== 'object') continue;
    const b = ensureBucket(r.platformId || r.harnessId || r.host, r.hostInstanceId || r.instanceId);
    if (!b) continue;
    b.verification = r;
  }

  const buildProjection = (harnessId, tier) => {
    const h = ALL_HARNESS_REGISTRY[harnessId];
    const detection = detectHarnessV2(harnessId, {
      homeDir,
      env,
      config: cfg,
      workspaceDir,
      registeredClients: o.registeredClients,
      trustedBinDirs: o.trustedBinDirs,
      desktopInstallPaths: o.desktopInstallPaths,
    });
    const mcpConfig = h.generateMcpConfig({
      baseUrl,
      mcpPath,
      dataDir: cfg.dataDir ? redactHome(cfg.dataDir, homeDir) : 'data',
    });

    const instanceBuckets = [...byPlatform.get(harnessId).values()];
    const instances = instanceBuckets.map((b) => {
      const pairing = evaluatePairingEvidence(b.pairing, now, coreInstanceId);
      const isRevoked = pairing.revoked === true;
      const control = evaluateControlEvidence(b.control, now, coreInstanceId, controlStaleMs, isRevoked, {
        activeKeyId: pairing.valid ? pairing.keyId : null,
        keyRotatedAt: pairing.valid ? (pairing.rotatedAt ?? null) : null,
      });
      // P1-5：统一校验 MCP / ECHO / Verification 与当前活跃 keyId 和 connectionEpoch 的绑定，
      // 防止重连新 epoch 或轮换新 keyId 后把旧 epoch / 旧 key 的缓存证据拼成 full_linked。
      const activeBinding = {
        activeKeyId: (pairing.valid && pairing.keyId) || (control.valid && control.keyId) || null,
        activeKeyBoundAt: pairing.valid ? (pairing.rotatedAt ?? pairing.boundAt ?? null) : null,
        keyRotatedAt: pairing.valid ? (pairing.rotatedAt ?? null) : null,
        activeEpoch: (control.valid && control.connectionEpoch != null) ? Number(control.connectionEpoch) : null,
        activeEpochBoundAt: control.valid ? (control.authenticatedAt ?? null) : null,
      };
      const mcp = evaluateMcpEvidence(b.mcp, now, coreInstanceId, mcpTtlMs, isRevoked, activeBinding);
      const echo = evaluateEchoEvidence(b.echo, now, coreInstanceId, echoTtlMs, isRevoked, activeBinding);
      const verif = evaluateVerificationEvidence(b.verification, now, coreInstanceId, isRevoked, activeBinding);

      // P1-5 Round 2 严格绑定门禁：进入 full_linked 必须满足：
      //   1) pairing 活跃 keyId === control 鉴权 keyId，且 control 具备有效 connectionEpoch；
      //   2) MCP 与 ECHO 均显式携带 keyId === activeKeyId 且 connectionEpoch === activeEpoch
      //      （绝不允许缺失 keyId 或缺失 connectionEpoch 仅靠时间戳蒙混进入 full_linked）。
      const bindingReasons = [];
      const activeKeyId = (pairing.valid && pairing.keyId) ? String(pairing.keyId) : null;
      const activeEpoch = (control.valid && control.connectionEpoch != null && Number.isInteger(Number(control.connectionEpoch)))
        ? Number(control.connectionEpoch)
        : null;
      const pairingEpoch = (b.pairing && b.pairing.connectionEpoch !== null && b.pairing.connectionEpoch !== undefined && Number.isInteger(Number(b.pairing.connectionEpoch)))
        ? Number(b.pairing.connectionEpoch)
        : null;
      const controlMatchesPairing = Boolean(
        pairing.valid
        && control.valid
        && activeKeyId
        && control.keyId
        && String(control.keyId) === activeKeyId
        && activeEpoch !== null
        && pairingEpoch !== null
        && pairingEpoch === activeEpoch,
      );
      if (pairing.valid && control.valid && !controlMatchesPairing) {
        bindingReasons.push(pairingEpoch === null ? 'pairing_epoch_binding_missing' : 'pairing_control_binding_mismatch');
      }

      const mcpKeyId = mcp.keyId != null ? String(mcp.keyId).trim() : '';
      const mcpEpoch = (mcp.connectionEpoch !== null && mcp.connectionEpoch !== undefined)
        ? Number(mcp.connectionEpoch)
        : null;
      const echoKeyId = echo.keyId != null ? String(echo.keyId).trim() : '';
      const echoEpoch = (echo.connectionEpoch !== null && echo.connectionEpoch !== undefined)
        ? Number(echo.connectionEpoch)
        : null;

      let mcpExplicitlyBound = false;
      let echoExplicitlyBound = false;
      if (controlMatchesPairing) {
        if (mcp.valid) {
          if (!mcpKeyId) bindingReasons.push('mcp_key_binding_missing');
          else if (mcpKeyId !== activeKeyId) bindingReasons.push('mcp_key_mismatch');
          if (mcpEpoch === null || !Number.isInteger(mcpEpoch)) bindingReasons.push('mcp_epoch_binding_missing');
          else if (mcpEpoch !== activeEpoch) bindingReasons.push('mcp_epoch_mismatch');
          mcpExplicitlyBound = (mcpKeyId === activeKeyId) && (mcpEpoch === activeEpoch);
        }
        if (echo.valid) {
          if (!echoKeyId) bindingReasons.push('echo_key_binding_missing');
          else if (echoKeyId !== activeKeyId) bindingReasons.push('echo_key_mismatch');
          if (echoEpoch === null || !Number.isInteger(echoEpoch)) bindingReasons.push('echo_epoch_binding_missing');
          else if (echoEpoch !== activeEpoch) bindingReasons.push('echo_epoch_mismatch');
          echoExplicitlyBound = (echoKeyId === activeKeyId) && (echoEpoch === activeEpoch);
        }
      }

      const allFourValid = Boolean(
        controlMatchesPairing
        && mcp.valid
        && echo.valid
        && mcpExplicitlyBound
        && echoExplicitlyBound,
      );
      let linkState;
      if (allFourValid) {
        linkState = LINK_STATES.FULL_LINKED;
      } else if (mcp.valid) {
        linkState = LINK_STATES.MCP_ONLY;
      } else if (detection.installed || b.registered || pairing.status === 'active' || control.valid) {
        linkState = LINK_STATES.INSTALLED_UNLINKED;
      } else {
        linkState = LINK_STATES.NOT_INSTALLED;
      }

      const reasonCodes = [
        ...pairing.reasonCodes,
        ...mcp.reasonCodes,
        ...control.reasonCodes,
        ...echo.reasonCodes,
        ...bindingReasons,
      ];

      const verifiedCapabilities = {
        mcp: mcp.valid,
        control: control.valid,
        echo: echo.valid,
        pairing: pairing.valid,
        isolatedDraft: verif.isolatedDraft.valid,
        scopedExecute: verif.scopedExecute.valid,
        targetedCancel: verif.targetedCancel.valid,
        receiptVerified: verif.receiptVerified.valid,
        taskExecutionReady: Boolean(
          allFourValid
          && verif.isolatedDraft.valid
          && verif.scopedExecute.valid
          && verif.targetedCancel.valid
          && verif.receiptVerified.valid,
        ),
      };

      return {
        coreInstanceId,
        platformId: harnessId,
        hostInstanceId: b.hostInstanceId,
        variant: b.variant || (detection.variants.length === 1 ? detection.variants[0] : null),
        protocolVersion: control.protocolVersion || mcp.protocolVersion || b.protocolVersion || null,
        connectionEpoch: control.connectionEpoch ?? b.connectionEpoch ?? null,
        keyId: pairing.keyId || (b.control && b.control.keyId) || null,
        linkState,
        evidence: {
          mcp,
          control,
          echo,
          pairing,
          isolatedDraft: verif.isolatedDraft,
          scopedExecute: verif.scopedExecute,
          targetedCancel: verif.targetedCancel,
          receiptVerified: verif.receiptVerified,
        },
        verifiedCapabilities,
        reasonCodes: [...new Set(reasonCodes)],
      };
    });

    // 平台级状态：严格取单个实例能达到的最高档，绝不把多个实例的证据拼成绿灯！
    let bestInstance = null;
    for (const inst of instances) {
      if (!bestInstance || LINK_STATE_RANK[inst.linkState] > LINK_STATE_RANK[bestInstance.linkState]) {
        bestInstance = inst;
      }
    }

    const linkState = bestInstance
      ? bestInstance.linkState
      : (detection.installed ? LINK_STATES.INSTALLED_UNLINKED : LINK_STATES.NOT_INSTALLED);

    const platformReasonCodes = bestInstance
      ? bestInstance.reasonCodes.slice()
      : [...detection.reasonCodes, ...(detection.installed ? ['mcp_evidence_missing'] : [])];

    const verifiedCapabilities = bestInstance
      ? { ...bestInstance.verifiedCapabilities }
      : {
        mcp: false,
        control: false,
        echo: false,
        pairing: false,
        isolatedDraft: false,
        scopedExecute: false,
        targetedCancel: false,
        receiptVerified: false,
        taskExecutionReady: false,
      };

    return {
      platformId: harnessId,
      id: harnessId,
      tier,
      name: h.name,
      vendor: h.vendor,
      description: h.description,
      installed: detection.installed || Boolean(bestInstance && bestInstance.linkState !== LINK_STATES.NOT_INSTALLED),
      linkState,
      detection: {
        installed: detection.installed,
        redactedPaths: detection.redactedPaths,
        evidence: detection.evidence,
        locationHints: detection.locationHints,
        variants: detection.variants,
        residualOnly: detection.residualOnly,
      },
      instances,
      evidence: bestInstance ? bestInstance.evidence : null,
      verifiedCapabilities,
      declaredCapabilities: { ...h.capabilities },
      requirements: {
        mcp: 'Host-initiated initialize -> tools/list -> read-only tools/call with nonce challenge',
        control: 'control-v2 Ed25519 challenge-response with 15s heartbeat / 45s lease',
        echo: 'Idempotent commit receipt verifiable in unified ECHO database',
        pairing: 'Active Ed25519 public key with proof of possession',
        execution: 'Isolated draft + scoped execute + targeted cancel + 9-byte BRIDGE_OK receipt.txt verification',
      },
      reasonCodes: [...new Set(platformReasonCodes)],
      mcpConfig,
      onboardingPromptEndpoint: `${baseUrl}/api/harnesses/${harnessId}/onboarding-prompt`,
    };
  };

  const primary = PRIMARY_HARNESS_IDS.map((id) => buildProjection(id, 'primary'));
  const legacy = LEGACY_HARNESS_IDS.map((id) => buildProjection(id, 'legacy'));
  const harnesses = [...primary, ...legacy];

  const byLinkState = {
    [LINK_STATES.NOT_INSTALLED]: 0,
    [LINK_STATES.INSTALLED_UNLINKED]: 0,
    [LINK_STATES.MCP_ONLY]: 0,
    [LINK_STATES.FULL_LINKED]: 0,
  };
  for (const item of harnesses) {
    byLinkState[item.linkState] = (byLinkState[item.linkState] || 0) + 1;
  }

  return {
    ok: true,
    apiVersion: 2,
    coreInstanceId,
    generatedAt: new Date(now).toISOString(),
    endpoint: { baseUrl, mcpUrl: baseUrl + mcpPath, controlUrl },
    ttlsMs: {
      controlHeartbeatMs: EVIDENCE_TTLS_MS.CONTROL_HEARTBEAT_MS,
      controlStaleMs,
      mcpMs: mcpTtlMs,
      echoMs: echoTtlMs,
    },
    summary: {
      total: harnesses.length,
      primaryCount: primary.length,
      legacyCount: legacy.length,
      byLinkState,
    },
    primary,
    legacy,
    harnesses,
  };
}

/**
 * 供 GET /api/harnesses 直接调用的五平台总览（全程只读、零隐私泄漏）。
 * 当传入 apiVersion: 2 时返回 Wave 7 七项总览与四态诚实证据视图。
 *
 * @param {{
 *   apiVersion?: number,
 *   controlHub?: { snapshot?: () => any[], getVerifiedInstances?: (opts?: object) => any[] },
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
  if (Number(o.apiVersion) === 2) {
    return getHarnessesOverviewV2(o);
  }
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
