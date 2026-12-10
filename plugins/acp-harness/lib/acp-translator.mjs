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

const PURE_ALWAYS_DENY_RE = /^(总是拒绝|始终拒绝|永久拒绝|本会话拒绝|always[\s_-]*(?:deny|reject)|(?:deny|reject)[\s_-]*always)$/;
const PURE_ONCE_DENY_RE = /^(否|不|不行|不要|不用|别|算了|拒绝|取消|不同意|不许|不可|no|n|nope|deny|reject|cancel|reject[\s_-]*once|deny[\s_-]*once)$/;
const PURE_ALWAYS_ALLOW_RE = /^(总是允许|始终允许|永久允许|本会话允许|本会话允许同类|全部允许|总是同意|always[\s_-]*(?:allow|approve)|(?:allow|approve)[\s_-]*always)$/;
const PURE_ONCE_ALLOW_RE = /^(是|是的|允许|允许一次|同意|放行|批准|可以|行|好|好的|准了|确定|yes|y|ok|okay|allow|approve|allow[\s_-]*once|approve[\s_-]*once)$/;

/**
 * 将用户在审批卡中的点选或手打文本分类为明确动作或「驳回并附补充说明」：
 * - kind: 'selected'        → 精确按钮或纯短肯定/否定词，安全映射到具体 optionId
 * - kind: 'unmatched_allow' → 纯短允许词，但后端只给 allow_always（无一次性允许项），返回取消绝不放大
 * - kind: 'feedback'        → 带条件/补充说明的长句（如「可以，但先备份再改」），先安全拒绝原操作再转交代理调整
 * - kind: 'cancelled'       → 空回复或无法继续
 */
export function classifyPermissionReply(options, answerText) {
  const list = Array.isArray(options) ? options : [];
  if (!list.length) return { kind: 'cancelled', option: null };
  const raw = String(answerText || '').trim();
  const low = raw.toLowerCase();
  if (!low) return { kind: 'cancelled', option: null };

  // 1) 精确匹配按钮标签或 optionId（显式点击按钮，含主动点选「总是允许」）
  const exact = list.find((o) =>
    String(o?.name || '').trim().toLowerCase() === low
    || String(o?.optionId || '').trim().toLowerCase() === low
  );
  if (exact) return { kind: 'selected', option: exact };

  const optTag = (o) => String(o?.kind || o?.optionId || '').trim().toLowerCase();
  const optName = (o) => String(o?.name || '').trim().toLowerCase();
  const isAlwaysOpt = (o) =>
    /(?:^|[_-])always(?:$|[_-])|allow_always|reject_always|always_allow|always_reject/.test(optTag(o))
    || /(?:^|[\s_-])always(?:$|[\s_-])|总是|始终|永久/.test(optName(o));
  const isRejectOpt = (o) => /reject|deny/.test(optTag(o));
  const isAllowOpt = (o) => /allow/.test(optTag(o)) && !isRejectOpt(o);
  const isOnceOpt = (o) => /(?:^|[_-])once(?:$|[_-])|allow_once|reject_once/.test(optTag(o));

  const core = low.replace(/[。！!？?.,，~～\s]+$/g, '').trim();

  // 2) 纯短拒绝（含「不」「不行」「否」「拒绝」「总是拒绝」等）：拒绝优先于允许
  if (PURE_ALWAYS_DENY_RE.test(core)) {
    const picked = list.find((o) => isRejectOpt(o) && isAlwaysOpt(o))
      || list.find((o) => isRejectOpt(o))
      || null;
    return picked ? { kind: 'selected', option: picked } : { kind: 'cancelled', option: null };
  }
  if (PURE_ONCE_DENY_RE.test(core)) {
    const picked = list.find((o) => isRejectOpt(o) && isOnceOpt(o))
      || list.find((o) => isRejectOpt(o) && !isAlwaysOpt(o))
      || list.find((o) => isRejectOpt(o))
      || null;
    return picked ? { kind: 'selected', option: picked } : { kind: 'cancelled', option: null };
  }

  // 3) 纯短总是允许：显式授权 allow_always，找不到时可安全降级到 allow_once
  if (PURE_ALWAYS_ALLOW_RE.test(core)) {
    const picked = list.find((o) => isAllowOpt(o) && isAlwaysOpt(o))
      || list.find((o) => isAllowOpt(o) && isOnceOpt(o))
      || list.find((o) => isAllowOpt(o) && !isAlwaysOpt(o))
      || null;
    return picked ? { kind: 'selected', option: picked } : { kind: 'unmatched_allow', option: null };
  }

  // 4) 纯短单次允许（含「是」「允许」「可以」「行」「好」「yes」「ok」）：
  //    严守最小权限，仅匹配 allow_once 或不含 always 的普通 allow，绝不回落到 allow_always
  if (PURE_ONCE_ALLOW_RE.test(core)) {
    const picked = list.find((o) => isAllowOpt(o) && isOnceOpt(o))
      || list.find((o) => isAllowOpt(o) && !isAlwaysOpt(o))
      || null;
    return picked ? { kind: 'selected', option: picked } : { kind: 'unmatched_allow', option: null };
  }

  // 5) 非纯短指令视为用户的补充说明/条件修改（例如「可以，但先备份再改」「别改这个文件」）：
  //    仅返回一次性拒绝选项（绝不选 reject_always 以免永久拉黑工具），并携带原话转发给代理调整方案
  const safeRejectOnce = list.find((o) => isRejectOpt(o) && isOnceOpt(o))
    || list.find((o) => isRejectOpt(o) && !isAlwaysOpt(o))
    || null;
  return { kind: 'feedback', option: null, rejectOption: safeRejectOnce, feedback: raw };
}

export function matchPermissionOption(options, answerText) {
  const res = classifyPermissionReply(options, answerText);
  return res.kind === 'selected' ? res.option : null;
}

export function buildApprovalFeedbackPrompt(items = []) {
  const lines = [
    '[系统转达·用户审批补充说明]',
    '刚才待审批的操作已被拦截，未按原参数执行。用户在审批框中给出的补充要求如下：',
  ];
  for (const it of Array.isArray(items) ? items : []) {
    const tool = String(it?.toolTitle || '待审批操作').slice(0, 120);
    const fb = String(it?.feedback || '').slice(0, 1200);
    lines.push(`- 对应操作：${tool}`);
    lines.push(`- 用户要求：${fb}`);
  }
  lines.push('请严格按用户的补充要求调整方案后再继续执行或回复；如调整后仍需敏感操作，请重新发起审批。');
  return lines.join('\n');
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
