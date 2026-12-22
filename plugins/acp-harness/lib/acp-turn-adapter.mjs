/**
 * Generic Standard ACP v1 -> AgentSoul TurnBackend Adapter (< 400 lines, HPA §9.1).
 *
 * Bridges any ACP v1 compliant agent profile into AgentSoul's default conversation runtime:
 * - Maps Soul `sessionId` <-> persistent ACP `sessionId` (auto-resumes after Core restarts).
 * - Syncs Soul's unified model / reasoningEffort / permissionMode into ACP configOptions.
 * - Bridges `session/request_permission` and `elicitation/create` directly into Soul's
 *   QuestionStore approval card (`requestApproval`).
 * - Supports mid-turn `steer` and `abort` (`session/cancel`), plus optional post-turn sync.
 */

import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { createAcpRpcClient, makeTypedError, normalizeConfigOptions } from './acp-rpc.mjs';
import { redactUserHome } from './acp-profiles.mjs';
import {
  atomicWriteJson,
  buildApprovalFeedbackPrompt,
  buildFallbackModels,
  classifyPermissionReply,
  emitAcpSessionUpdate,
  extractModelsFromConfigOptions,
  formatPermissionDetail,
  safeReadJson,
  syncExternalLogIfApplicable,
} from './acp-translator.mjs';

