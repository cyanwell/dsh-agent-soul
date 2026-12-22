// adapters.mjs —— 跨宿主执行适配器（DSH / Antigravity / AgentSoul Native / External）。
// 每个适配器显式声明真实能力矩阵；不支持的动作一律返回结构化 CAPABILITY_UNSUPPORTED，绝不伪造。

function findHost(controlHub, hostName, requiredCap = null) {
  if (!controlHub || !controlHub.hosts) return null;
  for (const h of controlHub.hosts.values()) {
    if (!h || !h.conn || !h.conn.open) continue;
    if (hostName && h.host !== hostName) continue;
    if (requiredCap && (!h.caps || !h.caps.has(requiredCap))) continue;
    return h;
  }
  return null;
}

/**
 * 将 DSH / Antigravity / AgentSoul 三种宿主的原始帧统一归一化为行为监督事件流：
 *   { seq, time, kind: 'step' | 'reasoning' | 'text' | 'tool_call' | 'tool_result' | 'error' | 'turn_end', ... }
 */
export function normalizeTraceFrames(rawFrames, source = 'dsh') {
  const list = Array.isArray(rawFrames) ? rawFrames : [];
  const events = [];

  for (let i = 0; i < list.length; i++) {
    const f = list[i];
    if (!f || typeof f !== 'object') continue;
    const seq = Number.isFinite(Number(f.seq)) ? Number(f.seq) : i;
    const time = Number.isFinite(Number(f.time)) ? Number(f.time)
      : (Number.isFinite(Number(f.t)) ? Number(f.t)
        : (f.at ? (Date.parse(f.at) || 0) : 0));
    const type = String(f.type || '').trim();

    if (source === 'dsh') {
      if (type === 'step/start') {
        events.push({ seq, time, kind: 'step', turn: f.data?.turn ?? null, step: f.data?.step ?? null });
        continue;
      }
      if (type === 'turn/end') {
        events.push({ seq, time, kind: 'turn_end', turn: f.data?.turn ?? null, reason: f.data?.reason?.kind || null });
        continue;
      }
      if (type === 'assistant/message') {
        const blocks = f.data?.message?.content || [];
        let hasText = false;
        let hasTool = false;
        let reasoningText = '';
        let assistantText = '';
        for (const b of blocks) {
          if (!b || typeof b !== 'object') continue;
          if (b.type === 'reasoning' && b.text) {
            reasoningText += (reasoningText ? '\n' : '') + String(b.text);
          } else if (b.type === 'text' && b.text) {
            hasText = true;
            assistantText += (assistantText ? '\n' : '') + String(b.text);
          } else if (b.type === 'tool-call') {
            hasTool = true;
            const argsStr = typeof b.arguments === 'string' ? b.arguments : JSON.stringify(b.arguments || {});
            events.push({
              seq,
              time,
              kind: 'tool_call',
              name: String(b.name || 'unknown'),
              argsText: argsStr.slice(0, 4000),
            });
          }
        }
        if (reasoningText) {
          events.push({
            seq,
            time,
            kind: 'reasoning',
            text: reasoningText.slice(0, 12000),
            hasOutput: hasText || hasTool,
          });
        }
        if (assistantText) {
          events.push({ seq, time, kind: 'text', text: assistantText.slice(0, 6000) });
        }
        continue;
      }
      if (type === 'tool/result') {
        const blocks = f.data?.message?.content || f.data?.content || [];
        const txt = Array.isArray(blocks)
          ? blocks.map((b) => (b && typeof b.text === 'string' ? b.text : JSON.stringify(b || ''))).join('\n')
          : String(f.data?.output || f.data?.content || '');
        events.push({
          seq,
          time,
          kind: 'tool_result',
          text: txt.slice(0, 6000),
          isError: Boolean(f.data?.isError || f.data?.message?.isError),
        });
        continue;
      }
      if (type === 'error' || type === 'agent/error') {
        events.push({ seq, time, kind: 'error', text: String(f.data?.message || f.data?.error || f.message || '').slice(0, 600) });
      }
      continue;
    }

    // Antigravity & AgentSoul 标准 FRAME 格式
    if (type === 'thinking' || type === 'reasoning') {
      events.push({ seq, time, kind: 'reasoning', text: String(f.content || f.text || '').slice(0, 12000), hasOutput: true });
    } else if (type === 'assistant') {
      const txt = String(f.content || f.text || '');
      if (f.thinking || f.reasoning) {
        events.push({ seq, time, kind: 'reasoning', text: String(f.thinking || f.reasoning).slice(0, 12000), hasOutput: Boolean(txt) });
      }
      if (txt) events.push({ seq, time, kind: 'text', text: txt.slice(0, 6000) });
      events.push({ seq, time, kind: 'step' });
    } else if (type === 'tool_call') {
      const argsStr = typeof f.args === 'string' ? f.args : JSON.stringify(f.args || f.arguments || {});
      events.push({ seq, time, kind: 'tool_call', name: String(f.name || 'unknown'), argsText: argsStr.slice(0, 4000) });
    } else if (type === 'tool_result') {
      const txt = String(f.content || f.output || '');
      events.push({ seq, time, kind: 'tool_result', text: txt.slice(0, 6000), isError: f.ok === false || /^\[失败\]/.test(txt) });
    } else if (type === 'error') {
      events.push({ seq, time, kind: 'error', text: String(f.message || f.content || '').slice(0, 600) });
    }
  }

  return events;
}

