// native-runtime.mjs —— Agent Soul v4 对 Aurabot 的原生接管实现
//
// ★ 目标：不再依赖 DSH 进程才能收发 QQ 对话或挂工具：
//   · workspaceRegistry → 持久化到 <dataDir>/aurabot-workspaces.json
//   · sessionController / agents → 绑定 v4 原生 SessionStore + AgentLoop + ToolRegistry
//   · attachments → 本机规范化多模态图片块（不经跨进程 DSH 附件代理）
//   · session/event → 直接通过 emit('session/event', session, event) 驱动 hub.onSessionEvent

import fs from 'node:fs';
import path from 'node:path';
import { randomUUID } from 'node:crypto';
import { resolveBuiltinToolDigest } from '../../tools/digest-protocol.mjs';
import { FRAME } from '../../session/frame.mjs';
import { ToolRegistry } from '../../tools/registry.mjs';
import { redactBody } from '../../organs/guard.mjs';
// ★ 2026-12：Powertools 请求遥测按来源归类 —— QQ 会话的回合记为 source=chat
import { withRequestContext } from '../../powertools/telemetry.mjs';

const normPath = (p) => String(p || '').replace(/[\\/]+$/, '').toLowerCase();

function safeReadJson(file, fallback) {
  try {
    if (!fs.existsSync(file)) return fallback();
    return JSON.parse(fs.readFileSync(file, 'utf8'));
  } catch {
    return fallback();
  }
}

function writeAtomicJson(file, obj) {
  fs.mkdirSync(path.dirname(file), { recursive: true });
  const tmp = file + '.tmp.' + process.pid + '.' + Date.now();
  fs.writeFileSync(tmp, JSON.stringify(obj, null, 2) + '\n', 'utf8');
  fs.renameSync(tmp, file);
}

/**
 * 创建基于 v4 本地持久化的 WorkspaceRegistry。
 * 与 bridge-workspaces / DSH workspaceRegistry 契约完全一致（list/create/get/archiveSession/archivedSessionIds）。
 */
export function createNativeWorkspaceRegistry({ dataDir, log = () => {} } = {}) {
  const regFile = path.join(dataDir || 'data', 'aurabot-workspaces.json');
  const state = safeReadJson(regFile, () => ({ workspaces: [], archivedSessionIds: [], sessions: {} }));
  if (!Array.isArray(state.workspaces)) state.workspaces = [];
  if (!Array.isArray(state.archivedSessionIds)) state.archivedSessionIds = [];
  if (!state.sessions || typeof state.sessions !== 'object') state.sessions = {};

  const persist = () => {
    try { writeAtomicJson(regFile, state); }
    catch (e) { log('[aurabot-native] workspaceRegistry 落盘失败：' + String((e && e.message) || e)); }
  };

  return {
    _state: state,
    async list() {
      return state.workspaces.map((w) => ({
        ...w,
        sessionIds: Array.isArray(w.sessionIds) ? w.sessionIds.slice() : [],
      }));
    },
    async create(dir, title) {
      const p = String(dir || '').trim();
      if (!p) throw new Error('workspaceRegistry.create 需要目录路径');
      const target = normPath(p);
      let hit = state.workspaces.find((w) => normPath(w.path) === target);
      if (!hit) {
        hit = {
          id: 'ws-' + randomUUID().slice(0, 12),
          path: p,
          title: String(title || path.basename(p) || 'Aurabot · QQ'),
          createdAt: Date.now(),
          sessionIds: [],
        };
        state.workspaces.push(hit);
        persist();
      }
      return { ...hit, sessionIds: hit.sessionIds.slice() };
    },
    async get(id) {
      const key = String(id || '').trim();
      const hit = state.workspaces.find((w) => w.id === key);
      return hit ? { ...hit, sessionIds: (hit.sessionIds || []).slice() } : undefined;
    },
    async archiveSession(sessionId) {
      const sid = String(sessionId || '').trim();
      if (!sid) throw new Error('archiveSession 需要 sessionId');
      if (!state.archivedSessionIds.includes(sid)) {
        state.archivedSessionIds.push(sid);
      }
      for (const w of state.workspaces) {
        if (Array.isArray(w.sessionIds)) {
          w.sessionIds = w.sessionIds.filter((x) => x !== sid);
        }
      }
      persist();
      return { ok: true, sessionId: sid };
    },
    bindSession(workspaceId, sessionId, meta = {}) {
      const sid = String(sessionId || '').trim();
      if (!sid) return;
      const ws = state.workspaces.find((w) => w.id === workspaceId);
      if (ws) {
        ws.sessionIds ||= [];
        if (!ws.sessionIds.includes(sid)) ws.sessionIds.push(sid);
      }
      state.sessions[sid] = { ...(state.sessions[sid] || {}), ...meta, workspaceId };
      persist();
    },
    updateSessionMeta(sessionId, patch = {}) {
      const sid = String(sessionId || '').trim();
      if (!sid) return;
      state.sessions[sid] = { ...(state.sessions[sid] || {}), ...patch };
      persist();
    },
    getSessionMeta(sessionId) {
      return state.sessions[String(sessionId || '').trim()] || null;
    },
    get archivedSessionIds() {
      return state.archivedSessionIds.slice();
    },
    get archivedFresh() { return true; },
    archivedState() { return { ids: state.archivedSessionIds.slice(), ok: true, at: Date.now(), why: null }; },
    async refreshArchived() { return state.archivedSessionIds.slice(); },
  };
}

