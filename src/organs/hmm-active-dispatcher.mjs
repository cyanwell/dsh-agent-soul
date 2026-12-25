// src/organs/hmm-active-dispatcher.mjs —— HMM 活跃会话观察与真实投递调度器
// ============================================================================
// 核心职责：
//   1. 为每个活跃会话（Native / DSH / Antigravity）维护独立的 SessionObservationWindow；
//   2. 监听/同步 ControlHub 在线宿主的活跃会话，自动登记观察窗口；
//   3. 严格落实「首次破阈值装载 → 话题维持静默驻留（0 重复注入）→ 阶段成果动态更新 → 话题切换立即卸载」；
//   4. 对 Native 提供逐字节稳定的 getLoadedChainBlock(sessionId) 槽位（保护前缀缓存与模型专注度）；
//   5. 对 DSH / Antigravity 在显式 deliver:true 或 config.hmm.autoDeliverToHosts=true 时，
//      经由 sessionRouter.deliverToHostSession 真实投递动态推理链（支持防抖、指纹去重与会话自愈）并留存投递历史。

import { normalizeHostId } from '../federation/session-router.mjs';
import { SYSTEM_SEED_SESSION_ID } from './ledger-service.mjs';
import { HMM_BLOCK_CHARS, HMM_DELTA_CHARS } from '../memory/echo-evidence-policy.mjs';
import {
  allowed,
  isPrivilegedViewer,
  redactForViewer,
  redactBeforePersist,
  inferAudienceFromContext,
  inferAudienceFromStorageRow,
  DEFAULT_AUDIENCE,
  DEFAULT_SCENE,
} from '../security/audience-policy.mjs';

const DEFAULT_DEBOUNCE_MS = 1200;
const DEFAULT_MAX_HISTORY = 20;
const MAX_WINDOWS = 128;
const MAX_CANDIDATES = 120;
const CANONICAL_UUID_RE = /^(?:session-)?[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}$/i;

export const CANDIDATE_MO_TYPES = Object.freeze(['fact', 'gain', 'loss']);

const LOSS_HINT_RE = /(?:失败|报错|崩溃|踩坑|超标|异常|退化|阻塞|故障|教训|缺陷|死锁|污染|超时|漏洞|失联|偏高|偏低|误杀|泄露)/;
const GAIN_HINT_RE = /(?:完成|通过|合格|稳定|提升|优化|突破|解决|降至|提速|达标|上线|修复|打通|良率|成功|验证完成)/;

function inferCandidateType(text) {
  const s = String(text == null ? '' : text);
  if (LOSS_HINT_RE.test(s) && !GAIN_HINT_RE.test(s)) return 'loss';
  if (GAIN_HINT_RE.test(s)) return 'gain';
  if (LOSS_HINT_RE.test(s)) return 'loss';
  return 'fact';
}

