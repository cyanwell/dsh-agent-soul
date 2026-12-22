/**
 * Generic ACP v1 Backend Profile Registry & Safe Executable Probing (< 400 lines, HPA §9.1).
 *
 * - Ships built-in read-only auto-detection profiles for standard ACP v1 agents
 *   (Antigravity CLI, Claude Code ACP, Codex ACP, Gemini CLI, OpenCode).
 * - Loads arbitrary user-defined ACP v1 backends from `<pluginDataDir>/backends.json`.
 * - Zero hardcoded personal paths or credentials; paths in DTOs are home-redacted.
 * - Rejects Windows .cmd/.bat wrappers for deterministic stdio framing & process-tree cleanup.
 */

import { spawnSync } from 'node:child_process';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';

const PRIVATE_ENV_PREFIXES = Object.freeze([
  'AGENT_SOUL_',
  'AGENT_',
  'AGENTS_ANYWHERE',
  'AA_',
  'NODE_OPTIONS',
  'NODE_INSPECT',
  'ELECTRON_',
]);

export const BACKEND_ID_RE = /^[a-z0-9][a-z0-9_-]{0,47}$/;

export function redactUserHome(rawPath) {
  const s = String(rawPath || '').trim();
  if (!s) return '';
  const home = os.homedir();
  if (!home) return s;
  const normS = s.replace(/\\/g, '/');
  const normH = home.replace(/\\/g, '/').replace(/\/+$/, '');
  if (normS.toLowerCase().startsWith(normH.toLowerCase())) {
    return '~' + normS.slice(normH.length);
  }
  return s;
}

export function expandHome(rawPath) {
  const s = String(rawPath || '').trim();
  if (!s) return '';
  if (s === '~') return os.homedir();
  if (s.startsWith('~/') || s.startsWith('~\\')) {
    return path.join(os.homedir(), s.slice(2));
  }
  return s;
}

export function buildCleanChildEnv(extraEnv = {}) {
  const env = {};
  for (const [k, v] of Object.entries(process.env)) {
    if (v === undefined) continue;
    const upper = k.toUpperCase();
    if (PRIVATE_ENV_PREFIXES.some((prefix) => upper.startsWith(prefix))) continue;
    env[k] = v;
  }
  if (extraEnv && typeof extraEnv === 'object') {
    for (const [k, v] of Object.entries(extraEnv)) {
      if (v !== undefined && v !== null) env[k] = String(v);
    }
  }
  return env;
}

/** Built-in standard ACP v1 presets (zero personal paths). */
export function getBuiltinProfiles() {
  const isWin = process.platform === 'win32';
  const home = os.homedir();
  const localApp = process.env.LOCALAPPDATA || path.join(home, 'AppData', 'Local');

  return [
    {
      id: 'antigravity',
      name: 'Antigravity CLI (ACP)',
      builtin: true,
      enabled: true,
      command: isWin ? 'agy.exe' : 'agy',
      args: ['acp'],
      versionArgs: ['--version'],
      candidatePaths: isWin
        ? [path.join(localApp, 'agy', 'bin', 'agy.exe')]
        : [path.join(home, '.local', 'bin', 'agy'), '/usr/local/bin/agy'],
      defaultModels: [
        { id: 'gemini-4-neon', label: 'Gemini 4 Neon', supportsReasoning: true, reasoningEfforts: ['low', 'medium', 'high', 'xhigh'], defaultReasoningEffort: 'high', supportsVision: true },
      ],
      syncAdapter: 'antigravity-cli',
    },
    {
      id: 'claude-code',
      name: 'Claude Code (ACP)',
      builtin: true,
      enabled: true,
      command: isWin ? 'claude-agent-acp.exe' : 'claude-agent-acp',
      args: [],
      versionArgs: ['--version'],
      candidatePaths: [],
      defaultModels: [{ id: 'default', label: 'Claude Code Default', supportsReasoning: true, reasoningEfforts: ['low', 'medium', 'high'], defaultReasoningEffort: 'medium', supportsVision: true }],
    },
    {
      id: 'codex',
      name: 'OpenAI Codex (ACP)',
      builtin: true,
      enabled: true,
      command: isWin ? 'codex-acp.exe' : 'codex-acp',
      args: [],
      versionArgs: ['--version'],
      candidatePaths: [],
      defaultModels: [{ id: 'default', label: 'Codex Default', supportsReasoning: true, reasoningEfforts: ['low', 'medium', 'high'], defaultReasoningEffort: 'medium', supportsVision: true }],
    },
    {
      id: 'gemini-cli',
      name: 'Gemini CLI (ACP)',
      builtin: true,
      enabled: true,
      command: isWin ? 'gemini.exe' : 'gemini',
      args: ['--experimental-acp'],
      versionArgs: ['--version'],
      candidatePaths: [],
      defaultModels: [{ id: 'default', label: 'Gemini CLI Default', supportsReasoning: true, reasoningEfforts: ['low', 'medium', 'high'], defaultReasoningEffort: 'medium', supportsVision: true }],
    },
    {
      id: 'opencode',
      name: 'OpenCode (ACP)',
      builtin: true,
      enabled: true,
      command: isWin ? 'opencode.exe' : 'opencode',
      args: ['acp'],
      versionArgs: ['--version'],
      candidatePaths: [],
      defaultModels: [{ id: 'default', label: 'OpenCode Default', supportsReasoning: true, reasoningEfforts: ['low', 'medium', 'high'], defaultReasoningEffort: 'medium', supportsVision: true }],
    },
  ];
}