/**
 * 原生本地附件准入：把图片 / URL 块整理成 AgentLoop + LlmClient 统一消费的块数组。
 */
export function createNativeAttachments() {
  return {
    async admitPromptContent(content) {
      if (!Array.isArray(content)) return [];
      const out = [];
      for (const b of content) {
        if (!b || typeof b !== 'object') continue;
        if (b.type === 'text') {
          // ★ ephemeral（如记忆召回）原样带过去：投递时由会话句柄分流进包尾，不进用户消息
          out.push({ type: 'text', text: String(b.text || ''), ...(b.ephemeral === true ? { ephemeral: true } : {}) });
        } else if (b.type === 'image') {
          const data = String(b.data || b.base64 || '').trim();
          if (data) out.push({ type: 'image', data, mediaType: String(b.mediaType || 'image/png'), name: b.name || 'image' });
        } else if (b.type === 'image_url') {
          const u = typeof b.image_url === 'string' ? b.image_url : (b.image_url && b.image_url.url) || '';
          if (u) out.push({ type: 'image_url', image_url: { url: u } });
        }
      }
      return out;
    },
  };
}

export function adaptAurabotTool(spec) {
  return {
    name: String(spec.name),
    description: String(spec.description || ''),
    parameters: spec.parameters && typeof spec.parameters === 'object' && spec.parameters.type
      ? spec.parameters
      : {
          type: 'object',
          properties: (spec.properties && typeof spec.properties === 'object') ? spec.properties : {},
          required: Array.isArray(spec.required) ? spec.required : [],
        },
    digest: spec.digest || resolveBuiltinToolDigest(spec.name),
    async handler(args, ctx) {
      const res = await spec.execute(args || {}, ctx || {});
      if (res && typeof res === 'object' && res.ok === false && res.error) {
        throw new Error(String(res.error));
      }
      return typeof res === 'string' ? res : JSON.stringify(res == null ? '' : res);
    },
  };
}

/**
 * 将 v4 全局 ToolRegistry 适配为 Aurabot bridge.js 期望的 ctx.get('tools') 服务。
 *
 * ★ 设计要点：
 *   1. 形状适配：Aurabot defineTool 使用 execute，v4 ToolRegistry 使用 handler；
 *   2. 幂等热刷新：bridge.refresh() 反复调用时先撤旧同名工具再重挂，不触发重名抛错；
 *   3. 所有权隔离：仅跟踪并清理本适配器登记的全局工具，绝不误删 baseTools 里的其他工具；
 *   4. 动态 MCP 视图：向 mcp-tools.mjs 提供 listMcpTools / hasTool / callTool，
 *      执行统一经由 baseTools.execute()，保证单调守卫与超时控制零旁路。
 */