function normalizeCandidateRef(rawRef, sessionId) {
  const s = String(rawRef == null ? '' : rawRef).trim();
  if (/^(?:墨:[1-9]\d{0,11}|(?:log|v4log):[^#\s]+#seq=\d+|file:[^\r\n]+:[1-9]\d{0,9}(?:-[1-9]\d{0,9})?|session:[A-Za-z0-9._~:-]{1,128}|echo:[A-Za-z0-9._~:#/-]{1,160})$/.test(s)) {
    return s;
  }
  if (s.startsWith('idx:')) {
    const id = s.slice(4).replace(/[^A-Za-z0-9._~:#/-]/g, '').slice(0, 160);
    if (id && /[A-Za-z0-9]/.test(id)) return 'echo:' + id;
  }
  const safeSess = String(sessionId || 'default').replace(/[^A-Za-z0-9._~:-]/g, '-').slice(0, 120) || 'default';
  return 'session:' + (/[A-Za-z0-9]/.test(safeSess) ? safeSess : 'default');
}

function buildCompactMcpDelta(action, activeChain, stageVersion) {
  if (!activeChain || typeof activeChain !== 'object') return null;
  const ver = Number(stageVersion || activeChain.stageVersion || 1);
  const sig = `${activeChain.chainId || 'chain'}:v${ver}:${activeChain.primaryPtr || activeChain.primaryNodeId || ''}`;
  const viaEdges = Array.isArray(activeChain.viaEdges) && activeChain.viaEdges.length
    ? activeChain.viaEdges.slice(0, 6)
    : Array.from(new Set((activeChain.reasoningTrace || []).map((s) => s && s.viaEdge).filter(Boolean))).slice(0, 6);
  return {
    sig,
    payload: {
      action,
      chainId: activeChain.chainId || null,
      stageVersion: ver,
      triggerTrack: activeChain.triggerTrack || null,
      primaryPtr: activeChain.primaryPtr || null,
      primaryNodeId: activeChain.primaryNodeId || null,
      primarySid: activeChain.primarySid || null,
      crossSession: Boolean(activeChain.crossSession),
      crossPlatform: Boolean(activeChain.crossPlatform),
      weight: Math.round((Number(activeChain.loadedWeight || 0)) * 10000) / 10000,
      viaEdges,
      ...(activeChain.answerCaution ? {needsVerification:true} : {}),
      snippet: activeChain.snippet ? String(activeChain.snippet).slice(0, HMM_DELTA_CHARS) : null,
    },
  };
}

function parseSessionFromPtr(ptr) {
  if (typeof ptr !== 'string') return '';
  const m = /^(?:log|v4log):([^#\s]+)#seq=\d+$/.exec(ptr.trim());
  return m ? m[1] : '';
}

function lookupNodePolicyFromMetaDb(metaDb, { sid, nodeId, ptr }) {
  if (!metaDb || typeof metaDb.prepare !== 'function') return null;
  const nid = String(nodeId || '');
  const s = String(sid || '');
  try {
    if (nid.startsWith('mo:') || (typeof ptr === 'string' && ptr.startsWith('墨:'))) {
      const rowId = nid.startsWith('mo:') ? Number(nid.slice(3)) : Number(String(ptr).slice(2));
      if (Number.isInteger(rowId) && rowId > 0) {
        const tbl = metaDb.prepare("SELECT name FROM sqlite_master WHERE type = 'table' AND name = 'mo_ledger_visibility'").get();
        if (tbl && tbl.name === 'mo_ledger_visibility') {
          const r = metaDb.prepare('SELECT audience, scene FROM mo_ledger_visibility WHERE row_id = ?').get(rowId);
          if (r) return { audience: r.audience, scene: r.scene || DEFAULT_SCENE };
        }
      }
      return { audience: DEFAULT_AUDIENCE, scene: DEFAULT_SCENE };
    }
    if (nid.startsWith('w:') && s) {
      const ord = Number(nid.slice(2));
      if (Number.isInteger(ord) && ord >= 0) {
        const cols = new Set(metaDb.prepare('PRAGMA table_info(echo_words)').all().map((c) => c.name));
        const extra = (cols.has('audience') ? ', audience' : '') + (cols.has('scene') ? ', scene' : '');
        const r = metaDb.prepare('SELECT ws, session' + extra + ' FROM echo_words WHERE echo_source_id = ? AND word_ord = ?').get(s, ord);
        if (r) return inferAudienceFromStorageRow(r);
      }
    } else if (nid.startsWith('s:') && s) {
      const cmp = nid.slice(2);
      if (cmp) {
        const cols = new Set(metaDb.prepare('PRAGMA table_info(echo_summaries)').all().map((c) => c.name));
        const extra = (cols.has('audience') ? ', audience' : '') + (cols.has('scene') ? ', scene' : '');
        const r = metaDb.prepare('SELECT ws, session, full_json' + extra + ' FROM echo_summaries WHERE echo_source_id = ? AND cmp_id = ?').get(s, cmp);
        if (r) return inferAudienceFromStorageRow(r);
      }
    }
  } catch { /* 只读探测失败回退默认最严格策略 */ }
  return null;
}

function resolveChainNodePolicy(metaDb, nodeRef) {
  if (!nodeRef || typeof nodeRef !== 'object') {
    return { audience: DEFAULT_AUDIENCE, scene: DEFAULT_SCENE };
  }
  if (nodeRef.audience !== undefined && nodeRef.audience !== null) {
    return {
      audience: nodeRef.audience,
      scene: nodeRef.scene !== undefined && nodeRef.scene !== null ? nodeRef.scene : DEFAULT_SCENE,
    };
  }
  const sid = nodeRef.primarySid || nodeRef.sid || nodeRef.echoSourceId || '';
  const nodeId = nodeRef.primaryNodeId || nodeRef.nodeId || '';
  const ptr = nodeRef.primaryPtr || nodeRef.ptr || '';
  const fromDb = lookupNodePolicyFromMetaDb(metaDb, { sid, nodeId, ptr });
  if (fromDb) return fromDb;
  const sess = nodeRef.session || parseSessionFromPtr(ptr);
  return inferAudienceFromStorageRow({
    ws: nodeRef.ws,
    session: sess,
    full_json: nodeRef.full_json,
  });
}

function deriveEffectiveViewer({ viewer, scene, groupId, peerId, sessionId, win }) {
  if (viewer !== undefined) {
    return { enforced: true, viewer };
  }
  if (groupId !== undefined && groupId !== null && String(groupId).trim() !== '') {
    return {
      enforced: true,
      viewer: { role: 'group', groupId: String(groupId).trim(), scene: scene || 'group' },
    };
  }
  if (peerId !== undefined && peerId !== null && String(peerId).trim() !== '') {
    return {
      enforced: true,
      viewer: { role: 'peer', peerId: String(peerId).trim(), scene: scene || 'federation' },
    };
  }
  if (scene === 'group') {
    const m = /^group:([^\s]+)$/.exec(String(sessionId || '').trim());
    return {
      enforced: true,
      viewer: { role: 'group', groupId: m ? m[1] : null, scene: 'group' },
    };
  }
  if (scene === 'federation') {
    const m = /^peer:([^\s]+)$/.exec(String(sessionId || '').trim());
    return {
      enforced: true,
      viewer: { role: 'peer', peerId: m ? m[1] : null, scene: 'federation' },
    };
  }
  if (scene === 'public') {
    return {
      enforced: true,
      viewer: { role: 'public', scene: 'direct' },
    };
  }
  if (win && win.viewerEnforced) {
    return { enforced: true, viewer: win.viewer };
  }
  return { enforced: false, viewer: undefined };
}

/**
 * 将 activeChain 渲染为逐字节稳定的动态推理链文本块。
 * 注意：故意不包含变动时间戳或 turnsHeld 等每轮跳变字段，
 * 以保证在 chainAction === 'held' 期间槽位文本 100% 逐字节稳定，保护前缀缓存。
 * 可选传入 viewer：未授权受众返回空串，非 owner 视角自动执行 redactForViewer。
 */
export function renderActiveChainBlock(activeChain, viewer = undefined) {
  if (!activeChain || typeof activeChain !== 'object') return '';
  const enforced = viewer !== undefined;
  if (enforced) {
    const policyRec = resolveChainNodePolicy(null, activeChain);
    if (!allowed(policyRec, viewer)) return '';
  }
  const nonOwner = enforced && !isPrivilegedViewer(viewer);
  const rawTrace = Array.isArray(activeChain.reasoningTrace) ? activeChain.reasoningTrace : [];
  const visibleTrace = enforced
    ? rawTrace.filter((step) => allowed(resolveChainNodePolicy(null, step), viewer))
    : rawTrace;

  const traceLines = visibleTrace.length
    ? visibleTrace.slice(0, 6).map((s, idx) => (
        `  ${idx + 1}. [轮#${s.turn ?? '?'}] ${s.nodeId || ''}`
        + (s.viaEdge ? ` --(${s.viaEdge})-->` : '')
        + ` ${s.ptr || ''}`
        + (Array.isArray(s.terms) && s.terms.length ? ` {${s.terms.slice(0, 3).join(',')}}` : '')
      )).join('\n')
    : '  (直达种子高权激活)';

  const rawSnippet = activeChain.snippet ? String(activeChain.snippet).slice(0, HMM_BLOCK_CHARS) : '';
  const snippetText = nonOwner && rawSnippet ? redactForViewer(rawSnippet, viewer) : rawSnippet;

  const block = [
    `===== ECHO 动态推理链（${activeChain.chainId || 'chain'} · 阶段 v${activeChain.stageVersion || 1}） =====`,
    `主证据门牌：${activeChain.primaryPtr || activeChain.primaryNodeId}（装载权重 ${Number(activeChain.loadedWeight || 0).toFixed(2)}，累计 ${activeChain.turnsAccumulated || 1} 轮抬升）`,
    activeChain.answerCaution ? '待核实：此处只有话题线索，尚不能据此确认问题中的关系。' : '',
    snippetText ? `关联原文摘要：${snippetText}` : '',
    '可追溯推理链：\n' + traceLines,
    '历史摘录只作线索。权重表示话题热度。引用前核实人物、时间和原文，证据不足时请按门牌调用 soul_echo_open。',
  ].filter(Boolean).join('\n');

  return nonOwner ? redactForViewer(block, viewer) : block;
}

export function createHmmActiveDispatcher({
  tracker,
  sessionRouter = null,
  control = null,
  config = {},
  bus = null,
  log = () => {},
  nowFn = Date.now,
} = {}) {
  if (!tracker || typeof tracker.observeTurn !== 'function') {
    throw new Error('createHmmActiveDispatcher 需要有效的 tracker（EchoGraphHmmTracker）');
  }

  const hmmCfg = (config && config.hmm && typeof config.hmm === 'object') ? config.hmm : {};
  const autoDeliverDefault = Boolean(hmmCfg.autoDeliverToHosts === true);
  const autoDeliverHosts = new Set(
    (Array.isArray(hmmCfg.autoDeliverHosts) && hmmCfg.autoDeliverHosts.length
      ? hmmCfg.autoDeliverHosts
      : ['dsh', 'antigravity']
    ).map((h) => normalizeHostId(h)).filter(Boolean)
  );
  const deliveryDebounceMs = Number.isFinite(Number(hmmCfg.deliveryDebounceMs)) && Number(hmmCfg.deliveryDebounceMs) >= 0
    ? Number(hmmCfg.deliveryDebounceMs)
    : DEFAULT_DEBOUNCE_MS;
  const maxHistory = Number.isFinite(Number(hmmCfg.maxDeliveryHistory)) && Number(hmmCfg.maxDeliveryHistory) > 0
    ? Math.floor(Number(hmmCfg.maxDeliveryHistory))
    : DEFAULT_MAX_HISTORY;

  const nowMs = () => {
    const t = Number(nowFn());
    return Number.isFinite(t) ? t : Date.now();
  };

  /** @type {Map<string, object>} sessionId -> SessionObservationWindow */
  const windows = new Map();
  /** @type {Map<string, object>} candidateId -> MoCandidate（仅内存待审队列，经人工确认才写 SQLite） */
  const candidates = new Map();
  let candidateSeq = 0;

  function clearLoadedEvidence(win) {
    win.loadedChainBlock = '';
    win.loadedChainSig = null;
    win.loadedChainPolicy = null;
    win.lastDeliveredSig = null;
    win.lastDeliveredAtMs = null;
    win.pendingMcpDelta = null;
    win.pendingMcpPolicy = null;
    win.lastConsumedMcpSig = null;
    win.lastChainAction = 'unloaded';
  }

  // A rendered string must never outlive its tracker session or a replaced
  // stage. Delivery history and pending human approvals are independent.
  function currentWindow(sid) {
    const win = windows.get(sid);
    if (!win || !win.loadedChainSig) return win;
    const ttl = tracker.config?.idleTtlMs;
    if (ttl > 0 && win.wallObservedMs != null && nowMs() - win.wallObservedMs >= ttl) {
      clearLoadedEvidence(win);
      if (typeof tracker.resetSession === 'function') tracker.resetSession(sid);
    } else if (typeof tracker.getActiveChain === 'function') {
      const active = tracker.getActiveChain(sid);
      const sig = active && `${active.chainId}:v${active.stageVersion}:${active.primaryPtr}`;
      if (sig !== win.loadedChainSig) clearLoadedEvidence(win);
    }
    return win;
  }

  function ensureWindow(sessionId, meta = {}, ts = nowMs()) {
    const sid = String(sessionId == null ? '' : sessionId).trim() || 'default';
    let win = windows.get(sid);
    if (win) {
      windows.delete(sid);
      windows.set(sid, win);
      win.lastSeenAt = ts;
    } else {
      while (windows.size >= MAX_WINDOWS) {
        const oldest = windows.keys().next().value;
        if (oldest === undefined) break;
        windows.delete(oldest);
      }
      win = {
        sessionId: sid,
        targetSessionId: sid,
        host: 'native',
        workspace: '',
        projectId: '',
        title: null,
        createdAt: ts,
        lastSeenAt: ts,
        lastObservedAt: null,
        lastDeliveredAtMs: null,
        lastDeliveredSig: null,
        loadedChainBlock: '',
        loadedChainSig: null,
        loadedChainPolicy: null,
        viewerEnforced: false,
        viewer: undefined,
        scene: null,
        lastChainAction: 'observing',
        pendingMcpDelta: null,
        pendingMcpPolicy: null,
        lastConsumedMcpSig: null,
        deliveryCount: 0,
        suppressedCount: 0,
        deliveryHistory: [],
      };
      windows.set(sid, win);
    }

    if (meta && typeof meta === 'object') {
      if (meta.host) {
        const nh = normalizeHostId(meta.host);
        if (nh) win.host = nh;
      }
      if (meta.workspace !== undefined && meta.workspace !== null && String(meta.workspace).trim() !== '') {
        win.workspace = String(meta.workspace).trim();
      }
      if (meta.projectId !== undefined && meta.projectId !== null && String(meta.projectId).trim() !== '') {
        win.projectId = String(meta.projectId).trim();
      }
      if (meta.title !== undefined && meta.title !== null && String(meta.title).trim() !== '') {
        win.title = String(meta.title).trim();
      }
      if (meta.targetSessionId !== undefined && meta.targetSessionId !== null && String(meta.targetSessionId).trim() !== '') {
        win.targetSessionId = String(meta.targetSessionId).trim();
      }
    }
    return win;
  }

  function appendWindowHistory(win, entry, ts) {
    const rec = { ...entry, at: entry.at || new Date(ts).toISOString() };
    win.deliveryHistory.push(rec);
    if (win.deliveryHistory.length > maxHistory) {
      win.deliveryHistory.splice(0, win.deliveryHistory.length - maxHistory);
    }
    if (typeof tracker.recordDelivery === 'function') {
      try { tracker.recordDelivery(win.sessionId, rec, ts); } catch {}
    }
    return rec;
  }

  /**
   * 登记或刷新来自 ControlHub 宿主的活跃会话窗口。
   */
  function touchHostSession(rawHost, sessionId, meta = {}, ts = nowMs()) {
    const host = normalizeHostId(rawHost);
    const sid = String(sessionId == null ? '' : sessionId).trim();
    if (!host || !sid) return null;
    const win = ensureWindow(sid, { ...meta, host, targetSessionId: sid }, ts);
    if (typeof tracker.setSessionMeta === 'function') {
      try { tracker.setSessionMeta(sid, { host, workspace: win.workspace || undefined }, ts); } catch {}
    }
    return win;
  }

  /**
   * 扫描 ControlHub 当前在线宿主快照，将活跃会话自动登记进观察窗口。
   */
  function syncFromControlHub(ts = nowMs()) {
    if (!control || typeof control.snapshot !== 'function') return [];
    let snap = [];
    try { snap = control.snapshot() || []; } catch { return []; }
    const synced = [];
    for (const h of snap) {
      if (!h || !h.host || h.host === '(未 hello)') continue;
      const host = normalizeHostId(h.host);
      const sid = h.state && h.state.sessionId ? String(h.state.sessionId).trim() : '';
      if (!host || !sid) continue;
      const win = touchHostSession(host, sid, {
        workspace: (h.state && h.state.workspace) || (h.meta && h.meta.workspace) || '',
        title: (h.state && h.state.sessionTitle) || null,
      }, ts);
      if (win) synced.push({ sessionId: win.sessionId, host: win.host, workspace: win.workspace || null });
    }
    return synced;
  }

  /**
   * 推进一轮会话级 HMM 观察，并在满足「首次装载 / 阶段性成果更新」条件时执行防抖去重后的真实投递。
   */
  async function observeAndDeliver({
    sessionId,
    text,
    host = null,
    workspace = null,
    projectId = null,
    workspaceId = null,
    milestone = false,
    deliver = undefined,
    autoHeal = true,
    metaDb = null,
    graphDb = null,
    echoSourceId = null,
    nowMs: explicitNowMs = undefined,
    forceDeliver = false,
    runTurn = false,
    extractCandidate: wantExtractCandidate = false,
    candidateType = null,
    candidateText = null,
    candidateRef = null,
    candidateFeel = null,
    viewer = undefined,
    scene = undefined,
    groupId = undefined,
    peerId = undefined,
  } = {}) {
    if (config && config.hmm && config.hmm.enabled === false) {
      return { ok: true, skipped: true, reason: 'hmm-disabled' };
    }
    const ts = Number.isFinite(Number(explicitNowMs)) ? Number(explicitNowMs) : nowMs();
    const sid = String(sessionId == null ? '' : sessionId).trim() || 'default';
    const win = ensureWindow(sid, {
      ...(host ? { host } : {}),
      ...(workspace ? { workspace } : {}),
      ...(projectId ? { projectId } : {}),
    }, ts);
    win.lastObservedAt = ts;

    const effective = deriveEffectiveViewer({ viewer, scene, groupId, peerId, sessionId: sid, win });
    if (effective.enforced) {
      win.viewerEnforced = true;
      win.viewer = effective.viewer;
      win.scene = scene || (effective.viewer && effective.viewer.scene) || win.scene;
    }

    const effHost = normalizeHostId(host || win.host || 'native') || 'native';
    const effWorkspace = String(workspace ?? win.workspace ?? '').trim();
    const effProjectId = String(projectId ?? win.projectId ?? '').trim();

    const rawPulse = tracker.observeTurn({
      sessionId: sid,
      text,
      metaDb,
      graphDb,
      nowMs: ts,
      echoSourceId,
      milestone: Boolean(milestone),
      host: effHost,
      workspace: effWorkspace || null,
      ...(effective.enforced ? { viewer: effective.viewer } : {}),
    });

    let pulse = rawPulse;
    let activeChainPolicy = null;
    if (effective.enforced) {
      const nonOwner = !isPrivilegedViewer(effective.viewer);
      const filterCandidateList = (list) => {
        if (!Array.isArray(list)) return list;
        return list
          .filter((item) => allowed(resolveChainNodePolicy(metaDb, item), effective.viewer))
          .map((item) => (nonOwner && item && item.snippet
            ? { ...item, snippet: redactForViewer(item.snippet, effective.viewer) }
            : item));
      };

      const filteredTop = filterCandidateList(rawPulse.topCandidates);
      let nextActive = rawPulse.activeChain;
      let nextPushed = rawPulse.pushed;
      let isolated = false;

      if (nextActive) {
        activeChainPolicy = resolveChainNodePolicy(metaDb, nextActive);
        if (!allowed(activeChainPolicy, effective.viewer)) {
          isolated = true;
          nextActive = null;
          nextPushed = null;
        } else {
          const origTrace = Array.isArray(nextActive.reasoningTrace) ? nextActive.reasoningTrace : [];
          const filteredTrace = origTrace.filter((step) => allowed(resolveChainNodePolicy(metaDb, step), effective.viewer));
          nextActive = {
            ...nextActive,
            audience: activeChainPolicy.audience,
            scene: activeChainPolicy.scene,
            reasoningTrace: filteredTrace,
            ...(nonOwner && nextActive.snippet ? { snippet: redactForViewer(nextActive.snippet, effective.viewer) } : {}),
          };
        }
      }

      if (nextPushed && !isolated) {
        const pushPolicy = resolveChainNodePolicy(metaDb, nextPushed);
        if (!allowed(pushPolicy, effective.viewer)) {
          nextPushed = null;
        } else if (nonOwner && nextPushed.snippet) {
          nextPushed = { ...nextPushed, snippet: redactForViewer(nextPushed.snippet, effective.viewer) };
        }
      }

      if (isolated) {
        pulse = {
          ...rawPulse,
          activeChain: null,
          pushed: null,
          shouldDeliver: false,
          chainAction: 'isolated',
          isolated: true,
          isolationReason: 'AUDIENCE_ISOLATED',
          ...(filteredTop !== undefined ? { topCandidates: filteredTop } : {}),
        };
      } else {
        pulse = {
          ...rawPulse,
          activeChain: nextActive,
          pushed: nextPushed,
          ...(filteredTop !== undefined ? { topCandidates: filteredTop } : {}),
        };
      }
    }

    if (pulse.resetReason || (pulse.turn === 1 && win.loadedChainSig) || !pulse.activeChain) {
      clearLoadedEvidence(win);
    }
    win.wallObservedMs = nowMs();
    win.lastChainAction = pulse.chainAction;

    // 同步维护 Native / 通用稳定推理链文本槽位 + 无打扰 MCP 增量回执槽位
    if (pulse.chainAction === 'isolated') {
      win.loadedChainBlock = '';
      win.loadedChainSig = null;
      win.loadedChainPolicy = null;
      win.pendingMcpDelta = null;
      win.pendingMcpPolicy = null;
      win.suppressedCount += 1;
    } else if (pulse.chainAction === 'loaded' || pulse.chainAction === 'updated') {
      const nextSig = pulse.activeChain
        ? `${pulse.activeChain.chainId}:v${pulse.stageVersion}:${pulse.activeChain.primaryPtr}`
        : null;
      const chainPolicy = activeChainPolicy || (pulse.activeChain ? resolveChainNodePolicy(metaDb, pulse.activeChain) : null);
      if (nextSig !== win.loadedChainSig) {
        win.loadedChainBlock = renderActiveChainBlock(pulse.activeChain, effective.enforced ? effective.viewer : undefined);
        win.loadedChainSig = nextSig;
        win.loadedChainPolicy = chainPolicy;
      }
      if (pulse.activeChain && nextSig && nextSig !== win.lastConsumedMcpSig) {
        win.pendingMcpDelta = buildCompactMcpDelta(pulse.chainAction, pulse.activeChain, pulse.stageVersion);
        win.pendingMcpPolicy = chainPolicy;
      } else {
        win.pendingMcpDelta = null;
        win.pendingMcpPolicy = null;
      }
    } else if (pulse.chainAction === 'held') {
      // 话题维持期间绝不改动 loadedChainBlock，亦不重复投递，且 MCP 增量回执严格返回 null！
      win.suppressedCount += 1;
      win.pendingMcpDelta = null;
      win.pendingMcpPolicy = null;
    } else if (pulse.chainAction === 'unloaded') {
      clearLoadedEvidence(win);
    } else {
      win.pendingMcpDelta = null;
      win.pendingMcpPolicy = null;
    }

    const effectiveTriggerTrack = (pulse.activeChain && pulse.activeChain.triggerTrack) || pulse.triggerTrack || null;
    let delivery = {
      attempted: false,
      delivered: false,
      skipped: true,
      reason: pulse.chainAction === 'held' ? 'chain-held-no-reinject' : pulse.chainAction,
      host: effHost,
      workspace: effWorkspace || null,
      stageVersion: pulse.stageVersion,
      chainAction: pulse.chainAction,
      triggerTrack: effectiveTriggerTrack,
    };

    if (pulse.shouldDeliver === true && pulse.activeChain) {
      const sig = `${pulse.activeChain.chainId}:v${pulse.stageVersion}:${pulse.activeChain.primaryPtr}`;

      if (!forceDeliver && win.lastDeliveredSig === sig) {
        win.suppressedCount += 1;
        delivery = {
          attempted: false,
          delivered: false,
          skipped: true,
          reason: 'duplicate-stage-version',
          host: effHost,
          workspace: effWorkspace || null,
          stageVersion: pulse.stageVersion,
          chainAction: pulse.chainAction,
        };
      } else if (
        !forceDeliver
        && !milestone
        && pulse.chainAction === 'updated'
        && win.lastDeliveredAtMs != null
        && (ts - win.lastDeliveredAtMs) < deliveryDebounceMs
      ) {
        win.suppressedCount += 1;
        delivery = {
          attempted: false,
          delivered: false,
          skipped: true,
          reason: 'debounced',
          host: effHost,
          workspace: effWorkspace || null,
          stageVersion: pulse.stageVersion,
          chainAction: pulse.chainAction,
        };
      } else if (effHost === 'native') {
        // Native 会话：若显式 deliver=true 且绑定了 sessionRouter 则写入/注入真实会话；否则通过逐字节稳定槽位交付给 AgentLoop
        if (deliver === true && sessionRouter && typeof sessionRouter.deliverToHostSession === 'function') {
          const r = await sessionRouter.deliverToHostSession({
            host: 'native',
            workspace: effWorkspace || undefined,
            sessionId: win.targetSessionId || sid,
            title: `ECHO 动态推理链 v${pulse.stageVersion}`,
            message: win.loadedChainBlock,
            from: 'agent-soul-hmm',
            kind: 'event',
            autoHeal,
            runTurn,
            metadata: {
              source: 'hmm-active-chain',
              chainId: pulse.activeChain.chainId,
              stageVersion: pulse.stageVersion,
              chainAction: pulse.chainAction,
              triggerTrack: effectiveTriggerTrack,
              primaryPtr: pulse.activeChain.primaryPtr,
            },
          });
          if (r && r.ok && r.delivered) {
            win.lastDeliveredSig = sig;
            win.lastDeliveredAtMs = ts;
            win.deliveryCount += 1;
            if (r.resolvedSessionId) win.targetSessionId = r.resolvedSessionId;
          }
          delivery = {
            attempted: true,
            delivered: Boolean(r && r.ok && r.delivered),
            skipped: false,
            host: 'native',
            channel: (r && r.channel) || 'native-session',
            workspace: (r && r.workspace) || effWorkspace || null,
            originalSessionId: (r && r.originalSessionId) || sid,
            resolvedSessionId: (r && r.resolvedSessionId) || sid,
            healed: Boolean(r && r.healed),
            healAction: (r && r.healAction) || null,
            stageVersion: pulse.stageVersion,
            chainAction: pulse.chainAction,
            triggerTrack: effectiveTriggerTrack,
            chainId: pulse.activeChain.chainId,
            primaryPtr: pulse.activeChain.primaryPtr,
            ...(r && !r.ok ? { code: r.code || 'DELIVER_FAILED', error: r.error } : {}),
          };
          appendWindowHistory(win, delivery, ts);
        } else {
          win.lastDeliveredSig = sig;
          win.lastDeliveredAtMs = ts;
          win.deliveryCount += 1;
          delivery = {
            attempted: true,
            delivered: true,
            skipped: false,
            host: 'native',
            channel: 'native-stable-slot',
            workspace: effWorkspace || null,
            resolvedSessionId: sid,
            healed: false,
            stageVersion: pulse.stageVersion,
            chainAction: pulse.chainAction,
            triggerTrack: effectiveTriggerTrack,
            chainId: pulse.activeChain.chainId,
            primaryPtr: pulse.activeChain.primaryPtr,
          };
          appendWindowHistory(win, delivery, ts);
        }
      } else {
        // 外部宿主（dsh / antigravity 等）：显式 deliver=true 或开启 config.hmm.autoDeliverToHosts 时走 sessionRouter 真实投递
        const wantExternalDeliver = deliver === true || (deliver !== false && autoDeliverDefault && autoDeliverHosts.has(effHost));
        if (!wantExternalDeliver) {
          delivery = {
            attempted: false,
            delivered: false,
            skipped: true,
            reason: 'auto-deliver-disabled',
            host: effHost,
            workspace: effWorkspace || null,
            stageVersion: pulse.stageVersion,
            chainAction: pulse.chainAction,
          };
        } else if (!sessionRouter || typeof sessionRouter.deliverToHostSession !== 'function') {
          delivery = {
            attempted: false,
            delivered: false,
            skipped: true,
            reason: 'session-router-unavailable',
            host: effHost,
            workspace: effWorkspace || null,
            stageVersion: pulse.stageVersion,
            chainAction: pulse.chainAction,
          };
        } else {
          const r = await sessionRouter.deliverToHostSession({
            host: effHost,
            workspace: effWorkspace || undefined,
            projectId: effProjectId || undefined,
            workspaceId: workspaceId || undefined,
            sessionId: win.targetSessionId || sid,
            title: `ECHO 动态推理链 v${pulse.stageVersion}`,
            message: win.loadedChainBlock,
            from: 'agent-soul-hmm',
            kind: 'event',
            autoHeal,
            metadata: {
              source: 'hmm-active-chain',
              chainId: pulse.activeChain.chainId,
              stageVersion: pulse.stageVersion,
              chainAction: pulse.chainAction,
              triggerTrack: effectiveTriggerTrack,
              primaryPtr: pulse.activeChain.primaryPtr,
            },
          });
          if (r && r.ok && r.delivered) {
            win.lastDeliveredSig = sig;
            win.lastDeliveredAtMs = ts;
            win.deliveryCount += 1;
            if (r.resolvedSessionId) win.targetSessionId = r.resolvedSessionId;
          }
          delivery = {
            attempted: true,
            delivered: Boolean(r && r.ok && r.delivered),
            skipped: false,
            host: effHost,
            channel: (r && r.channel) || null,
            workspace: (r && r.workspace) || effWorkspace || null,
            originalSessionId: (r && r.originalSessionId) || win.targetSessionId || sid,
            resolvedSessionId: (r && r.resolvedSessionId) || null,
            healed: Boolean(r && r.healed),
            healAction: (r && r.healAction) || null,
            queuedToInbox: Boolean(r && r.queuedToInbox),
            stageVersion: pulse.stageVersion,
            chainAction: pulse.chainAction,
            triggerTrack: effectiveTriggerTrack,
            chainId: pulse.activeChain.chainId,
            primaryPtr: pulse.activeChain.primaryPtr,
            ...(r && !r.ok ? { code: r.code || 'DELIVER_FAILED', stage: r.stage || null, error: r.error } : {}),
          };
          appendWindowHistory(win, delivery, ts);
        }
      }

      if (bus && typeof bus.emit === 'function') {
        try {
          bus.emit('echo:proactive-push', {
            sessionId: sid,
            host: effHost,
            chainAction: pulse.chainAction,
            triggerTrack: effectiveTriggerTrack,
            stageVersion: pulse.stageVersion,
            pushed: pulse.pushed,
            activeChain: pulse.activeChain,
            topicShifted: pulse.topicShifted,
            delivery,
          }).catch(() => {});
        } catch (e) {
          log('[hmm-dispatcher] bus.emit 失败: ' + String((e && e.message) || e));
        }
      }
    }

    // 候选《墨》自动提炼：窗口到达 updated（阶段性成果）或显式 extractCandidate 时产出结构化候选
    // 铁律：仅允许 fact / gain / loss，绝不自动生成已生效 promise，等待人工确认才写 SQLite！
    let extractedCandidate = null;
    if (!pulse.isolated && (pulse.chainAction === 'updated' || wantExtractCandidate === true)) {
      const extRes = extractCandidate({
        sessionId: sid,
        host: effHost,
        type: candidateType || undefined,
        text: candidateText || text || (pulse.activeChain && pulse.activeChain.snippet) || '',
        ref: candidateRef || (pulse.activeChain && pulse.activeChain.primaryPtr) || null,
        feel: candidateFeel || null,
        activeChain: pulse.activeChain,
        stageVersion: pulse.stageVersion,
        dedupeByStage: wantExtractCandidate !== true,
        scene: scene || (effective.enforced && effective.viewer && effective.viewer.scene) || undefined,
        groupId: groupId || (effective.enforced && effective.viewer && effective.viewer.groupId) || undefined,
        peerId: peerId || (effective.enforced && effective.viewer && effective.viewer.peerId) || undefined,
        ts,
      });
      if (extRes && extRes.ok && extRes.candidate) {
        extractedCandidate = extRes.candidate;
      }
    }

    return {
      ...pulse,
      delivery,
      loadedChainBlock: win.loadedChainBlock || null,
      ...(extractedCandidate ? { extractedCandidate } : {}),
    };
  }

  /**
   * 候选《墨》提炼入队（仅内存队列，绝不自动写盘，严格禁止生成 promise）。
   */
  function extractCandidate({
    sessionId,
    host = null,
    type = null,
    text = '',
    ref = null,
    feel = null,
    activeChain = null,
    stageVersion = null,
    dedupeByStage = false,
    audience = undefined,
    scene = undefined,
    groupId = undefined,
    peerId = undefined,
    ts = nowMs(),
  } = {}) {
    const sid = String(sessionId == null ? '' : sessionId).trim() || 'default';
    const rawType = type == null ? '' : String(type).trim().toLowerCase();
    if (rawType === 'promise') {
      return {
        ok: false,
        code: 'PROMISE_HUMAN_REQUIRED',
        error: '候选《墨》严禁生成 promise，承诺必须由人工主导经双闸门签署',
      };
    }

    const win = windows.get(sid) || null;
    const chain = activeChain || (typeof tracker.getActiveChain === 'function' ? tracker.getActiveChain(sid) : null);
    const bodyText = redactBeforePersist(String(text || (chain && chain.snippet) || '')).replace(/\s+/g, ' ').trim().slice(0, 320);
    if (!bodyText) {
      return { ok: false, code: 'EMPTY_CANDIDATE_TEXT', error: '候选《墨》正文不能为空' };
    }

    const vis = inferAudienceFromContext({
      audience,
      scene: scene || (win && win.scene) || undefined,
      groupId: groupId || (win && win.viewer && win.viewer.groupId) || undefined,
      peerId: peerId || (win && win.viewer && win.viewer.peerId) || undefined,
      source: sid,
    });
    const finalType = CANDIDATE_MO_TYPES.includes(rawType) ? rawType : inferCandidateType(bodyText);
    const finalRef = normalizeCandidateRef(ref || (chain && chain.primaryPtr) || '', sid);
    const chainId = chain ? chain.chainId : null;
    const ver = stageVersion != null ? Number(stageVersion) : (chain ? Number(chain.stageVersion || 0) : 0);

    // 自动提炼按 (sessionId, chainId, stageVersion) 去重；显式提炼仅按 (sessionId, type, text) 精确去重
    for (const existing of candidates.values()) {
      if (existing.status !== 'pending' || existing.sessionId !== sid) continue;
      if (dedupeByStage && chainId && ver > 0 && existing.chainId === chainId && existing.stageVersion === ver) {
        return { ok: true, deduplicated: true, candidate: { ...existing } };
      }
      if (existing.type === finalType && existing.text === bodyText) {
        return { ok: true, deduplicated: true, candidate: { ...existing } };
      }
    }

    while (candidates.size >= MAX_CANDIDATES) {
      let evictKey = null;
      for (const [k, v] of candidates) {
        if (v.status !== 'pending') { evictKey = k; break; }
      }
      if (!evictKey) evictKey = candidates.keys().next().value;
      if (evictKey === undefined) break;
      candidates.delete(evictKey);
    }

    candidateSeq += 1;
    const id = `cand-${ts}-${candidateSeq}`;
    const rec = {
      id,
      sessionId: sid,
      host: normalizeHostId(host || (win && win.host) || 'native') || 'native',
      type: finalType,
      text: bodyText,
      ref: finalRef,
      feel: feel == null ? null : redactBeforePersist(String(feel)).trim().slice(0, 160) || null,
      audience: vis.audience,
      scene: vis.scene,
      status: 'pending',
      chainId,
      stageVersion: ver,
      primaryPtr: chain ? chain.primaryPtr : null,
      crossPlatform: Boolean(chain && chain.crossPlatform),
      sourceTerms: chain && Array.isArray(chain.sourceTerms) ? chain.sourceTerms.slice(0, 8) : [],
      createdAt: new Date(ts).toISOString(),
      decidedAt: null,
      ledgerRowId: null,
    };
    candidates.set(id, rec);
    return { ok: true, deduplicated: false, candidate: { ...rec } };
  }

  function listCandidates({ status = 'pending', sessionId = null, limit = 50, viewer = undefined } = {}) {
    const wantStatus = String(status == null ? 'pending' : status).trim().toLowerCase();
    const wantSid = sessionId ? String(sessionId).trim() : null;
    const cap = Number.isFinite(Number(limit)) && Number(limit) > 0
      ? Math.max(1, Math.min(200, Math.floor(Number(limit))))
      : 50;
    const hasViewer = viewer !== undefined;
    const nonOwner = hasViewer && !isPrivilegedViewer(viewer);

    let pendingCount = 0;
    const matched = [];
    for (const c of candidates.values()) {
      if (hasViewer && !allowed(c, viewer)) continue;
      if (c.status === 'pending') pendingCount += 1;
      if (wantStatus !== 'all' && c.status !== wantStatus) continue;
      if (wantSid && c.sessionId !== wantSid) continue;
      matched.push(nonOwner
        ? { ...c, text: redactForViewer(c.text, viewer), feel: c.feel ? redactForViewer(c.feel, viewer) : null }
        : { ...c });
    }
    matched.reverse();
    return {
      ok: true,
      count: matched.slice(0, cap).length,
      totalMatched: matched.length,
      pendingCount,
      candidates: matched.slice(0, cap),
    };
  }

  function getCandidate(id) {
    const key = String(id == null ? '' : id).trim();
    if (!key) return null;
    const rec = candidates.get(key);
    return rec ? { ...rec } : null;
  }

  /**
   * 审核决策候选《墨》：accept（写入 SQLite mo_ledger）或 dismiss（忽略）。
   * 铁律：readonly 硬拒 SOUL_READONLY；promise 硬拒 PROMISE_HUMAN_REQUIRED！
   */
  async function decideCandidate({
    id,
    decision,
    type = null,
    text = null,
    ref = null,
    feel = undefined,
    sessionId = null,
    ledgerService = null,
    readonly = false,
    ts = nowMs(),
  } = {}) {
    if (readonly === true) {
      return {
        ok: false,
        status: 'rejected',
        reason: 'UNAVAILABLE',
        code: 'SOUL_READONLY',
        service: 'online',
        error: '只读模式下禁止审核写入候选《墨》',
      };
    }

    const candId = String(id == null ? '' : id).trim();
    const act = String(decision == null ? '' : decision).trim().toLowerCase();
    if (!candId) {
      return { ok: false, code: 'INVALID_INPUT', error: '缺少候选 id' };
    }
    if (act !== 'accept' && act !== 'dismiss') {
      return { ok: false, code: 'INVALID_INPUT', error: 'decision 仅支持 accept | dismiss' };
    }

    const overrideType = type == null ? '' : String(type).trim().toLowerCase();
    if (overrideType === 'promise') {
      return {
        ok: false,
        code: 'PROMISE_HUMAN_REQUIRED',
        error: '候选《墨》决策接口硬拒 promise，承诺必须由人工主导走双闸门签署',
      };
    }

    const rec = candidates.get(candId);
    if (!rec) {
      return { ok: false, code: 'CANDIDATE_NOT_FOUND', error: '未找到指定候选《墨》: ' + candId };
    }
    if (rec.type === 'promise') {
      return {
        ok: false,
        code: 'PROMISE_HUMAN_REQUIRED',
        error: '候选《墨》决策接口硬拒 promise，承诺必须由人工主导走双闸门签署',
      };
    }
    if (rec.status !== 'pending') {
      return {
        ok: false,
        code: 'CANDIDATE_ALREADY_DECIDED',
        error: '该候选已被处理（当前状态: ' + rec.status + '）',
        candidate: { ...rec },
      };
    }

    const decidedAt = new Date(ts).toISOString();
    if (act === 'dismiss') {
      rec.status = 'dismissed';
      rec.decidedAt = decidedAt;
      return { ok: true, decision: 'dismiss', candidate: { ...rec } };
    }

    // accept 分支：严格校验类型白名单（fact / gain / loss）并写入 SQLite mo_ledger
    const finalType = overrideType || rec.type;
    if (!CANDIDATE_MO_TYPES.includes(finalType)) {
      return {
        ok: false,
        code: finalType === 'promise' ? 'PROMISE_HUMAN_REQUIRED' : 'BAD_TYPE',
        error: '候选《墨》确认入库仅允许 fact / gain / loss，收到: ' + finalType,
      };
    }
    const finalText = text != null && String(text).trim() ? String(text).trim().slice(0, 600) : rec.text;
    const finalRef = ref != null && String(ref).trim() ? String(ref).trim() : rec.ref;
    const finalFeel = feel !== undefined ? (feel == null ? null : String(feel).trim() || null) : rec.feel;

    if (!ledgerService || typeof ledgerService.append !== 'function') {
      return {
        ok: false,
        code: 'LEDGER_SERVICE_UNAVAILABLE',
        error: 'SQLite《墨》账本服务不可用，无法写入 mo_ledger',
      };
    }

    const rawActorSid = String(sessionId || '').trim();
    const actorSessionId = CANONICAL_UUID_RE.test(rawActorSid) ? rawActorSid : SYSTEM_SEED_SESSION_ID;

    const appendRes = await ledgerService.append({
      type: finalType,
      text: finalText,
      ref: finalRef,
      feel: finalFeel,
      sessionId: actorSessionId,
      byUser: true,
      allowPromise: false,
    });
    if (!appendRes || !appendRes.ok) {
      return {
        ok: false,
        code: (appendRes && appendRes.code) || 'LEDGER_WRITE_FAILED',
        error: (appendRes && (appendRes.message || appendRes.error)) || '写入 SQLite mo_ledger 失败',
        candidate: { ...rec },
      };
    }

    rec.type = finalType;
    rec.text = finalText;
    rec.ref = finalRef;
    rec.feel = finalFeel;
    rec.status = 'accepted';
    rec.decidedAt = decidedAt;
    rec.ledgerRowId = appendRes.row ? appendRes.row.rowId : null;

    return {
      ok: true,
      decision: 'accept',
      candidate: { ...rec },
      ledgerRow: appendRes.row || null,
    };
  }

  /** Forward citation diagnostics and verified human actions to the tracker. */
  function evaluateImplicitAdoption({
    sessionId,
    assistantText,
    graphDb = null,
    readonly = false,
    verifiedHumanAction = false,
    edgeReinforceDelta = 0.05,
    ignoreThreshold = 3,
    nowMs: explicitNowMs = undefined,
  } = {}) {
    if (typeof tracker.evaluateImplicitAdoption !== 'function') {
      return { ok: false, code: 'IMPLICIT_ADOPTION_UNSUPPORTED', evaluated: false, adopted: false, damped: false };
    }
    const ts = Number.isFinite(Number(explicitNowMs)) ? Number(explicitNowMs) : nowMs();
    const res = tracker.evaluateImplicitAdoption({
      sessionId,
      assistantText,
      graphDb,
      readonly,
      verifiedHumanAction: verifiedHumanAction === true,
      edgeReinforceDelta,
      ignoreThreshold,
      nowMs: ts,
    });
    if (verifiedHumanAction === true && !readonly && res && (res.damped === true || res.unloaded === true)) {
      const sid = String(sessionId == null ? '' : sessionId).trim() || 'default';
      const win = windows.get(sid);
      if (win) {
        win.loadedChainBlock = '';
        win.loadedChainSig = null;
        win.loadedChainPolicy = null;
        win.lastDeliveredSig = null;
        win.pendingMcpDelta = null;
        win.pendingMcpPolicy = null;
        win.lastConsumedMcpSig = null;
        win.lastChainAction = 'unloaded';
      }
    }
    return res;
  }

  /**
   * 无打扰 MCP 增量回执接口：
   *   - 仅当窗口刚进入 loaded 或 updated 且该版本尚未随 MCP 回执送出时，返回紧凑 JSON 摘要；
   *   - held / observing / unloaded 状态下严格返回 null（0 字节不占上下文）！
   */
  function consumePendingMcpDelta(sessionIdOrOpts) {
    const isObj = Boolean(sessionIdOrOpts && typeof sessionIdOrOpts === 'object');
    const rawSid = isObj ? sessionIdOrOpts.sessionId : sessionIdOrOpts;
    const explicitViewer = isObj && Object.prototype.hasOwnProperty.call(sessionIdOrOpts, 'viewer')
      ? sessionIdOrOpts.viewer
      : undefined;
    const sid = String(rawSid == null ? '' : rawSid).trim() || 'default';
    const win = currentWindow(sid) || null;
    const trackerState = typeof tracker.getSessionState === 'function' ? tracker.getSessionState(sid) : null;
    const effectiveState = (win && win.lastChainAction === 'isolated')
      ? 'isolated'
      : ((trackerState && trackerState.exists && trackerState.windowState)
        ? trackerState.windowState
        : (win ? win.lastChainAction : 'observing'));

    // 硬守卫：held / observing / unloaded / isolated 一律严格返回 null，0 字节不打扰上下文
    if (effectiveState !== 'loaded' && effectiveState !== 'updated') {
      if (win) win.pendingMcpDelta = null;
      return null;
    }

    const viewer = explicitViewer !== undefined ? explicitViewer : (win && win.viewerEnforced ? win.viewer : undefined);
    const hasViewer = viewer !== undefined;
    const nonOwner = hasViewer && !isPrivilegedViewer(viewer);

    if (win && win.pendingMcpDelta && win.pendingMcpDelta.sig !== win.lastConsumedMcpSig) {
      if (hasViewer && !allowed(win.pendingMcpPolicy || resolveChainNodePolicy(null, win.pendingMcpDelta.payload), viewer)) {
        return null;
      }
      const delta = win.pendingMcpDelta;
      win.lastConsumedMcpSig = delta.sig;
      win.pendingMcpDelta = null;
      const payload = { ...delta.payload };
      if (nonOwner && payload.snippet) payload.snippet = redactForViewer(payload.snippet, viewer);
      return payload;
    }

    // 兜底：若调用方绕过 observeAndDeliver 直接调用了 tracker.observeTurn 进入 loaded/updated
    const activeChain = trackerState && trackerState.activeChain;
    if (activeChain) {
      if (hasViewer && !allowed(resolveChainNodePolicy(null, activeChain), viewer)) {
        return null;
      }
      const built = buildCompactMcpDelta(effectiveState, activeChain, trackerState.stageVersion);
      if (built) {
        const targetWin = win || ensureWindow(sid, {}, nowMs());
        if (built.sig !== targetWin.lastConsumedMcpSig) {
          targetWin.lastConsumedMcpSig = built.sig;
          targetWin.pendingMcpDelta = null;
          const payload = { ...built.payload };
          if (nonOwner && payload.snippet) payload.snippet = redactForViewer(payload.snippet, viewer);
          return payload;
        }
      }
    }

    return null;
  }

  /**
   * 供 Native AgentLoop 读取的逐字节稳定推理链块（话题维持期间 0 变化，卸载后返回空串）。
   * 可选传入 viewer：未授权受众返回空串，非 owner 视角自动脱敏。
   */
  function getLoadedChainBlock(sessionId, viewer = undefined) {
    const sid = String(sessionId == null ? '' : sessionId).trim() || 'default';
    const win = currentWindow(sid);
    const effectiveViewer = viewer !== undefined ? viewer : (win && win.viewerEnforced ? win.viewer : undefined);
    if (win) {
      if (!win.loadedChainBlock) return '';
      if (effectiveViewer !== undefined) {
        const pol = win.loadedChainPolicy || { audience: DEFAULT_AUDIENCE, scene: DEFAULT_SCENE };
        if (!allowed(pol, effectiveViewer)) return '';
        if (!isPrivilegedViewer(effectiveViewer)) return redactForViewer(win.loadedChainBlock, effectiveViewer);
      }
      return win.loadedChainBlock || '';
    }
    const active = typeof tracker.getActiveChain === 'function' ? tracker.getActiveChain(sid) : null;
    return active ? renderActiveChainBlock(active, effectiveViewer) : '';
  }

  function getLoadedChainEvidence(sessionId, viewer = undefined) {
    const text = getLoadedChainBlock(sessionId, viewer);
    if (!text) return null;
    const active = tracker.getActiveChain?.(sessionId);
    return { text, ptr: active?.primaryPtr || null, sourceId:active?.primarySid || null,
      stageVersion:active?.stageVersion || null };
  }

  function getWindowState(sessionId, ts = nowMs()) {
    const sid = String(sessionId == null ? '' : sessionId).trim() || 'default';
    const win = currentWindow(sid) || null;
    const base = tracker.getSessionState(sid, ts);
    const history = (win && win.deliveryHistory.length)
      ? win.deliveryHistory.slice(-maxHistory)
      : (Array.isArray(base.deliveryHistory) ? base.deliveryHistory : []);
    return {
      ...base,
      host: (win && win.host) || base.host || null,
      workspace: (win && win.workspace) || base.workspace || null,
      targetSessionId: win ? win.targetSessionId : sid,
      hasLoadedBlock: Boolean(win && win.loadedChainBlock),
      hasPendingMcpDelta: Boolean(win && win.pendingMcpDelta && (base.windowState === 'loaded' || base.windowState === 'updated')),
      deliveryCount: win ? win.deliveryCount : history.length,
      suppressedCount: win ? win.suppressedCount : 0,
      deliveryHistory: history,
    };
  }

  function listWindows(ts = nowMs()) {
    syncFromControlHub(ts);
    const listed = tracker.listSessions();
    const seen = new Set();
    const merged = [];

    for (const item of listed.sessions || []) {
      seen.add(item.sessionId);
      const win = windows.get(item.sessionId) || null;
      merged.push({
        ...item,
        host: (win && win.host) || item.host || null,
        workspace: (win && win.workspace) || item.workspace || null,
        targetSessionId: win ? win.targetSessionId : item.sessionId,
        hasLoadedBlock: Boolean(win && win.loadedChainBlock),
        deliveryCount: win ? win.deliveryCount : (Array.isArray(item.deliveryHistory) ? item.deliveryHistory.length : 0),
        suppressedCount: win ? win.suppressedCount : 0,
        deliveryHistory: win ? win.deliveryHistory.slice(-5) : (item.deliveryHistory || []),
      });
    }

    for (const win of windows.values()) {
      if (seen.has(win.sessionId)) continue;
      merged.push({
        sessionId: win.sessionId,
        host: win.host,
        workspace: win.workspace || null,
        targetSessionId: win.targetSessionId,
        turn: 0,
        topicEpoch: 0,
        topicShifts: 0,
        totalPushes: 0,
        totalAcks: 0,
        totalReclaimedNodes: 0,
        windowState: 'observing',
        stageVersion: 0,
        activeChain: null,
        activeNodeCount: 0,
        activeTopicTerms: [],
        lastPushedPtr: null,
        hasLoadedBlock: Boolean(win.loadedChainBlock),
        deliveryCount: win.deliveryCount,
        suppressedCount: win.suppressedCount,
        deliveryHistory: win.deliveryHistory.slice(-5),
        lastActiveAt: new Date(win.lastSeenAt).toISOString(),
      });
    }

    return {
      ok: true,
      count: merged.length,
      maxSessions: listed.maxSessions,
      autoDeliverToHosts: autoDeliverDefault,
      sessions: merged,
    };
  }

  function resetWindow(sessionId) {
    if (sessionId === '*') {
      windows.clear();
      candidates.clear();
      return tracker.resetSession('*');
    }
    const sid = String(sessionId == null ? '' : sessionId).trim() || 'default';
    windows.delete(sid);
    for (const [k, c] of Array.from(candidates.entries())) {
      if (c.sessionId === sid && c.status === 'pending') candidates.delete(k);
    }
    return tracker.resetSession(sid);
  }

  return {
    observeAndDeliver,
    touchHostSession,
    syncFromControlHub,
    getLoadedChainBlock,
    getLoadedChainEvidence,
    getWindowState,
    listWindows,
    resetWindow,
    renderActiveChainBlock,
    consumePendingMcpDelta,
    evaluateImplicitAdoption,
    extractCandidate,
    listCandidates,
    getCandidate,
    decideCandidate,
    tracker,
  };
}