export function createDshAdapter({ controlHub, log = () => {} }) {
  /** @type {Map<string, Array<Function>>} sessionId -> invoker unregisters */
  const invokerDisposers = new Map();

  function cleanupInvokers(sessionId) {
    const list = invokerDisposers.get(sessionId);
    if (!list) return;
    for (const off of list) { try { off(); } catch {} }
    invokerDisposers.delete(sessionId);
  }

  return {
    name: 'dsh',
    capabilities: Object.freeze({
      create: true,
      followup: true,
      steer: true,
      cancel: true,
      dispose: true,
      scopedTools: true,
      freeParking: true,
    }),

    isOnline() {
      return Boolean(findHost(controlHub, 'dsh', 'agent'));
    },

    async spawn(spec) {
      const h = findHost(controlHub, 'dsh', 'agent');
      if (!h) {
        return { ok: false, code: 'HOST_OFFLINE', message: 'DSH 宿主未连接或缺少 agent 能力' };
      }
      const sid = String(spec.sessionId || ('swarm-' + Date.now() + '-' + Math.random().toString(36).slice(2, 8))).trim();
      const agentOptions = {};
      if (spec.provider) agentOptions.provider = String(spec.provider);
      if (spec.model) agentOptions.model = String(spec.model);
      if (spec.reasoningEffort) agentOptions.reasoningEffort = String(spec.reasoningEffort);
      if (Number.isFinite(Number(spec.maxTokens)) && Number(spec.maxTokens) > 0) agentOptions.maxTokens = Number(spec.maxTokens);

      const toolSpecs = [];
      const disposers = [];
      if (Array.isArray(spec.tools) && typeof controlHub.registerInvoker === 'function') {
        for (const t of spec.tools) {
          if (!t || !t.name || typeof t.handler !== 'function') continue;
          const invKey = String(t.invokerKey || (t.name + '::' + sid));
          const off = controlHub.registerInvoker(invKey, (args) => t.handler(args, { sessionId: sid }));
          disposers.push(off);
          toolSpecs.push({
            name: String(t.name),
            description: String(t.description || ''),
            parameters: t.parameters || { type: 'object', properties: {} },
            invokerKey: invKey,
            timeoutMs: Number(t.timeoutMs) > 0 ? Number(t.timeoutMs) : 30000,
          });
        }
      }
      if (disposers.length) invokerDisposers.set(sid, disposers);

      try {
        const created = await controlHub.exec(h.id, 'agent', 'create', {
          sessionId: sid,
          ...(spec.cwd ? { cwd: spec.cwd } : {}),
          ...(spec.title ? { title: spec.title } : {}),
          ...(spec.preset ? { preset: spec.preset } : {}),
          ...(Object.keys(agentOptions).length ? { agentOptions } : {}),
          ...(toolSpecs.length ? { tools: toolSpecs } : {}),
        }, 15000);

        const actualSid = (created && created.sessionId) || sid;
        let delivered = false;
        if (spec.prompt) {
          const fu = await controlHub.exec(h.id, 'agent', 'followup', {
            sessionId: actualSid,
            text: String(spec.prompt),
          }, 15000);
          delivered = Boolean(fu && (fu.delivered !== false));
        }
        return {
          ok: true,
          host: 'dsh',
          sessionId: actualSid,
          delivered,
          details: created || null,
        };
      } catch (e) {
        cleanupInvokers(sid);
        log('dsh spawn failed (' + sid + '): ' + String((e && e.message) || e), 'error');
        return {
          ok: false,
          code: (e && e.code) || 'SPAWN_FAILED',
          message: String((e && e.message) || e),
        };
      }
    },

    async followup({ sessionId, text }) {
      const h = findHost(controlHub, 'dsh', 'agent');
      if (!h) return { ok: false, code: 'HOST_OFFLINE', message: 'DSH 宿主未连接' };
      try {
        const r = await controlHub.exec(h.id, 'agent', 'followup', {
          sessionId: String(sessionId),
          text: String(text),
        }, 15000);
        return { ok: true, delivered: Boolean(r && r.delivered !== false), data: r };
      } catch (e) {
        return { ok: false, code: (e && e.code) || 'FOLLOWUP_FAILED', message: String((e && e.message) || e) };
      }
    },

    async steer({ sessionId, text }) {
      const h = findHost(controlHub, 'dsh', 'agent');
      if (!h) return { ok: false, code: 'HOST_OFFLINE', message: 'DSH 宿主未连接' };
      try {
        const r = await controlHub.exec(h.id, 'agent', 'steer', {
          sessionId: String(sessionId),
          text: String(text),
        }, 15000);
        return { ok: true, delivered: Boolean(r && r.delivered !== false), data: r };
      } catch (e) {
        return { ok: false, code: (e && e.code) || 'STEER_FAILED', message: String((e && e.message) || e) };
      }
    },

    async cancel({ sessionId, reason = 'swarm cancel' }) {
      const h = findHost(controlHub, 'dsh', 'huanqi');
      if (!h) return { ok: false, code: 'HOST_OFFLINE', message: 'DSH 宿主未连接或无 huanqi 能力' };
      try {
        const r = await controlHub.exec(h.id, 'huanqi', 'break-turn', {
          sessionId: String(sessionId),
          reason: String(reason),
          keepInbox: false,
        }, 15000);
        return { ok: true, cancelled: Boolean(r && r.cancelled), data: r };
      } catch (e) {
        return { ok: false, code: (e && e.code) || 'CANCEL_FAILED', message: String((e && e.message) || e) };
      }
    },

    async dispose({ sessionId, cancelReason = '', archive = false }) {
      const sid = String(sessionId || '');
      cleanupInvokers(sid);
      const h = findHost(controlHub, 'dsh', 'agent');
      if (!h) return { ok: false, code: 'HOST_OFFLINE', message: 'DSH 宿主未连接' };
      try {
        const r = await controlHub.exec(h.id, 'agent', 'dispose', {
          sessionId: sid,
          cancelReason: cancelReason || undefined,
          archive: Boolean(archive),
        }, 15000);
        return { ok: true, data: r };
      } catch (e) {
        return { ok: false, code: (e && e.code) || 'DISPOSE_FAILED', message: String((e && e.message) || e) };
      }
    },

    async probeStatus({ sessionId }) {
      const h = findHost(controlHub, 'dsh', 'agent');
      if (!h) return { ok: false, code: 'HOST_OFFLINE' };
      try {
        const r = await controlHub.exec(h.id, 'agent', 'status', { sessionId: String(sessionId) }, 5000);
        return {
          ok: true,
          live: Boolean(r && r.live),
          status: (r && r.status) || 'unknown',
          lastError: (r && r.lastError) || null,
        };
      } catch (e) {
        return { ok: false, code: (e && e.code) || 'PROBE_FAILED', message: String((e && e.message) || e) };
      }
    },

    async readRecentTrace({ sessionId, tailFrames = 80 }) {
      const h = findHost(controlHub, 'dsh', 'sessions');
      if (!h) return { ok: false, code: 'HOST_OFFLINE', events: [] };
      try {
        const r = await controlHub.exec(h.id, 'sessions', 'read', {
          sessionId: String(sessionId),
          tailFrames: Math.max(10, Math.min(Number(tailFrames) || 80, 400)),
        }, 6000);
        const raw = Array.isArray(r && r.frames) ? r.frames : [];
        return {
          ok: true,
          source: 'dsh',
          totalFrames: Number(r && r.total) || raw.length,
          events: normalizeTraceFrames(raw, 'dsh'),
        };
      } catch (e) {
        return { ok: false, code: (e && e.code) || 'TRACE_READ_FAILED', message: String((e && e.message) || e), events: [] };
      }
    },

    disposeAll() {
      for (const sid of [...invokerDisposers.keys()]) cleanupInvokers(sid);
    },
  };
}

