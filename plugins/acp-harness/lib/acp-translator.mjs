/**
 * Pure ACP v1 <-> AgentSoul Protocol Translation & Sync Helpers (< 400 lines, HPA §9.1).
 *
 * Isolates configOptions -> model catalog extraction, permission/elicitation formatting,
 * option matching, atomic persistence, and optional post-turn external transcript sync.
 */

import fs from 'node:fs';
import path from 'node:path';
import { pathToFileURL } from 'node:url';
import { redactUserHome } from './acp-profiles.mjs';
import { normalizeConfigOptions } from './acp-rpc.mjs';

export function safeReadJson(filePath, fallback) {
  try {
    if (!fs.existsSync(filePath)) return fallback;
    return JSON.parse(fs.readFileSync(filePath, 'utf8'));
  } catch { return fallback; }
}

export function atomicWriteJson(filePath, obj) {
  fs.mkdirSync(path.dirname(filePath), { recursive: true });
  const tmp = `${filePath}.tmp-${process.pid}-${Date.now()}`;
  fs.writeFileSync(tmp, JSON.stringify(obj, null, 2), 'utf8');
  fs.renameSync(tmp, filePath);
}

export function resolveCurrentSoulAppDir(dataDir) {
  const soulHome = process.env.AGENT_SOUL_HOME || (dataDir ? path.dirname(dataDir) : '');
  if (!soulHome) return null;
  try {
    const curFile = path.join(soulHome, 'app', 'current.txt');
    if (fs.existsSync(curFile)) {
      const ver = fs.readFileSync(curFile, 'utf8').trim();
      if (ver && !/[\\/]|\.\./.test(ver)) {
        const dir = path.join(soulHome, 'app', ver);
        if (fs.existsSync(dir)) return dir;
      }
    }
  } catch { /* ignore */ }
  return null;
}

export function buildFallbackModels(profile) {
  return (profile.defaultModels || []).map((m) => ({
    provider: profile.providerId,
    providerName: profile.name,
    protocol: 'acp-v1',
    model: m.id,
    label: m.label || m.id,
    configured: true,
    supportsReasoning: Boolean(m.supportsReasoning),
    reasoningEfforts: Array.isArray(m.reasoningEfforts) ? m.reasoningEfforts : [],
    defaultReasoningEffort: m.defaultReasoningEffort || 'high',
    supportsVision: Boolean(m.supportsVision),
    inputModalities: m.supportsVision ? ['text', 'image'] : ['text'],
    contextWindow: 1048576,
  }));
}

export function extractModelsFromConfigOptions(profile, configOptions = [], capabilities = {}) {
  const normalized = normalizeConfigOptions(configOptions);
  const modelOpt = normalized.find((o) => o && o.category === 'model');
  const effortOpt = normalized.find((o) => o && o.category === 'effort');
  const efforts = Array.isArray(effortOpt?.options)
    ? effortOpt.options.map((x) => String(x.value || '')).filter(Boolean)
    : [];
  const defaultEffort = String(effortOpt?.currentValue || efforts[0] || 'off');
  const supportsVision = Boolean(capabilities?.promptCapabilities?.image);

  if (!modelOpt || !Array.isArray(modelOpt.options) || !modelOpt.options.length) {
    return [];
  }
  return modelOpt.options.map((choice) => ({
    provider: profile.providerId,
    providerName: profile.name,
    protocol: 'acp-v1',
    model: String(choice.value || ''),
    label: String(choice.name || choice.label || choice.value || ''),
    configured: true,
    supportsReasoning: efforts.length > 0,
    reasoningEfforts: efforts,
    defaultReasoningEffort: efforts.length ? defaultEffort : 'off',
    supportsVision,
    inputModalities: supportsVision ? ['text', 'image'] : ['text'],
    contextWindow: 1048576,
  })).filter((m) => m.model);
}

export function formatPermissionDetail(toolCall = {}) {
  const parts = [];
  if (toolCall.name) parts.push(`工具: ${toolCall.name}`);
  if (Array.isArray(toolCall.locations) && toolCall.locations.length) {
    parts.push('位置: ' + toolCall.locations.map((l) => redactUserHome(l?.path || '')).filter(Boolean).join(', '));
  }
  if (Array.isArray(toolCall.content)) {
    for (const c of toolCall.content) {
      if (c && c.type === 'diff') {
        parts.push(`变更 (${redactUserHome(c.path || '')}):\n${String(c.newText || c.diff || '').slice(0, 500)}`);
      }
    }
  }
  const rawIn = toolCall.rawInput || toolCall.args;
  if (!parts.length && rawIn) {
    try { parts.push(JSON.stringify(rawIn, null, 2).slice(0, 700)); } catch { /* ignore */ }
  }
  return parts.join('\n').slice(0, 1100);
}