export function createAcpTurnAdapter({
  profile,
  executable,
  version = null,
  dataDir = '',
  pluginDataDir = '',
  defaultCwd = '',
  autoSyncExternalLogs = true,
  log = () => {},
} = {}) {
  const mapFile = path.join(pluginDataDir, `session-map-${profile.id}.json`);
  const cacheFile = path.join(pluginDataDir, `models-cache-${profile.id}.json`);
  const persistedMap = safeReadJson(mapFile, { sessions: {} });
  const persistedCache = safeReadJson(cacheFile, { models: [] });

  const soulToAcp = new Map();
  const acpToSoul = new Map();
  const activeRunByAcp = new Map();

  for (const [soulSid, rec] of Object.entries(persistedMap.sessions || {})) {
    if (rec && rec.acpSessionId) {
      soulToAcp.set(soulSid, {
        acpSessionId: String(rec.acpSessionId),
        cwd: String(rec.cwd || ''),
        attached: false,
        configOptions: [],
      });
      acpToSoul.set(String(rec.acpSessionId), soulSid);
    }
  }

  let cachedModels = Array.isArray(persistedCache.models) && persistedCache.models.length
    ? persistedCache.models
    : buildFallbackModels(profile);

  let client = null;
  let startingPromise = null;
  let disposed = false;

  function persistMap() {
    const out = {};
    for (const [soulSid, rec] of soulToAcp.entries()) {
      out[soulSid] = { acpSessionId: rec.acpSessionId, cwd: rec.cwd };
    }
    try { atomicWriteJson(mapFile, { updatedAt: new Date().toISOString(), sessions: out }); } catch { /* ignore */ }
  }

  function updateModelCache(configOptions) {
    const fresh = extractModelsFromConfigOptions(profile, configOptions, client?.capabilities || {});
    if (fresh.length) {
      cachedModels = fresh;
      try { atomicWriteJson(cacheFile, { updatedAt: new Date().toISOString(), models: fresh }); } catch { /* ignore */ }
    }
  }

  function resolveCwd(overrideCwd) {
    const cands = [overrideCwd, profile.cwd, defaultCwd, os.homedir()];
    for (const c of cands) {
      if (c && fs.existsSync(c)) return c;
    }
    return os.homedir();
  }

  function handleSessionUpdate(params) {
    const acpSid = String(params?.sessionId || '');
    const update = params?.update;
    if (!acpSid || !update || typeof update !== 'object') return;
    const soulSid = acpToSoul.get(acpSid);
    const binding = soulSid ? soulToAcp.get(soulSid) : null;

    if (update.sessionUpdate === 'config_option_update' && Array.isArray(update.configOptions)) {
      const norm = normalizeConfigOptions(update.configOptions);
      if (binding) binding.configOptions = norm;
      updateModelCache(norm);
      return;
    }

    const run = activeRunByAcp.get(acpSid);
    if (run) emitAcpSessionUpdate(run, update);
  }

  async function handleAgentRequest(method, params) {
    const acpSid = String(params?.sessionId || '');
    const run = activeRunByAcp.get(acpSid);
    if (!run || typeof run.requestApproval !== 'function') {
      return method === 'session/request_permission'
        ? { outcome: { outcome: 'cancelled' } }
        : { action: 'cancel' };
    }

    if (method === 'session/request_permission') {
      const tc = params?.toolCall || {};
      const opts = Array.isArray(params?.options) ? params.options : [];
      const labels = opts.length ? opts.map((o) => String(o.name || o.optionId || 'Allow')) : ['Allow', 'Deny'];
      const toolTitle = String(tc.title || tc.name || '工具操作');
      const res = await run.requestApproval({
        title: `[${profile.name}] 权限审批：${toolTitle}`,
        detail: formatPermissionDetail(tc),
        options: labels,
      });
      if (!res || !res.ok) return { outcome: { outcome: 'cancelled' } };
      const classified = classifyPermissionReply(opts, res.answer);
      if (classified.kind === 'selected' && classified.option?.optionId) {
        return { outcome: { outcome: 'selected', optionId: String(classified.option.optionId) } };
      }
      if (classified.kind === 'feedback') {
        run.pendingFeedbacks.push({ toolTitle, feedback: classified.feedback });
        run.onEvent({
          kind: 'steer_applied',
          sessionId: run.soulSessionId,
          count: 1,
          texts: [`已拦截原操作，将补充说明转交代理调整：${classified.feedback}`],
        });
        return classified.rejectOption?.optionId
          ? { outcome: { outcome: 'selected', optionId: String(classified.rejectOption.optionId) } }
          : { outcome: { outcome: 'cancelled' } };
      }
      return { outcome: { outcome: 'cancelled' } };
    }

    if (method === 'elicitation/create') {
      const props = params?.requestedSchema?.properties || {};
      const keys = Object.keys(props);
      const firstDef = keys.length ? props[keys[0]] : null;
      const enumOpts = Array.isArray(firstDef?.enum) && firstDef.enum.length ? firstDef.enum.map(String) : ['确认', '取消'];
      const res = await run.requestApproval({
        title: `[${profile.name}] ${String(params?.message || 'Agent 需要你提供信息')}`,
        detail: keys.length ? `所需字段: ${keys.join(', ')}` : '',
        options: enumOpts,
      });
      if (!res || !res.ok || /^(取消|拒绝|cancel|decline)$/i.test(String(res.answer || ''))) {
        return { action: 'cancel' };
      }
      const content = {};
      if (keys.length) content[keys[0]] = res.answer;
      return { action: 'accept', content };
    }

    throw makeTypedError('ACP_METHOD_UNSUPPORTED', `Unsupported client request: ${method}`, { rpcCode: -32601 });
  }

  async function ensureConnected() {
    if (disposed) throw makeTypedError('ACP_DISPOSED', `ACP 后端 ${profile.id} 已卸载`);
    if (client && client.started) return client;
    if (startingPromise) return startingPromise;
    startingPromise = (async () => {
      const cli = createAcpRpcClient({
        executable,
        args: profile.args,
        cwd: resolveCwd(),
        extraEnv: profile.env,
        onUpdate: handleSessionUpdate,
        onRequest: handleAgentRequest,
        onLog: log,
        onExit: ({ code, signal }) => {
          for (const b of soulToAcp.values()) b.attached = false;
          log(`ACP 后端 ${profile.id} 退出 (code=${code}, signal=${signal})`, 'warn');
        },
      });
      await cli.start();
      client = cli;
      log(`ACP 后端 ${profile.id} 已连接 (pid=${cli.pid})`);
      return cli;
    })().finally(() => { startingPromise = null; });
    return startingPromise;
  }

  async function ensureAcpSession(soulSessionId, cwdOverride = '') {
    const cli = await ensureConnected();
    let binding = soulToAcp.get(soulSessionId);
    const targetCwd = resolveCwd(cwdOverride || binding?.cwd);
    if (binding && binding.attached) return { cli, binding };

    if (binding && binding.acpSessionId) {
      try {
        const resumed = await cli.resumeSession({ sessionId: binding.acpSessionId, cwd: targetCwd, mcpServers: [] });
        binding.attached = true;
        binding.configOptions = resumed.configOptions || binding.configOptions || [];
        updateModelCache(binding.configOptions);
        return { cli, binding };
      } catch { /* fallback to fresh session */ }
    }

    const created = await cli.newSession({ cwd: targetCwd, mcpServers: [] });
    const acpSid = String(created.sessionId || '');
    if (!acpSid) throw makeTypedError('ACP_SESSION_FAILED', `ACP 后端 ${profile.id} 未返回 sessionId`);
    binding = { acpSessionId: acpSid, cwd: targetCwd, attached: true, configOptions: created.configOptions || [] };
    soulToAcp.set(soulSessionId, binding);
    acpToSoul.set(acpSid, soulSessionId);
    persistMap();
    updateModelCache(binding.configOptions);
    return { cli, binding };
  }

  async function applySessionConfig(cli, binding, { model, reasoningEffort, permissionMode } = {}) {
    const setByCategory = async (cat, desiredVal) => {
      if (!desiredVal) return;
      const opt = (binding.configOptions || []).find((o) => o && o.category === cat);
      if (!opt) {
        if (cat === 'permission') {
          try { await cli.setMode({ sessionId: binding.acpSessionId, modeId: desiredVal }); } catch { /* ignore */ }
        }
        return;
      }
      const choices = Array.isArray(opt.options) ? opt.options : [];
      const wantLow = String(desiredVal).toLowerCase();
      let hit = choices.find((c) => String(c.value || '').toLowerCase() === wantLow);
      if (!hit && cat === 'effort') {
        if (wantLow === 'max') {
          hit = choices.find((c) => String(c.value || '').toLowerCase() === 'xhigh')
            || choices.find((c) => String(c.value || '').toLowerCase() === 'high');
        } else if (wantLow === 'xhigh') {
          hit = choices.find((c) => String(c.value || '').toLowerCase() === 'max')
            || choices.find((c) => String(c.value || '').toLowerCase() === 'high');
        }
      }
      const targetVal = hit ? hit.value : desiredVal;
      if (String(opt.currentValue || '') === String(targetVal)) return;
      try {
        const res = await cli.setConfigOption({ sessionId: binding.acpSessionId, configId: opt.id, value: targetVal });
        if (Array.isArray(res.configOptions) && res.configOptions.length) {
          binding.configOptions = res.configOptions;
          updateModelCache(binding.configOptions);
        }
      } catch (e) {
        log(`ACP(${profile.id}) 切换 ${cat}=${targetVal} 跳过: ${String(e?.message || e)}`, 'warn');
      }
    };

    if (model && model !== 'default') await setByCategory('model', model);
    if (reasoningEffort && reasoningEffort !== 'off') await setByCategory('effort', reasoningEffort);
    if (permissionMode) await setByCategory('permission', permissionMode);
  }

  async function warmCatalog() {
    if (disposed) return cachedModels;
    try {
      const cli = await ensureConnected();
      const probe = await cli.newSession({ cwd: resolveCwd(), mcpServers: [] });
      updateModelCache(probe.configOptions || []);
      if (probe.sessionId) await cli.closeSession({ sessionId: probe.sessionId }).catch(() => {});
    } catch (e) {
      log(`后台探测 ACP(${profile.id}) 模型目录跳过: ${String(e?.message || e)}`, 'warn');
    }
    return cachedModels;
  }

  return {
    id: `acp-${profile.id}`,
    providerId: profile.providerId,
    name: profile.name,
    protocol: 'acp-v1',
    isAvailable: () => !disposed && Boolean(executable),
    listModels: () => cachedModels.map((m) => ({ ...m })),
    warmCatalog,
    getStatusDto: () => ({
      id: profile.id,
      name: profile.name,
      providerId: profile.providerId,
      protocol: 'acp-v1',
      installed: Boolean(executable),
      connected: Boolean(client && client.started),
      pid: client ? client.pid : null,
      version: version || null,
      executable: redactUserHome(executable),
      modelCount: cachedModels.length,
      mappedSessions: soulToAcp.size,
      builtin: profile.builtin,
    }),
    async listRemoteSessions() {
      const cli = await ensureConnected();
      const page = await cli.listSessions({});
      return (page?.sessions || []).map((s) => ({
        acpSessionId: String(s.sessionId || ''),
        soulSessionId: acpToSoul.get(String(s.sessionId || '')) || null,
        title: String(s.title || ''),
        cwd: redactUserHome(s.cwd || ''),
        updatedAt: s.updatedAt || null,
      }));
    },
    async onConfigChange(soulSessionId, cfg) {
      const binding = soulToAcp.get(soulSessionId);
      if (!binding || !binding.attached || !client || !client.started) return;
      await applySessionConfig(client, binding, cfg);
    },
    async runTurn({ sessionId, text = '', images = [], model, reasoningEffort, permissionMode, signal, onEvent, requestApproval }) {
      const { cli, binding } = await ensureAcpSession(sessionId);
      await applySessionConfig(cli, binding, { model, reasoningEffort, permissionMode });

      const blocks = [];
      if (text) blocks.push({ type: 'text', text: String(text) });
      for (const im of (Array.isArray(images) ? images : []).slice(0, 6)) {
        if (im && im.data && im.mediaType) {
          blocks.push({ type: 'image', mimeType: String(im.mediaType), data: String(im.data) });
        }
      }
      if (!blocks.length) throw makeTypedError('ACP_EMPTY_PROMPT', '发送内容不能为空');

      const run = {
        soulSessionId: sessionId,
        onEvent: typeof onEvent === 'function' ? onEvent : () => {},
        requestApproval,
        accText: '',
        accReasoning: '',
        emittedTools: new Set(),
        completedTools: new Set(),
        pendingFeedbacks: [],
      };
      activeRunByAcp.set(binding.acpSessionId, run);
      run.onEvent({ kind: 'step', step: 1, maxSteps: 0, sessionId });

      const onAbort = () => { try { cli.cancel({ sessionId: binding.acpSessionId }); } catch { /* ignore */ } };
      if (signal) signal.addEventListener('abort', onAbort, { once: true });

      try {
        let res = await cli.prompt({ sessionId: binding.acpSessionId, prompt: blocks });
        let followups = 0;
        while (!signal?.aborted && run.pendingFeedbacks.length && followups < 2) {
          followups += 1;
          const fbItems = run.pendingFeedbacks.splice(0, run.pendingFeedbacks.length);
          if (run.accText && !run.accText.endsWith('\n')) {
            run.accText += '\n\n';
            run.onEvent({ kind: 'delta', type: 'text', delta: '\n\n', sessionId });
          }
          const fbPrompt = buildApprovalFeedbackPrompt(fbItems);
          res = await cli.prompt({ sessionId: binding.acpSessionId, prompt: [{ type: 'text', text: fbPrompt }] });
        }
        if (signal?.aborted || res?.stopReason === 'cancelled') {
          return { ok: false, aborted: true, reason: 'cancelled', text: run.accText, reasoning: run.accReasoning, externalSessionId: binding.acpSessionId };
        }
        syncExternalLogIfApplicable({ autoSyncExternalLogs, profile, dataDir, acpSessionId: binding.acpSessionId }).catch(() => {});
        return {
          ok: true,
          text: run.accText,
          reasoning: run.accReasoning,
          model: model || cachedModels[0]?.model || 'default',
          externalSessionId: binding.acpSessionId,
          steps: Math.max(1, run.emittedTools.size + 1),
        };
      } finally {
        if (signal) signal.removeEventListener('abort', onAbort);
        activeRunByAcp.delete(binding.acpSessionId);
      }
    },
    async steer(soulSessionId, steerText) {
      const binding = soulToAcp.get(soulSessionId);
      if (!binding || !binding.attached || !client || !client.started) return { ok: false };
      await client.prompt({ sessionId: binding.acpSessionId, prompt: [{ type: 'text', text: String(steerText || '') }] });
      return { ok: true };
    },
    abort(soulSessionId) {
      const binding = soulToAcp.get(soulSessionId);
      if (binding && client && client.started) client.cancel({ sessionId: binding.acpSessionId });
    },
    async dispose() {
      disposed = true;
      activeRunByAcp.clear();
      if (client) {
        await client.close();
        client = null;
      }
    },
  };
}
