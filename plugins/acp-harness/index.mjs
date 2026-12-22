/**
 * AgentSoul v4 Standard ACP v1 Multi-Backend Plugin (`acp-harness`, v1.0.0)
 *
 * Strictly conforms to AgentSoul HPA v1.2:
 * - Zero direct imports of core internal files; integrates via `ctx.getService('harnessRuntime')`.
 * - Every source file < 400 lines (§9.1), plain DTO boundaries (§4.1), typed errors, full resource cleanup.
 * - Exact capability parity: declares `["tool", "mcp", "service"]` and registers all three without unused caps.
 * - Supports ALL standard ACP v1 backends (auto-probed built-in presets + user-defined `backends.json`),
 *   plugging directly into AgentSoul's default chat sessions, unified permission modes, and QuestionStore approvals.
 */

import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import {
  loadMergedProfiles,
  normalizeBackendProfile,
  probeExecutableVersion,
  redactUserHome,
  resolveProfileExecutable,
  saveUserBackendOverride,
} from './lib/acp-profiles.mjs';
import { createAcpTurnAdapter } from './lib/acp-turn-adapter.mjs';

const HERE = path.dirname(fileURLToPath(import.meta.url));
const POOL_SYM = Symbol.for('agentsoul.acpHarness.pool.v1');
const runtimePool = globalThis[POOL_SYM] || (globalThis[POOL_SYM] = new Map());

export const meta = {
  id: 'acp-harness',
  name: '通用标准 ACP v1 多后端接入层',
  version: '1.0.0',
  description: '将任意遵循标准 ACP v1 协议的 CLI/Agent 后端接入 AgentSoul 默认会话与统一权限审批体系',
  license: 'MIT',
  spc: '1.0',
  ns: 'standard',
  isolation: 'inline',
  capabilities: ['tool', 'mcp', 'service'],
  optional: ['service:harnessRuntime'],
};

function createLogger(ctx) {
  return (msg, level = 'info') => {
    try {
      if (ctx?.log && typeof ctx.log[level] === 'function') ctx.log[level](`[acp-harness] ${msg}`);
      else if (typeof ctx?.log === 'function') ctx.log(`[acp-harness] ${msg}`);
    } catch { /* ignore */ }
  };
}

function getHarnessRuntimeService(ctx) {
  if (ctx && typeof ctx.getService === 'function') {
    const svc = ctx.getService('harnessRuntime');
    if (svc && typeof svc.registerTurnBackend === 'function') return svc;
  }
  return null;
}