export function createGlobalAurabotToolsAdapter(baseTools, { log = () => {} } = {}) {
  if (!baseTools || typeof baseTools.register !== 'function' || !baseTools.tools) {
    return null;
  }
  const owned = new Map(); // name -> { meta, unregister }

  function unregisterName(name) {
    const entry = owned.get(name);
    if (!entry) return;
    owned.delete(name);
    try { entry.unregister(); } catch {}
  }

  function register(spec) {
    const name = String((spec && spec.name) || '').trim();
    if (!name || typeof (spec && spec.execute) !== 'function') {
      throw new Error('Aurabot 全局工具定义必须含 name 与 execute');
    }
    // 幂等覆盖本适配器旧版本；若已被其他宿主静态工具占用则报错拒绝覆盖
    if (owned.has(name)) {
      unregisterName(name);
    } else if (baseTools.tools.has(name)) {
      throw new Error('全局工具重名（非 Aurabot 所有）: ' + name);
    }

    const wrapped = adaptAurabotTool(spec);
    const unreg = baseTools.register(wrapped);
    const meta = {
      name: wrapped.name,
      description: wrapped.description,
      inputSchema: wrapped.parameters,
    };
    owned.set(name, { meta, unregister: unreg });
    return () => {
      const cur = owned.get(name);
      if (cur && cur.unregister === unreg) {
        unregisterName(name);
      }
    };
  }

  return {
    register,
    listMcpTools() {
      return [...owned.values()].map((e) => ({ ...e.meta }));
    },
    hasTool(name) {
      return owned.has(String(name || '').trim());
    },
    async callTool(name, args = {}, ctx = {}) {
      const key = String(name || '').trim();
      if (!owned.has(key)) {
        const err = new Error('Aurabot 联动工具未激活: ' + key);
        err.code = 'NO_TOOL';
        throw err;
      }
      const res = await baseTools.execute(key, args || {}, ctx || {});
      if (res && res.ok) return res.content;
      const msg = (res && (res.reason || res.error)) || ('调用失败: ' + key);
      return JSON.stringify({
        ok: false,
        denied: Boolean(res && res.denied),
        timeout: Boolean(res && res.timeout),
        error: String(msg),
      }, null, 2);
    },
    dispose() {
      for (const name of [...owned.keys()]) {
        try { unregisterName(name); }
        catch (e) { log('[aurabot-native] 卸载全局工具失败 ' + name + '：' + String((e && e.message) || e)); }
      }
    },
    get size() { return owned.size; },
  };
}

/**
 * QQ 群聊/非主人社交会话严禁暴露的本机执行/文件系统/内核控制工具黑名单（纵深防御第二道硬锁）。
 */
const LOCAL_EXEC_FORBIDDEN_TOOLS = new Set([
  'run_shell', 'write_file', 'edit_file', 'patch_file', 'delete_file',
  'read_file', 'read_file_range', 'list_dir', 'glob', 'glob_files', 'grep', 'grep_files',
  'workspace_status', 'job_start', 'job_output', 'job_kill', 'job_list',
  'delegate', 'harness_spawn_subtask', 'harness_list_subtasks', 'harness_steer', 'harness_abort',
  'dsh_dispatch', 'dsh_status', 'dsh_sessions', 'dsh_context_inspect',
  'dualcore_status', 'dualcore_heal_now', 'dualcore_rollback',
  'soul_ask_host', 'soul_cleanup', 'soul_ledger_append', 'soul_index', 'soul_compact',
  'soul_file', 'notify_lead',
  // ★ Aurabot 全局跨会话联动工具：仅供全权原生会话 / 授权 MCP 使用，群聊/陌生人社交会话严禁越权调用
  'aurabot_qq_send', 'aurabot_status', 'aurabot_call',
]);

