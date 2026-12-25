// src/team/team-hub.mjs —— 原生一等「智能体团队内核」（Swarm × Committee 深度统一编排门面）
//
// 核心设计原则：
//   1. 一等原生能力 & 发行包依赖闭合：src/ 绝不静态 import 外部 plugins/ 文件（保证单包自包含不崩）；
//   2. 单实例零冲突：优先复用 pluginHost 已激活的 'swarm' 与 'committee' 服务（与 /api/p/soul-swarm/*、
//      /api/p/agent-committee/* 共享同一底层内存状态），仅在未激活时按需动态加载并共享数据目录；
//   3. 严守委员会密封与去匿名化红线（H3 / C1-C3）：
//      - 在 sealed || !identityRevealed 阶段（DELIBERATING / DISCUSSING / FINAL_VOTING / ACCEPTANCE /
//        TALLYING / AWAITING_USER / ESCALATED）绝不调用 sw.getSwarmDetail 覆盖脱敏结果；
//      - 对 Committee 详情、SSE 实时流、overview 以及关联的 Swarm 详情/列表/流全部强制白名单脱敏投影，
//        零泄露 memberId、rev-*-r1、sessionId、actorToken、secret、票面与原始板报/日志/告警。

import crypto from 'node:crypto';
import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath, pathToFileURL } from 'node:url';
import { getDeepSeekPricingStatus } from './codex-cost-radar.mjs';

export const TEAM_KINDS = Object.freeze(['swarm', 'committee', 'codex']);
const SEALED_PHASES = new Set(['DELIBERATING', 'DISCUSSING', 'FINAL_VOTING', 'ACCEPTANCE']);
const IDENTITY_REVEAL_PHASES = new Set(['OPEN', 'DECIDED', 'DAG_READY', 'EXECUTING', 'AUDITING', 'DONE', 'CLOSED']);
const SSE_WHITELIST_KEYS = Object.freeze([
  'ok',
  'committeeId',
  'rev',
  'phase',
  'round',
  'discussionRound',
  'submittedCount',
  'totalMembers',
  'pendingMembers',
  'sealed',
  'updatedAt',
  'generatedAt',
]);

const HERE_DIR = path.dirname(fileURLToPath(import.meta.url));

function resolveOptionalPluginModule(...relSegments) {
  const candidates = [
    path.resolve(HERE_DIR, '..', '..', 'plugins', ...relSegments),
    // 兼容安装布局 app/<version>/src/team/ -> <installRoot>/plugins/...
    path.resolve(HERE_DIR, '..', '..', '..', '..', 'plugins', ...relSegments),
  ];
  for (const abs of candidates) {
    if (fs.existsSync(abs)) return abs;
  }
  return null;
}

function isSealedPhase(phase) {
  return SEALED_PHASES.has(String(phase || '').trim());
}

function isIdentityRevealed(phase) {
  return IDENTITY_REVEAL_PHASES.has(String(phase || '').trim());
}

function projectStreamSnapshot(raw, { anonymizeMembers = false } = {}) {
  if (!raw || typeof raw !== 'object') return null;
  const out = {};
  for (const key of SSE_WHITELIST_KEYS) {
    if (!Object.prototype.hasOwnProperty.call(raw, key)) continue;
    const v = raw[key];
    if (key === 'pendingMembers') {
      const arr = Array.isArray(v) ? v.slice(0, 64) : [];
      if (anonymizeMembers) {
        out.pendingCount = arr.length;
        out.pendingMembers = [];
      } else {
        out[key] = arr.map((x) => String(x));
      }
    } else if (key === 'submittedCount' || key === 'totalMembers' || key === 'round' || key === 'discussionRound') {
      out[key] = Number.isFinite(Number(v)) ? Number(v) : null;
    } else if (key === 'ok' || key === 'sealed') {
      out[key] = Boolean(v);
    } else {
      out[key] = v === null || v === undefined ? null : String(v);
    }
  }
  return out;
}

function anonymizePhaseSlice(slice) {
  if (!slice || typeof slice !== 'object') return slice;
  const out = { ...slice };
  if (Array.isArray(out.submittedMembers)) {
    out.submittedCount = out.submittedMembers.length;
    out.submittedMembers = [];
  }
  if (Array.isArray(out.pendingMembers)) {
    out.pendingCount = out.pendingMembers.length;
    out.pendingMembers = [];
  }
  // DECIDED 前（sealed || !identityRevealed）严格剥离一切带真实 memberId 的逐委员票面与历史轮次明细
  if (Object.prototype.hasOwnProperty.call(out, 'reports')) out.reports = {};
  if (Object.prototype.hasOwnProperty.call(out, 'finalReports')) out.finalReports = {};
  if (Object.prototype.hasOwnProperty.call(out, 'anchorReports')) out.anchorReports = null;
  if (Array.isArray(out.roundsHistory)) {
    out.roundsHistoryCount = out.roundsHistory.length;
    out.roundsHistory = [];
  }
  if (Object.prototype.hasOwnProperty.call(out, 'userNote')) out.userNote = null;
  return out;
}

function nowIso() {
  return new Date().toISOString();
}

function safeElapsedMs(createdAt, endAt = null, now = Date.now()) {
  const s = Date.parse(String(createdAt || ''));
  if (!Number.isFinite(s)) return 0;
  const e = endAt ? (Date.parse(String(endAt)) || now) : now;
  return Math.max(0, e - s);
}

function normalizeCommitteeStatus(phase) {
  const p = String(phase || 'OPEN').toUpperCase();
  if (p === 'CLOSED') return 'closed';
  if (p === 'DONE') return 'done';
  if (p === 'ESCALATED') return 'escalated';
  if (p === 'EXECUTING') return 'executing';
  if (p === 'AUDITING') return 'auditing';
  if (p === 'DELIBERATING' || p === 'DISCUSSING' || p === 'FINAL_VOTING' || p === 'TALLYING' || p === 'AWAITING_USER') {
    return 'deliberating';
  }
  if (p === 'ACCEPTANCE') return 'acceptance';
  return 'active';
}

function isCommitteeActivePhase(phase) {
  const p = String(phase || '').toUpperCase();
  return p !== 'CLOSED' && p !== 'DONE';
}

function extractAttentionEvent(raw) {
  if (!raw || typeof raw !== 'object') return { swarmId: null, attention: null };
  if (raw.attention && typeof raw.attention === 'object') {
    return {
      swarmId: raw.swarmId || raw.attention.swarmId || null,
      attention: raw.attention,
    };
  }
  return {
    swarmId: raw.swarmId || null,
    attention: raw,
  };
}

function projectRestrictedWorkers(workers, sealed) {
  return (Array.isArray(workers) ? workers : []).map((w, idx) => ({
    key: (w && w.key) ? String(w.key) : `session-${idx + 1}`,
    ...(w && w.alias ? { alias: String(w.alias) } : {}),
    role: (w && w.role) || null,
    tier: (w && Number.isInteger(w.tier)) ? w.tier : null,
    status: (w && w.status) || null,
    killed: Boolean(w && w.killed),
    elapsedMs: (w && Number(w.elapsedMs)) || 0,
    sealed: Boolean(sealed),
  }));
}

function projectCommitteeSessionsFromStatus(statusView) {
  const sessions = Array.isArray(statusView?.swarm?.sessions) ? statusView.swarm.sessions : [];
  return sessions.map((s, idx) => ({
    key: s.key || `session-${idx + 1}`,
    alias: s.alias || null,
    role: s.role || null,
    tier: Number.isInteger(s.tier) ? s.tier : null,
    status: s.status || null,
    source: s.source || 'roster',
    phase: s.phase || null,
    round: s.round ?? null,
    sealed: Boolean(statusView.sealed),
  }));
}

function extractRecentLogs(workers, board, limit = 30) {
  const lim = Math.max(1, Math.min(120, Number(limit) || 30));
  const merged = [];
  for (const b of (Array.isArray(board) ? board : [])) {
    merged.push({
      at: b.time || b.at || null,
      source: 'board',
      kind: b.kind || 'post',
      seq: b.seq ?? null,
      channel: b.channel || 'general',
      agent: b.agent || 'system',
      text: String(b.text || '').slice(0, 400),
    });
  }
  for (const w of (Array.isArray(workers) ? workers : [])) {
    for (const l of (Array.isArray(w.recentLogs) ? w.recentLogs : [])) {
      if (l.source === 'board') continue;
      merged.push({ ...l, workerName: w.name });
    }
  }
  merged.sort((a, b) => String(a.at || '').localeCompare(String(b.at || '')));
  return merged.slice(-lim);
}

const SOUL_ROLE_NAME_MAP = [
  { rx: /architect|架构/i, slug: 'soul-architect' },
  { rx: /coder|dev|engineer|开发|全栈/i, slug: 'soul-coder' },
  { rx: /auditor|audit|qa|review|红队|审计/i, slug: 'soul-auditor' },
  { rx: /research|scout|调研|情报/i, slug: 'soul-researcher' },
  { rx: /worker|苦力/i, slug: 'soul-worker' },
];

function buildDefaultSoulMemberBaseName(memberName, role) {
  const cleanSlug = (raw) => {
    const s = String(raw || '')
      .trim()
      .replace(/[^a-zA-Z0-9_-]+/g, '-')
      .replace(/-+/g, '-')
      .replace(/^[^a-zA-Z0-9]+/, '')
      .replace(/-+$/, '')
      .slice(0, 42);
    if (!s || s.toLowerCase() === 'all') return '';
    return s;
  };

  const explicit = cleanSlug(memberName);
  if (explicit) return explicit;

  const roleStr = String(role || '').trim();
  for (const item of SOUL_ROLE_NAME_MAP) {
    if (item.rx.test(roleStr)) return item.slug;
  }
  const roleSlug = cleanSlug(roleStr.toLowerCase());
  if (roleSlug) {
    return roleSlug.startsWith('soul-') ? roleSlug.slice(0, 42) : `soul-${roleSlug}`.slice(0, 42);
  }
  return 'soul-expert';
}

function pickUniqueSoulMemberName(swInst, baseName) {
  const roster = swInst && swInst.roster;
  const hasName = (n) => Boolean(roster && typeof roster.has === 'function' && roster.has(n));
  if (!hasName(baseName)) return baseName;
  const prefix = baseName.slice(0, 42);
  for (let i = 0; i < 16; i++) {
    const suffix = crypto.randomBytes(2).toString('hex');
    const cand = `${prefix}-${suffix}`;
    if (!hasName(cand)) return cand;
  }
  return `${prefix.slice(0, 34)}-${Date.now().toString(36)}`;
}

function enrichSwarmWorkersWithLastMessage(workers, board) {
  const boardList = Array.isArray(board) ? board : [];
  return (Array.isArray(workers) ? workers : []).map((w) => {
    if (!w || typeof w !== 'object') return w;
    let latestText = typeof w.lastMessage === 'string' && w.lastMessage.trim() ? w.lastMessage : '';
    let latestAt = w.lastMessageAt || null;

    if (!latestText) {
      for (let i = boardList.length - 1; i >= 0; i--) {
        const e = boardList[i];
        if (!e || e.agent !== w.name || e.kind === 'system') continue;
        const txt = String(e.text || '').trim();
        if (txt) {
          latestText = txt.slice(0, 2400);
          latestAt = e.time || e.at || latestAt;
          break;
        }
      }
    }

    if (!latestText && Array.isArray(w.recentLogs)) {
      for (let i = w.recentLogs.length - 1; i >= 0; i--) {
        const l = w.recentLogs[i];
        if (!l || (l.source !== 'board' && l.source !== 'session')) continue;
        if (l.source === 'board' && l.agent && l.agent !== w.name) continue;
        const txt = String(l.text || '').trim();
        if (txt) {
          latestText = txt.slice(0, 2400);
          latestAt = l.at || latestAt;
          break;
        }
      }
    }

    if (!latestText && w.lastOutputSummary) {
      latestText = String(w.lastOutputSummary);
      latestAt = latestAt || w.lastOutputAt || null;
    }

    return {
      ...w,
      lastMessage: latestText,
      lastMessageAt: latestAt || w.lastOutputAt || null,
    };
  });
}

/**
 * 创建原生一等智能体团队内核（统一融合 soul-swarm 与 agent-committee）。
 */