export async function activate(ctx) {
  const log = createLogger(ctx);
  const dataDir = String(ctx?.dataDir || ctx?.env?.dataDir || process.env.AGENT_SOUL_DATA || '').trim();
  const pluginDataDir = String(ctx?.config?.pluginDataDir || path.join(HERE, 'data'));
  fs.mkdirSync(pluginDataDir, { recursive: true });

  const defaultCwd = String(
    ctx?.config?.defaultCwd || (dataDir ? path.join(path.dirname(dataDir), 'workspace') : process.cwd())
  );
  const autoSyncExternalLogs = ctx?.config?.autoSyncExternalLogs !== false;
  const backendsFile = path.join(pluginDataDir, 'backends.json');
  const poolKey = path.resolve(pluginDataDir);

  let poolEntry = runtimePool.get(poolKey);
  if (!poolEntry) {
    poolEntry = {
      refs: 0,
      adapters: new Map(),      // backendId -> adapter
      unregisters: new Map(),   // backendId -> disposer from harnessRuntime
      probeSummaries: new Map(), // backendId -> plain DTO
      warmTimers: new Set(),
    };
    runtimePool.set(poolKey, poolEntry);
  }
  poolEntry.refs += 1;

  const harnessRuntime = getHarnessRuntimeService(ctx);

  function mountProfile(profile) {
    if (!profile || !profile.enabled) {
      poolEntry.probeSummaries.set(profile.id, {
        id: profile.id,
        name: profile.name,
        providerId: profile.providerId,
        enabled: false,
        installed: false,
        connected: false,
        builtin: profile.builtin,
      });
      return { mounted: false, reason: 'disabled' };
    }

    const resolved = resolveProfileExecutable(profile);
    if (!resolved.ok) {
      poolEntry.probeSummaries.set(profile.id, {
        id: profile.id,
        name: profile.name,
        providerId: profile.providerId,
        enabled: true,
        installed: false,
        connected: false,
        builtin: profile.builtin,
        code: resolved.code,
        note: resolved.error,
      });
      return { mounted: false, reason: resolved.code };
    }

    const ver = probeExecutableVersion(resolved.executable, profile.versionArgs);
    const oldDispose = poolEntry.unregisters.get(profile.id);
    if (typeof oldDispose === 'function') {
      try { oldDispose(); } catch { /* ignore */ }
      poolEntry.unregisters.delete(profile.id);
    }
    const oldAdapter = poolEntry.adapters.get(profile.id);
    if (oldAdapter) {
      oldAdapter.dispose().catch(() => {});
      poolEntry.adapters.delete(profile.id);
    }

    const adapter = createAcpTurnAdapter({
      profile,
      executable: resolved.executable,
      version: ver.ok ? ver.version : null,
      dataDir,
      pluginDataDir,
      defaultCwd,
      autoSyncExternalLogs,
      log,
    });
    poolEntry.adapters.set(profile.id, adapter);
    poolEntry.probeSummaries.set(profile.id, adapter.getStatusDto());

    if (harnessRuntime) {
      const disposeReg = harnessRuntime.registerTurnBackend(adapter);
      if (typeof disposeReg === 'function') poolEntry.unregisters.set(profile.id, disposeReg);
    }

    // Non-blocking background catalog warm-up so Soul's default model selector shows real models immediately
    const timer = setTimeout(() => {
      poolEntry.warmTimers.delete(timer);
      adapter.warmCatalog().then(() => {
        poolEntry.probeSummaries.set(profile.id, adapter.getStatusDto());
      }).catch(() => {});
    }, 150);
    if (timer.unref) timer.unref();
    poolEntry.warmTimers.add(timer);

    return { mounted: true, providerId: profile.providerId };
  }

  function reloadAllProfiles() {
    const profiles = loadMergedProfiles(backendsFile);
    const mounted = [];
    for (const p of profiles) {
      if (poolEntry.adapters.has(p.id)) {
        if (harnessRuntime && !poolEntry.unregisters.has(p.id)) {
          const disposeReg = harnessRuntime.registerTurnBackend(poolEntry.adapters.get(p.id));
          if (typeof disposeReg === 'function') poolEntry.unregisters.set(p.id, disposeReg);
        }
        continue;
      }
      const res = mountProfile(p);
      if (res.mounted) mounted.push(p.id);
    }
    return mounted;
  }

  function getStatusDto() {
    const backends = [];
    for (const [id, summary] of poolEntry.probeSummaries.entries()) {
      const adapter = poolEntry.adapters.get(id);
      backends.push(adapter ? adapter.getStatusDto() : { ...summary });
    }
    return {
      ok: true,
      pluginId: meta.id,
      version: meta.version,
      protocol: 'acp-v1',
      harnessConnected: Boolean(harnessRuntime),
      backendsFile: redactUserHome(backendsFile),
      installedCount: backends.filter((b) => b.installed).length,
      totalProfiles: backends.length,
      backends,
    };
  }

  async function listBackendSessions(backendId = '') {
    const targetId = String(backendId || '').trim().toLowerCase();
    const out = [];
    for (const [id, adapter] of poolEntry.adapters.entries()) {
      if (targetId && id !== targetId) continue;
      try {
        const list = await adapter.listRemoteSessions();
        out.push({ ok: true, backendId: id, providerId: adapter.providerId, sessions: list });
      } catch (e) {
        out.push({ ok: false, backendId: id, code: e?.code || 'ACP_LIST_FAILED', error: String(e?.message || e), sessions: [] });
      }
    }
    return { ok: true, count: out.length, backends: out };
  }

  function registerCustomBackend(raw = {}) {
    const norm = normalizeBackendProfile({ ...raw, builtin: false });
    if (!norm.ok) {
      return { ok: false, code: norm.code, error: norm.error };
    }
    saveUserBackendOverride(backendsFile, norm.profile);
    const res = mountProfile(norm.profile);
    return {
      ok: true,
      backendId: norm.profile.id,
      providerId: norm.profile.providerId,
      mounted: res.mounted,
      reason: res.reason || null,
      status: getStatusDto(),
    };
  }

  reloadAllProfiles();

  if (typeof ctx.registerService === 'function') {
    await ctx.registerService('acpHarness', {
      getStatus: () => getStatusDto(),
      listSessions: (id) => listBackendSessions(id),
      registerBackend: (raw) => registerCustomBackend(raw),
    });
  }

  if (typeof ctx.registerTool === 'function') {
    await ctx.registerTool({
      name: 'acp_backends_status',
      description: '查看已探测与自定义配置的所有标准 ACP v1 后端状态、可用模型数与 Soul 挂载情况（只读）。',
      parameters: { type: 'object', properties: {} },
      digest: { kind: 'json', targetArgs: [], foldPolicy: 'turn-end' },
      handler: async () => getStatusDto(),
    });

    await ctx.registerTool({
      name: 'acp_list_sessions',
      description: '列出指定或全部已挂载标准 ACP v1 后端的远端会话清单及对应的 Soul 会话映射（只读）。',
      parameters: {
        type: 'object',
        properties: {
          backendId: { type: 'string', description: '可选后端 id（如 antigravity / claude-code / opencode），留空查询全部' },
        },
      },
      digest: { kind: 'json', targetArgs: ['backendId'], foldPolicy: 'turn-end' },
      handler: async (args = {}) => await listBackendSessions(args.backendId),
    });

    await ctx.registerTool({
      name: 'acp_register_backend',
      description: '新增或更新一个自定义标准 ACP v1 后端配置并立即探测挂载到 Soul 默认模型列表。',
      parameters: {
        type: 'object',
        properties: {
          id: { type: 'string', description: '唯一后端标识（小写字母/数字/-/_）' },
          name: { type: 'string', description: '展示名称' },
          command: { type: 'string', description: '原生可执行命令或绝对路径' },
          args: { type: 'array', items: { type: 'string' }, description: '启动参数数组，例如 ["acp"]' },
          enabled: { type: 'boolean', description: '是否启用（默认 true）' },
        },
        required: ['id', 'command'],
      },
      digest: { kind: 'json', targetArgs: ['id', 'name'], foldPolicy: 'turn-end' },
      handler: async (args = {}) => registerCustomBackend(args),
    });
  }

  if (typeof ctx.registerMcpTool === 'function') {
    await ctx.registerMcpTool({
      name: 'acp_harness_snapshot',
      description: '只读获取通用标准 ACP v1 多后端接入层当前状态与已挂载后端摘要。',
      readOnly: true,
      inputSchema: { type: 'object', properties: {} },
      digest: { kind: 'json', targetArgs: [], foldPolicy: 'turn-end' },
      handler: async () => getStatusDto(),
    });
  }

  const cleanup = async () => {
    poolEntry.refs = Math.max(0, poolEntry.refs - 1);
    if (poolEntry.refs > 0) return;
    runtimePool.delete(poolKey);
    for (const t of poolEntry.warmTimers) clearTimeout(t);
    poolEntry.warmTimers.clear();
    for (const unreg of poolEntry.unregisters.values()) {
      try { unreg(); } catch { /* ignore */ }
    }
    poolEntry.unregisters.clear();
    const disposals = [];
    for (const adapter of poolEntry.adapters.values()) {
      disposals.push(adapter.dispose().catch(() => {}));
    }
    poolEntry.adapters.clear();
    await Promise.all(disposals);
  };

  if (typeof ctx.onDispose === 'function') {
    ctx.onDispose(cleanup);
  }

  return { ok: true, id: meta.id, version: meta.version };
}

export default { ...meta, activate };
