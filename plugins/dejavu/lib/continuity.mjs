/**
 * 既视感 3.0 · 新会话记忆初始化（会话接续 2.0）核心模块
 *
 * 定位：既视感下属能力，部署在 AgentSoul v4，统一向所有接入 Soul 的宿主开放
 *      （AgentSoul 原生会话 / Antigravity / DSH）。
 *
 * 铁律：
 *   1. 默认常驻「待命（disarmed）」，绝不对每个新会话自动注入；
 *   2. 仅当用户在面板预览并确认「装填给下一个新会话」后才进入「已装填（armed）」；
 *   3. 下一个符合条件的真实人类新主会话到达时，在 SQLite 事务内原子消费一次并立即自动复位为待命；
 *   4. 四道防抢铁闸：原子消费锁 + 新会话真身判据 + 子代理/委员会首句拦截 + 可选目标宿主锁定。
 */

import fs from 'node:fs';
import path from 'node:path';
import { openSqlite } from './db.mjs';
import {
  ensureDejaVuSchema,
  listCards,
  getCard,
  getContinuityArm,
  setContinuityArm,
  clearContinuityArm,
  consumeContinuityArmAtomic,
  listContinuityLog,
} from './store.mjs';
import { isPollutedDialogueRow, countHan } from './engine.mjs';