export function normalizeBackendProfile(raw) {
  if (!raw || typeof raw !== 'object') {
    return { ok: false, code: 'CONFIG_INVALID', error: '后端配置必须是对象' };
  }
  const id = String(raw.id || '').trim().toLowerCase();
  if (!BACKEND_ID_RE.test(id)) {
    return { ok: false, code: 'CONFIG_INVALID', error: '后端 id 不合法（仅允许小写字母、数字、-、_）' };
  }
  const command = String(raw.command || '').trim();
  if (!command) {
    return { ok: false, code: 'CONFIG_INVALID', error: `后端 ${id} 缺少可执行命令 command` };
  }
  const args = Array.isArray(raw.args) ? raw.args.map((a) => String(a)) : [];
  return {
    ok: true,
    profile: {
      id,
      name: String(raw.name || id).trim().slice(0, 80),
      providerId: `acp:${id}`,
      builtin: Boolean(raw.builtin),
      enabled: raw.enabled !== false,
      command,
      args,
      cwd: raw.cwd ? String(raw.cwd).trim() : '',
      env: (raw.env && typeof raw.env === 'object' && !Array.isArray(raw.env)) ? { ...raw.env } : {},
      versionArgs: Array.isArray(raw.versionArgs) ? raw.versionArgs.map(String) : ['--version'],
      candidatePaths: Array.isArray(raw.candidatePaths) ? raw.candidatePaths.map(String) : [],
      defaultModels: Array.isArray(raw.defaultModels) ? raw.defaultModels : [],
      syncAdapter: raw.syncAdapter ? String(raw.syncAdapter) : null,
    },
  };
}

export function loadMergedProfiles(backendsFile) {
  const map = new Map();
  for (const raw of getBuiltinProfiles()) {
    const n = normalizeBackendProfile(raw);
    if (n.ok) map.set(n.profile.id, n.profile);
  }
  if (backendsFile && fs.existsSync(backendsFile)) {
    try {
      const parsed = JSON.parse(fs.readFileSync(backendsFile, 'utf8'));
      const list = Array.isArray(parsed) ? parsed : (Array.isArray(parsed?.backends) ? parsed.backends : []);
      for (const item of list) {
        if (!item || typeof item !== 'object') continue;
        const id = String(item.id || '').trim().toLowerCase();
        const prev = map.get(id);
        const merged = prev ? { ...prev, ...item, builtin: prev.builtin } : { ...item, builtin: false };
        const n = normalizeBackendProfile(merged);
        if (n.ok) map.set(n.profile.id, n.profile);
      }
    } catch { /* ignore malformed user override */ }
  }
  return [...map.values()];
}