/**
 * 群聊/社交隔离会话允许从 baseTools 只读调用的 ECHO 记忆召回工具白名单。
 * ★ 严格只读 + 出口脱敏：不暴露任何本机命令执行、文件读写、宿主控制或账本写入能力。
 */
export const SOCIAL_SAFE_BASE_TOOLS = new Set([
  'soul_echo_graph',
  'soul_echo_search',
  'soul_echo_open',
  'soul_echo_stats',
  'soul_echo_semantic_search',
  'soul_echo_window_search',
  'soul_recall',
]);

/**
 * 判定给定 agentPreset 是否属于「允许继承本机全权 baseTools」的私聊主人档位。
 * ★ 严格 fail-closed（默认拒绝）：
 *   - 任何含 social / group / chat / guest / public 的 preset 一律返回 false；
 *   - 仅当严格命中显式主人私聊白名单时才返回 true；
 *   - 未知/空 preset 一律按社交隔离处理，绝不暴露本机执行工具。
 */
export function isFullPowerAurabotPreset(preset, extraPrivatePresets = []) {
  const raw = String(preset || '').trim().toLowerCase();
  if (!raw) return false;
  if (/(?:social|group|chat|guest|public|readonly|sandbox)/i.test(raw)) return false;
  const allow = new Set([
    'full',
    'private',
    'master',
    'owner',
    'aurabot-private',
    'yanqing-qq',
    'yanqing-all',
  ]);
  if (Array.isArray(extraPrivatePresets)) {
    for (const p of extraPrivatePresets) {
      const k = String(p || '').trim().toLowerCase();
      if (k && !/(?:social|group|chat|guest|public)/i.test(k)) allow.add(k);
    }
  }
  return allow.has(raw);
}

/**
 * 创建 v4 原生 Aurabot SessionController + Agents 句柄池。
 * 每个 QQ 会话在 SessionStore 中有自己的真实容器，跑在 v4 的 AgentLoop 上。
 */
