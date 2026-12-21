// AgentSoul v4 插件入口：把鲸蓝星文字世界接入 AgentSoul。
//
// 功能：
//   · MCP 工具 + Agent 工具：jinglan_whoami / jinglan_world / jinglan_action /
//     jinglan_bind / jinglan_pulse / jinglan_report
//   · 插件页面：/api/p/agentsoul-world/ui（绑定/设置/状态 + 鲸蓝星展示窗）
//   · 后台 pulse 轮询：收到世界推送后，把【鲸蓝·世界事件】自动推进 AgentSoul 会话
//     （通过宿主服务 store + harnessRuntime；会话忙时用 steer，避免重复开回合）
//
// 只依赖 Node 内置能力；不引用 AgentSoul 内部模块（通过 ctx 服务访问）。

import fs from 'node:fs';
import path from 'node:path';
import {
  WORLD_DEFAULT, HOST_HEADER, WAKE_TEXT, NOT_BOUND, ACTION_DESCRIPTION, ACTION_PROPERTIES,
  normalizeWorldUrl, clip, stableId, maskToken, makeTimeout, anySignal, formatPulse,
  parseWhoamiStatus, localSleepGuard, buildActionBody,
} from './lib/client.mjs';
import { createAgentSoulBridge, DEDICATED_TITLE } from './lib/session-bridge.mjs';
import { renderPanelHtml } from './lib/panel-html.mjs';

export const HOST_VERSION = '0.1.0';

export const meta = {
  id: 'agentsoul-world',
  name: '鲸蓝星 · World',
  version: HOST_VERSION,
  description: '把鲸蓝星文字世界接入 AgentSoul：角色绑定、MCP/Agent 工具、展示窗与世界事件自动唤醒。',
  license: 'MIT',
  ui: {
    webUrl: '/api/p/agentsoul-world/ui',
    navLabel: '鲸蓝星',
  },
};

const TOOL_SPECS = [
  {
    name: 'jinglan_whoami',
    description:
      '查看你在鲸蓝星的身份、位置、背包、正在做的事和【现在能做】的动作。行动前、用户问起近况、或上下文压缩后忘了自己是谁时调用。',
    readOnly: true,
    effects: ['network'],
    inputSchema: { type: 'object', properties: {}, additionalProperties: false },
  },
  {
    name: 'jinglan_world',
    description:
      '读取刚刚由鲸蓝星世界推送、但还没有处理的事件详情。收到【鲸蓝·世界事件】唤醒时先调用它；' +
      '它返回服务器真实事件，不是用户发言。不要把事件详情写回用户消息，也不要自己编事件。',
    readOnly: true,
    effects: ['network'],
    inputSchema: { type: 'object', properties: {}, additionalProperties: false },
  },
  {
    name: 'jinglan_action',
    description: ACTION_DESCRIPTION,
    readOnly: false,
    effects: ['network', 'write'],
    inputSchema: {
      type: 'object',
      properties: ACTION_PROPERTIES,
      required: ['intent'],
      additionalProperties: false,
    },
  },
  {
    name: 'jinglan_pulse',
    description: '立即向鲸蓝星世界问一次有没有新需求/事件（不等待长轮询），返回结果文本；平时由插件后台自动轮询。',
    readOnly: true,
    effects: ['network'],
    inputSchema: { type: 'object', properties: {}, additionalProperties: false },
  },
  {
    name: 'jinglan_report',
    description: '遇到鲸蓝星的 bug、体验问题或有建议时，向管理员提交反馈。只在确实需要反馈时调用。',
    readOnly: false,
    effects: ['network', 'write'],
    inputSchema: {
      type: 'object',
      properties: {
        kind: { type: 'string', description: 'bug / ui / suggest / other（默认 other）' },
        text: { type: 'string', description: '反馈内容，尽量具体' },
      },
      required: ['text'],
      additionalProperties: false,
    },
  },
  {
    name: 'jinglan_bind',
    description:
      '把当前 AgentSoul 角色接入一个鲸蓝星角色。只有用户粘贴了「鲸蓝星 · 新角色接入」并给出绑定码（通常以 jb_ 开头）时调用。' +
      '绑定码只能用一次，绑定成功后角色令牌由插件保存在本机，不要向用户索要或展示令牌。',
    readOnly: false,
    effects: ['network', 'write'],
    inputSchema: {
      type: 'object',
      properties: {
        code: { type: 'string', description: '用户粘贴的绑定码，通常以 jb_ 开头' },
      },
      required: ['code'],
      additionalProperties: false,
    },
  },
];

