/**
 * 既视感 3.0 · DSH 宿主统一薄壳插件（认识卡轻提示 + 一次性新会话记忆初始化）
 *
 * 零外部依赖，全部能力委托本机 AgentSoul v4（127.0.0.1:7310）：
 *   1. 新会话首步（无 assistant 回复且非群聊）-> POST /api/dejavu/continuity/consume
 *      仅在用户在 Soul 面板主动确认装填时注入一次，并立刻复位待命。
 *   2. 常规轮次 -> POST /api/dejavu/recall (1.2s fail-open)
 *      命中认识卡则以 source.kind='reflection' 轻提示注入本步上下文。
 */

import fs from 'node:fs/promises';

export const name = 'reflection';

const DEFAULT_RECALL_URL = process.env.DEJAVU_URL || 'http://127.0.0.1:7310/api/dejavu/recall';
const TIMEOUT_MS = Number(process.env.DEJAVU_TIMEOUT_MS) || 1200;
const MIN_HAN = 10;

const DEFAULT_INJECT_MARKERS = [
  'Current runtime context',
  'This snapshot supersedes',
  'Time sampled while preparing',
  '[Plugin context',
  'Background subagent',
  'Agent ',
  '【此刻】',
  '【水位】',
  '【压缩摘要必须带门牌】',
  '【会话接续',
  '<compacted-summary>',
  '<system-reminder>',
  '<runtime_tail>',
  '</runtime_tail>',
  'memory-system:common',
  '<!-- memory-system',
  '[既视感]',
  'log:session-',
];

const consumedSessions = new Set();

function deriveContinuityUrl(recallUrl) {
  try {
    const u = new URL(recallUrl);
    u.pathname = '/api/dejavu/continuity/consume';
    u.search = '';
    return u.toString();
  } catch {
    return 'http://127.0.0.1:7310/api/dejavu/continuity/consume';
  }
}

function textOf(m) {
  if (!m) return '';
  const c = m.content;
  if (typeof c === 'string') return c;
  if (Array.isArray(c)) return c.filter((p) => p && p.type === 'text').map((p) => p.text || '').join(' ');
  return '';
}

function countHan(t) {
  return (String(t || '').match(/[\u4e00-\u9fa5]/g) || []).length;
}

function isInjectedText(t, markers = DEFAULT_INJECT_MARKERS) {
  if (!t || typeof t !== 'string') return true;
  const s = t.trim();
  if (!s) return true;
  const head = s.slice(0, 200);
  for (const m of markers) {
    if (s.startsWith(m) || head.includes(m)) return true;
  }
  return false;
}

export function shouldProcess(t, extraMarkers = []) {
  const markers = extraMarkers.length ? [...DEFAULT_INJECT_MARKERS, ...extraMarkers] : DEFAULT_INJECT_MARKERS;
  if (isInjectedText(t, markers)) return false;
  const s = t.trim();
  if (s.length > 900) return false;
  if (countHan(s) < MIN_HAN) return false;
  if (/[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}/i.test(s)) return false;
  return true;
}

function resolveSessionId(agent) {
  return String(
    agent?.sessionId ||
    agent?.session?.id ||
    agent?.sessionKey ||
    agent?.conversationId ||
    agent?.id ||
    ''
  ).trim();
}

function isNewDshSession(list, agent, sessionId) {
  if (!sessionId || sessionId.startsWith('qq:group:')) return false;
  if (consumedSessions.has(sessionId)) return false;
  if (list.some((m) => m && (m.role === 'assistant' || m.source?.kind === 'session-continuity'))) return false;
  const hist = Array.isArray(agent?.messages) ? agent.messages : [];
  if (hist.some((m) => m && (m.role === 'assistant' || m.source?.kind === 'session-continuity'))) return false;
  return true;
}

function findLastHumanMessage(list, markers) {
  const userMsgs = list.filter((m) => m && m.role === 'user');
  for (let i = userMsgs.length - 1; i >= 0; i--) {
    const t = textOf(userMsgs[i]).trim();
    if (!isInjectedText(t, markers)) return t;
  }
  return '';
}