export const SUBAGENT_SESSION_RE = /^(execution-|committee-|aa_|swarm-|subagent-|qq:group:)/i;
export const SUBAGENT_USER_RE = /^(你是智能体委员会|你是器官|你是独立|你是这个工作区|你在审计|你的任务：|任务：|任务单|执行单|\[Swarm\s|【任务|请审计|Review\s|Replay\s|Background subagent|Team message from|Current runtime context|This snapshot supersedes|Time sampled while preparing|<system-reminder>)/i;
const TOOL_ONLY_ASSISTANT_RE = /^(\[tool_calls\]|\[tool_call\]|\[thinking\])/i;

export function estimateTokensCn(text) {
  const s = String(text || '');
  if (!s) return 0;
  const han = countHan(s);
  const nonHan = Math.max(0, s.length - han);
  return Math.ceil(han * 0.72 + nonHan * 0.3);
}

export function isSubagentRequest({ sessionId = '', firstUserText = '', extraNonHumanPrefixes = [] } = {}) {
  const sid = String(sessionId || '').trim();
  const txt = String(firstUserText || '').trim();
  if (sid && SUBAGENT_SESSION_RE.test(sid)) return { blocked: true, reason: 'subagent_session_prefix' };
  if (txt && SUBAGENT_USER_RE.test(txt)) return { blocked: true, reason: 'subagent_prompt_prefix' };
  if (txt && Array.isArray(extraNonHumanPrefixes)) {
    for (const p of extraNonHumanPrefixes) {
      if (p && txt.startsWith(String(p))) return { blocked: true, reason: 'subagent_custom_prefix' };
    }
  }
  if (txt && (txt.includes('作业规范：') || txt.includes('一单一容器') || txt.includes('盲审阶段严禁'))) {
    return { blocked: true, reason: 'subagent_prompt_marker' };
  }
  return { blocked: false, reason: 'ok' };
}

function isCleanHumanUser(row, extraNonHumanPrefixes = []) {
  if (!row || row.content_class !== 'dialogue' || row.role !== 'user') return false;
  if (isPollutedDialogueRow(row, extraNonHumanPrefixes)) return false;
  const s = String(row.text || '').trim();
  if (!s || SUBAGENT_USER_RE.test(s)) return false;
  if (countHan(s) < 4) return false;
  return true;
}

function isCleanHumanAssistant(row) {
  if (!row || row.content_class !== 'dialogue' || row.role !== 'assistant') return false;
  const s = String(row.text || '').trim();
  if (!s || TOOL_ONLY_ASSISTANT_RE.test(s)) return false;
  if (countHan(s) < 4) return false;
  return true;
}

function detectHostFromSession(sessionId) {
  const s = String(sessionId || '');
  if (s.startsWith('agy-')) return 'antigravity';
  if (s.startsWith('session-')) return 'dsh';
  if (s.startsWith('s_')) return 'soul';
  return 'other';
}

function hostLabel(host) {
  if (host === 'antigravity') return 'Antigravity';
  if (host === 'dsh') return 'DSH';
  if (host === 'soul') return 'AgentSoul';
  return host || '未知';
}

function fmtShortTime(iso) {
  if (!iso) return '';
  try {
    const d = new Date(iso);
    const pad = (n) => String(n).padStart(2, '0');
    return `${pad(d.getMonth() + 1)}-${pad(d.getDate())} ${pad(d.getHours())}:${pad(d.getMinutes())}`;
  } catch {
    return String(iso).slice(5, 16);
  }
}

function buildCleanTurns(rows, extraNonHumanPrefixes = []) {
  const turns = [];
  let cur = null;
  for (const r of rows) {
    if (isCleanHumanUser(r, extraNonHumanPrefixes)) {
      if (cur) turns.push(cur);
      cur = {
        t: r.t,
        userSeq: Number(r.seq) || 0,
        userText: String(r.text || '').replace(/\s+/g, ' ').trim(),
        assistantSeq: null,
        assistantText: '',
      };
    } else if (cur && isCleanHumanAssistant(r)) {
      cur.assistantSeq = Number(r.seq) || 0;
      cur.assistantText = String(r.text || '').replace(/\s+/g, ' ').trim();
    }
  }
  if (cur) turns.push(cur);
  return turns;
}

function clipText(text, maxLen) {
  const s = String(text || '').trim();
  if (s.length <= maxLen) return s;
  return s.slice(0, Math.max(0, maxLen - 1)) + '…';
}

function loadNsMaps(metaDb) {
  const nsBySid = new Map();
  const sidsByNs = new Map();
  if (!metaDb) return { nsBySid, sidsByNs };
  try {
    for (const s of metaDb.prepare('SELECT echo_source_id AS sid, namespace FROM echo_index_sources').all()) {
      const ns = s.namespace || 'log';
      nsBySid.set(s.sid, ns);
      if (!sidsByNs.has(ns)) sidsByNs.set(ns, []);
      sidsByNs.get(ns).push(s.sid);
    }
  } catch {}
  return { nsBySid, sidsByNs };
}

function hasGnTable(db) {
  if (!db) return false;
  try {
    const r = db.prepare("SELECT 1 AS ok FROM sqlite_master WHERE type='table' AND name='gn' LIMIT 1").get();
    return Boolean(r && r.ok);
  } catch {
    return false;
  }
}

/**
 * 识别最近的真实人类主会话列表（过滤委员会/Swarm/器官子代理）。
 * 优先走 echo-graph.db 的 gn 时间索引；若未构建图库，自动平滑退化到 meta.sqlite 的 echo_words。
 */
export function listMainSessions(metaDb, graphDb, limit = 20, extraNonHumanPrefixes = []) {
  if (!metaDb) return [];
  const lim = Math.max(1, Math.min(40, Number(limit) || 20));
  const { nsBySid } = loadNsMaps(metaDb);

  let candidates = [];
  if (hasGnTable(graphDb)) {
    candidates = graphDb.prepare(`
      SELECT sid, session, COUNT(*) AS nodes, MAX(t_ms) AS maxT, MIN(t_ms) AS minT
      FROM gn
      WHERE kind = 'word'
      GROUP BY sid, session
      ORDER BY maxT DESC
      LIMIT 90
    `).all();
  } else {
    try {
      candidates = metaDb.prepare(`
        SELECT echo_source_id AS sid, session, COUNT(*) AS nodes, MAX(t) AS maxIso
        FROM echo_words
        WHERE content_class = 'dialogue'
        GROUP BY echo_source_id, session
        ORDER BY maxIso DESC
        LIMIT 90
      `).all().map((r) => ({
        sid: r.sid,
        session: r.session,
        nodes: r.nodes,
        maxT: Date.parse(r.maxIso) || 0,
      }));
    } catch {
      candidates = [];
    }
  }

  const getDialogue = metaDb.prepare(`
    SELECT seq, t, role, content_class, text
    FROM echo_words
    WHERE echo_source_id = ? AND session = ? AND content_class = 'dialogue'
    ORDER BY seq ASC
  `);

  const out = [];
  const seenSess = new Set();
  for (const c of candidates) {
    if (!c.session || seenSess.has(c.session)) continue;
    if (SUBAGENT_SESSION_RE.test(c.session)) continue;
    const rows = getDialogue.all(c.sid, c.session);
    const firstUser = rows.find((r) => r.role === 'user');
    if (firstUser && SUBAGENT_USER_RE.test(String(firstUser.text || '').trim())) continue;
    const cleanUsers = rows.filter((r) => isCleanHumanUser(r, extraNonHumanPrefixes));
    if (cleanUsers.length < 2) continue;

    seenSess.add(c.session);
    const lastU = cleanUsers[cleanUsers.length - 1];
    out.push({
      sessionId: c.session,
      sid: c.sid,
      ns: nsBySid.get(c.sid) || 'log',
      host: detectHostFromSession(c.session),
      nodes: Number(c.nodes) || 0,
      cleanTurns: cleanUsers.length,
      lastAt: c.maxT ? new Date(Number(c.maxT)).toISOString() : (lastU.t || null),
      lastUserPreview: clipText(String(lastU.text || '').replace(/\s+/g, ' '), 68),
    });
    if (out.length >= lim) break;
  }
  return out;
}

function extractSessionTailTurns(metaDb, sid, sessionId, wantTurns = 4, extraNonHumanPrefixes = []) {
  const rows = metaDb.prepare(`
    SELECT seq, t, role, content_class, text
    FROM echo_words
    WHERE echo_source_id = ? AND session = ? AND content_class = 'dialogue'
    ORDER BY seq ASC
  `).all(sid, sessionId);
  const turns = buildCleanTurns(rows, extraNonHumanPrefixes);
  return {
    totalTurns: turns.length,
    turns: turns.slice(-Math.max(1, Math.min(10, wantTurns))),
  };
}

function extractCardCrossSessionEpisodes(metaDb, sidsByNs, card, maxEpisodes = 3, extraNonHumanPrefixes = []) {
  if (!metaDb) return [];
  const ptrs = Array.isArray(card.evidencePtrs) ? card.evidencePtrs : [];
  const getWindow = metaDb.prepare(`
    SELECT seq, t, role, content_class, text
    FROM echo_words
    WHERE echo_source_id = ? AND session = ? AND content_class = 'dialogue' AND seq BETWEEN ? AND ?
    ORDER BY seq ASC
  `);

  const episodes = [];
  const seenSess = new Set();
  for (const ptr of ptrs) {
    if (episodes.length >= maxEpisodes) break;
    const m = /^([^:]+):([^#]+)#seq=(\d+)$/.exec(String(ptr || ''));
    if (!m) continue;
    const [, ns, sess, seqStr] = m;
    if (SUBAGENT_SESSION_RE.test(sess) || seenSess.has(sess)) continue;
    const seq = Number(seqStr);
    const sids = sidsByNs.get(ns) || [];
    let rows = [];
    for (const sid of sids) {
      const r = getWindow.all(sid, sess, Math.max(0, seq - 20), seq + 28);
      if (r.length) { rows = r; break; }
    }
    const turns = buildCleanTurns(rows, extraNonHumanPrefixes);
    if (!turns.length) continue;
    let bestIdx = 0;
    let bestDist = Infinity;
    turns.forEach((tr, i) => {
      const d = Math.min(
        Math.abs(tr.userSeq - seq),
        tr.assistantSeq ? Math.abs(tr.assistantSeq - seq) : Infinity,
      );
      if (d < bestDist) { bestDist = d; bestIdx = i; }
    });
    seenSess.add(sess);
    episodes.push({
      ptr,
      sessionId: sess,
      host: detectHostFromSession(sess),
      t: turns[bestIdx].t,
      turn: turns[bestIdx],
    });
  }
  episodes.sort((a, b) => (Date.parse(a.t) || 0) - (Date.parse(b.t) || 0));
  return episodes;
}

export function createDejaVuContinuity(options = {}) {
  const metaPath = String(options.metaPath || '');
  const dbPath = String(options.dbPath || options.graphPath || '');
  const graphDbPath = String(options.graphDbPath || options.graphPath || '');
  const userLabel = String(options.userLabel || '用户').trim() || '用户';
  const assistantLabel = String(options.assistantLabel || '助手').trim() || '助手';
  const extraNonHumanPrefixes = Array.isArray(options.extraNonHumanPrefixes) ? options.extraNonHumanPrefixes : [];
  const log = typeof options.log === 'function' ? options.log : () => {};

  function sameFile(a, b) {
    if (!a || !b) return false;
    return path.resolve(a).toLowerCase() === path.resolve(b).toLowerCase();
  }

  function withDbs(fn, dbMode = 'readwrite') {
    if (!dbPath) throw new Error('dbPath not configured');
    const mDb = (metaPath && fs.existsSync(metaPath)) ? openSqlite(metaPath, { mode: 'readonly' }) : null;
    const dDb = openSqlite(dbPath, { mode: dbMode });
    let gDb = null;
    const shareGraph = sameFile(dbPath, graphDbPath);
    if (shareGraph) {
      gDb = dDb;
    } else if (graphDbPath && fs.existsSync(graphDbPath)) {
      try { gDb = openSqlite(graphDbPath, { mode: 'readonly' }); } catch { gDb = null; }
    }
    try {
      if (dbMode !== 'readonly') ensureDejaVuSchema(dDb);
      return fn(mDb, dDb, gDb);
    } finally {
      try { if (mDb) mDb.close(); } catch {}
      try { if (gDb && !shareGraph) gDb.close(); } catch {}
      try { dDb.close(); } catch {}
    }
  }

  function withDejaVuDb(fn) {
    if (!dbPath) throw new Error('dbPath not configured');
    const dDb = openSqlite(dbPath, { mode: 'readwrite' });
    try {
      ensureDejaVuSchema(dDb);
      return fn(dDb);
    } finally {
      try { dDb.close(); } catch {}
    }
  }

  /**
   * 实时组装新会话记忆初始化包（所见即所得预览，不修改装填态）。
   */
  function preview(opts = {}) {
    const mode = ['latest_tail', 'cards', 'session'].includes(opts.mode) ? opts.mode : 'latest_tail';
    const wantTurns = Math.max(1, Math.min(8, Number(opts.turns) || 4));
    const maxChars = Math.max(800, Math.min(4500, Number(opts.maxChars) || 2400));
    const includeOverview = Boolean(opts.includeOverview);
    const excludeSessionId = String(opts.excludeSessionId || '').trim();
    const cardIds = Array.isArray(opts.cardIds) ? opts.cardIds.map(String).filter(Boolean).slice(0, 3) : [];
    const targetSessionId = String(opts.sessionId || '').trim();

    return withDbs((metaDb, dejavuDb, graphDb) => {
      ensureDejaVuSchema(dejavuDb);
      const { sidsByNs } = loadNsMaps(metaDb);
      const sections = [];
      let sourceSummary = '';
      const meta = { mode, includeOverview };

      if (includeOverview) {
        const activeStatus = listCards(dejavuDb, { status: 'active' })
          .filter((c) => c.cardKind === 'status')
          .slice(0, 6);
        if (activeStatus.length) {
          const lines = activeStatus.map((c) => `- ${c.topic}（${String(c.updatedAt || '').slice(5, 10)}）：${c.currentText}`);
          sections.push('### 近期活跃主线底图\n' + lines.join('\n'));
          meta.overviewCards = activeStatus.length;
        }
      }

      if (mode === 'cards') {
        if (!cardIds.length) {
          return { ok: false, error: '主题初始化模式请至少选择 1 张认识卡' };
        }
        const pickedCards = cardIds.map((id) => getCard(dejavuDb, id)).filter(Boolean);
        if (!pickedCards.length) {
          return { ok: false, error: '未找到选中的认识卡' };
        }
        const perCardBudget = Math.floor((maxChars - 260) / pickedCards.length);
        const cardBlocks = [];
        const topics = [];
        for (const card of pickedCards) {
          topics.push(card.topic);
          const eps = extractCardCrossSessionEpisodes(metaDb, sidsByNs, card, 3, extraNonHumanPrefixes);
          const lines = [
            `#### 主题：${card.topic}（${card.cardId} · 最新更新 ${String(card.updatedAt || '').slice(0, 10)}）`,
            `- 当前认识：${card.currentText}`,
          ];
          let used = lines.join('\n').length;
          if (eps.length) {
            lines.push('- 跨会话连贯原文摘录（按时间升序）：');
            for (const ep of eps) {
              const uLine = `  [${fmtShortTime(ep.t)} · ${hostLabel(ep.host)} ${ep.ptr}] ${userLabel}：${clipText(ep.turn.userText, 180)}`;
              const aLine = ep.turn.assistantText
                ? `  [${fmtShortTime(ep.t)}] ${assistantLabel}：${clipText(ep.turn.assistantText, 240)}`
                : '';
              const chunk = aLine ? (uLine + '\n' + aLine) : uLine;
              if (used + chunk.length > perCardBudget && lines.length > 3) break;
              lines.push(chunk);
              used += chunk.length;
            }
          }
          cardBlocks.push(lines.join('\n'));
        }
        sourceSummary = `指定认识卡：${topics.join('、')}`;
        sections.push('### 主题认识与跨会话原文链\n' + cardBlocks.join('\n\n'));
        meta.cardIds = pickedCards.map((c) => c.cardId);
      } else {
        if (!metaDb) {
          return { ok: false, error: '未检测到 ECHO 历史索引库（meta.sqlite）' };
        }
        const mains = listMainSessions(metaDb, graphDb, 25, extraNonHumanPrefixes);
        let chosen = null;
        if (mode === 'session' && targetSessionId) {
          chosen = mains.find((m) => m.sessionId === targetSessionId) || null;
          if (!chosen && hasGnTable(graphDb)) {
            const gRow = graphDb.prepare("SELECT sid, session, MAX(t_ms) AS maxT FROM gn WHERE session = ? AND kind = 'word' GROUP BY sid, session LIMIT 1").get(targetSessionId);
            if (gRow) {
              chosen = {
                sessionId: gRow.session,
                sid: gRow.sid,
                host: detectHostFromSession(gRow.session),
                lastAt: gRow.maxT ? new Date(Number(gRow.maxT)).toISOString() : null,
              };
            }
          }
          if (!chosen) {
            const mRow = metaDb.prepare("SELECT echo_source_id AS sid, session, MAX(t) AS maxIso FROM echo_words WHERE session = ? AND content_class = 'dialogue' GROUP BY echo_source_id, session LIMIT 1").get(targetSessionId);
            if (mRow) {
              chosen = {
                sessionId: mRow.session,
                sid: mRow.sid,
                host: detectHostFromSession(mRow.session),
                lastAt: mRow.maxIso || null,
              };
            }
          }
        } else {
          chosen = mains.find((m) => m.sessionId !== excludeSessionId) || mains[0] || null;
        }
        if (!chosen) {
          return { ok: false, error: '未找到可用的历史主会话' };
        }
        const { totalTurns, turns } = extractSessionTailTurns(metaDb, chosen.sid, chosen.sessionId, wantTurns, extraNonHumanPrefixes);
        if (!turns.length) {
          return { ok: false, error: `会话 ${chosen.sessionId} 无可提取的干净人类对话` };
        }

        const overviewLen = sections.reduce((acc, s) => acc + s.length, 0);
        const bodyBudget = Math.max(500, maxChars - overviewLen - 220);
        const formattedTurns = [];
        let accLen = 0;
        for (let i = turns.length - 1; i >= 0; i--) {
          const tr = turns[i];
          const uLine = `[${fmtShortTime(tr.t)} #${tr.userSeq}] ${userLabel}：${clipText(tr.userText, 260)}`;
          const aLine = tr.assistantText
            ? `[${fmtShortTime(tr.t)} #${tr.assistantSeq}] ${assistantLabel}：${clipText(tr.assistantText, 360)}`
            : '';
          const pair = aLine ? (uLine + '\n' + aLine) : uLine;
          if (formattedTurns.length > 0 && accLen + pair.length > bodyBudget) break;
          formattedTurns.unshift(pair);
          accLen += pair.length + 1;
        }

        sourceSummary = `${mode === 'latest_tail' ? '最近主会话热尾' : '指定主会话'}：${hostLabel(chosen.host)} ${chosen.sessionId.slice(0, 22)}（最近 ${formattedTurns.length}/${totalTurns} 轮）`;
        sections.push('### 最近连贯对话原文\n' + formattedTurns.join('\n'));
        meta.sessionId = chosen.sessionId;
        meta.host = chosen.host;
        meta.turnsIncluded = formattedTurns.length;
        meta.totalTurns = totalTurns;
      }

      const modeLabel = mode === 'latest_tail' ? '最近主会话热尾' : (mode === 'cards' ? '指定认识卡主题' : '指定历史主会话');
      const header = [
        '【会话接续 · 既视感 3.0 真实记忆初始化】',
        `> 模式：${modeLabel}｜来源：${sourceSummary}`,
        '> 以下为此前真实对话原文与认识，用于衔接上下文；请自然延续，以用户本轮最新发言为准。',
      ].join('\n');

      const text = header + '\n\n' + sections.join('\n\n');
      return {
        ok: true,
        mode,
        sourceSummary,
        text,
        chars: text.length,
        estTokens: estimateTokensCn(text),
        meta,
      };
    }, 'readwrite');
  }

  function arm(opts = {}) {
    const mode = ['latest_tail', 'cards', 'session'].includes(opts.mode) ? opts.mode : 'latest_tail';
    const targetHost = ['any', 'antigravity', 'dsh', 'soul'].includes(opts.targetHost) ? opts.targetHost : 'any';
    const ttlMinutes = opts.ttlMinutes === 0 ? 0 : Math.max(5, Math.min(720, Number(opts.ttlMinutes) || 30));
    const customText = typeof opts.customText === 'string' ? opts.customText.trim() : '';

    let payloadText = customText;
    let sourceSummary = String(opts.sourceSummary || '').trim();
    if (!payloadText) {
      const pv = preview(opts);
      if (!pv.ok) return pv;
      payloadText = pv.text;
      sourceSummary = pv.sourceSummary;
    }
    if (payloadText.length < 30) {
      return { ok: false, error: '初始化文本过短，拒绝装填' };
    }

    const nowMs = Date.now();
    const armedAt = new Date(nowMs).toISOString();
    const expiresAt = ttlMinutes > 0 ? new Date(nowMs + ttlMinutes * 60_000).toISOString() : null;
    const estTokens = estimateTokensCn(payloadText);

    const saved = withDejaVuDb((db) => setContinuityArm(db, {
      mode,
      targetHost,
      sourceSpec: {
        sessionId: opts.sessionId || '',
        cardIds: Array.isArray(opts.cardIds) ? opts.cardIds : [],
        turns: Number(opts.turns) || 4,
        maxChars: Number(opts.maxChars) || 2400,
        includeOverview: Boolean(opts.includeOverview),
        ttlMinutes,
      },
      sourceSummary: sourceSummary || (mode === 'latest_tail' ? '最近主会话热尾' : mode),
      payloadText,
      estTokens,
      armedAt,
      expiresAt,
    }));

    log(`[dejavu-3.0] 已装填一次性新会话记忆（mode=${mode}, host=${targetHost}, chars=${payloadText.length}, ttl=${ttlMinutes}m）`);
    return { ok: true, arm: saved };
  }

  function disarm() {
    const cleared = withDejaVuDb((db) => clearContinuityArm(db));
    log('[dejavu-3.0] 已撤回新会话初始化装填');
    return { ok: true, arm: cleared };
  }

  function consume({ host = 'unknown', sessionId = '', isNewSession = false, firstUserText = '' } = {}) {
    if (!isNewSession) {
      return { ok: true, injected: false, reason: 'not_new_session' };
    }
    const subCheck = isSubagentRequest({ sessionId, firstUserText, extraNonHumanPrefixes });
    if (subCheck.blocked) {
      return { ok: true, injected: false, reason: subCheck.reason };
    }

    const res = withDejaVuDb((db) => consumeContinuityArmAtomic(db, {
      host,
      sessionId,
      firstUserPreview: firstUserText,
      nowMs: Date.now(),
    }));

    if (res.injected) {
      log(`[dejavu-3.0] 新会话消费成功：host=${host} session=${sessionId} chars=${res.chars}（已自动复位待命）`);
    }
    return { ok: true, ...res };
  }

  function status() {
    return withDbs((metaDb, dejavuDb, graphDb) => {
      let curArm = getContinuityArm(dejavuDb);
      const nowMs = Date.now();
      let remainingSec = null;
      if (curArm.armed && curArm.expiresAt) {
        const expMs = Date.parse(curArm.expiresAt);
        if (Number.isFinite(expMs) && expMs <= nowMs) {
          curArm = clearContinuityArm(dejavuDb);
        } else if (Number.isFinite(expMs)) {
          remainingSec = Math.max(0, Math.round((expMs - nowMs) / 1000));
        }
      }
      const mainSessions = listMainSessions(metaDb, graphDb, 20, extraNonHumanPrefixes);
      const logs = listContinuityLog(dejavuDb, 30);
      return {
        ok: true,
        arm: curArm,
        remainingSec,
        mainSessions,
        logs,
      };
    }, 'readwrite');
  }

  return {
    preview,
    arm,
    disarm,
    consume,
    status,
  };
}