export function createAntigravityAdapter({ controlHub, log = () => {} }) {
  return {
    name: 'antigravity',
    capabilities: Object.freeze({
      create: true,
      followup: false,
      steer: false,
      cancel: false,
      dispose: true,
      scopedTools: false,
      freeParking: false,
    }),

    isOnline() {
      return Boolean(findHost(controlHub, 'antigravity', 'agy-session'));
    },

    async spawn(spec) {
      const h = findHost(controlHub, 'antigravity', 'agy-session');
      if (!h) {
        return { ok: false, code: 'HOST_OFFLINE', message: 'Antigravity 桥接未连接' };
      }
      try {
        const rawPrompt = spec.prompt ? String(spec.prompt) : '';
        const cwdPrefix = (spec.cwd && rawPrompt && !rawPrompt.includes(String(spec.cwd)))
          ? `[目标工作区绝对路径: ${String(spec.cwd)}]\n`
          : '';
        const finalPrompt = cwdPrefix + rawPrompt;
        const body = {
          ...(spec.title ? { title: String(spec.title).slice(0, 80) } : {}),
          model: String(spec.model || 'pro'),
          tags: Array.isArray(spec.tags) && spec.tags.length ? spec.tags : ['soul-swarm'],
          ...(spec.projectId ? { projectId: String(spec.projectId) } : {}),
          ...(finalPrompt ? { prompt: [{ text: finalPrompt }] } : {}),
        };
        const r = await controlHub.exec(h.id, 'agy-session', 'create', body, 15000);
        const conv = (r && r.conversation) || r || {};
        const rawId = conv.id || conv.conversationId;
        if (!rawId) {
          return { ok: false, code: 'SPAWN_BAD_RESPONSE', message: 'Antigravity CreateConversation 未返回 conversation.id' };
        }
        return {
          ok: true,
          host: 'antigravity',
          sessionId: 'agy-' + String(rawId).replace(/^agy-/, ''),
          cwd: spec.cwd || null,
          delivered: Boolean(finalPrompt),
          details: conv,
        };
      } catch (e) {
        log('antigravity spawn failed: ' + String((e && e.message) || e), 'error');
        return { ok: false, code: (e && e.code) || 'SPAWN_FAILED', message: String((e && e.message) || e) };
      }
    },

    async followup() {
      return {
        ok: false,
        unsupported: true,
        code: 'CAPABILITY_UNSUPPORTED',
        message: 'Antigravity ConversationService 不支持向已有会话发送 followup；单轮评审请使用 one-shot 拉起，多轮监工请选用 dsh 宿主',
      };
    },

    async steer() {
      return {
        ok: false,
        unsupported: true,
        code: 'CAPABILITY_UNSUPPORTED',
        message: 'Antigravity 宿主不支持外部 steer 插话',
      };
    },

    async cancel() {
      return {
        ok: false,
        unsupported: true,
        code: 'CAPABILITY_UNSUPPORTED',
        message: 'Antigravity 宿主不支持外部 cancel',
      };
    },

    async dispose({ sessionId, archive = true }) {
      const h = findHost(controlHub, 'antigravity', 'agy-session');
      if (!h) return { ok: false, code: 'HOST_OFFLINE', message: 'Antigravity 桥接未连接' };
      const rawId = String(sessionId || '').replace(/^agy-/, '').trim();
      if (!rawId) return { ok: false, code: 'BAD_SESSION_ID', message: '缺少 conversationId' };
      try {
        const r = await controlHub.exec(h.id, 'agy-session', 'update', {
          conversationId: rawId,
          annotations: { archived: archive !== false },
        }, 10000);
        return { ok: true, archived: true, data: r };
      } catch (e) {
        return { ok: false, code: (e && e.code) || 'DISPOSE_FAILED', message: String((e && e.message) || e) };
      }
    },

    async probeStatus({ sessionId }) {
      const h = findHost(controlHub, 'antigravity', 'agy-session');
      if (!h) return { ok: false, code: 'HOST_OFFLINE' };
      const rawId = String(sessionId || '').replace(/^agy-/, '').trim();
      if (!rawId) return { ok: false, code: 'BAD_SESSION_ID' };
      try {
        const r = await controlHub.exec(h.id, 'agy-session', 'get', { conversationId: rawId }, 5000);
        const runState = r && r.state && r.state.runState ? String(r.state.runState) : 'unknown';
        return {
          ok: true,
          live: runState === 'RUN_STATE_RUNNING',
          status: runState,
          lastError: null,
        };
      } catch (e) {
        return { ok: false, code: (e && e.code) || 'PROBE_FAILED', message: String((e && e.message) || e) };
      }
    },

    async readRecentTrace({ sessionId, tailFrames = 80 }) {
      const h = findHost(controlHub, 'antigravity', 'agy-sessions');
      if (!h) return { ok: false, code: 'HOST_OFFLINE', events: [] };
      const rawId = String(sessionId || '').replace(/^agy-/, '').trim();
      if (!rawId) return { ok: false, code: 'BAD_SESSION_ID', events: [] };
      try {
        const r = await controlHub.exec(h.id, 'agy-sessions', 'read', {
          sessionId: rawId,
          limit: Math.max(10, Math.min(Number(tailFrames) || 80, 400)),
        }, 6000);
        const raw = Array.isArray(r && r.frames) ? r.frames : [];
        return {
          ok: true,
          source: 'antigravity',
          totalFrames: Number(r && r.total) || raw.length,
          events: normalizeTraceFrames(raw, 'antigravity'),
        };
      } catch (e) {
        return { ok: false, code: (e && e.code) || 'TRACE_READ_FAILED', message: String((e && e.message) || e), events: [] };
      }
    },

    disposeAll() {},
  };
}