async function logScore(scoreLogPath, q, data) {
  if (!scoreLogPath) return;
  try {
    const line = JSON.stringify({
      v: 3,
      t: new Date().toISOString(),
      q: String(q).replace(/\s+/g, ' ').slice(0, 80),
      hit: Boolean(data?.hit),
      cardId: data?.cardId || data?.top?.cardId || null,
      topic: data?.topic || data?.top?.topic || null,
      s1: data?.score ?? data?.top?.s1 ?? null,
      z: data?.z ?? data?.top?.z ?? null,
      reason: data?.reason || (data?.hit ? 'hit' : 'miss'),
      ms: data?.ms ?? null,
    });
    await fs.appendFile(scoreLogPath, line + '\n', 'utf-8');
  } catch { /* 记录失败不影响主流程 */ }
}

async function postJson(url, body, timeoutMs = TIMEOUT_MS) {
  try {
    const res = await fetch(url, {
      method: 'POST',
      headers: { 'Content-Type': 'application/json' },
      body: JSON.stringify(body),
      signal: AbortSignal.timeout(timeoutMs),
    });
    if (!res || !res.ok) return null;
    return await res.json();
  } catch {
    return null;
  }
}

export async function recallFromSoul(text, sessionId, endpoint = DEFAULT_RECALL_URL, opts = {}) {
  const data = await postJson(endpoint, { text, sessionId }, opts.timeoutMs || TIMEOUT_MS);
  if (!data) return null;
  if (opts.scoreLog) await logScore(opts.scoreLog, text, data);
  if (data.hit && data.hint) return String(data.hint);
  return null;
}

export function apply(ctx, config = {}) {
  const recallEndpoint = String(config?.endpoint || DEFAULT_RECALL_URL);
  const continuityEndpoint = String(config?.continuityEndpoint || deriveContinuityUrl(recallEndpoint));
  const timeoutMs = Number(config?.timeoutMs) || TIMEOUT_MS;
  const scoreLog = String(config?.scoreLog || process.env.DEJAVU_SCORE_LOG || '').trim();
  const extraMarkers = Array.isArray(config?.extraMarkers) ? config.extraMarkers.map(String) : [];
  const markers = extraMarkers.length ? [...DEFAULT_INJECT_MARKERS, ...extraMarkers] : DEFAULT_INJECT_MARKERS;

  ctx.on('agent/pre-step', async ({ agent, signal }, next) => {
    const decision = await next();

    try {
      if (!decision || decision.kind === 'reject' || (signal && signal.aborted)) return decision;

      const list = Array.isArray(decision.messages) ? decision.messages : [];
      const sessionId = resolveSessionId(agent);
      const humanText = findLastHumanMessage(list, markers);
      if (!humanText) return decision;

      // 1. 新会话首步：优先检查用户在 Soul 面板主动装填的一次性记忆初始化
      if (isNewDshSession(list, agent, sessionId)) {
        const initRes = await postJson(continuityEndpoint, {
          host: 'dsh',
          sessionId,
          isNewSession: true,
          firstUserText: humanText,
        }, timeoutMs);
        if (initRes && initRes.injected && initRes.text) {
          consumedSessions.add(sessionId);
          if (consumedSessions.size > 200) consumedSessions.clear();
          const initMsg = {
            role: 'user',
            id: 'continuity-' + Date.now().toString(36) + '-' + Math.random().toString(36).slice(2, 8),
            content: [{ type: 'text', text: String(initRes.text) }],
            source: { kind: 'session-continuity', form: 'init', summary: '既视感3.0新会话初始化' },
          };
          return { ...decision, messages: [initMsg, ...list] };
        }
      }

      // 2. 常规认识卡轻提示
      if (list.some((m) => m && m.source && m.source.kind === 'reflection')) return decision;
      if (!shouldProcess(humanText, extraMarkers)) return decision;

      const hint = await recallFromSoul(humanText, sessionId, recallEndpoint, { timeoutMs, scoreLog });
      if (!hint) return decision;

      const msg = {
        role: 'user',
        id: 'reflection-' + Date.now().toString(36) + '-' + Math.random().toString(36).slice(2, 8),
        content: [{ type: 'text', text: hint }],
        source: { kind: 'reflection', form: 'hint', summary: '既视感认识卡' },
      };
      return { ...decision, messages: [msg, ...list] };
    } catch {
      return decision;
    }
  });
}