export function createTeamHub(deps = {}) {
  const {
    dataDir = null,
    pluginHost = null,
    controlHub = null,
    harnessRuntime = null,
    store = null,
    bus = null,
    swarmManager = null,
    committeeOrchestrator = null,
    codexEngine = null,
    autoInitNative = true,
    readonly = false,
    log = () => {},
  } = deps;

  let ownedSwarm = null;
  let ownedCommittee = null;
  let initPromise = null;
  const localListeners = new Set();

  // 双引擎联合作战关联表：Map<swarmId, Set<codexAgentId>>
  const dualLinks = new Map();
  const dualLinksPath = dataDir ? path.join(path.resolve(dataDir), 'team-dual-links.json') : null;

  function loadDualLinks() {
    if (!dualLinksPath || !fs.existsSync(dualLinksPath)) return;
    try {
      const parsed = JSON.parse(fs.readFileSync(dualLinksPath, 'utf8'));
      const mapObj = parsed && parsed.links && typeof parsed.links === 'object' ? parsed.links : {};
      for (const [sid, arr] of Object.entries(mapObj)) {
        if (!sid || !Array.isArray(arr)) continue;
        const set = new Set(arr.map((x) => String(x || '').trim()).filter(Boolean));
        if (set.size > 0) dualLinks.set(sid, set);
      }
    } catch (err) {
      try { log('[team] 读取双引擎关联记录失败：' + String((err && err.message) || err).slice(0, 160), 'warn'); } catch {}
    }
  }

  function saveDualLinks() {
    if (readonly || !dualLinksPath) return;
    try {
      fs.mkdirSync(path.dirname(dualLinksPath), { recursive: true });
      const linksObj = {};
      for (const [sid, set] of dualLinks.entries()) {
        if (set && set.size > 0) linksObj[sid] = [...set];
      }
      const payload = JSON.stringify({
        version: 1,
        updatedAt: nowIso(),
        links: linksObj,
      }, null, 2);
      const tmp = `${dualLinksPath}.${process.pid}.${Date.now()}.tmp`;
      fs.writeFileSync(tmp, payload, 'utf8');
      try {
        fs.renameSync(tmp, dualLinksPath);
      } catch {
        fs.copyFileSync(tmp, dualLinksPath);
        try { fs.unlinkSync(tmp); } catch {}
      }
    } catch (err) {
      try { log('[team] 持久化双引擎关联记录失败：' + String((err && err.message) || err).slice(0, 160), 'warn'); } catch {}
    }
  }

  function checkSwarmMutable(swarmId) {
    const sid = String(swarmId || '').trim();
    if (!sid) {
      return { ok: false, status: 400, code: 'BAD_SWARM_ID', message: '缺少 swarmId' };
    }
    const sw = getSwarm();
    const cm = getCommittee();
    if (!sw) {
      return { ok: false, status: 503, code: 'SWARM_UNAVAILABLE', message: 'Swarm 引擎尚未就绪' };
    }
    const existing = typeof sw.getSwarm === 'function' ? sw.getSwarm(sid) : null;
    if (!existing) {
      return { ok: false, status: 404, code: 'SWARM_NOT_FOUND', message: `找不到指定的 Swarm 群聊: ${sid}` };
    }
    if (existing.meta && existing.meta.status === 'terminated') {
      return { ok: false, status: 409, code: 'SWARM_TERMINATED', message: `Swarm 群聊已解散: ${sid}` };
    }
    const restriction = getCommitteeRestrictionForSwarm(cm, sw, sid);
    if (restriction.restricted) {
      return {
        ok: false,
        status: 403,
        code: 'COMMITTEE_SEALED',
        message: '密封盲审中的委员会群聊禁止注入外部成员',
      };
    }
    return { ok: true, swarm: existing };
  }

  function linkCodexToSwarm(swarmId, agentId) {
    const sid = String(swarmId || '').trim();
    const aid = String(agentId || '').trim();
    if (!sid || !aid) {
      return { ok: false, status: 400, code: 'BAD_LINK_ARGS', message: '缺少 swarmId 或 agentId' };
    }
    const sw = getSwarm();
    if (sw) {
      const check = checkSwarmMutable(sid);
      if (!check.ok) return check;
    }
    let set = dualLinks.get(sid);
    if (!set) {
      set = new Set();
      dualLinks.set(sid, set);
    }
    set.add(aid);
    saveDualLinks();
    return { ok: true, swarmId: sid, agentId: aid };
  }

  function getLinkedCodexAgents(swarmId) {
    const sid = String(swarmId || '').trim();
    const set = dualLinks.get(sid);
    if (!set || set.size === 0) return [];
    const cx = getCodexEngine();
    if (!cx || typeof cx.getAgent !== 'function') return [];
    const alive = [];
    for (const aid of set) {
      try {
        const a = cx.getAgent(aid);
        if (a) alive.push(a);
      } catch {}
    }
    return alive;
  }

  function buildSwarmLastMessagePreview(swarmId, swarmSummary, linkedAgents = []) {
    const candidates = [];
    const sw = getSwarm();
    const swInst = sw && typeof sw.getSwarm === 'function' ? sw.getSwarm(swarmId) : null;
    const entries = Array.isArray(swInst?.board?.entries) ? swInst.board.entries : [];
    for (let i = entries.length - 1; i >= 0; i--) {
      const e = entries[i];
      const txt = String(e?.text || '').replace(/\s+/g, ' ').trim();
      if (!txt) continue;
      if (e.kind !== 'system') {
        candidates.push({ at: Date.parse(String(e.time || e.at || '')) || 0, text: txt, priority: 2 });
        break;
      }
    }
    if (candidates.length === 0 && entries.length > 0) {
      for (let i = entries.length - 1; i >= 0; i--) {
        const e = entries[i];
        const txt = String(e?.text || '').replace(/\s+/g, ' ').trim();
        if (txt) {
          candidates.push({ at: Date.parse(String(e.time || e.at || '')) || 0, text: txt, priority: 1 });
          break;
        }
      }
    }
    if (candidates.length === 0 && Array.isArray(swarmSummary?.workers)) {
      for (const w of swarmSummary.workers) {
        const txt = String(w?.lastMessage || w?.lastOutputSummary || '').replace(/\s+/g, ' ').trim();
        if (txt) {
          candidates.push({ at: Date.parse(String(w.lastMessageAt || w.lastOutputAt || '')) || 0, text: txt, priority: 2 });
        }
      }
    }
    for (const a of linkedAgents) {
      const lastMsg = String(a?.lastMessage || '').replace(/\s+/g, ' ').trim();
      if (lastMsg) {
        candidates.push({ at: Number(a.finishedAt || a.startedAt) || 0, text: lastMsg, priority: 2 });
      }
    }
    if (candidates.length === 0) return '';
    candidates.sort((x, y) => (y.priority - x.priority) || (y.at - x.at));
    return candidates[0].text.slice(0, 80);
  }

  loadDualLinks();

  function getCodexEngine() {
    return codexEngine || null;
  }

  function resolvePluginService(name) {
    if (!pluginHost || typeof pluginHost.getService !== 'function') return null;
    try { return pluginHost.getService(name) || null; } catch { return null; }
  }

  function resolveModelPoolInfo(poolName = null) {
    const cx = getCodexEngine();
    const status = cx && typeof cx.getPoolStatus === 'function' ? cx.getPoolStatus() : buildDefaultCodexPool();
    const pools = {
      official: {
        provider: 'official',
        model: 'gpt-5.4',
        ready: Boolean(status?.providers?.official?.ready),
        coolingDown: Boolean(status?.providers?.official?.coolingDown),
      },
      ssll: {
        provider: 'ssll',
        model: 'gpt-5.4',
        ready: Boolean(status?.providers?.ssll?.ready),
      },
      deepseek: {
        provider: 'deepseek',
        model: 'deepseek-v4.1-flash',
        ready: Boolean(status?.providers?.deepseek?.ready),
      },
    };
    if (poolName) {
      const key = String(poolName).trim().toLowerCase();
      return pools[key] || null;
    }
    return { available: Boolean(cx), pools, providers: status.providers || {} };
  }

  function wireSwarmModelPoolResolver(sw) {
    if (sw && typeof sw.setModelPoolResolver === 'function' && !sw._modelPoolResolver) {
      sw.setModelPoolResolver((poolName) => resolveModelPoolInfo(poolName));
    }
    return sw;
  }

  function getSwarm() {
    if (swarmManager) return wireSwarmModelPoolResolver(swarmManager);
    const fromPlugin = resolvePluginService('swarm');
    if (fromPlugin) return wireSwarmModelPoolResolver(fromPlugin);
    return wireSwarmModelPoolResolver(ownedSwarm);
  }

  function getCommittee() {
    if (committeeOrchestrator) return committeeOrchestrator;
    const fromPlugin = resolvePluginService('committee');
    if (fromPlugin) return fromPlugin;
    return ownedCommittee;
  }

  function emitLocal(event) {
    const payload = { at: nowIso(), ...event };
    for (const fn of localListeners) {
      try { fn(payload); } catch {}
    }
  }

  async function ensureReady() {
    const curSw = getSwarm();
    const curCm = getCommittee();
    if (curSw && curCm) {
      if (!curSw._initialized && curSw !== resolvePluginService('swarm') && typeof curSw.init === 'function') {
        await curSw.init();
      }
      if (!curCm._loaded && typeof curCm.init === 'function') {
        await curCm.init();
      }
      return { swarm: curSw, committee: curCm };
    }
    if (!autoInitNative || !dataDir) {
      return { swarm: curSw, committee: curCm };
    }
    if (!initPromise) {
      initPromise = (async () => {
        if (!getSwarm() && !readonly) {
          const swModPath = resolveOptionalPluginModule('soul-swarm', 'lib', 'swarm-manager.mjs');
          if (swModPath) {
            const { SwarmManager } = await import(pathToFileURL(swModPath).href);
            const swDir = path.join(dataDir, 'plugins', 'soul-swarm', 'data');
            const sw = new SwarmManager({
              dataDir: swDir,
              controlHub: controlHub || globalThis.__controlHub || null,
              harnessRuntime: harnessRuntime || null,
              codexEngine: codexEngine || null,
              store: store || null,
              emitEvent: (ev, payload) => {
                if (bus && typeof bus.emit === 'function') {
                  try { bus.emit(ev, payload)?.catch?.(() => {}); } catch {}
                }
              },
              log: (m, lvl) => { try { log('[team/swarm] ' + m, lvl); } catch {} },
              monitorIntervalMs: 15000,
            });
            await sw.init();
            ownedSwarm = sw;
          }
        }
        if (!getCommittee() && !readonly) {
          const cmModPath = resolveOptionalPluginModule('agent-committee', 'lib', 'orchestrator.mjs');
          if (cmModPath) {
            const { CommitteeOrchestrator } = await import(pathToFileURL(cmModPath).href);
            const cmDir = path.join(dataDir, 'plugins', 'agent-committee', 'data');
            const cm = new CommitteeOrchestrator({
              dataDir: cmDir,
              getSwarm: () => getSwarm(),
              emitEvent: (ev, payload) => {
                if (bus && typeof bus.emit === 'function') {
                  try { bus.emit(ev, payload)?.catch?.(() => {}); } catch {}
                }
              },
              log: (m, lvl) => { try { log('[team/committee] ' + m, lvl); } catch {} },
              requireActorToken: true,
            });
            await cm.init();
            ownedCommittee = cm;
          }
        }
      })().catch((e) => {
        initPromise = null;
        try { log('[team] 原生团队初始化失败：' + String((e && e.message) || e), 'warn'); } catch {}
      });
    }
    await initPromise;
    return { swarm: getSwarm(), committee: getCommittee() };
  }

  async function ensureSwarmEngine() {
    await ensureReady();
    return getSwarm();
  }

  async function spawnSoulTeamMember(body = {}) {
    if (readonly) {
      return { ok: false, status: 403, code: 'SOUL_READONLY', message: '只读模式下禁止唤起 Soul 团队专家' };
    }
    const cleanPrompt = String(body.prompt ?? body.brief ?? body.message ?? body.text ?? '').trim();
    if (!cleanPrompt) {
      return { ok: false, status: 400, code: 'EMPTY_PROMPT', message: '任务指令 prompt 不能为空' };
    }

    const sw = await ensureSwarmEngine();
    if (!sw) {
      return { ok: false, status: 503, code: 'SWARM_UNAVAILABLE', message: 'Swarm 引擎尚未就绪，无法唤起 Soul 专家' };
    }

    const reqSwarmId = body.swarmId ? String(body.swarmId).trim() : '';
    const rawTitle = String(body.title || '').trim();
    const roleText = String(body.role || '').trim() || 'Soul 专家';
    const cleanModel = body.model ? String(body.model).trim() : undefined;
    const cleanProvider = body.provider ? String(body.provider).trim() : undefined;
    const cleanPreset = body.preset ? String(body.preset).trim() : undefined;
    const cleanWorkspace = body.workspace || body.cwd ? String(body.workspace || body.cwd).trim() : undefined;

    let targetSwarmId = reqSwarmId;
    let targetTitle = rawTitle || `[Soul专家] ${cleanPrompt.slice(0, 24)}`;

    if (targetSwarmId) {
      const mutableCheck = checkSwarmMutable(targetSwarmId);
      if (!mutableCheck.ok) {
        return mutableCheck;
      }
      targetTitle = mutableCheck.swarm.meta?.title || targetSwarmId;
    } else {
      const created = await sw.createSwarm({
        title: targetTitle,
        owner: String(body.owner || 'lead').trim() || 'lead',
        ...(body.template ? { template: String(body.template).trim() } : {}),
        ...(body.protocol && typeof body.protocol === 'object' ? { protocol: body.protocol } : {}),
        ...(body.plan && typeof body.plan === 'object' ? { plan: body.plan } : {}),
        ...(body.goal && typeof body.goal === 'object' ? { goal: body.goal } : {}),
        ...(Array.isArray(body.channels) ? { channels: body.channels } : {}),
      });
      if (!created || !created.ok) {
        return {
          ok: false,
          status: 400,
          code: (created && created.code) || 'SWARM_CREATE_FAILED',
          message: (created && created.message) || '创建 Soul 专家群聊失败',
        };
      }
      targetSwarmId = created.swarmId;
      targetTitle = created.meta?.title || targetTitle;
    }

    const swInst = typeof sw.getSwarm === 'function' ? sw.getSwarm(targetSwarmId) : null;
    const baseName = buildDefaultSoulMemberBaseName(body.memberName ?? body.name, roleText);
    const resolvedMemberName = pickUniqueSoulMemberName(swInst, baseName);

    const addRes = await sw.addMember(targetSwarmId, {
      name: resolvedMemberName,
      role: roleText,
      host: 'soul',
      brief: cleanPrompt,
      model: cleanModel,
      ...(cleanProvider ? { provider: cleanProvider } : {}),
      ...(cleanPreset ? { preset: cleanPreset } : {}),
      ...(cleanWorkspace ? { cwd: cleanWorkspace } : {}),
      ...(body.workspaceMode ? { workspaceMode: String(body.workspaceMode).trim() } : {}),
      ...(Array.isArray(body.fileOwnership) ? { fileOwnership: body.fileOwnership } : {}),
      ...(body.readOnly !== undefined ? { readOnly: Boolean(body.readOnly) } : {}),
      ...(body.mentionsOnly !== undefined ? { mentionsOnly: Boolean(body.mentionsOnly) } : {}),
      ...(body.pool ? { pool: String(body.pool).trim() } : {}),
      ...(body.channel ? { channel: String(body.channel).trim() } : {}),
      ...(Array.isArray(body.channels) ? { channels: body.channels } : {}),
      ...(body.taskSummary ? { taskSummary: String(body.taskSummary).trim() } : {}),
    });

    if (!addRes || !addRes.ok) {
      const errCode = (addRes && addRes.code) || 'SOUL_SPAWN_FAILED';
      const status = errCode === 'HOST_OFFLINE'
        ? 503
        : errCode === 'MAX_CONCURRENT_EXCEEDED'
        ? 429
        : errCode === 'SWARM_NOT_FOUND'
        ? 404
        : 400;
      return {
        ok: false,
        status,
        code: errCode,
        message: (addRes && addRes.message) || '拉起 Soul 本体专家失败',
        swarmId: targetSwarmId,
      };
    }

    const freshSw = typeof sw.getSwarm === 'function' ? sw.getSwarm(targetSwarmId) : null;
    const swarmMeta = (freshSw && freshSw.meta) || null;
    const finalTitle = swarmMeta?.title || targetTitle;
    const msg = addRes.queued
      ? `Soul 专家 @${resolvedMemberName} 已进入等待队列`
      : `已唤起 Soul 本体专家 @${resolvedMemberName}`;

    emitLocal({
      type: 'soul_spawn',
      kind: 'swarm',
      id: targetSwarmId,
      swarmId: targetSwarmId,
      memberName: resolvedMemberName,
      host: 'soul',
      member: addRes.member || null,
    });

    return {
      ok: true,
      swarmId: targetSwarmId,
      title: finalTitle,
      memberName: resolvedMemberName,
      host: 'soul',
      queued: Boolean(addRes.queued),
      message: msg,
      member: addRes.member || null,
      swarm: swarmMeta,
      template: swarmMeta?.template || null,
      protocol: swarmMeta?.protocol || null,
    };
  }

  async function spawnDualBatchTeam(options = {}) {
    if (readonly) {
      return { ok: false, status: 403, code: 'SOUL_READONLY', message: '只读模式下禁止发起双引擎联合作战' };
    }
    const taskGoal = String(options.goal ?? options.prompt ?? '').trim();
    if (!taskGoal) {
      return { ok: false, status: 400, code: 'EMPTY_GOAL', message: '双引擎联合作战目标 goal / prompt 不能为空' };
    }

    const DEFAULT_CLI_ROLES = ['coder', 'auditor', 'architect', 'researcher'];
    const DEFAULT_SOUL_ROLES = ['Soul 架构师', 'Soul 调研员', 'Soul 审计官', 'Soul 执行官'];

    let cliSpecs = [];
    if (Array.isArray(options.cliExperts)) {
      cliSpecs = options.cliExperts.slice(0, 8).map((item, idx) => {
        const obj = item && typeof item === 'object' ? item : {};
        return {
          name: obj.name ? String(obj.name).trim() : '',
          rolePreset: obj.rolePreset ? String(obj.rolePreset).trim() : DEFAULT_CLI_ROLES[idx % DEFAULT_CLI_ROLES.length],
          provider: obj.provider ? String(obj.provider).trim() : (options.provider || 'auto'),
          model: obj.model ? String(obj.model).trim() : (options.model || undefined),
          cwd: obj.cwd || obj.workspace || options.cwd || options.workspace || process.cwd(),
          prompt: obj.prompt ? String(obj.prompt).trim() : '',
          permissionPreset: obj.permissionPreset || undefined,
          reasoningEffort: obj.reasoningEffort || undefined,
        };
      });
    } else {
      const rawCliCount = options.cliCount === undefined || options.cliCount === null ? 1 : Number(options.cliCount);
      const cliCount = Number.isFinite(rawCliCount) ? Math.max(0, Math.min(4, Math.floor(rawCliCount))) : 1;
      for (let i = 0; i < cliCount; i++) {
        const rolePreset = DEFAULT_CLI_ROLES[i % DEFAULT_CLI_ROLES.length];
        cliSpecs.push({
          name: '',
          rolePreset,
          provider: options.provider || 'auto',
          model: options.model || undefined,
          cwd: options.cwd || options.workspace || process.cwd(),
          prompt: '',
        });
      }
    }

    let soulSpecs = [];
    if (Array.isArray(options.soulExperts)) {
      soulSpecs = options.soulExperts.slice(0, 8).map((item, idx) => {
        const obj = item && typeof item === 'object' ? item : {};
        return {
          memberName: obj.memberName || obj.name ? String(obj.memberName || obj.name).trim() : '',
          role: obj.role ? String(obj.role).trim() : DEFAULT_SOUL_ROLES[idx % DEFAULT_SOUL_ROLES.length],
          model: obj.model ? String(obj.model).trim() : (options.model || undefined),
          provider: obj.provider ? String(obj.provider).trim() : undefined,
          preset: obj.preset ? String(obj.preset).trim() : undefined,
          workspace: obj.workspace || obj.cwd || options.workspace || options.cwd || undefined,
          prompt: obj.prompt ? String(obj.prompt).trim() : '',
        };
      });
    } else {
      const rawSoulCount = options.soulCount === undefined || options.soulCount === null ? 1 : Number(options.soulCount);
      const soulCount = Number.isFinite(rawSoulCount) ? Math.max(0, Math.min(4, Math.floor(rawSoulCount))) : 1;
      for (let i = 0; i < soulCount; i++) {
        soulSpecs.push({
          memberName: '',
          role: DEFAULT_SOUL_ROLES[i % DEFAULT_SOUL_ROLES.length],
          model: options.model || undefined,
          workspace: options.workspace || options.cwd || undefined,
          prompt: '',
        });
      }
    }

    if (cliSpecs.length + soulSpecs.length < 1) {
      return { ok: false, status: 400, code: 'EMPTY_BATCH', message: '至少需要指定 1 名 CLI 专家或 Soul 本体专家' };
    }

    const sw = await ensureSwarmEngine();
    if (!sw) {
      return { ok: false, status: 503, code: 'SWARM_UNAVAILABLE', message: 'Swarm 引擎尚未就绪，无法发起双引擎联合作战' };
    }

    const reqSwarmId = options.swarmId ? String(options.swarmId).trim() : '';
    let targetSwarmId = reqSwarmId;
    let targetTitle = String(options.title || '').trim() || `双引擎群 · ${taskGoal.slice(0, 24)}`;

    if (targetSwarmId) {
      const mutableCheck = checkSwarmMutable(targetSwarmId);
      if (!mutableCheck.ok) {
        return mutableCheck;
      }
      targetTitle = mutableCheck.swarm.meta?.title || targetSwarmId;
    } else {
      const created = await sw.createSwarm({
        title: targetTitle,
        owner: String(options.owner || 'lead').trim() || 'lead',
      });
      if (!created || !created.ok) {
        return {
          ok: false,
          status: 400,
          code: (created && created.code) || 'SWARM_CREATE_FAILED',
          message: (created && created.message) || '创建双引擎联合作战群失败',
        };
      }
      targetSwarmId = created.swarmId;
      targetTitle = created.meta?.title || targetTitle;
      if (typeof sw.post === 'function') {
        try {
          await sw.post(targetSwarmId, {
            agent: 'system',
            channel: 'general',
            kind: 'system',
            text: `已发起双引擎联合作战：CLI 侧 ${cliSpecs.length} 名 + Soul 本体侧 ${soulSpecs.length} 名专家正在入群`,
            meta: { event: 'dual_spawn_init', cliPlanned: cliSpecs.length, soulPlanned: soulSpecs.length },
            autoWake: false,
          });
        } catch {}
      }
    }

    const cx = getCodexEngine();
    const codexAgents = [];
    const soulMembers = [];
    const errors = [];

    const cliPromises = cliSpecs.map(async (spec, idx) => {
      if (!cx || typeof cx.spawnAgent !== 'function') {
        errors.push({ side: 'cli', index: idx, rolePreset: spec.rolePreset, code: 'CODEX_UNAVAILABLE', error: 'Codex CLI 引擎尚未就绪' });
        return;
      }
      try {
        const rolePrompt = spec.prompt
          ? spec.prompt
          : `${taskGoal}\n\n[双引擎联合作战 · CLI 侧分工 #${idx + 1} (${spec.rolePreset})] 请在工作区中专注完成你负责的分析/实现/验证任务，并输出清晰可核验的结论。`;
        const agent = cx.spawnAgent({
          name: spec.name || `[CLI·${spec.rolePreset}] ${taskGoal.slice(0, 18)}`,
          rolePreset: spec.rolePreset,
          provider: spec.provider || 'auto',
          model: spec.model,
          cwd: spec.cwd,
          prompt: rolePrompt,
          ...(spec.permissionPreset ? { permissionPreset: spec.permissionPreset } : {}),
          ...(spec.reasoningEffort ? { reasoningEffort: spec.reasoningEffort } : {}),
        });
        linkCodexToSwarm(targetSwarmId, agent.id);
        codexAgents.push(agent);
        if (typeof sw.post === 'function') {
          try {
            await sw.post(targetSwarmId, {
              agent: 'system',
              channel: 'general',
              kind: 'system',
              text: `CLI 专家 ${agent.name} 已加入群聊（池: ${agent.provider}，角色: ${agent.rolePreset || spec.rolePreset}，id: ${agent.id}）`,
              meta: { event: 'cli_joined', agentId: agent.id, provider: agent.provider, rolePreset: agent.rolePreset || spec.rolePreset },
              autoWake: false,
            });
          } catch {}
        }
      } catch (err) {
        errors.push({
          side: 'cli',
          index: idx,
          rolePreset: spec.rolePreset,
          code: err?.code || 'CLI_SPAWN_FAILED',
          error: String((err && err.message) || err),
        });
      }
    });

    const soulPromises = soulSpecs.map(async (spec, idx) => {
      try {
        const soulPrompt = spec.prompt
          ? spec.prompt
          : `${taskGoal}\n\n[双引擎联合作战 · Soul 本体侧分工 #${idx + 1} (${spec.role})] 请结合 ECHO 记忆与当前项目上下文给出深度分析、风险点与可执行建议。`;
        const res = await spawnSoulTeamMember({
          swarmId: targetSwarmId,
          title: targetTitle,
          memberName: spec.memberName || undefined,
          role: spec.role,
          prompt: soulPrompt,
          model: spec.model,
          provider: spec.provider,
          preset: spec.preset,
          workspace: spec.workspace,
        });
        if (res && res.ok) {
          soulMembers.push({
            memberName: res.memberName,
            role: spec.role,
            host: 'soul',
            queued: Boolean(res.queued),
            member: res.member || null,
          });
        } else {
          errors.push({
            side: 'soul',
            index: idx,
            role: spec.role,
            code: (res && res.code) || 'SOUL_SPAWN_FAILED',
            error: (res && res.message) || 'Soul 分身唤起失败',
          });
        }
      } catch (err) {
        errors.push({
          side: 'soul',
          index: idx,
          role: spec.role,
          code: err?.code || 'SOUL_SPAWN_FAILED',
          error: String((err && err.message) || err),
        });
      }
    });

    await Promise.allSettled([...cliPromises, ...soulPromises]);

    if (codexAgents.length === 0 && soulMembers.length === 0) {
      return {
        ok: false,
        status: 500,
        code: 'DUAL_SPAWN_ALL_FAILED',
        swarmId: targetSwarmId,
        title: targetTitle,
        cliCount: 0,
        soulCount: 0,
        codexAgents: [],
        soulMembers: [],
        errors,
        message: '双引擎批量唤起全部失败，请查看 errors 详情',
      };
    }

    emitLocal({
      type: 'dual_spawn',
      kind: 'swarm',
      id: targetSwarmId,
      swarmId: targetSwarmId,
      cliCount: codexAgents.length,
      soulCount: soulMembers.length,
    });

    return {
      ok: true,
      swarmId: targetSwarmId,
      title: targetTitle,
      cliCount: codexAgents.length,
      soulCount: soulMembers.length,
      codexAgents,
      soulMembers,
      errors,
      message: `双引擎联合作战已就位：CLI 侧 ${codexAgents.length} 名 + Soul 本体侧 ${soulMembers.length} 名专家已入群`,
    };
  }

  function buildCommitteeToSwarmMap(cm) {
    const bySwarmId = new Map();
    if (!cm || !cm.state || !cm.state.committees) return bySwarmId;
    for (const c of Object.values(cm.state.committees)) {
      if (c && c.swarmId && c.committeeId) {
        bySwarmId.set(c.swarmId, c);
      }
    }
    return bySwarmId;
  }

  /**
   * 统一判定指定 Swarm 是否受委员会 C1/C2/C3 密封或去匿名化约束（fail-closed）。
   */
  function getCommitteeRestrictionForSwarm(cm, sw, swarmId) {
    const swInst = sw && typeof sw.getSwarm === 'function' ? sw.getSwarm(swarmId) : null;
    const extraCid = swInst && swInst.meta && swInst.meta.extra && swInst.meta.extra.committeeId
      ? String(swInst.meta.extra.committeeId)
      : null;
    let committee = null;
    if (cm && cm.state && cm.state.committees) {
      if (extraCid && cm.state.committees[extraCid]) {
        committee = cm.state.committees[extraCid];
      } else {
        for (const c of Object.values(cm.state.committees)) {
          if (c && c.swarmId === swarmId) {
            committee = c;
            break;
          }
        }
      }
    }
    if (!committee && !extraCid) {
      return { linked: false, restricted: false, sealed: false, identityRevealed: true, committeeId: null, phase: null };
    }
    if (!committee) {
      return { linked: true, restricted: true, sealed: true, identityRevealed: false, committeeId: extraCid, phase: 'SEALED' };
    }
    const phase = String(committee.phase || 'OPEN');
    const sealed = isSealedPhase(phase);
    const identityRevealed = isIdentityRevealed(phase);
    return {
      linked: true,
      restricted: sealed || !identityRevealed,
      sealed,
      identityRevealed,
      committeeId: committee.committeeId,
      phase,
    };
  }

  function buildSwarmInstanceItem(s, restriction = null) {
    const restricted = Boolean(restriction && restriction.restricted);
    const membersCount = Number(s.membersCount) || 0;
    const workingCount = Number(s.workingCount) || 0;
    const waitingCount = Number(s.waitingCount) || 0;
    const queuedCount = Number(s.queuedCount) || 0;
    const openAttentions = Number(s.openAttentions) || 0;
    const linkedAgents = restricted ? [] : getLinkedCodexAgents(s.id);
    const lastMessagePreview = restricted ? '' : buildSwarmLastMessagePreview(s.id, s, linkedAgents);
    return {
      kind: 'swarm',
      id: s.id,
      title: s.title || s.id,
      status: s.status || 'active',
      phase: restriction ? restriction.phase : null,
      sealed: Boolean(restriction && restriction.sealed),
      identityRevealed: restriction ? Boolean(restriction.identityRevealed) : true,
      ...(restricted ? { committeeSealed: true } : {}),
      owner: restricted ? null : (s.owner || null),
      membersCount,
      totalMembersCount: Number(s.totalMembersCount ?? membersCount) || membersCount,
      workingCount,
      waitingCount,
      queuedCount,
      openAttentions,
      linkedCodexCount: linkedAgents.length,
      lastMessagePreview,
      boardSeq: Number(s.boardSeq) || 0,
      swarmId: s.id,
      linkedCommitteeId: (restriction && restriction.committeeId) || null,
      template: restricted ? null : (s.template || null),
      protocol: restricted ? null : (s.protocol || null),
      planSummary: restricted ? null : (s.planSummary || null),
      dagSummary: null,
      elapsedMs: Number(s.elapsedMs) || safeElapsedMs(s.createdAt, s.terminatedAt),
      createdAt: s.createdAt || null,
      updatedAt: s.updatedAt || s.createdAt || null,
      workers: restricted
        ? projectRestrictedWorkers(s.workers, restriction.sealed)
        : (Array.isArray(s.workers) ? s.workers : []),
    };
  }

  function buildCommitteeInstanceItem(c, sw) {
    const now = Date.now();
    const sealed = isSealedPhase(c.phase);
    const identityRevealed = isIdentityRevealed(c.phase);
    let swStatus = null;
    if (sw && c.swarmId && typeof sw.getStatus === 'function') {
      try {
        const st = sw.getStatus(c.swarmId, { includeKilled: false, includeAcked: false, recentBoard: 0 });
        if (st && st.ok) swStatus = st;
      } catch {}
    }
    const activeSwMembers = swStatus?.counts?.activeMembers ?? 0;
    const workingCount = swStatus?.counts?.working ?? 0;
    const queuedCount = swStatus?.counts?.queued ?? 0;
    const openAttentions = swStatus?.counts?.openAttentions ?? 0;
    const membersCount = Math.max(Number(c.memberCount) || 0, activeSwMembers);
    const endAt = c.phase === 'CLOSED' ? (c.updatedAt || null) : null;

    return {
      kind: 'committee',
      id: c.committeeId,
      title: c.topic || c.committeeId,
      status: normalizeCommitteeStatus(c.phase),
      phase: c.phase || 'OPEN',
      sealed,
      identityRevealed,
      deliberationMode: c.deliberationMode || 'blind_only',
      acceptanceProfile: c.acceptanceProfile || 'standard',
      chair: c.chair ? { id: c.chair.id, host: c.chair.host, model: c.chair.model || null } : null,
      membersCount,
      workingCount,
      waitingCount: Math.max(0, activeSwMembers - workingCount),
      queuedCount,
      openAttentions,
      unreadChairNotices: Number(c.unreadChairNotices) || 0,
      swarmId: c.swarmId || null,
      linkedCommitteeId: null,
      dagSummary: c.dag || null,
      deliberationRound: Number(c.deliberationRound) || 0,
      discussionRound: Number(c.discussionRound) || 0,
      deliberationOutcome: sealed ? null : (c.deliberationOutcome || null),
      auditVerdict: sealed ? null : (c.auditVerdict || null),
      elapsedMs: safeElapsedMs(c.createdAt, endAt, now),
      createdAt: c.createdAt || null,
      updatedAt: c.updatedAt || c.createdAt || null,
    };
  }

  function buildCodexInstanceItem(a) {
    const running = a.status === 'running';
    return {
      kind: 'codex',
      id: a.id,
      title: a.name || a.id,
      status: a.status || 'done',
      phase: a.phase || null,
      activeMembers: running ? 1 : 0,
      totalMembers: 1,
      membersCount: 1,
      workingCount: running ? 1 : 0,
      waitingCount: 0,
      queuedCount: 0,
      openAttentions: a.stallWarning ? 1 : 0,
      elapsedMs: Number(a.durationMs) || 0,
      createdAt: a.startedAt ? new Date(a.startedAt).toISOString() : null,
      updatedAt: (a.finishedAt || a.startedAt) ? new Date(a.finishedAt || a.startedAt).toISOString() : null,
      meta: {
        provider: a.provider,
        rolePreset: a.rolePreset || null,
        model: a.model || 'config-default',
        phase: a.phase || null,
        costCny: Number(a.costCny) || 0,
        savedCny: Number(a.savedCny) || 0,
      },
    };
  }

  function buildDefaultCodexPool() {
    const pricing = getDeepSeekPricingStatus();
    return {
      available: false,
      codexBinaryFound: false,
      routingMode: 'smart',
      autoThresholdPct: 98,
      providers: {
        official: { ready: false, coolingDown: false, runs: 0, active: 0, costCny: 0, savedCny: 0 },
        ssll: { ready: false, runs: 0, active: 0, costCny: 0, savedCny: 0 },
        deepseek: { ready: false, runs: 0, active: 0, costCny: 0, savedCny: 0 },
      },
      officialQuota: {
        used5hPct: null,
        used7dPct: null,
        cooldownUntil: null,
      },
      deepseekPricing: {
        tier: pricing.tier,
        multiplier: pricing.multiplier,
        label: pricing.label,
        nextSwitchText: pricing.nextSwitchText,
      },
      totals: {
        totalAgents: 0,
        runningAgents: 0,
        totalTokens: 0,
        totalCostCny: 0,
        totalSavedCny: 0,
      },
    };
  }

  async function listInstances({ kind = null, status = null, includeLinkedSwarms = true } = {}) {
    await ensureReady();
    const sw = getSwarm();
    const cm = getCommittee();
    const cx = getCodexEngine();
    const normKind = kind ? String(kind).trim().toLowerCase() : null;
    const normStatus = status ? String(status).trim().toLowerCase() : null;

    const out = [];

    if ((!normKind || normKind === 'committee') && cm && typeof cm.overview === 'function') {
      const ov = cm.overview();
      const list = Array.isArray(ov && ov.committees) ? ov.committees : [];
      for (const c of list) {
        out.push(buildCommitteeInstanceItem(c, sw));
      }
    }

    if ((!normKind || normKind === 'swarm') && sw) {
      const list = typeof sw.listSwarmsDetailed === 'function'
        ? sw.listSwarmsDetailed()
        : (typeof sw.listSwarms === 'function' ? sw.listSwarms() : []);
      for (const s of list) {
        const restriction = getCommitteeRestrictionForSwarm(cm, sw, s.id);
        if (!includeLinkedSwarms && restriction.linked) continue;
        out.push(buildSwarmInstanceItem(s, restriction));
      }
    }

    if ((!normKind || normKind === 'codex') && cx && typeof cx.listAgents === 'function') {
      for (const a of cx.listAgents()) {
        out.push(buildCodexInstanceItem(a));
      }
    }

    const filtered = normStatus
      ? out.filter((item) => {
        const st = String(item.status || '').toLowerCase();
        const ph = String(item.phase || '').toLowerCase();
        if (normStatus === 'active') {
          if (item.kind === 'swarm') return st === 'active';
          if (item.kind === 'codex') return st === 'running';
          return isCommitteeActivePhase(item.phase);
        }
        return st === normStatus || ph === normStatus;
      })
      : out;

    filtered.sort((a, b) => String(b.updatedAt || b.createdAt || '').localeCompare(String(a.updatedAt || a.createdAt || '')));
    return {
      ok: true,
      count: filtered.length,
      instances: filtered,
    };
  }

  async function overview() {
    await ensureReady();
    const sw = getSwarm();
    const cm = getCommittee();
    const cx = getCodexEngine();

    const hosts = sw && typeof sw.adapterCapabilities === 'function'
      ? sw.adapterCapabilities()
      : null;

    const swarmsRaw = sw
      ? (typeof sw.listSwarmsDetailed === 'function' ? sw.listSwarmsDetailed() : sw.listSwarms())
      : [];
    const committeesRaw = cm && typeof cm.overview === 'function'
      ? ((cm.overview() || {}).committees || [])
      : [];

    const swarmItems = swarmsRaw.map((s) => buildSwarmInstanceItem(s, getCommitteeRestrictionForSwarm(cm, sw, s.id)));
    const committeeItems = committeesRaw.map((c) => buildCommitteeInstanceItem(c, sw));

    let onlineMembers = 0;
    let workingMembers = 0;
    let waitingMembers = 0;
    let queuedMembers = 0;
    const openAttentionsList = [];

    for (const s of swarmsRaw) {
      onlineMembers += Number(s.membersCount) || 0;
      workingMembers += Number(s.workingCount) || 0;
      waitingMembers += Number(s.waitingCount) || 0;
      queuedMembers += Number(s.queuedCount) || 0;

      if (sw && typeof sw.getStatus === 'function') {
        try {
          const st = sw.getStatus(s.id, { includeKilled: false, includeAcked: false, recentBoard: 0 });
          const restriction = getCommitteeRestrictionForSwarm(cm, sw, s.id);
          if (st && st.ok && Array.isArray(st.attentions)) {
            for (const att of st.attentions) {
              if (restriction.restricted) {
                openAttentionsList.push({
                  id: att.id,
                  kind: 'committee',
                  instanceId: restriction.committeeId || s.id,
                  swarmId: s.id,
                  attentionKind: att.kind || 'fyi',
                  severity: att.severity || 'info',
                  count: Number(att.occurrences ?? att.count) || 1,
                  at: att.lastSeenAt || att.createdAt || null,
                  sealed: true,
                });
              } else {
                openAttentionsList.push({
                  id: att.id,
                  kind: restriction.linked ? 'committee' : 'swarm',
                  instanceId: restriction.committeeId || s.id,
                  swarmId: s.id,
                  attentionKind: att.kind || 'fyi',
                  severity: att.severity || 'info',
                  agent: att.agent || null,
                  parent: att.parent || null,
                  summary: String(att.summary || '').slice(0, 280),
                  count: Number(att.occurrences ?? att.count) || 1,
                  at: att.lastSeenAt || att.createdAt || null,
                });
              }
            }
          }
        } catch {}
      }
    }

    const activeDagWaves = [];
    let dagNodesTotal = 0;
    let dagNodesRunning = 0;
    let dagNodesVerified = 0;

    for (const c of committeesRaw) {
      if (!c.dag) continue;
      const counts = c.dag.counts || {};
      const total = Number(c.dag.total) || 0;
      const running = Number(counts.running) || 0;
      const ready = Number(counts.ready) || 0;
      const verified = Number(counts.verified) || 0;
      const submitted = Number(counts.submitted) || 0;
      const blocked = Number(counts.blocked) || 0;

      dagNodesTotal += total;
      dagNodesRunning += running;
      dagNodesVerified += verified;

      if (isCommitteeActivePhase(c.phase) && total > 0) {
        let activeNodes = [];
        try {
          const st = cm.getStatus(c.committeeId, { redactSealed: true });
          if (st && st.ok && st.dag && Array.isArray(st.dag.nodes)) {
            activeNodes = st.dag.nodes
              .filter((n) => ['ready', 'running', 'submitted', 'blocked'].includes(n.status))
              .slice(0, 12)
              .map((n) => ({
                id: n.id,
                title: n.title || n.id,
                status: n.status,
                owner: n.owner || null,
                assignedEngineer: n.assignedEngineer || null,
                supervisionState: n.supervisionState || null,
              }));
          }
        } catch {}
        activeDagWaves.push({
          committeeId: c.committeeId,
          swarmId: c.swarmId || null,
          title: c.topic || c.committeeId,
          phase: c.phase,
          total,
          running,
          ready,
          submitted,
          verified,
          blocked,
          allVerified: Boolean(c.dag.allVerified),
          activeNodes,
        });
      }
    }

    openAttentionsList.sort((a, b) => String(b.at || '').localeCompare(String(a.at || '')));

    const activeSwarmCount = swarmItems.filter((s) => s.status === 'active').length;
    const activeCommitteeCount = committeeItems.filter((c) => isCommitteeActivePhase(c.phase)).length;
    const codexPool = cx && typeof cx.getPoolStatus === 'function'
      ? cx.getPoolStatus()
      : buildDefaultCodexPool();
    const codexAgents = cx && typeof cx.listAgents === 'function' ? cx.listAgents() : [];
    const codexItems = codexAgents.map(buildCodexInstanceItem);
    const codexTotal = Number(codexPool.totals?.totalAgents) || codexItems.length;
    const codexRunning = Number(codexPool.totals?.runningAgents) || codexItems.filter((x) => x.status === 'running').length;
    const codexSavedCny = Number(codexPool.totals?.totalSavedCny) || 0;
    const codexReady = Boolean(cx && (typeof cx.isAvailable === 'function' ? cx.isAvailable() : true));

    const instances = [...committeeItems, ...swarmItems, ...codexItems].sort((a, b) =>
      String(b.updatedAt || b.createdAt || '').localeCompare(String(a.updatedAt || a.createdAt || ''))
    );

    return {
      ok: true,
      generatedAt: nowIso(),
      engines: {
        swarmReady: Boolean(sw),
        committeeReady: Boolean(cm),
        codexReady,
        sharedWithPluginHost: {
          swarm: Boolean(sw && resolvePluginService('swarm') === sw),
          committee: Boolean(cm && resolvePluginService('committee') === cm),
        },
      },
      hosts,
      codexPool,
      summary: {
        totalInstances: instances.length,
        activeInstances: activeSwarmCount + activeCommitteeCount + codexRunning,
        swarmCount: swarmItems.length,
        activeSwarmCount,
        committeeCount: committeeItems.length,
        activeCommitteeCount,
        codexTotal,
        codexRunning,
        codexSavedCny,
        onlineMembers,
        workingMembers,
        waitingMembers,
        queuedMembers,
        openAttentions: openAttentionsList.length,
        activeDagWaves: activeDagWaves.length,
        dagNodesTotal,
        dagNodesRunning,
        dagNodesVerified,
      },
      activeDagWaves,
      openAttentions: openAttentionsList.slice(0, 50),
      instances,
    };
  }

  async function getInstanceDetail(kind, id, opts = {}) {
    await ensureReady();
    const normKind = String(kind || '').trim().toLowerCase();
    const normId = String(id || '').trim();
    if (!TEAM_KINDS.includes(normKind)) {
      return { ok: false, status: 400, code: 'INVALID_KIND', message: 'kind 必须为 swarm、committee 或 codex' };
    }
    if (!normId) {
      return { ok: false, status: 400, code: 'BAD_ID', message: '缺少团队实例 id' };
    }

    const includeKilled = opts.includeKilled !== false;
    const includeAcked = Boolean(opts.includeAcked);
    const recentBoard = Math.max(1, Math.min(200, Number(opts.recentBoard) || 50));
    const logLimit = Math.max(1, Math.min(100, Number(opts.logLimit) || 25));

    const sw = getSwarm();
    const cm = getCommittee();
    const cx = getCodexEngine();

    if (normKind === 'codex') {
      if (!cx) return { ok: false, status: 503, code: 'CODEX_UNAVAILABLE', message: 'Codex 引擎尚未就绪' };
      const agent = cx.getAgent(normId);
      if (!agent) {
        return { ok: false, status: 404, code: 'CODEX_AGENT_NOT_FOUND', message: '找不到指定的 Codex 专家实例' };
      }
      return {
        ok: true,
        kind: 'codex',
        id: agent.id,
        title: agent.name,
        status: agent.status,
        phase: agent.phase,
        elapsedMs: agent.durationMs,
        createdAt: agent.startedAt ? new Date(agent.startedAt).toISOString() : null,
        updatedAt: (agent.finishedAt || agent.startedAt) ? new Date(agent.finishedAt || agent.startedAt).toISOString() : null,
        agent,
        instance: agent,
        meta: {
          provider: agent.provider,
          rolePreset: agent.rolePreset,
          model: agent.model,
          phase: agent.phase,
          costCny: agent.costCny,
          savedCny: agent.savedCny,
        },
      };
    }

    if (normKind === 'swarm') {
      if (!sw) return { ok: false, status: 503, code: 'SWARM_UNAVAILABLE', message: 'Swarm 引擎尚未就绪' };
      let detail = null;
      if (typeof sw.getSwarmDetail === 'function') {
        detail = sw.getSwarmDetail(normId, { includeKilled, includeAcked, recentBoard, logLimit });
      } else if (typeof sw.getStatus === 'function') {
        // 兼容旧版 soul-swarm 插件（无 getSwarmDetail）：安全退回 getStatus 并构造 workers/board 视图
        const base = sw.getStatus(normId, { includeKilled, includeAcked, recentBoard });
        if (base && base.ok) {
          const rosterList = Array.isArray(base.roster) ? base.roster : [];
          const boardList = Array.isArray(base.recentBoard) ? base.recentBoard : [];
          detail = {
            ...base,
            elapsedMs: safeElapsedMs(base.swarm?.createdAt, base.swarm?.terminatedAt),
            board: boardList,
            workers: rosterList.map((m) => ({
              ...m,
              logs: boardList.filter((e) => e && e.agent === m.name).slice(-logLimit),
            })),
          };
        } else {
          detail = base;
        }
      }
      if (!detail || !detail.ok) {
        return {
          ok: false,
          status: detail && detail.code === 'SWARM_NOT_FOUND' ? 404 : 400,
          code: (detail && detail.code) || 'SWARM_NOT_FOUND',
          message: (detail && detail.message) || '找不到指定的 Swarm 实例',
        };
      }
      const restriction = getCommitteeRestrictionForSwarm(cm, sw, normId);

      // H3 硬红线：若该 Swarm 关联了一个仍处于未封轮或未揭示身份状态的委员会，强制返回白名单脱敏视图！
      if (restriction.restricted) {
        const safeWorkers = projectRestrictedWorkers(detail.workers, restriction.sealed);
        const safeBoard = (Array.isArray(detail.board || detail.recentBoard) ? (detail.board || detail.recentBoard) : []).map((e) => ({
          seq: e.seq ?? null,
          time: e.time || e.at || null,
          channel: e.channel || null,
          kind: e.kind || null,
          sealed: true,
        }));
        const safeAttentions = (Array.isArray(detail.attentions) ? detail.attentions : []).map((a) => ({
          id: a.id,
          kind: a.kind || null,
          at: a.createdAt || a.lastSeenAt || null,
          acked: Boolean(a.acked),
          sealed: true,
        }));
        return {
          ok: true,
          kind: 'swarm',
          id: normId,
          title: detail.swarm?.title || normId,
          status: detail.swarm?.status || 'active',
          phase: restriction.phase,
          sealed: restriction.sealed,
          identityRevealed: restriction.identityRevealed,
          committeeSealed: true,
          swarmId: normId,
          linkedCommitteeId: restriction.committeeId,
          elapsedMs: detail.elapsedMs || 0,
          createdAt: detail.swarm?.createdAt || null,
          updatedAt: detail.swarm?.updatedAt || detail.swarm?.createdAt || null,
          counts: detail.counts || null,
          hosts: detail.hosts || null,
          workers: safeWorkers,
          roster: safeWorkers,
          queuedMembers: Array.isArray(detail.queuedMembers)
            ? detail.queuedMembers.map((q, idx) => ({ key: `queued-${idx + 1}`, role: q.role || null, tier: q.tier ?? null, status: 'queued', sealed: true }))
            : [],
          linkedCodexAgents: [],
          linkedCodexCount: 0,
          dag: null,
          board: safeBoard,
          messages: safeBoard,
          attentions: safeAttentions,
          channels: (detail.channels || []).map((c) => ({ channel: c.channel || c.name, count: c.count || 0, lastSeq: c.lastSeq || 0, archived: Boolean(c.archived) })),
          plan: null,
          recentLogs: [],
          instance: detail.swarm ? {
            id: detail.swarm.id,
            title: detail.swarm.title,
            status: detail.swarm.status,
            createdAt: detail.swarm.createdAt,
            updatedAt: detail.swarm.updatedAt,
          } : null,
        };
      }

      const board = Array.isArray(detail.board) ? detail.board : (detail.recentBoard || []);
      const workers = enrichSwarmWorkersWithLastMessage(Array.isArray(detail.workers) ? detail.workers : [], board);
      const linkedCodexAgents = getLinkedCodexAgents(normId);
      const recentLogs = extractRecentLogs(workers, board, logLimit * 2);

      return {
        ok: true,
        kind: 'swarm',
        id: normId,
        title: detail.swarm?.title || normId,
        status: detail.swarm?.status || 'active',
        phase: restriction.phase,
        sealed: false,
        identityRevealed: true,
        swarmId: normId,
        linkedCommitteeId: restriction.committeeId,
        elapsedMs: detail.elapsedMs || 0,
        createdAt: detail.swarm?.createdAt || null,
        updatedAt: detail.swarm?.updatedAt || detail.swarm?.createdAt || null,
        counts: detail.counts || null,
        hosts: detail.hosts || null,
        workers,
        roster: detail.roster || [],
        queuedMembers: detail.queuedMembers || [],
        linkedCodexAgents,
        linkedCodexCount: linkedCodexAgents.length,
        dag: null,
        board,
        messages: board,
        attentions: detail.attentions || [],
        channels: detail.channels || [],
        plan: detail.plan || null,
        protocol: detail.protocol || null,
        template: detail.template || null,
        recentLogs,
        instance: detail.swarm || null,
      };
    }

    // kind === 'committee'
    if (!cm) return { ok: false, status: 503, code: 'COMMITTEE_UNAVAILABLE', message: 'Committee 引擎尚未就绪' };
    const statusView = cm.getStatus(normId, { redactSealed: true });
    if (!statusView || !statusView.ok) {
      return {
        ok: false,
        status: statusView && statusView.code === 'COMMITTEE_NOT_FOUND' ? 404 : 400,
        code: (statusView && statusView.code) || 'COMMITTEE_NOT_FOUND',
        message: (statusView && statusView.message) || '找不到指定的 Committee 实例',
      };
    }

    const sealed = Boolean(statusView.sealed);
    const identityRevealed = Boolean(statusView.identityRevealed);
    const restricted = sealed || !identityRevealed;
    const endAt = statusView.phase === 'CLOSED' ? (statusView.updatedAt || null) : null;

    // H3 硬红线：在 sealed || !identityRevealed 期间严禁调 sw.getSwarmDetail，严格仅从 redact.mjs 的白名单投影 statusView.swarm 映射！
    let workersView = [];
    let rosterView = [];
    let boardView = [];
    let attentionsView = [];
    let recentLogsView = [];
    let countsView = (statusView.swarm && statusView.swarm.counts) || {
      activeMembers: (statusView.members || []).length,
      working: 0,
      queued: 0,
      boardSeq: 0,
      openAttentions: 0,
    };
    let hostsView = (statusView.swarm && statusView.swarm.hosts) || null;

    if (restricted) {
      const safeSessions = projectCommitteeSessionsFromStatus(statusView);
      workersView = safeSessions;
      rosterView = safeSessions;
      // H3 硬红线：只要 sealed || !identityRevealed，board 与 attentions 均强制剥离 text / summary / agent，防止 @rev-<memberId> 或封轮公示泄露真实身份
      boardView = (Array.isArray(statusView.swarm?.board) ? statusView.swarm.board : []).map((e) => ({
        seq: e.seq ?? null,
        channel: e.channel || null,
        kind: e.kind || null,
        at: e.at || e.time || null,
        sealed: true,
      }));
      attentionsView = (Array.isArray(statusView.swarm?.attentions) ? statusView.swarm.attentions : []).map((a) => ({
        id: a.id,
        kind: a.kind || null,
        at: a.at || a.createdAt || null,
        acked: Boolean(a.acked),
        sealed: true,
      }));
      recentLogsView = [];
    } else {
      let swDetail = null;
      if (sw && statusView.swarmId && typeof sw.getSwarmDetail === 'function') {
        try {
          const sd = sw.getSwarmDetail(statusView.swarmId, { includeKilled, includeAcked, recentBoard, logLimit });
          if (sd && sd.ok) swDetail = sd;
        } catch {}
      }
      boardView = (swDetail && (swDetail.board || swDetail.recentBoard)) || (statusView.swarm && statusView.swarm.recentBoard) || [];
      workersView = enrichSwarmWorkersWithLastMessage((swDetail && swDetail.workers) || [], boardView);
      rosterView = (swDetail && swDetail.roster) || (statusView.swarm && statusView.swarm.roster) || [];
      attentionsView = (swDetail && swDetail.attentions) || (statusView.swarm && statusView.swarm.attentions) || [];
      recentLogsView = extractRecentLogs(workersView, boardView, logLimit * 2);
      if (swDetail && swDetail.counts) countsView = swDetail.counts;
      if (swDetail && swDetail.hosts) hostsView = swDetail.hosts;
    }

    return {
      ok: true,
      kind: 'committee',
      id: statusView.committeeId,
      title: statusView.topic || statusView.committeeId,
      status: normalizeCommitteeStatus(statusView.phase),
      phase: statusView.phase,
      sealed,
      identityRevealed,
      deliberationMode: statusView.deliberationMode || 'blind_only',
      acceptanceProfile: statusView.acceptanceProfile || 'standard',
      swarmId: statusView.swarmId || null,
      elapsedMs: safeElapsedMs(statusView.createdAt, endAt),
      createdAt: statusView.createdAt || null,
      updatedAt: statusView.updatedAt || statusView.createdAt || null,
      chair: statusView.chair || null,
      counts: countsView,
      hosts: hostsView,
      workers: workersView,
      roster: rosterView,
      members: statusView.members || [],
      dag: statusView.dag || null,
      board: boardView,
      messages: boardView,
      attentions: attentionsView,
      recentLogs: recentLogsView,
      deliberation: restricted ? anonymizePhaseSlice(statusView.deliberation) : (statusView.deliberation || null),
      discussion: restricted ? anonymizePhaseSlice(statusView.discussion) : (statusView.discussion || null),
      acceptance: restricted ? anonymizePhaseSlice(statusView.acceptance) : (statusView.acceptance || null),
      audit: statusView.audit || null,
      finalAnalysis: statusView.finalAnalysis || null,
      phaseHistory: statusView.phaseHistory || [],
      chairInbox: identityRevealed ? (statusView.chairInbox || []) : [],
      instance: {
        committeeId: statusView.committeeId,
        swarmId: statusView.swarmId,
        topic: statusView.topic,
        question: statusView.question,
        phase: statusView.phase,
        sealed,
        identityRevealed,
        deliberationMode: statusView.deliberationMode,
        acceptanceProfile: statusView.acceptanceProfile,
      },
    };
  }

  async function steerInstance(kind, id, body = {}) {
    if (readonly) {
      return { ok: false, status: 403, code: 'SOUL_READONLY', message: '只读模式下禁止发送团队纠偏指令' };
    }
    await ensureReady();
    const normKind = String(kind || '').trim().toLowerCase();
    const normId = String(id || '').trim();
    if (!TEAM_KINDS.includes(normKind)) {
      return { ok: false, status: 400, code: 'INVALID_KIND', message: 'kind 必须为 swarm、committee 或 codex' };
    }
    const text = String(body.text ?? body.message ?? '').trim().slice(0, 4000);
    if (!text) {
      return { ok: false, status: 400, code: 'EMPTY_TEXT', message: '纠偏指令 text 不能为空' };
    }

    const sw = getSwarm();
    const cm = getCommittee();
    const cx = getCodexEngine();

    if (normKind === 'codex') {
      if (!cx) return { ok: false, status: 503, code: 'CODEX_UNAVAILABLE', message: 'Codex 引擎尚未就绪' };
      try {
        const agent = cx.steerAgent(normId, text);
        emitLocal({ type: 'steer', kind: 'codex', id: normId, text, agent });
        return { ok: true, kind: 'codex', id: agent.id, agent };
      } catch (e) {
        return {
          ok: false,
          status: e?.status || 400,
          code: e?.code || 'CODEX_STEER_FAILED',
          message: String(e?.message || e),
        };
      }
    }

    if (normKind === 'swarm') {
      if (!sw) return { ok: false, status: 503, code: 'SWARM_UNAVAILABLE', message: 'Swarm 引擎尚未就绪' };

      const targetCodexId = body.targetCodexId ? String(body.targetCodexId).trim() : '';
      if (targetCodexId) {
        const linkedSet = dualLinks.get(normId);
        if (!linkedSet || !linkedSet.has(targetCodexId)) {
          return {
            ok: false,
            status: 404,
            code: 'CODEX_NOT_IN_SWARM',
            message: `CLI 专家 ${targetCodexId} 未绑定到群聊 ${normId}，拒绝跨群追问`,
          };
        }
        if (!cx || typeof cx.steerAgent !== 'function') {
          return { ok: false, status: 503, code: 'CODEX_UNAVAILABLE', message: 'Codex 引擎尚未就绪，无法定向追问 CLI 专家' };
        }
        try {
          const agent = cx.steerAgent(targetCodexId, text);
          emitLocal({ type: 'steer', kind: 'swarm', id: normId, routed: 'codex', targetCodexId, text, agent });
          return { ok: true, kind: 'swarm', id: normId, routed: 'codex', targetCodexId, agent };
        } catch (e) {
          return {
            ok: false,
            status: e?.status || 400,
            code: e?.code || 'CODEX_STEER_FAILED',
            message: String(e?.message || e),
          };
        }
      }

      const r = await sw.steerControl(normId, {
        target: body.target || body.worker || body.member || null,
        broadcast: Boolean(body.broadcast),
        text,
        channel: body.channel || 'general',
        sender: body.sender || body.actor || 'team-mission-control',
        wake: body.wake !== false && body.autoWake !== false,
      });
      if (!r.ok) {
        const status = r.code === 'SWARM_NOT_FOUND' || r.code === 'MEMBER_NOT_FOUND' ? 404 : 400;
        return { ...r, status };
      }

      const linkedAgents = Boolean(body.broadcast) ? getLinkedCodexAgents(normId) : [];
      if (Boolean(body.broadcast) && linkedAgents.length > 0 && cx && typeof cx.steerAgent === 'function') {
        let codexSteeredCount = 0;
        const codexSteeredIds = [];
        const codexSteerErrors = [];
        for (const a of linkedAgents) {
          if (!a || a.status === 'stopped' || a.status === 'killed') continue;
          try {
            cx.steerAgent(a.id, text);
            codexSteeredCount += 1;
            codexSteeredIds.push(a.id);
          } catch (err) {
            codexSteerErrors.push({ agentId: a.id, error: String((err && err.message) || err) });
          }
        }
        emitLocal({
          type: 'steer',
          kind: 'swarm',
          id: normId,
          routed: 'dual',
          codexSteeredCount,
          mode: r.mode,
          entry: r.entry,
        });
        return {
          ...r,
          kind: 'swarm',
          id: normId,
          routed: 'dual',
          codexSteeredCount,
          codexSteeredIds,
          codexSteerErrors,
        };
      }

      emitLocal({ type: 'steer', kind: 'swarm', id: normId, target: body.target || null, mode: r.mode, entry: r.entry });
      return { ...r, kind: 'swarm', id: normId };
    }

    if (!cm) return { ok: false, status: 503, code: 'COMMITTEE_UNAVAILABLE', message: 'Committee 引擎尚未就绪' };
    const snap = typeof cm.getCommitteeSnapshotRaw === 'function' ? cm.getCommitteeSnapshotRaw(normId) : null;
    if (!snap || !snap.ok || !snap.committee) {
      return { ok: false, status: 404, code: 'COMMITTEE_NOT_FOUND', message: '找不到指定的 Committee 实例' };
    }
    const c = snap.committee;
    if (c.phase === 'CLOSED') {
      return { ok: false, status: 409, code: 'COMMITTEE_CLOSED', message: '委员会已结案关闭，无法再纠偏' };
    }

    if (body.nodeId && c.phase === 'EXECUTING' && typeof cm.engineerControl === 'function') {
      const engRes = await cm.engineerControl({
        committeeId: c.committeeId,
        memberId: body.memberId || c.chair?.id || 'chair',
        nodeId: String(body.nodeId).trim(),
        action: 'steer',
        text,
      });
      if (engRes && engRes.ok) {
        emitLocal({ type: 'steer', kind: 'committee', id: c.committeeId, nodeId: body.nodeId, text });
        return { ...engRes, kind: 'committee', id: c.committeeId, swarmId: c.swarmId };
      }
      return { ...(engRes || { ok: false, code: 'STEER_FAILED' }), status: 400 };
    }

    if (!sw || !c.swarmId) {
      return { ok: false, status: 503, code: 'SWARM_UNAVAILABLE', message: '委员会底层 Swarm 服务不可用' };
    }

    let resolvedTarget = body.target || body.worker || body.member || null;
    if (resolvedTarget && c.memberRuntime && c.memberRuntime[resolvedTarget]) {
      const rt = c.memberRuntime[resolvedTarget];
      const swInst = sw.getSwarm(c.swarmId);
      const cand = rt.execSwarmName || rt.reviewSwarmName;
      if (cand && swInst && swInst.roster.get(cand) && !swInst.roster.get(cand).killed) {
        resolvedTarget = cand;
      }
    }

    const r = await sw.steerControl(c.swarmId, {
      target: resolvedTarget,
      broadcast: Boolean(body.broadcast) || !resolvedTarget,
      text,
      channel: body.channel || 'escalation',
      sender: body.sender || body.actor || 'team-mission-control',
      wake: body.wake !== false && body.autoWake !== false,
    });
    if (!r.ok) {
      const status = r.code === 'SWARM_NOT_FOUND' || r.code === 'MEMBER_NOT_FOUND' ? 404 : 400;
      return { ...r, status };
    }

    if (typeof cm._recordEvent === 'function') {
      try {
        await cm._recordEvent('team.steer', {
          committeeId: c.committeeId,
          swarmId: c.swarmId,
          mode: r.mode,
          targets: r.targets,
          sender: body.sender || body.actor || 'team-mission-control',
        }, `cm:steer:${c.committeeId}:${Date.now()}`);
      } catch {}
    }
    emitLocal({
      type: 'steer',
      kind: 'committee',
      id: c.committeeId,
      swarmId: c.swarmId,
      mode: r.mode,
      targets: r.targets,
      entry: r.entry,
    });
    return { ...r, kind: 'committee', id: c.committeeId, committeeId: c.committeeId, swarmId: c.swarmId };
  }

  async function killInstance(kind, id, body = {}) {
    if (readonly) {
      return { ok: false, status: 403, code: 'SOUL_READONLY', message: '只读模式下禁止终止团队或成员' };
    }
    await ensureReady();
    const normKind = String(kind || '').trim().toLowerCase();
    const normId = String(id || '').trim();
    if (!TEAM_KINDS.includes(normKind)) {
      return { ok: false, status: 400, code: 'INVALID_KIND', message: 'kind 必须为 swarm、committee 或 codex' };
    }

    const targetRaw = String(body.target || body.worker || body.member || '').trim();
    const scopeRaw = String(body.scope || '').trim().toLowerCase();
    const killWhole = Boolean(body.all)
      || scopeRaw === 'swarm'
      || scopeRaw === 'committee'
      || scopeRaw === 'team'
      || !targetRaw
      || targetRaw === '*'
      || targetRaw === 'all';
    const reason = String(body.reason || 'terminated by team-mission-control').trim().slice(0, 200);
    const archive = Boolean(body.archive);
    const cascade = body.cascade !== false;
    const actor = String(body.actor || body.sender || 'team-mission-control').trim().slice(0, 64);

    const sw = getSwarm();
    const cm = getCommittee();
    const cx = getCodexEngine();

    if (normKind === 'codex') {
      if (!cx) return { ok: false, status: 503, code: 'CODEX_UNAVAILABLE', message: 'Codex 引擎尚未就绪' };
      try {
        const agent = cx.stopAgent(normId, { remove: Boolean(body.remove) });
        emitLocal({ type: 'kill', kind: 'codex', id: normId, reason, agent });
        return { ok: true, kind: 'codex', id: agent.id, status: agent.status, agent, reason };
      } catch (e) {
        return {
          ok: false,
          status: e?.status || 400,
          code: e?.code || 'CODEX_STOP_FAILED',
          message: String(e?.message || e),
        };
      }
    }

    if (normKind === 'swarm') {
      if (!sw) return { ok: false, status: 503, code: 'SWARM_UNAVAILABLE', message: 'Swarm 引擎尚未就绪' };
      const r = killWhole
        ? await sw.killSwarm(normId, { reason, archive, actor })
        : await sw.killMember(normId, targetRaw, { reason, archive, cascade, actor });
      if (!r.ok) {
        const status = r.code === 'SWARM_NOT_FOUND' || r.code === 'MEMBER_NOT_FOUND' ? 404 : 400;
        return { ...r, status };
      }
      emitLocal({ type: 'kill', kind: 'swarm', id: normId, scope: r.scope, killed: r.killed, reason });
      return { ...r, kind: 'swarm', id: normId };
    }

    if (!cm) return { ok: false, status: 503, code: 'COMMITTEE_UNAVAILABLE', message: 'Committee 引擎尚未就绪' };
    const snap = typeof cm.getCommitteeSnapshotRaw === 'function' ? cm.getCommitteeSnapshotRaw(normId) : null;
    if (!snap || !snap.ok || !snap.committee) {
      return { ok: false, status: 404, code: 'COMMITTEE_NOT_FOUND', message: '找不到指定的 Committee 实例' };
    }
    const c = snap.committee;

    if (!killWhole) {
      if (!sw || !c.swarmId) {
        return { ok: false, status: 503, code: 'SWARM_UNAVAILABLE', message: '委员会底层 Swarm 服务不可用' };
      }
      let resolvedTarget = targetRaw;
      if (c.memberRuntime && c.memberRuntime[targetRaw]) {
        const rt = c.memberRuntime[targetRaw];
        const swInst = sw.getSwarm(c.swarmId);
        const cand = rt.execSwarmName || rt.reviewSwarmName;
        if (cand && swInst && swInst.roster.get(cand) && !swInst.roster.get(cand).killed) {
          resolvedTarget = cand;
        }
      }
      const r = await sw.killMember(c.swarmId, resolvedTarget, { reason, archive, cascade, actor });
      if (!r.ok) {
        const status = r.code === 'SWARM_NOT_FOUND' || r.code === 'MEMBER_NOT_FOUND' ? 404 : 400;
        return { ...r, status };
      }
      if (typeof cm._recordEvent === 'function') {
        try {
          await cm._recordEvent('team.kill_member', {
            committeeId: c.committeeId,
            swarmId: c.swarmId,
            target: resolvedTarget,
            killed: r.killed,
            reason,
            actor,
          }, `cm:killm:${c.committeeId}:${Date.now()}`);
        } catch {}
      }
      emitLocal({ type: 'kill', kind: 'committee', id: c.committeeId, scope: 'worker', killed: r.killed, reason });
      return { ...r, kind: 'committee', id: c.committeeId, committeeId: c.committeeId, swarmId: c.swarmId };
    }

    const dissRes = await cm.dissolve({ committeeId: c.committeeId, reason, archive });
    if (!dissRes || !dissRes.ok) {
      return { ...(dissRes || { ok: false, code: 'DISSOLVE_FAILED' }), status: 400 };
    }
    let swarmKillRes = null;
    if (sw && c.swarmId && sw.getSwarm(c.swarmId)) {
      try {
        swarmKillRes = await sw.killSwarm(c.swarmId, { reason: `[committee dissolve] ${reason}`, archive, actor });
      } catch {}
    }
    const auditRecord = {
      event: 'audit_kill',
      scope: 'committee',
      committeeId: c.committeeId,
      swarmId: c.swarmId,
      actor,
      reason,
      killed: (swarmKillRes && swarmKillRes.killed) || [],
      at: nowIso(),
    };
    emitLocal({ type: 'kill', kind: 'committee', id: c.committeeId, scope: 'committee', phase: dissRes.phase, audit: auditRecord });
    return {
      ok: true,
      kind: 'committee',
      id: c.committeeId,
      committeeId: c.committeeId,
      swarmId: c.swarmId,
      scope: 'committee',
      phase: dissRes.phase,
      status: 'closed',
      killed: auditRecord.killed,
      audit: auditRecord,
      reason,
    };
  }

  async function subscribeStream(kind, id, onEvent) {
    await ensureReady();
    const normKind = String(kind || '').trim().toLowerCase();
    const normId = String(id || '').trim();
    if (!TEAM_KINDS.includes(normKind)) {
      return { ok: false, status: 400, code: 'INVALID_KIND', message: 'kind 必须为 swarm、committee 或 codex' };
    }
    const detail = await getInstanceDetail(normKind, normId, { includeKilled: true, recentBoard: 30, logLimit: 15 });
    if (!detail.ok) return detail;

    const sw = getSwarm();
    const cm = getCommittee();
    const cx = getCodexEngine();
    const cleanups = [];

    if (normKind === 'codex' && cx) {
      const onState = (agent) => {
        if (agent && agent.id === normId) {
          onEvent('state', { kind: 'codex', id: normId, agent });
        }
      };
      const onOutput = (ev) => {
        if (ev && ev.agentId === normId) {
          onEvent('output', { kind: 'codex', id: normId, seq: ev.seq, data: ev.data });
        }
      };
      const onRemoved = (ev) => {
        if (ev && ev.agentId === normId) {
          onEvent('removed', { kind: 'codex', id: normId });
        }
      };
      cx.on('state', onState);
      cx.on('output', onOutput);
      cx.on('removed', onRemoved);
      cleanups.push(() => {
        cx.off('state', onState);
        cx.off('output', onOutput);
        cx.off('removed', onRemoved);
      });
    }

    // Committee 受限状态首帧严格投影为白名单字段（SSE_WHITELIST_KEYS 且匿名化 pendingMembers），零泄露票面与成员身份
    let initialSnapshot = detail;
    if (normKind === 'committee' && cm && (detail.sealed || !detail.identityRevealed)) {
      const safeSnap = projectStreamSnapshot(cm.getStreamSnapshot(normId), { anonymizeMembers: true });
      if (safeSnap) {
        initialSnapshot = { kind: 'committee', id: normId, ...safeSnap };
      }
    }

    if (normKind === 'swarm' && sw) {
      const emitRestrictedSwarmPulse = (r) => {
        const st = typeof sw.getStatus === 'function'
          ? sw.getStatus(normId, { includeKilled: false, includeAcked: false, recentBoard: 0 })
          : null;
        onEvent('snapshot', {
          kind: 'swarm',
          id: normId,
          swarmId: normId,
          committeeId: r.committeeId,
          committeeSealed: true,
          sealed: r.sealed,
          identityRevealed: r.identityRevealed,
          phase: r.phase,
          counts: (st && st.ok) ? st.counts : null,
        });
      };

      if (typeof sw.onBoardPost === 'function') {
        cleanups.push(sw.onBoardPost(({ swarmId: sid, entry }) => {
          if (sid !== normId) return;
          const r = getCommitteeRestrictionForSwarm(cm, sw, normId);
          if (r.restricted) { emitRestrictedSwarmPulse(r); return; }
          onEvent('board_post', { kind: 'swarm', id: normId, swarmId: normId, entry });
        }));
      }
      if (typeof sw.onAttention === 'function') {
        cleanups.push(sw.onAttention((raw) => {
          const { swarmId: sid, attention } = extractAttentionEvent(raw);
          if (!attention || sid !== normId) return;
          const r = getCommitteeRestrictionForSwarm(cm, sw, normId);
          if (r.restricted) { emitRestrictedSwarmPulse(r); return; }
          onEvent('attention', { kind: 'swarm', id: normId, swarmId: normId, attention });
        }));
      }
      if (typeof sw.onStatusChange === 'function') {
        cleanups.push(sw.onStatusChange((ev) => {
          if (!ev || ev.swarmId !== normId) return;
          const r = getCommitteeRestrictionForSwarm(cm, sw, normId);
          if (r.restricted) { emitRestrictedSwarmPulse(r); return; }
          onEvent(ev.type || 'status', { kind: 'swarm', id: normId, ...ev });
        }));
      }
    }

    if (normKind === 'committee' && cm) {
      const targetSwarmId = detail.swarmId;
      const currentCommitteeRestriction = () => {
        try {
          const rawSnap = cm.getStreamSnapshot(normId);
          if (!rawSnap) return { restricted: true, safeSnap: null };
          const restricted = Boolean(rawSnap.sealed) || !isIdentityRevealed(rawSnap.phase);
          return { restricted, safeSnap: projectStreamSnapshot(rawSnap, { anonymizeMembers: restricted }) };
        } catch {
          return { restricted: true, safeSnap: null };
        }
      };

      const emitCommitteeWhitelist = (eventName) => {
        const { safeSnap } = currentCommitteeRestriction();
        if (safeSnap) {
          onEvent(eventName, { kind: 'committee', id: normId, ...safeSnap });
        }
      };

      if (bus && typeof bus.on === 'function') {
        try {
          const off = bus.on('committee:*', (rawEv) => {
            const evType = String((rawEv && rawEv.type) || '');
            const payload = (rawEv && rawEv.payload && typeof rawEv.payload === 'object') ? rawEv.payload : rawEv;
            if (!payload || payload.committeeId !== normId) return;
            const { restricted, safeSnap } = currentCommitteeRestriction();
            if (!safeSnap) return;
            if (restricted) {
              onEvent('snapshot', { kind: 'committee', id: normId, ...safeSnap });
              return;
            }
            const name = evType.includes('dag') ? 'dag_update' : (evType.includes('phase') || evType.includes('dissolved') ? 'phase_change' : 'team_status');
            onEvent(name, { kind: 'committee', id: normId, ...safeSnap, eventType: evType });
          });
          if (typeof off === 'function') cleanups.push(off);
        } catch {}
      }

      if (sw && targetSwarmId) {
        if (typeof sw.onBoardPost === 'function') {
          cleanups.push(sw.onBoardPost(({ swarmId: sid, entry }) => {
            if (sid !== targetSwarmId) return;
            const { restricted } = currentCommitteeRestriction();
            if (restricted) {
              emitCommitteeWhitelist('snapshot');
              return;
            }
            onEvent('board_post', { kind: 'committee', id: normId, swarmId: targetSwarmId, entry });
          }));
        }
        if (typeof sw.onStatusChange === 'function') {
          cleanups.push(sw.onStatusChange((ev) => {
            if (!ev || ev.swarmId !== targetSwarmId) return;
            const { restricted } = currentCommitteeRestriction();
            if (restricted) {
              emitCommitteeWhitelist('snapshot');
              return;
            }
            onEvent(ev.type || 'worker_status', {
              kind: 'committee',
              id: normId,
              swarmId: targetSwarmId,
              workerName: ev.workerName || null,
              status: ev.status || null,
              reason: ev.reason || null,
              sealed: false,
            });
          }));
        }
        if (typeof sw.onAttention === 'function') {
          cleanups.push(sw.onAttention((raw) => {
            const { swarmId: sid, attention } = extractAttentionEvent(raw);
            if (!attention || sid !== targetSwarmId) return;
            const { restricted } = currentCommitteeRestriction();
            if (restricted) {
              emitCommitteeWhitelist('snapshot');
              return;
            }
            onEvent('attention', { kind: 'committee', id: normId, swarmId: targetSwarmId, attention });
          }));
        }
      }
    }

    const onLocal = (ev) => {
      if (!ev || ev.kind !== normKind || ev.id !== normId) return;
      if (normKind === 'committee' && cm) {
        const rawSnap = cm.getStreamSnapshot(normId);
        const restricted = !rawSnap || Boolean(rawSnap.sealed) || !isIdentityRevealed(rawSnap.phase);
        if (restricted) {
          const safeSnap = projectStreamSnapshot(rawSnap, { anonymizeMembers: true });
          if (safeSnap) onEvent('snapshot', { kind: 'committee', id: normId, ...safeSnap });
          return;
        }
      }
      if (normKind === 'swarm' && sw) {
        const r = getCommitteeRestrictionForSwarm(cm, sw, normId);
        if (r.restricted) {
          onEvent('snapshot', {
            kind: 'swarm',
            id: normId,
            swarmId: normId,
            committeeId: r.committeeId,
            committeeSealed: true,
            sealed: r.sealed,
            identityRevealed: r.identityRevealed,
            phase: r.phase,
          });
          return;
        }
      }
      onEvent(ev.type || 'team_event', ev);
    };
    localListeners.add(onLocal);
    cleanups.push(() => localListeners.delete(onLocal));

    return {
      ok: true,
      snapshot: initialSnapshot,
      unsubscribe() {
        for (const fn of cleanups.splice(0)) {
          try { fn(); } catch {}
        }
      },
    };
  }

  // ── Swarm v2 深度融合一等 API（有序板 / 多频道 / plan.json / 门铃席位 / 热切模型 / 模板 / 看门狗） ──

  async function listSwarmTemplates() {
    const sw = await ensureSwarmEngine();
    if (sw && typeof sw.listTemplates === 'function') {
      return { ok: true, templates: sw.listTemplates() };
    }
    return { ok: true, templates: [] };
  }

  async function readSwarmBoard(swarmId, opts = {}) {
    await ensureReady();
    const sw = getSwarm();
    const cm = getCommittee();
    if (!sw) return { ok: false, status: 503, code: 'SWARM_UNAVAILABLE', message: 'Swarm 引擎尚未就绪' };
    const sid = String(swarmId || '').trim();
    const restriction = getCommitteeRestrictionForSwarm(cm, sw, sid);
    if (restriction.restricted) {
      return { ok: false, status: 403, code: 'COMMITTEE_SEALED', message: '密封/未揭示身份委员会禁止直读原始消息板' };
    }
    const r = await sw.readBoard(sid, opts);
    if (!r.ok) return { ...r, status: r.code === 'SWARM_NOT_FOUND' ? 404 : 400 };
    return r;
  }

  async function postSwarmBoard(swarmId, body = {}) {
    if (readonly) return { ok: false, status: 403, code: 'SOUL_READONLY', message: '只读模式下禁止写消息板' };
    await ensureReady();
    const check = checkSwarmMutable(swarmId);
    if (!check.ok) return check;
    const sw = getSwarm();
    const r = await sw.post(String(swarmId).trim(), body);
    if (!r.ok) {
      const status = r.code === 'SWARM_NOT_FOUND' ? 404 : (r.code === 'CHANNEL_ARCHIVED' ? 409 : 400);
      return { ...r, status };
    }
    return r;
  }

  async function getSwarmPlan(swarmId) {
    await ensureReady();
    const sw = getSwarm();
    const cm = getCommittee();
    if (!sw) return { ok: false, status: 503, code: 'SWARM_UNAVAILABLE', message: 'Swarm 引擎尚未就绪' };
    const sid = String(swarmId || '').trim();
    const restriction = getCommitteeRestrictionForSwarm(cm, sw, sid);
    if (restriction.restricted) {
      return { ok: false, status: 403, code: 'COMMITTEE_SEALED', message: '密封/未揭示身份委员会禁止直读作战总览' };
    }
    if (typeof sw.getPlan !== 'function') {
      return { ok: false, status: 501, code: 'PLAN_UNSUPPORTED', message: '当前 Swarm 引擎不支持 plan.json' };
    }
    const r = sw.getPlan(sid);
    if (!r.ok) return { ...r, status: r.code === 'SWARM_NOT_FOUND' ? 404 : 400 };
    return r;
  }

  async function updateSwarmPlan(swarmId, patch = {}) {
    if (readonly) return { ok: false, status: 403, code: 'SOUL_READONLY', message: '只读模式下禁止修改作战总览' };
    await ensureReady();
    const check = checkSwarmMutable(swarmId);
    if (!check.ok) return check;
    const sw = getSwarm();
    if (typeof sw.updatePlan !== 'function') {
      return { ok: false, status: 501, code: 'PLAN_UNSUPPORTED', message: '当前 Swarm 引擎不支持 plan.json' };
    }
    const r = await sw.updatePlan(String(swarmId).trim(), patch);
    if (!r.ok) return { ...r, status: r.code === 'SWARM_NOT_FOUND' ? 404 : 400 };
    emitLocal({ type: 'plan_update', kind: 'swarm', id: String(swarmId).trim(), swarmId: String(swarmId).trim(), plan: r.plan });
    return r;
  }

  async function listSwarmChannels(swarmId, { includeArchived = false } = {}) {
    await ensureReady();
    const sw = getSwarm();
    const cm = getCommittee();
    if (!sw) return { ok: false, status: 503, code: 'SWARM_UNAVAILABLE', message: 'Swarm 引擎尚未就绪' };
    const sid = String(swarmId || '').trim();
    const r = sw.listChannels(sid, { includeArchived });
    if (!r.ok) return { ...r, status: r.code === 'SWARM_NOT_FOUND' ? 404 : 400 };
    const restriction = getCommitteeRestrictionForSwarm(cm, sw, sid);
    if (restriction.restricted) {
      return {
        ok: true,
        swarmId: sid,
        channels: r.channels.map((c) => ({ channel: c.channel, count: c.count, lastSeq: c.lastSeq, archived: c.archived })),
      };
    }
    return r;
  }

  async function manageSwarmChannel(swarmId, body = {}) {
    if (readonly) return { ok: false, status: 403, code: 'SOUL_READONLY', message: '只读模式下禁止管理频道' };
    await ensureReady();
    const check = checkSwarmMutable(swarmId);
    if (!check.ok) return check;
    const sw = getSwarm();
    const sid = String(swarmId).trim();
    const action = String(body.action || 'create').trim().toLowerCase();
    let r;
    if (action === 'subscribe') r = await sw.subscribeChannel(sid, body.channel || body.name, body.member);
    else if (action === 'unsubscribe') r = await sw.unsubscribeChannel(sid, body.channel || body.name, body.member);
    else if (action === 'archive' || action === 'unarchive') {
      r = await sw.archiveChannel(sid, body.channel || body.name, { archived: action === 'archive', actor: body.actor || 'team-mission-control' });
    } else {
      r = await sw.createChannel(sid, body);
    }
    if (!r.ok) return { ...r, status: r.code === 'SWARM_NOT_FOUND' || r.code === 'MEMBER_NOT_FOUND' ? 404 : 400 };
    return r;
  }

  async function switchSwarmMemberModel(swarmId, memberName, body = {}) {
    if (readonly) return { ok: false, status: 403, code: 'SOUL_READONLY', message: '只读模式下禁止热切模型' };
    await ensureReady();
    const check = checkSwarmMutable(swarmId);
    if (!check.ok) return check;
    const sw = getSwarm();
    const r = await sw.switchModel(String(swarmId).trim(), String(memberName || '').trim(), body);
    if (!r.ok) return { ...r, status: r.code === 'SWARM_NOT_FOUND' || r.code === 'MEMBER_NOT_FOUND' ? 404 : 400 };
    return r;
  }

  async function manageSwarmMemberSeat(swarmId, memberName, body = {}) {
    if (readonly) return { ok: false, status: 403, code: 'SOUL_READONLY', message: '只读模式下禁止修改成员席位状态' };
    await ensureReady();
    const check = checkSwarmMutable(swarmId);
    if (!check.ok) return check;
    const sw = getSwarm();
    const sid = String(swarmId).trim();
    const name = String(memberName || '').trim();
    const action = String(body.action || '').trim().toLowerCase();
    let r;
    if (action === 'waiting') r = await sw.markMemberWaiting(sid, name, { mentionsOnly: body.mentionsOnly });
    else if (action === 'working') r = await sw.markMemberWorking(sid, name, body);
    else if (action === 'stopped') r = await sw.markMemberStopped(sid, name, body);
    else if (action === 'away') r = await sw.setMemberAway(sid, name, body);
    else if (action === 'return' || action === 'wake') r = await sw.returnMember(sid, name, { ...body, wake: action === 'wake' || Boolean(body.wake) });
    else if (action === 'policy') r = await sw.setMemberWaitPolicy(sid, name, body);
    else r = { ok: false, code: 'BAD_SEAT_ACTION', message: '不支持的席位动作: ' + action };
    if (!r.ok) return { ...r, status: r.code === 'SWARM_NOT_FOUND' || r.code === 'MEMBER_NOT_FOUND' ? 404 : 400 };
    return r;
  }

  async function knockSwarmMembers(swarmId, body = {}) {
    if (readonly) return { ok: false, status: 403, code: 'SOUL_READONLY', message: '只读模式下禁止定向敲门' };
    await ensureReady();
    const check = checkSwarmMutable(swarmId);
    if (!check.ok) return check;
    const sw = getSwarm();
    const r = await sw.knockMembers(String(swarmId).trim(), body);
    if (!r.ok) return { ...r, status: r.code === 'SWARM_NOT_FOUND' || r.code === 'MEMBER_NOT_FOUND' ? 404 : 400 };
    return r;
  }

  async function checkSwarmStall(swarmId, body = {}) {
    if (readonly) return { ok: false, status: 403, code: 'SOUL_READONLY', message: '只读模式下禁止触发破僵看门狗' };
    await ensureReady();
    const check = checkSwarmMutable(swarmId);
    if (!check.ok) return check;
    const sw = getSwarm();
    const r = await sw.checkStall(String(swarmId || '').trim(), body);
    if (!r.ok) return { ...r, status: r.code === 'SWARM_NOT_FOUND' ? 404 : 400 };
    return r;
  }

  async function dispose() {
    localListeners.clear();
    if (codexEngine && typeof codexEngine.dispose === 'function') {
      try { codexEngine.dispose(); } catch {}
    }
    if (ownedCommittee && typeof ownedCommittee.dispose === 'function') {
      try { ownedCommittee.dispose(); } catch {}
      ownedCommittee = null;
    }
    if (ownedSwarm && typeof ownedSwarm.dispose === 'function') {
      try { await ownedSwarm.dispose(); } catch {}
      ownedSwarm = null;
    }
  }

  return {
    ensureReady,
    ensureSwarmEngine,
    getSwarm,
    getCommittee,
    getCodexEngine,
    get codexEngine() {
      return getCodexEngine();
    },
    overview,
    listInstances,
    getInstanceDetail,
    getLinkedCodexAgents,
    checkSwarmMutable,
    linkCodexToSwarm,
    spawnSoulTeamMember,
    spawnDualBatchTeam,
    steerInstance,
    killInstance,
    subscribeStream,
    listSwarmTemplates,
    readSwarmBoard,
    postSwarmBoard,
    getSwarmPlan,
    updateSwarmPlan,
    listSwarmChannels,
    manageSwarmChannel,
    switchSwarmMemberModel,
    manageSwarmMemberSeat,
    knockSwarmMembers,
    checkSwarmStall,
    dispose,
  };
}