export function createSoulNativeAdapter({ harnessRuntime = null, store = null, log = () => {}, onTurnComplete = null }) {
  function invokeNativeTurn(sid, promptText, llmCall) {
    const startedAt = Date.now();
    Promise.resolve(harnessRuntime.runTurn(String(sid), String(promptText), {
      ...(Object.keys(llmCall).length ? { llmCall } : {}),
    }))
      .then((res) => {
        if (typeof onTurnComplete === 'function') {
          Promise.resolve(onTurnComplete({
            sessionId: String(sid),
            ok: Boolean(res && res.ok !== false && !res.error && !res.aborted),
            aborted: Boolean(res && res.aborted),
            text: String((res && res.text) || ''),
            error: res && res.error ? String(res.error) : null,
            steps: Number(res && res.steps) || 0,
            durationMs: Number(res && res.durationMs) || (Date.now() - startedAt),
          })).catch(() => {});
        }
      })
      .catch((e) => {
        const msg = String((e && e.message) || e);
        log('soul native turn error (' + sid + '): ' + msg, 'error');
        if (typeof onTurnComplete === 'function') {
          Promise.resolve(onTurnComplete({
            sessionId: String(sid),
            ok: false,
            aborted: false,
            text: '',
            error: msg,
            steps: 0,
            durationMs: Date.now() - startedAt,
          })).catch(() => {});
        }
      });
  }

  return {
    name: 'soul',
    capabilities: Object.freeze({
      create: Boolean(harnessRuntime && store),
      followup: Boolean(harnessRuntime),
      steer: Boolean(harnessRuntime && typeof harnessRuntime.steer === 'function'),
      cancel: Boolean(harnessRuntime && typeof harnessRuntime.abort === 'function'),
      dispose: true,
      scopedTools: false,
      freeParking: true,
    }),

    isOnline() {
      return Boolean(harnessRuntime && store);
    },

    async spawn(spec) {
      if (!harnessRuntime || !store) {
        return { ok: false, code: 'HOST_UNAVAILABLE', message: 'AgentSoul 原生 harnessRuntime 不可用' };
      }
      try {
        const sid = String(spec.sessionId || ('soul-swarm-' + Date.now() + '-' + Math.random().toString(36).slice(2, 6))).trim();
        if (typeof store.create === 'function') {
          const cwd = spec.cwd ? String(spec.cwd) : null;
          const preset = spec.preset ? String(spec.preset) : null;
          // SessionStore.create(cwd, preset, opts) —— 会话 ID 必须通过 opts.id 传入，
          // 否则 sid 会被误当成 cwd 而随机生成新 ID，导致后续 runTurn(sid) 报「会话不存在」。
          store.create(cwd, preset, { id: sid, title: spec.title || sid, source: 'swarm' });
        }
        if (typeof store.load === 'function') {
          const created = store.load(sid);
          if (!created) {
            return { ok: false, code: 'SESSION_CREATE_FAILED', message: '原生会话创建后校验失败: ' + sid };
          }
        }
        const llmCall = {};
        if (spec.provider) llmCall.provider = String(spec.provider);
        if (spec.model) llmCall.model = String(spec.model);
        if (spec.prompt && typeof harnessRuntime.runTurn === 'function') {
          // 异步启动，不阻塞 MCP 20s 通道；回合结束回调自动发帖汇报并切回 waiting
          invokeNativeTurn(sid, String(spec.prompt), llmCall);
        }
        return { ok: true, host: 'soul', sessionId: sid, delivered: Boolean(spec.prompt) };
      } catch (e) {
        return { ok: false, code: 'SPAWN_FAILED', message: String((e && e.message) || e) };
      }
    },

    async followup({ sessionId, text, provider, model }) {
      if (!harnessRuntime || typeof harnessRuntime.runTurn !== 'function') {
        return { ok: false, code: 'HOST_UNAVAILABLE', message: 'AgentSoul harnessRuntime 不可用' };
      }
      const llmCall = {};
      if (provider) llmCall.provider = String(provider);
      if (model) llmCall.model = String(model);
      invokeNativeTurn(String(sessionId), String(text), llmCall);
      return { ok: true, delivered: true };
    },

    async steer({ sessionId, text }) {
      if (!harnessRuntime || typeof harnessRuntime.steer !== 'function') {
        return { ok: false, code: 'HOST_UNAVAILABLE', message: 'AgentSoul harnessRuntime 不支持 steer' };
      }
      const r = harnessRuntime.steer(String(sessionId), String(text));
      return { ok: Boolean(r && r.ok !== false), data: r };
    },

    async cancel({ sessionId, reason = 'swarm cancel' }) {
      if (!harnessRuntime || typeof harnessRuntime.abort !== 'function') {
        return { ok: false, code: 'HOST_UNAVAILABLE', message: 'AgentSoul harnessRuntime 不支持 abort' };
      }
      const r = harnessRuntime.abort(String(sessionId), String(reason));
      return { ok: Boolean(r && r.ok !== false), cancelled: Boolean(r && r.aborted), data: r };
    },

    async dispose({ sessionId, cancelReason = '' }) {
      if (cancelReason && harnessRuntime && typeof harnessRuntime.abort === 'function') {
        try { harnessRuntime.abort(String(sessionId), String(cancelReason)); } catch {}
      }
      return { ok: true };
    },

    async probeStatus({ sessionId }) {
      if (!harnessRuntime || typeof harnessRuntime.view !== 'function') {
        return { ok: true, live: false, status: 'idle', lastError: null };
      }
      const v = harnessRuntime.view();
      const active = Array.isArray(v && v.activeTurns) ? v.activeTurns.find((t) => t.sessionId === sessionId) : null;
      return { ok: true, live: Boolean(active), status: active ? 'running' : 'idle', lastError: null };
    },

    async readRecentTrace({ sessionId, tailFrames = 80 }) {
      if (!store || typeof store.load !== 'function') return { ok: false, code: 'HOST_UNAVAILABLE', events: [] };
      try {
        const loaded = store.load(String(sessionId));
        const frames = Array.isArray(loaded && loaded.frames) ? loaded.frames.slice(-Math.max(10, Math.min(Number(tailFrames) || 80, 400))) : [];
        return {
          ok: true,
          source: 'soul',
          totalFrames: Array.isArray(loaded && loaded.frames) ? loaded.frames.length : 0,
          events: normalizeTraceFrames(frames, 'soul'),
        };
      } catch (e) {
        return { ok: false, code: 'TRACE_READ_FAILED', message: String((e && e.message) || e), events: [] };
      }
    },

    disposeAll() {},
  };
}