export function saveUserBackendOverride(backendsFile, profilePatch) {
  let existing = [];
  if (backendsFile && fs.existsSync(backendsFile)) {
    try {
      const parsed = JSON.parse(fs.readFileSync(backendsFile, 'utf8'));
      existing = Array.isArray(parsed) ? parsed : (Array.isArray(parsed?.backends) ? parsed.backends : []);
    } catch { existing = []; }
  }
  const id = String(profilePatch.id || '').trim().toLowerCase();
  const idx = existing.findIndex((x) => x && String(x.id || '').trim().toLowerCase() === id);
  const clean = {
    id,
    name: profilePatch.name,
    command: profilePatch.command,
    args: profilePatch.args,
    enabled: profilePatch.enabled !== false,
    ...(profilePatch.cwd ? { cwd: profilePatch.cwd } : {}),
    ...(profilePatch.env && Object.keys(profilePatch.env).length ? { env: profilePatch.env } : {}),
  };
  if (idx >= 0) existing[idx] = clean;
  else existing.push(clean);

  fs.mkdirSync(path.dirname(backendsFile), { recursive: true });
  const tmp = `${backendsFile}.tmp-${process.pid}-${Date.now()}`;
  fs.writeFileSync(tmp, JSON.stringify({ version: 1, updatedAt: new Date().toISOString(), backends: existing }, null, 2), 'utf8');
  fs.renameSync(tmp, backendsFile);
  return clean;
}

export function resolveProfileExecutable(profile) {
  const isWin = process.platform === 'win32';
  const cmd = expandHome(profile.command);

  const checkDirect = (p) => {
    if (!p || !path.isAbsolute(p)) return null;
    if (!fs.existsSync(p)) return null;
    try { if (!fs.statSync(p).isFile()) return null; } catch { return null; }
    if (isWin && /\.(cmd|bat)$/i.test(p)) {
      return { ok: false, code: 'CLI_UNSUPPORTED', error: 'Windows 下不支持直接通过 .cmd/.bat 启动 ACP 管道，请填写原生可执行文件路径' };
    }
    return { ok: true, executable: p };
  };

  if (path.isAbsolute(cmd)) {
    const hit = checkDirect(cmd);
    return hit || { ok: false, code: 'CLI_MISSING', error: `未找到可执行文件：${redactUserHome(cmd)}` };
  }

  for (const cand of profile.candidatePaths || []) {
    const hit = checkDirect(expandHome(cand));
    if (hit && hit.ok) return hit;
  }

  try {
    const locator = isWin ? 'where.exe' : 'which';
    const r = spawnSync(locator, [cmd], { encoding: 'utf8', windowsHide: true, timeout: 4000 });
    if (r.status === 0 && r.stdout) {
      const lines = r.stdout.split(/\r?\n/).map((l) => l.trim()).filter(Boolean);
      for (const line of lines) {
        const hit = checkDirect(line);
        if (hit && hit.ok) return hit;
      }
    }
  } catch { /* ignore */ }

  return { ok: false, code: 'CLI_MISSING', error: `未在本机检测到 ${profile.command}` };
}

export function probeExecutableVersion(executable, versionArgs = ['--version']) {
  if (!executable) return { ok: false, code: 'CLI_MISSING', version: null };
  if (!Array.isArray(versionArgs) || !versionArgs.length) {
    return { ok: true, version: 'custom' };
  }
  try {
    const r = spawnSync(executable, versionArgs, {
      cwd: os.homedir(),
      env: buildCleanChildEnv(),
      encoding: 'utf8',
      windowsHide: true,
      timeout: 8000,
    });
    if (r.error || r.status !== 0) {
      return { ok: false, code: 'CLI_PROBE_FAILED', version: null, error: String(r.error?.message || r.stderr || `exit ${r.status}`).slice(0, 160) };
    }
    const ver = String(r.stdout || r.stderr || '').trim().split(/\r?\n/).pop() || 'unknown';
    return { ok: true, version: ver.slice(0, 64) };
  } catch (e) {
    return { ok: false, code: 'CLI_PROBE_FAILED', version: null, error: String(e?.message || e).slice(0, 160) };
  }
}