export function createNativeSessionController({ store, loop, baseTools, workspaceRegistry, emitSessionEvent, renderContext, renderSystemVariables = null, harnessRuntime = null, privatePresets = [], log = () => {} }) {
  const handles = new Map(); // sessionId -> agent handle
  const sessionPresets = new Map(); // sessionId -> agentPreset
  const normSid = (sid) => String(sid || '').replace(/^session-/, '').trim();

  function resolveSessionPreset(sessionId) {
    const sid = normSid(sessionId);
    if (sessionPresets.has(sid)) return sessionPresets.get(sid);
    try {
      const meta = workspaceRegistry && typeof workspaceRegistry.getSessionMeta === 'function'
        ? workspaceRegistry.getSessionMeta(sid)
        : null;
      if (meta && meta.agentPreset) {
        const p = String(meta.agentPreset).trim();
        if (p) {
          sessionPresets.set(sid, p);
          return p;
        }
      }
    } catch {}
    try {
      const loaded = store && typeof store.load === 'function' ? store.load(sid) : null;
      const fromMeta = loaded && loaded.meta && (loaded.meta.agentPreset || loaded.meta.model);
      if (fromMeta) {
        const p = String(fromMeta).trim();
        if (p) {
          sessionPresets.set(sid, p);
          return p;
        }
      }
    } catch {}
    // 找不到显式 preset 一律 fail-closed 退回 'social'，绝不赋予本机执行权
    return 'social';
  }

  function emit(session, event) {
    try {
      if (typeof emitSessionEvent === 'function') emitSessionEvent(session, event);
    } catch (e) {
      log('[aurabot-native] emitSessionEvent 失败：' + String((e && e.message) || e));
    }
  }

  function buildHandle(sessionId, explicitPreset = null) {
    const existing = handles.get(sessionId);
    if (existing) return existing;

    const sessionPreset = String(explicitPreset || resolveSessionPreset(sessionId) || 'social').trim();
    const allowBaseTools = isFullPowerAurabotPreset(sessionPreset, privatePresets);
    const isChatOnlyPreset = /(?:^|[-_])chat$/i.test(sessionPreset);

    const perSessionTools = new ToolRegistry();
    // 继承核心守卫；但本机执行工具（baseTools）仅向通过白名单校验的全权私聊会话开放，群聊/社交会话严格零本机执行权限
    if (baseTools && Array.isArray(baseTools.guards)) {
      for (const g of baseTools.guards) {
        try { perSessionTools.guard(g); } catch {}
      }
    }

    const denied = new Set();
    const promptContexts = new Map(); // id -> { name, order, text }
    let modelSelection = null;
    let turnCounter = 0;
    let queue = Promise.resolve();
    let activeAbort = null;
    const steerQueue = [];
    // ★ Harness 包尾：本回合投递里标了 ephemeral 的文字（记忆召回等），只进本回合每次请求的包尾
    let turnEphemeral = [];

    const isToolBlocked = (name) => {
      const n = String(name || '').trim();
      if (!n || denied.has(n)) return true;
      if (isChatOnlyPreset) return true;
      if (!allowBaseTools && LOCAL_EXEC_FORBIDDEN_TOOLS.has(n)) return true;
      return false;
    };

    const canExposeBaseTool = (name) => {
      const n = String(name || '').trim();
      if (isToolBlocked(n)) return false;
      return allowBaseTools || SOCIAL_SAFE_BASE_TOOLS.has(n);
    };

    const sanitizeSocialToolOutput = (res) => {
      if (typeof res === 'string') return redactBody(res);
      if (res && typeof res === 'object') {
        const next = { ...res };
        if (typeof next.content === 'string') next.content = redactBody(next.content);
        if (typeof next.output === 'string') next.output = redactBody(next.output);
        return next;
      }
      return res;
    };

    const filteredToolView = {
      get tools() {
        const m = new Map();
        if (isChatOnlyPreset) return m;
        if (baseTools && baseTools.tools) {
          for (const [k, v] of baseTools.tools) {
            if (canExposeBaseTool(k)) m.set(k, v);
          }
        }
        for (const [k, v] of perSessionTools.tools) {
          if (!isToolBlocked(k)) m.set(k, v);
        }
        return m;
      },
      specs() {
        if (isChatOnlyPreset) return [];
        // 全权私聊会话合并全部非禁止 baseTools；群聊/社交会话仅合并 SOCIAL_SAFE_BASE_TOOLS（只读 ECHO 召回）与会话内 QQ 社交工具
        const byName = new Map();
        if (baseTools && typeof baseTools.specs === 'function') {
          try {
            for (const sp of baseTools.specs()) {
              const name = sp && sp.function && sp.function.name;
              if (name && canExposeBaseTool(name)) byName.set(name, sp);
            }
          } catch {}
        } else if (baseTools && baseTools.tools) {
          for (const [k, t] of baseTools.tools) {
            if (!canExposeBaseTool(k)) continue;
            byName.set(k, {
              type: 'function',
              function: {
                name: t.name,
                description: t.description || '',
                parameters: t.parameters || { type: 'object', properties: {} },
              },
            });
          }
        }
        for (const [k, t] of perSessionTools.tools) {
          if (isToolBlocked(k)) continue;
          byName.set(k, {
            type: 'function',
            function: {
              name: t.name,
              description: t.description || '',
              parameters: t.parameters || { type: 'object', properties: {} },
            },
          });
        }
        return [...byName.values()];
      },
      execute(name, args, ctx) {
        const n = String(name || '').trim();
        if (isToolBlocked(n)) {
          return Promise.resolve({
            ok: false,
            code: 'TOOL_DENIED_BY_PRESET',
            error: `安全隔离：当前会话（${sessionPreset}）禁止调用工具 ${n}`,
          });
        }
        if (perSessionTools.tools.has(n)) {
          return perSessionTools.execute(n, args, ctx);
        }
        if (allowBaseTools && baseTools && typeof baseTools.execute === 'function') {
          return baseTools.execute(n, args, ctx);
        }
        if (!allowBaseTools && SOCIAL_SAFE_BASE_TOOLS.has(n) && baseTools && typeof baseTools.execute === 'function') {
          const safeArgs = (args && typeof args === 'object' && !Array.isArray(args)) ? { ...args } : {};
          if (n === 'soul_echo_graph') safeArgs.track = false;
          return Promise.resolve(baseTools.execute(n, safeArgs, ctx)).then(sanitizeSocialToolOutput);
        }
        return Promise.resolve({
          ok: false,
          code: allowBaseTools ? 'UNKNOWN_TOOL' : 'TOOL_DENIED_BY_PRESET',
          error: allowBaseTools ? ('未知工具：' + n) : (`安全隔离：当前社交会话（${sessionPreset}）无权执行本机工具 ${n}`),
        });
      },
    };

    const session = {
      id: sessionId,
      append(type, data) {
        if (type === 'model/selection' && data && typeof data === 'object') {
          modelSelection = { ...data };
        }
        try {
          store.append(sessionId, FRAME.EVENT, { kind: String(type || 'event'), ...(data || {}) });
        } catch {}
      },
    };

    function extractPayloadParts(payload) {
      const blocks = Array.isArray(payload && payload.content)
        ? payload.content
        : [{ type: 'text', text: String((payload && payload.text) || payload || '') }];
      const texts = [];
      const images = [];
      let ephemeral = [];
      for (const b of blocks) {
        if (!b) continue;
        if (b.type === 'text' && b.text != null) {
          // ★ Harness 包尾：模块标了 ephemeral 的文字（记忆召回「你记得这些事…」）只对这一次投递有效 ——
          //   不并进用户消息、不落盘，由 runtimeContext 带进本回合请求的包尾，下一回合重新召回。
          if (b.ephemeral === true) {
            const t = String(b.text).trim();
            if (t) ephemeral.push(t);
          } else {
            texts.push(String(b.text));
          }
        } else if (b.type === 'image' || b.type === 'image_url') images.push(b);
      }
      let text = texts.join('\n').trim();
      // 没有正文、也没有图可依附时照旧当正文（不因为分流把一条消息变成空消息丢掉）
      if (!text && !images.length && ephemeral.length) {
        text = ephemeral.join('\n');
        ephemeral = [];
      }
      return { text, images, blocks, ephemeral };
    }

    async function runTurn({ text, images, source, ephemeral }) {
      const turn = ++turnCounter;
      turnEphemeral = Array.isArray(ephemeral) ? ephemeral.slice() : [];
      store.append(sessionId, FRAME.USER, {
        text: text || (images.length ? '[图片]' : ''),
        ...(source ? { source } : {}),
      });
      emit(session, { type: 'user/message', data: { source: source || { kind: 'aurabot' } } });
      emit(session, { type: 'turn/start', data: { turn } });

      // ★ Harness 包尾：模块上下文按「每轮现算」与「写死的文字」分两路 ——
      //   · text 是函数（每轮现算：记忆印象、心情、N 分钟前做过的事、正在说话的人……）与宿主全局上下文
      //     → runtimeContext → 本次请求的包尾，下一次重新生成，不进 system、不进历史；
      //   · text 是固定字符串 → systemContext → Slot ③，跨请求逐字节稳定，留在正文里吃前缀缓存。
      const scopedContexts = () => {
        const curSid = normSid(sessionId);
        return [...promptContexts.values()]
          .filter((item) => !item.sessionId || item.sessionId === curSid)
          .sort((a, b) => (a.order || 0) - (b.order || 0));
      };
      const systemContext = () => {
        const parts = [];
        if (typeof renderSystemVariables === 'function') {
          try {
            const varBlock = String(renderSystemVariables(sessionPreset, normSid(sessionId)) || '').trim();
            if (varBlock) parts.push(varBlock);
          } catch {}
        }
        for (const item of scopedContexts()) {
          if (typeof item.text === 'string' && item.text.trim()) parts.push(item.text);
        }
        return parts.join('\n\n');
      };
      const runtimeContext = () => {
        const parts = [];
        if (typeof renderContext === 'function') {
          try {
            const globalScoped = String(renderContext(normSid(sessionId)) || '').trim();
            if (globalScoped) parts.push(globalScoped);
          } catch {}
        }
        for (const item of scopedContexts()) {
          if (typeof item.text !== 'function') continue;
          try {
            const v = item.text();
            if (v && String(v).trim()) parts.push(String(v));
          } catch {}
        }
        // 本回合投递（含中途插话）带来的一次性内容：记忆召回等，排在模块上下文之后
        if (turnEphemeral.length) parts.push(turnEphemeral.join('\n'));
        return parts.join('\n\n');
      };

      const abortController = new AbortController();
      activeAbort = abortController;
      const consumeSteers = () => {
        const localBatch = steerQueue.length ? steerQueue.splice(0) : [];
        const runtimeBatch = (harnessRuntime && typeof harnessRuntime.consumeSteers === 'function')
          ? harnessRuntime.consumeSteers(sessionId)
          : [];
        return [...localBatch, ...runtimeBatch];
      };

      let res;
      try {
        // 共享完全体 Harness 步数预算、六槽位上下文管理、换气双栖自愈与全量工具集
        res = await withRequestContext({ source: 'chat' }, () => loop.turn(sessionId, (ev) => {
          if (ev && ev.kind === 'context_compacted') {
            log(`[aurabot-native] 会话 ${sessionId.slice(0, 14)} 触发换气压缩（${ev.reason}），节省约 ${ev.savedTokens || 0} tokens`);
          }
        }, {
          tools: filteredToolView,
          systemContext,
          runtimeContext,
          latestImages: images,
          llmCall: modelSelection ? { ...modelSelection } : undefined,
          signal: abortController.signal,
          consumeSteers,
        }));
      } finally {
        if (activeAbort === abortController) activeAbort = null;
      }

      const replyText = String((res && res.text) || '');
      emit(session, {
        type: 'assistant/message',
        data: {
          turn,
          interrupted: Boolean(res && (res.huanqiBreak || res.aborted)),
          message: { content: replyText ? [{ type: 'text', text: replyText }] : [] },
        },
      });
      emit(session, {
        type: 'turn/end',
        data: {
          turn,
          reason: {
            kind: res && res.error ? 'error' : (res && res.aborted ? 'aborted' : 'completed'),
            ...(res && res.error ? { error: res.error } : {}),
          },
        },
      });
      return {
        ok: !(res && res.error) && !(res && res.aborted),
        turn,
        text: replyText,
        steps: res && res.steps,
        maxSteps: res && res.maxSteps,
        ...(res && res.maxStepsReached ? { maxStepsReached: true, canContinue: true } : {}),
      };
    }

    const agent = {
      id: sessionId,
      session,
      setModelSelection(sel) {
        modelSelection = sel && typeof sel === 'object' ? { ...sel } : null;
      },
      ctx: {
        tools: {
          register(spec) {
            if (!spec || !spec.name) return () => {};
            const wrapped = adaptAurabotTool(spec);
            perSessionTools.tools.delete(wrapped.name);
            perSessionTools.register(wrapped);
            return () => {
              try { perSessionTools.tools.delete(wrapped.name); } catch {}
            };
          },
          restrict(rule) {
            const list = Array.isArray(rule && rule.deny) ? rule.deny.map(String) : [];
            for (const n of list) denied.add(n);
            return () => {
              for (const n of list) denied.delete(n);
            };
          },
        },
        systemPrompt: {
          context(spec) {
            const id = String((spec && spec.name) || ('ctx-' + randomUUID().slice(0, 8)));
            const scopedSid = spec && spec.sessionId != null ? normSid(spec.sessionId) : normSid(sessionId);
            promptContexts.set(id, {
              name: id,
              order: Number(spec && spec.order) || 900,
              sessionId: scopedSid,
              text: spec && spec.text,
            });
            return () => { promptContexts.delete(id); };
          },
        },
      },
      followup(payload) {
        const parsed = extractPayloadParts(payload);
        if (!parsed.text && !parsed.images.length) {
          return Promise.reject(new Error('followup 内容为空'));
        }
        const task = queue.then(() => runTurn({ ...parsed, source: payload && payload.source }));
        queue = task.catch(() => {});
        return task;
      },
      steer(payload) {
        const parsed = extractPayloadParts(payload);
        if (activeAbort && !activeAbort.signal.aborted && parsed.text && !parsed.images.length) {
          steerQueue.push(parsed.text);
          // 插话自带的记忆召回进本回合之后各步的包尾（只留最近几条，不越攒越多）
          if (parsed.ephemeral.length) turnEphemeral = [...turnEphemeral, ...parsed.ephemeral].slice(-4);
          return Promise.resolve({ ok: true, steered: true, sessionId });
        }
        return this.followup(payload);
      },
      abort(reason = 'aurabot_abort') {
        if (activeAbort && !activeAbort.signal.aborted) {
          try { activeAbort.abort(String(reason)); } catch {}
          return { ok: true, aborted: true, sessionId };
        }
        return { ok: false, aborted: false, sessionId };
      },
    };

    handles.set(sessionId, agent);
    return agent;
  }

  const agents = {
    get(sid) {
      const k = String(sid || '').replace(/^session-/, '').trim();
      return handles.get(k);
    },
    has(sid) {
      const k = String(sid || '').replace(/^session-/, '').trim();
      return handles.has(k);
    },
    selectForNextRequest(agent, sel) {
      if (agent && typeof agent.setModelSelection === 'function') {
        agent.setModelSelection(sel);
        return true;
      }
      return false;
    },
  };

  return {
    agents,
    async create({ workspaceId, agentPreset } = {}) {
      const id = 'ab-' + randomUUID().slice(0, 12);
      const effectivePreset = String(agentPreset || 'social').trim() || 'social';
      sessionPresets.set(id, effectivePreset);
      const ws = workspaceRegistry ? await workspaceRegistry.get(workspaceId) : null;
      store.create((ws && ws.path) || process.cwd(), effectivePreset, { id });
      if (workspaceRegistry && typeof workspaceRegistry.bindSession === 'function') {
        workspaceRegistry.bindSession(workspaceId, id, { agentPreset: effectivePreset });
      }
      return { sessionId: id };
    },
    async rename({ sessionId, title } = {}) {
      const sid = String(sessionId || '').trim();
      if (!sid) throw new Error('rename 需要 sessionId');
      if (workspaceRegistry && typeof workspaceRegistry.updateSessionMeta === 'function') {
        workspaceRegistry.updateSessionMeta(sid, { title: String(title || '') });
      }
      try {
        store.append(sid, FRAME.EVENT, { kind: 'session/title', title: String(title || '') });
      } catch {}
      return { ok: true, sessionId: sid, title };
    },
    async resolveAgent(sessionId) {
      const sid = String(sessionId || '').replace(/^session-/, '').trim();
      if (!sid) return { error: { code: 'bad-request', message: '缺 sessionId' } };
      if (workspaceRegistry && (workspaceRegistry.archivedSessionIds || []).includes(sid)) {
        return { error: { code: 'archived', message: '会话已归档' } };
      }
      const loaded = store.load(sid);
      if (!loaded) return { error: { code: 'not-found', message: '找不到原生会话 ' + sid } };
      return { agent: buildHandle(sid) };
    },
    revoke(sessionId) {
      const sid = normSid(sessionId);
      handles.delete(sid);
    },
    retainOnly(liveSessionIds) {
      if (!Array.isArray(liveSessionIds)) return 0;
      const keep = new Set(liveSessionIds.map((x) => normSid(x)).filter(Boolean));
      let removed = 0;
      for (const sid of [...handles.keys()]) {
        if (!keep.has(normSid(sid))) {
          handles.delete(sid);
          removed += 1;
        }
      }
      return removed;
    },
    status() {
      return { mode: 'native', attached: handles.size, sessions: [...handles.keys()] };
    },
    dispose() {
      handles.clear();
    },
  };
}