export function createCodexAdapter({ teamHub = null, codexEngine = null, log = () => {} } = {}) {
  function resolveEngine() {
    if (codexEngine) return codexEngine;
    const hub = teamHub || globalThis.__teamHub || null;
    if (!hub) return null;
    if (hub.codexEngine) return hub.codexEngine;
    if (typeof hub.getCodexEngine === 'function') return hub.getCodexEngine();
    return null;
  }

  return {
    name: 'codex',
    capabilities: Object.freeze({
      create: true,
      followup: true,
      steer: true,
      cancel: true,
      dispose: true,
      scopedTools: false,
      freeParking: true,
    }),

    isOnline() {
      const engine = resolveEngine();
      return Boolean(engine && (typeof engine.isAvailable === 'function' ? engine.isAvailable() : true));
    },

    async spawn(spec = {}) {
      const engine = resolveEngine();
      if (!engine) {
        return { ok: false, code: 'CODEX_UNAVAILABLE', message: 'Codex 专家台引擎尚未挂载（teamHub.codexEngine 不可用）' };
      }
      if (typeof engine.isAvailable === 'function' && !engine.isAvailable()) {
        return { ok: false, code: 'CODEX_BINARY_MISSING', message: '本机未检测到 Codex CLI，无法派发 codex 席位' };
      }
      try {
        const agent = engine.spawnAgent({
          name: spec.title || spec.name || undefined,
          prompt: spec.prompt || '',
          cwd: spec.cwd || process.cwd(),
          rolePreset: spec.rolePreset || spec.preset || undefined,
          provider: spec.provider || 'auto',
          model: spec.model || undefined,
          reasoningEffort: spec.reasoningEffort || undefined,
          permissionPreset: spec.permissionPreset || undefined,
        });
        return {
          ok: true,
          host: 'codex',
          sessionId: agent.id,
          delivered: Boolean(spec.prompt),
          details: agent,
        };
      } catch (e) {
        log('codex spawn failed: ' + String((e && e.message) || e), 'error');
        return {
          ok: false,
          code: (e && e.code) || 'SPAWN_FAILED',
          message: String((e && e.message) || e),
        };
      }
    },

    async followup({ sessionId, text }) {
      const engine = resolveEngine();
      if (!engine) {
        return { ok: false, code: 'CODEX_UNAVAILABLE', message: 'Codex 专家台引擎不可用' };
      }
      try {
        const agent = engine.steerAgent(String(sessionId), String(text || ''));
        return { ok: true, delivered: true, data: agent };
      } catch (e) {
        return { ok: false, code: (e && e.code) || 'FOLLOWUP_FAILED', message: String((e && e.message) || e) };
      }
    },

    async steer({ sessionId, text }) {
      const engine = resolveEngine();
      if (!engine) {
        return { ok: false, code: 'CODEX_UNAVAILABLE', message: 'Codex 专家台引擎不可用' };
      }
      try {
        const agent = engine.steerAgent(String(sessionId), String(text || ''));
        return { ok: true, delivered: true, data: agent };
      } catch (e) {
        return { ok: false, code: (e && e.code) || 'STEER_FAILED', message: String((e && e.message) || e) };
      }
    },

    async switchModel({ sessionId, provider, pool, extraInstruction = '' }) {
      const engine = resolveEngine();
      if (!engine || typeof engine.switchAgentProvider !== 'function') {
        return { ok: false, code: 'CODEX_UNAVAILABLE', message: 'Codex 专家台引擎不支持热切换池' };
      }
      try {
        const targetProvider = String(pool || provider || '').trim();
        const agent = engine.switchAgentProvider(String(sessionId), targetProvider, {
          extraInstruction: String(extraInstruction || ''),
        });
        return { ok: true, delivered: true, data: agent };
      } catch (e) {
        return { ok: false, code: (e && e.code) || 'SWITCH_MODEL_FAILED', message: String((e && e.message) || e) };
      }
    },

    async cancel({ sessionId }) {
      const engine = resolveEngine();
      if (!engine) {
        return { ok: false, code: 'CODEX_UNAVAILABLE', message: 'Codex 专家台引擎不可用' };
      }
      try {
        const agent = engine.stopAgent(String(sessionId), { remove: false });
        return { ok: true, cancelled: true, data: agent };
      } catch (e) {
        return { ok: false, code: (e && e.code) || 'CANCEL_FAILED', message: String((e && e.message) || e) };
      }
    },

    async dispose({ sessionId }) {
      const engine = resolveEngine();
      if (!engine) return { ok: true };
      try {
        if (engine.getAgent(String(sessionId))) {
          engine.stopAgent(String(sessionId), { remove: false });
        }
        return { ok: true };
      } catch (e) {
        return { ok: false, code: (e && e.code) || 'DISPOSE_FAILED', message: String((e && e.message) || e) };
      }
    },

    async probeStatus({ sessionId }) {
      const engine = resolveEngine();
      if (!engine) return { ok: false, code: 'CODEX_UNAVAILABLE' };
      const agent = engine.getAgent(String(sessionId));
      if (!agent) return { ok: false, code: 'AGENT_NOT_FOUND', live: false, status: 'unknown', lastError: null };
      return {
        ok: true,
        live: agent.status === 'running',
        status: agent.status,
        lastError: agent.status === 'error' ? (agent.phase || 'error') : null,
      };
    },

    async readRecentTrace({ sessionId, tailFrames = 40 }) {
      const engine = resolveEngine();
      if (!engine) return { ok: false, code: 'CODEX_UNAVAILABLE', events: [] };
      const agent = engine.getAgent(String(sessionId));
      if (!agent) return { ok: false, code: 'AGENT_NOT_FOUND', events: [] };
      const timeline = Array.isArray(agent.timeline) ? agent.timeline.slice(-Math.max(5, Number(tailFrames) || 40)) : [];
      const events = timeline.map((ev, idx) => ({
        seq: idx + 1,
        time: Date.parse(ev.at || '') || 0,
        kind: ev.kind === 'tool' ? 'tool_call' : ev.kind === 'error' ? 'error' : ev.kind === 'done' ? 'turn_end' : 'text',
        name: ev.title || ev.kind,
        text: `${ev.title || ''}${ev.detail ? ': ' + ev.detail : ''}`,
      }));
      return {
        ok: true,
        source: 'codex',
        totalFrames: timeline.length,
        events,
      };
    },

    disposeAll() {},
  };
}

export function createExternalAdapter() {
  return {
    name: 'external',
    capabilities: Object.freeze({
      create: false,
      followup: false,
      steer: false,
      cancel: false,
      dispose: true,
      scopedTools: false,
      freeParking: true,
    }),
    isOnline() { return true; },
    async spawn(spec) {
      return {
        ok: true,
        host: 'external',
        sessionId: spec.sessionId || ('ext-' + Date.now().toString(36)),
        delivered: false,
      };
    },
    async followup() {
      return { ok: true, delivered: false, queuedForPoll: true };
    },
    async steer() {
      return { ok: false, unsupported: true, code: 'CAPABILITY_UNSUPPORTED', message: 'external 成员由调用方自行驱动，不支持外部 steer' };
    },
    async cancel() {
      return { ok: false, unsupported: true, code: 'CAPABILITY_UNSUPPORTED', message: 'external 成员不支持外部 cancel' };
    },
    async dispose() { return { ok: true }; },
    async probeStatus() { return { ok: true, live: true, status: 'waiting', lastError: null }; },
    async readRecentTrace() { return { ok: true, source: 'external', totalFrames: 0, events: [] }; },
    disposeAll() {},
  };
}