export function matchPermissionOption(options, answerText) {
  const list = Array.isArray(options) ? options : [];
  if (!list.length) return null;
  const raw = String(answerText || '').trim();
  const low = raw.toLowerCase();
  const exact = list.find((o) =>
    String(o.name || '').trim().toLowerCase() === low || String(o.optionId || '').trim().toLowerCase() === low
  );
  if (exact) return exact;
  if (/always|始终|总是|本会话/.test(low)) {
    const a = list.find((o) => /allow_always|always/i.test(String(o.kind || o.optionId || '')));
    if (a) return a;
  }
  if (/^(是|允许|同意|放行|yes|ok|allow)/i.test(low)) {
    const a = list.find((o) => /allow_once|allow/i.test(String(o.kind || o.optionId || '')));
    if (a) return a;
  }
  if (/^(否|拒绝|取消|no|deny|reject)/i.test(low)) {
    const d = list.find((o) => /reject|deny/i.test(String(o.kind || o.optionId || '')));
    if (d) return d;
  }
  return null;
}

export function emitAcpSessionUpdate(run, update) {
  const kind = update.sessionUpdate;
  if (kind === 'agent_message_chunk') {
    const delta = update.content?.type === 'text' ? String(update.content.text || '') : '';
    if (delta) {
      run.accText += delta;
      run.onEvent({ kind: 'delta', type: 'text', delta, sessionId: run.soulSessionId });
    }
    return;
  }
  if (kind === 'agent_thought_chunk') {
    const delta = update.content?.type === 'text' ? String(update.content.text || '') : '';
    if (delta) {
      run.accReasoning += delta;
      run.onEvent({ kind: 'delta', type: 'reasoning', delta, sessionId: run.soulSessionId });
    }
    return;
  }
  if (kind === 'tool_call' || kind === 'tool_call_update') {
    const tcId = String(update.toolCallId || update.title || 'tool');
    const name = String(update.name || update.title || 'tool');
    if (!run.emittedTools.has(tcId)) {
      run.emittedTools.add(tcId);
      run.onEvent({
        kind: 'tool',
        sessionId: run.soulSessionId,
        name,
        args: update.rawInput || update.args || { title: update.title || name },
      });
    }
    if ((update.status === 'completed' || update.status === 'failed') && !run.completedTools.has(tcId)) {
      run.completedTools.add(tcId);
      const rawOut = update.rawOutput !== undefined && update.rawOutput !== null
        ? (typeof update.rawOutput === 'string' ? update.rawOutput : JSON.stringify(update.rawOutput))
        : (update.status === 'failed' ? '工具执行失败' : '已完成');
      run.onEvent({
        kind: 'tool_result',
        sessionId: run.soulSessionId,
        name,
        content: String(rawOut).slice(0, 2000),
      });
    }
  }
}

export async function syncExternalLogIfApplicable({ autoSyncExternalLogs, profile, dataDir, acpSessionId }) {
  if (!autoSyncExternalLogs || profile.syncAdapter !== 'antigravity-cli' || !acpSessionId) return;
  const appDir = resolveCurrentSoulAppDir(dataDir);
  if (!appDir) return;
  const syncScript = path.join(appDir, 'tools', 'agy-sync.mjs');
  if (!fs.existsSync(syncScript)) return;
  try {
    const mod = await import(pathToFileURL(syncScript).href);
    if (typeof mod.syncAntigravity !== 'function') return;
    for (let i = 0; i < 3; i++) {
      try {
        await mod.syncAntigravity({ conversation: acpSessionId, dataDir: dataDir || undefined, quiet: true, timeoutMs: 6000 });
        return;
      } catch (e) {
        if (/EBUSY|EPERM|LOCK/i.test(String(e?.message || e))) {
          await new Promise((r) => setTimeout(r, 350 * (i + 1)));
          continue;
        }
        return;
      }
    }
  } catch { /* non-fatal */ }
}