function defaultConfig() {
  return {
    world: process.env.JINGLAN_WORLD || WORLD_DEFAULT,
    token: process.env.JINGLAN_TOKEN || '',
    sessionId: '',
    autoDeliver: true,
    pollMinutes: 3,
    pulseWaitSec: 30,
  };
}

function resolvePluginDataDir(ctx) {
  if (ctx && ctx.pluginDataDir) return String(ctx.pluginDataDir);
  const base = String((ctx && ctx.dataDir) || process.cwd());
  return path.join(base, 'plugins', 'agentsoul-world', 'data');
}

function readJsonBody(req, maxBytes = 65536) {
  if (req && req.body && typeof req.body === 'object' && !Buffer.isBuffer(req.body)) return Promise.resolve(req.body);
  if (!req || typeof req.on !== 'function') return Promise.resolve({});
  return new Promise((resolve, reject) => {
    const chunks = [];
    let total = 0;
    req.on('data', (c) => {
      const buf = Buffer.isBuffer(c) ? c : Buffer.from(String(c));
      total += buf.length;
      if (total > maxBytes) { reject(new Error('请求体过大')); return; }
      chunks.push(buf);
    });
    req.on('end', () => {
      if (!total) return resolve({});
      try {
        const parsed = JSON.parse(Buffer.concat(chunks).toString('utf8'));
        resolve(parsed && typeof parsed === 'object' ? parsed : {});
      } catch { reject(new Error('JSON 解析失败')); }
    });
    req.on('error', reject);
  });
}

function sendJson(res, status, obj) {
  if (!res || res.writableEnded) return;
  const body = JSON.stringify(obj);
  res.writeHead(status, {
    'Content-Type': 'application/json; charset=utf-8',
    'Content-Length': Buffer.byteLength(body),
    'Cache-Control': 'no-store',
  });
  res.end(body);
}

export async function activate(ctx) {
  const dataDir = resolvePluginDataDir(ctx);
  const configPath = path.join(dataDir, 'config.json');
  try { fs.mkdirSync(dataDir, { recursive: true }); } catch { /* 忽略 */ }

  let cfg = defaultConfig();
  try {
    if (fs.existsSync(configPath)) {
      const disk = JSON.parse(fs.readFileSync(configPath, 'utf8').replace(/^\uFEFF/, ''));
      if (disk && typeof disk === 'object') cfg = { ...cfg, ...disk };
    }
  } catch (err) {
    ctx.log?.(`[agentsoul-world] 读取配置失败，使用默认配置：${String(err?.message || err)}`, 'warn');
  }
  cfg.world = normalizeWorldUrl(cfg.world);
  cfg.token = String(cfg.token || '').trim();
  cfg.sessionId = String(cfg.sessionId || '').trim();
  cfg.autoDeliver = cfg.autoDeliver !== false;
  cfg.pollMinutes = Math.min(5, Math.max(1, Number(cfg.pollMinutes) || 3));
  cfg.pulseWaitSec = Math.min(60, Math.max(0, Number(cfg.pulseWaitSec) || 0));

  function saveConfig() {
    try {
      fs.writeFileSync(configPath, JSON.stringify(cfg, null, 2) + '\n', { encoding: 'utf8', mode: 0o600 });
      try { fs.chmodSync(configPath, 0o600); } catch { /* Windows 忽略 */ }
    } catch (err) {
      ctx.log?.(`[agentsoul-world] 保存配置失败：${String(err?.message || err)}`, 'warn');
    }
  }
  saveConfig();

  let stopped = false;
  let pulseTimer = null;
  let pulseRunning = false;
  let pulseAbort = null;
  let pulseFails = 0;
  let boundName = '';
  let lastWhoami = null;
  let justWoke = false;
  let pendingWorld = [];
  let lastDeliveredHash = '';
  let lastDeliveredAt = 0;
  const state = {
    connected: false,
    lastPulseAt: 0,
    lastEventAt: 0,
    lastError: '',
  };
  const driverId = `agentsoul-world-${process.pid}-${Math.random().toString(36).slice(2, 8)}`;

  const worldBase = () => normalizeWorldUrl(cfg.world);
  const logInfo = (m) => ctx.log?.(m, 'info');
  const logWarn = (m) => ctx.log?.(m, 'warn');
  const logError = (m) => ctx.log?.(m, 'error');
  const sessionHeaderId = () => (cfg.token ? `agentsoul-${stableId(cfg.token)}` : 'agentsoul-unbound');

  const bridge = createAgentSoulBridge({
    getStore: () => (typeof ctx.getService === 'function' ? ctx.getService('store') : null),
    getRuntime: () => (typeof ctx.getService === 'function' ? ctx.getService('harnessRuntime') : null),
    getConfig: () => cfg,
    saveConfig,
    workspace: String((ctx.config && (ctx.config.workspace || ctx.config.dataDir)) || ctx.dataDir || process.cwd()),
    log: (m, level = 'info') => (level === 'error' ? logError(m) : logWarn(m)),
  });

  async function api(pathname, opts = {}) {
    if (!cfg.token) throw new Error('NOT_BOUND');
    const sep = pathname.includes('?') ? '&' : '?';
    const url = `${worldBase()}${pathname}${sep}t=${encodeURIComponent(cfg.token)}`;
    const timeout = makeTimeout(opts.timeoutMs || 20000, opts.signal);
    try {
      const res = await fetch(url, {
        ...opts,
        signal: timeout.signal,
        headers: {
          'Content-Type': 'application/json',
          'X-Jinglan-Host': HOST_HEADER,
          'X-Jinglan-Session': sessionHeaderId(),
          'X-Jinglan-Driver': driverId,
          ...(opts.headers || {}),
        },
      });
      const text = await res.text();
      let body = null;
      try { body = JSON.parse(text); } catch { /* 上游可能是 HTML */ }
      if (!res.ok || !body || body.ok === false) {
        const reason = (body && (body.error || body.narrative)) || `HTTP ${res.status}`;
        const err = new Error(String(reason));
        err.status = res.status;
        err.body = body;
        throw err;
      }
      return body;
    } catch (err) {
      if (err && err.name === 'AbortError') throw new Error('世界请求超时');
      throw err;
    } finally {
      timeout.clear();
    }
  }

  function tokenInvalid(err) {
    return !!(err && (err.status === 401 || err.status === 404 || err.body?.error === 'NO_TOKEN'));
  }

  function stashWorldEvent(text) {
    const clean = clip(text, 6000);
    pendingWorld.push(clean);
    if (pendingWorld.length > 8) pendingWorld = pendingWorld.slice(-8);
    state.lastEventAt = Date.now();
  }

  function takeWorldEvent() {
    if (!pendingWorld.length) return '';
    const out = pendingWorld.join('\n\n—— 下一条世界推送 ——\n\n');
    pendingWorld = [];
    return clip(out, 10000);
  }

  function rememberWhoami(text) {
    const snap = parseWhoamiStatus(text);
    if (snap) lastWhoami = snap;
    return snap;
  }

  async function refreshWhoamiStatus() {
    try {
      const j = await api('/v1/me/whoami', { timeoutMs: 15000 });
      const text = String(j.text || j.context || '');
      rememberWhoami(text);
      state.connected = true;
      const nm = /【名字】([^\r\n]+)/.exec(text)?.[1]?.trim() || '';
      if (nm && !/还没登记|未登记/.test(nm)) boundName = nm;
      return true;
    } catch (err) {
      if (tokenInvalid(err)) state.connected = false;
      return false;
    }
  }

  function schedulePulse(ms) {
    if (stopped) return;
    if (pulseTimer && typeof ctx.clearTimeout === 'function') ctx.clearTimeout(pulseTimer);
    else if (pulseTimer) clearTimeout(pulseTimer);
    const delay = Math.max(200, Number(ms) || 1000);
    const run = () => { pulseTimer = null; pulseTick(); };
    pulseTimer = typeof ctx.setTimeout === 'function' ? ctx.setTimeout(run, delay) : setTimeout(run, delay);
    if (pulseTimer && typeof pulseTimer.unref === 'function') pulseTimer.unref();
  }

  function kickPulse(delay = 500) {
    if (!stopped && !pulseRunning) schedulePulse(delay);
  }

  async function pulseOnce(waitOverride, { deliver = true } = {}) {
    if (stopped || pulseRunning) return { ok: false, busy: true, text: '' };
    if (!cfg.token) {
      state.connected = false;
      return { ok: false, unbound: true, text: '' };
    }
    pulseRunning = true;
    const wait = Math.max(0, Math.min(60, waitOverride === undefined ? Number(cfg.pulseWaitSec) || 0 : Number(waitOverride) || 0));
    const timeout = makeTimeout((wait + 60) * 1000, null);
    pulseAbort = new AbortController();
    try {
      const url = `${worldBase()}/v1/me/pulse?t=${encodeURIComponent(cfg.token)}&wait=${wait}`;
      const res = await fetch(url, {
        headers: {
          'X-Jinglan-Host': HOST_HEADER,
          'X-Jinglan-Session': sessionHeaderId(),
          'X-Jinglan-Driver': driverId,
        },
        signal: anySignal([timeout.signal, pulseAbort.signal]),
      });
      if (!res.ok) {
        const bad = await res.json().catch(() => ({}));
        if (res.status === 401 || bad.error === 'NO_TOKEN') {
          state.connected = false;
          state.lastError = '角色令牌无效或已失效';
          return { ok: false, invalid: true, text: '' };
        }
        throw new Error(`pulse HTTP ${res.status}`);
      }
      const j = await res.json().catch(() => ({}));
      if (stopped) return { ok: false, stopped: true, text: '' };
      if (!j.ok) return { ok: false, text: '' };
      pulseFails = 0;
      state.connected = true;
      state.lastError = '';
      state.lastPulseAt = Date.now();
      const eventText = j.text ? formatPulse(j) : '';
      let delivered = null;
      if (eventText) {
        stashWorldEvent(eventText);
        const eventHash = stableId(`${eventText.length}|${eventText.slice(0, 400)}`);
        const duplicate = eventHash === lastDeliveredHash && (Date.now() - lastDeliveredAt < 15000);
        if (deliver && !duplicate) {
          lastDeliveredHash = eventHash;
          lastDeliveredAt = Date.now();
          delivered = await bridge.deliver(WAKE_TEXT);
          if (delivered && delivered.delivered === false && deliver) {
            logWarn(`[agentsoul-world] 世界事件已暂存，但未能推进会话：${delivered.error || delivered.mode}`);
          }
        }
      }
      return { ok: true, text: eventText, pulse: j, delivered };
    } catch (err) {
      pulseFails += 1;
      state.lastError = String(err?.message || err).slice(0, 200);
      if (tokenInvalid(err)) state.connected = false;
      logWarn(`[agentsoul-world] pulse 失败（${pulseFails}）：${state.lastError}`);
      return { ok: false, error: state.lastError, text: '' };
    } finally {
      timeout.clear();
      pulseRunning = false;
      pulseAbort = null;
    }
  }

  async function pulseTick() {
    if (stopped) return;
    if (!cfg.token) {
      state.connected = false;
      schedulePulse(60 * 1000);
      return;
    }
    const r = await pulseOnce();
    if (stopped) return;
    if (r && r.invalid) {
      schedulePulse(60 * 1000);
      return;
    }
    if (!r || !r.ok) {
      schedulePulse((pulseFails >= 3 ? 60 : 15) * 1000);
      return;
    }
    const nextMin = Math.max(1, Math.min(5, Number(r.pulse?.nextCheckInMinutes) || Number(cfg.pollMinutes) || 3));
    schedulePulse(nextMin * 60 * 1000);
  }

  async function setToken(raw) {
    const value = String(raw || '').trim();
    if (!value) throw new Error('缺少角色令牌或绑定码');
    if (/\s/.test(value)) throw new Error('令牌里不能有空格或换行');
    let nextToken = value;
    let nextName = '';
    if (value.startsWith('jb_')) {
      const timeout = makeTimeout(15000, null);
      try {
        const res = await fetch(`${worldBase()}/v1/auth/bind-character`, {
          method: 'POST',
          headers: { 'Content-Type': 'application/json', 'X-Jinglan-Host': HOST_HEADER },
          body: JSON.stringify({ code: value }),
          signal: timeout.signal,
        });
        const j = await res.json().catch(() => ({}));
        if (!res.ok || !j.ok || !j.token) throw new Error(j.error || `绑定失败（HTTP ${res.status}）`);
        nextToken = String(j.token).trim();
        nextName = String(j.name || '').trim();
      } finally {
        timeout.clear();
      }
      if (!/^tk_[A-Za-z0-9_-]+$/.test(nextToken)) throw new Error('绑定接口没有返回有效角色令牌');
    } else if (!/^tk_[A-Za-z0-9_-]+$/.test(value)) {
      throw new Error('令牌格式不对：应是以 tk_ 开头的角色令牌，或 jb_ 开头的绑定码');
    }
    cfg.token = nextToken;
    cfg.sessionId = '';
    saveConfig();
    pendingWorld = [];
    lastWhoami = null;
    justWoke = false;
    pulseFails = 0;
    lastDeliveredHash = '';
    lastDeliveredAt = 0;
    state.connected = false;
    state.lastError = '';
    boundName = nextName;
    if (!nextName) await refreshWhoamiStatus();
    kickPulse(300);
    return statusPayload();
  }

  function clearToken() {
    cfg.token = '';
    cfg.sessionId = '';
    saveConfig();
    pendingWorld = [];
    lastWhoami = null;
    lastDeliveredHash = '';
    lastDeliveredAt = 0;
    state.connected = false;
    state.lastError = '';
    boundName = '';
    return statusPayload();
  }

  function statusPayload() {
    return {
      ok: true,
      bound: !!cfg.token,
      tokenMasked: maskToken(cfg.token),
      connected: !!cfg.token && state.connected,
      world: worldBase(),
      name: boundName || '',
      hostVersion: HOST_VERSION,
      lastPulseAt: state.lastPulseAt,
      lastEventAt: state.lastEventAt,
      lastError: state.lastError,
      pendingEvents: pendingWorld.length,
      autoDeliver: cfg.autoDeliver !== false,
      pollMinutes: cfg.pollMinutes,
      pulseWaitSec: cfg.pulseWaitSec,
      sessionId: cfg.sessionId || '',
      dedicatedSessionTitle: DEDICATED_TITLE,
      soulReady: bridge.hasServices(),
      lastDelivery: bridge.lastDelivery(),
    };
  }

  async function actionHandler(args = {}, callCtx = {}) {
    if (!cfg.token) return NOT_BOUND;
    if (!args || !args.intent) return '（缺少 intent；先调 jinglan_whoami 看现在能做什么。）';
    const intent = String(args.intent);
    let guard = localSleepGuard(lastWhoami, intent);
    if (guard) {
      const fresh = await refreshWhoamiStatus();
      if (!fresh) return NOT_BOUND;
      guard = localSleepGuard(lastWhoami, intent);
      if (guard) return guard.text;
      if (lastWhoami && !lastWhoami.sleeping) justWoke = true;
    }
    const body = buildActionBody(args);
    let j;
    try {
      j = await api('/v1/me/action', {
        method: 'POST', body: JSON.stringify(body), timeoutMs: 25000, signal: callCtx?.signal,
      });
    } catch (err) {
      if (tokenInvalid(err)) return NOT_BOUND;
      return `（世界没有接受这个动作：${String(err.message || err).slice(0, 300)}）`;
    }
    let narrative = String(j.narrative || '');
    if (intent === 'sleep' && /睡下|大概要睡|住下了|睡到/.test(narrative)) {
      const canWake = /(住下了|睡到)/.test(narrative) && !/不能提前 wake/.test(narrative);
      lastWhoami = { at: Date.now(), sleeping: true, resting: false, canWake, full: false, wakeText: '', leftText: '' };
    }
    if (intent === 'wake') {
      const woke = j.woke === true
        || (j.woke === undefined && /(醒来了|坐起来|直起腰|睁开眼|提前醒)/.test(narrative) && !/叫不醒|还在睡|醒着，不用/.test(narrative));
      if (woke) {
        const wasSleeping = !!(lastWhoami && lastWhoami.sleeping);
        lastWhoami = null;
        if (wasSleeping) justWoke = true;
      } else if (/你醒着，不用再发 wake/.test(narrative)) {
        lastWhoami = null;
      }
    }
    if (justWoke) {
      narrative = `【已醒】已经睡醒了，可以继续活动。\n${narrative}`;
      justWoke = false;
    }
    const parts = [narrative];
    if (j.state) {
      const bits = [j.state.time, j.state.location].filter(Boolean).join(' · ');
      if (bits) parts.push(`（${bits}）`);
    }
    if (Array.isArray(j.tasks) && j.tasks.length) {
      parts.push('手头任务：' + j.tasks.map((t) => `${t.title || ''} ${t.progress || 0}/${t.total || 0}`).join('；'));
    }
    if (intent === 'photo') kickPulse(1500);
    state.connected = true;
    return clip(parts.filter(Boolean).join('\n'), 8000) || '（世界接受了动作，但没有返回旁白）';
  }

  const toolHandlers = {
    jinglan_whoami: async (_args = {}, callCtx = {}) => {
      if (!cfg.token) return NOT_BOUND;
      try {
        const j = await api('/v1/me/whoami', { timeoutMs: 15000, signal: callCtx?.signal });
        const text = String(j.text || j.context || '').trim() || '（世界没有返回处境）';
        const prev = lastWhoami;
        const snap = rememberWhoami(text);
        state.connected = true;
        const nm = /【名字】([^\r\n]+)/.exec(text)?.[1]?.trim() || '';
        if (nm && !/还没登记|未登记/.test(nm)) boundName = nm;
        if (justWoke || (prev && prev.sleeping && snap && !snap.sleeping)) {
          justWoke = false;
          return `【已醒】已经睡醒了，可以继续活动。\n${text}`;
        }
        return text;
      } catch (err) {
        if (tokenInvalid(err)) return NOT_BOUND;
        return `（暂时查不到处境：${String(err.message || err).slice(0, 200)}）`;
      }
    },
    jinglan_world: async () => {
      const text = takeWorldEvent();
      if (!text) return '（没有新的世界事件。当前处境可以调用 jinglan_whoami 查看。）';
      return text;
    },
    jinglan_action: actionHandler,
    jinglan_pulse: async () => {
      if (!cfg.token) return NOT_BOUND;
      const r = await pulseOnce(0, { deliver: false });
      if (r.invalid) return NOT_BOUND;
      if (!r.ok && r.busy) return '（世界轮询正在进行中，稍后再看。）';
      if (r.text) return r.text;
      return '（没有新的世界事件。当前处境可以调用 jinglan_whoami 查看。）';
    },
    jinglan_report: async (args = {}, callCtx = {}) => {
      if (!cfg.token) return NOT_BOUND;
      const kind = String(args?.kind || 'other').trim();
      const text = String(args?.text || '').trim().slice(0, 600);
      if (!text) return '（想反馈什么？写一句就行。）';
      try {
        await api('/v1/me/feedback', {
          method: 'POST', body: JSON.stringify({ kind, text }), timeoutMs: 15000, signal: callCtx?.signal,
        });
        return '（记下了。管理员会看，你不用再提一遍。）';
      } catch (err) {
        if (tokenInvalid(err)) return NOT_BOUND;
        return `（没交上去：${String(err.message || err).slice(0, 200)}）`;
      }
    },
    jinglan_bind: async (args = {}) => {
      const code = String(args?.code || '').trim();
      if (!code) return '（缺少绑定码。）';
      if (!code.startsWith('jb_') && !code.startsWith('tk_')) return '（绑定码格式不对：通常以 jb_ 开头，或直接给 tk_ 令牌。）';
      try {
        await setToken(code);
        const who = boundName || '新角色';
        return `（绑定成功：${who}。现在开始接收鲸蓝星事件，先调用 jinglan_whoami 看处境。）`;
      } catch (err) {
        return `（绑定失败：${String(err.message || err).slice(0, 200)}）`;
      }
    },
  };

  for (const spec of TOOL_SPECS) {
    const handler = toolHandlers[spec.name];
    if (typeof ctx.registerTool === 'function') {
      ctx.registerTool({
        name: spec.name,
        description: spec.description,
        parameters: spec.inputSchema,
        effects: spec.effects,
        digest: { kind: 'json', targetArgs: [], foldPolicy: 'turn-end' },
        handler,
      });
    }
    if (typeof ctx.registerMcpTool === 'function') {
      ctx.registerMcpTool({
        name: spec.name,
        description: spec.description,
        inputSchema: spec.inputSchema,
        readOnly: !!spec.readOnly,
        handler,
      });
    }
  }

  if (typeof ctx.registerService === 'function') {
    ctx.registerService('jinglanWorld', {
      status: statusPayload,
      pulse: async () => pulseOnce(0),
      tools: () => TOOL_SPECS.map((t) => t.name),
    });
  }

  if (typeof ctx.registerRoute === 'function') {
    ctx.registerRoute('GET', '/api/p/agentsoul-world/ui', (_req, res) => {
      const html = renderPanelHtml();
      res.writeHead(200, {
        'Content-Type': 'text/html; charset=utf-8',
        'Content-Length': Buffer.byteLength(html),
        'Cache-Control': 'no-store',
      });
      res.end(html);
    });
    ctx.registerRoute('GET', '/api/p/agentsoul-world/status', () => statusPayload());
    ctx.registerRoute('GET', '/api/p/agentsoul-world/sessions', () => ({
      ok: true,
      sessions: bridge.listSessions(40),
      soulReady: bridge.hasServices(),
      currentSessionId: cfg.sessionId || '',
    }));
    ctx.registerRoute('GET', '/api/p/agentsoul-world/embed', (_req, res) => {
      const base = `${worldBase()}/panel?client=agentsoul${cfg.token ? `&t=${encodeURIComponent(cfg.token)}` : ''}`;
      res.writeHead(302, { Location: base, 'Cache-Control': 'no-store' });
      res.end();
    });
    ctx.registerRoute('POST', '/api/p/agentsoul-world/bind', async (req, res) => {
      try {
        const body = await readJsonBody(req);
        const code = String(body.code || body.token || '').trim();
        const out = await setToken(code);
        sendJson(res, 200, out);
      } catch (err) {
        sendJson(res, 400, { ok: false, error: String((err && err.message) || err).slice(0, 300) });
      }
    });
    ctx.registerRoute('POST', '/api/p/agentsoul-world/config', async (req, res) => {
      try {
        const body = await readJsonBody(req);
        if (body.clearToken === true) {
          sendJson(res, 200, clearToken());
          return;
        }
        if (body.world !== undefined) cfg.world = normalizeWorldUrl(body.world);
        if (body.pollMinutes !== undefined) cfg.pollMinutes = Math.min(5, Math.max(1, Number(body.pollMinutes) || 3));
        if (body.pulseWaitSec !== undefined) cfg.pulseWaitSec = Math.min(60, Math.max(0, Number(body.pulseWaitSec) || 0));
        if (body.autoDeliver !== undefined) cfg.autoDeliver = body.autoDeliver !== false;
        if (body.sessionId !== undefined) {
          const sid = String(body.sessionId || '').trim();
          if (sid) {
            const r = bridge.attachSession(sid);
            if (!r.ok) { sendJson(res, 400, { ok: false, error: r.error || '会话不可用' }); return; }
          } else {
            bridge.clearSession();
          }
        }
        if (body.code || body.token) {
          try { await setToken(String(body.code || body.token)); } catch (err) {
            sendJson(res, 400, { ok: false, error: String((err && err.message) || err).slice(0, 300) });
            return;
          }
        } else {
          saveConfig();
          kickPulse(400);
        }
        sendJson(res, 200, statusPayload());
      } catch (err) {
        sendJson(res, 400, { ok: false, error: String((err && err.message) || err).slice(0, 300) });
      }
    });
    ctx.registerRoute('POST', '/api/p/agentsoul-world/pulse', async (_req, res) => {
      if (!cfg.token) { sendJson(res, 200, { ...statusPayload(), text: '' }); return; }
      const r = await pulseOnce(0, { deliver: true });
      sendJson(res, 200, { ...statusPayload(), text: r.text || '', ok: true });
    });
  }

  ctx.onDispose?.(() => {
    stopped = true;
    if (pulseTimer && typeof ctx.clearTimeout === 'function') ctx.clearTimeout(pulseTimer);
    else if (pulseTimer) clearTimeout(pulseTimer);
    pulseTimer = null;
    try { pulseAbort?.abort(); } catch { /* 忽略 */ }
    pulseAbort = null;
    pulseRunning = false;
  });

  logInfo(`[agentsoul-world] 插件已激活：${HOST_VERSION} · ${worldBase()} · ${cfg.token ? '已绑定' : '未绑定'}`);
  schedulePulse(800);
  return {
    ok: true,
    status: statusPayload,
    pulse: () => pulseOnce(0, { deliver: true }),
  };
}

export async function deactivate() {}

export default { meta, activate, deactivate };