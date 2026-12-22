// sessions-view.mjs —— 三级并发会话树（Tier1 书记 / Tier2 委员·审计员 / Tier3 执行工程师 + queued）
//
// 只读：卡片只做高亮与详情抽屉，不提供任何批准/否决/催办写操作。
// 动态文本一律 escapeHtml；宿主/模型/预算/看门狗字段缺失时逐级降级显示，绝不抛异常。

const HOST_LABEL = {
  dsh: 'DSH',
  antigravity: 'AGY',
  agy: 'AGY',
  soul: 'SOUL',
  external: 'EXT',
};

const ROLE_LABEL = {
  chair: '书记',
  member: '委员',
  auditor: '审计员',
  engineer: '工程师',
  worker: '执行',
};

const STATUS_LABEL = {
  working: '工作中',
  waiting: '等待中',
  queued: '排队中',
  stopped: '已停止',
  killed: '已终止',
  idle: '空闲',
};

const TIER_TITLE = {
  1: 'Tier 1 · 书记',
  2: 'Tier 2 · 委员 / 审计员',
  3: 'Tier 3 · 执行工程师',
};

const DAG_STATUS_PHASE = {
  pending: 'DAG_READY',
  ready: 'EXECUTING',
  dispatched: 'EXECUTING',
  running: 'EXECUTING',
  waiting_lock: 'EXECUTING',
  submitted: 'AUDITING',
  reviewing: 'AUDITING',
  auditing: 'AUDITING',
  verified: 'DONE',
  done: 'DONE',
  failed: 'ESCALATED',
  escalated: 'ESCALATED',
  blocked: 'ESCALATED',
  rework: 'EXECUTING',
};

function esc(value) {
  return String(value == null ? '' : value).replace(/[&<>"']/g, (ch) => {
    if (ch === '&') return '&amp;';
    if (ch === '<') return '&lt;';
    if (ch === '>') return '&gt;';
    if (ch === '"') return '&quot;';
    return '&#39;';
  });
}

function truncate(value, max) {
  const text = String(value == null ? '' : value);
  return text.length > max ? `${text.slice(0, max - 1)}…` : text;
}

function sessionKeyOf(session) {
  return String((session && (session.key || session.name || session.alias)) || '');
}

function dagNodeMap(graph) {
  const map = new Map();
  const dag = graph && graph.dag;
  if (dag && Array.isArray(dag.nodes)) {
    for (const node of dag.nodes) {
      if (node && node.id) map.set(String(node.id), node);
    }
  }
  return map;
}

function phaseOfSession(session, nodes) {
  if (!session) return null;
  const placement = session.placement || {};
  const main = placement.mainNode || session.dagNodeId || null;
  if (!main) return null;
  const raw = String(main);
  if (raw.startsWith('phase:')) return raw.slice(6);
  if (raw === 'committee:chair') return 'OPEN';
  if (nodes.has(raw)) return DAG_STATUS_PHASE[nodes.get(raw).status] || 'EXECUTING';
  return raw;
}

function tierOf(session) {
  const tier = Number(session && session.tier);
  if (tier >= 1 && tier <= 3) return tier;
  const role = String((session && session.role) || '').toLowerCase();
  if (role === 'chair') return 1;
  if (role === 'engineer') return 3;
  return 2;
}

function statusKeyOf(session) {
  const raw = String((session && session.status) || 'idle').toLowerCase();
  if (raw === 'working' || raw === 'waiting' || raw === 'queued' || raw === 'stopped' || raw === 'killed') return raw;
  if (raw === 'idle' || raw === 'ready') return 'idle';
  return 'idle';
}

function statusLabelOf(session) {
  const key = statusKeyOf(session);
  return STATUS_LABEL[key] || (session && session.status) || '未知';
}

function hostOf(session) {
  const host = String((session && session.host) || '').toLowerCase();
  if (!host) return { label: '密封', cls: '' };
  const known = HOST_LABEL[host];
  if (!known) return { label: truncate(host.toUpperCase(), 4), cls: 'is-ext' };
  return { label: known, cls: `is-${host === 'antigravity' ? 'agy' : host}` };
}

function budgetOf(session, graph, nodes) {
  const explicit = session.budget || (session.meta && session.meta.budget) || null;
  if (explicit && (Number(explicit.usedTurns) >= 0 || Number(explicit.maxTurns) > 0)) {
    const used = Number(explicit.usedTurns) || 0;
    const max = Number(explicit.maxTurns) || 0;
    const pct = max > 0 ? Math.min(100, Math.round((used / max) * 100)) : 0;
    return { label: max > 0 ? `${used}/${max} 轮` : `${used} 轮`, pct, tone: pct >= 90 ? 'bad' : pct >= 70 ? 'warn' : '' };
  }

  const placement = session.placement || {};
  const dagId = placement.dagNodeId || session.dagNodeId || null;
  if (dagId && nodes.has(String(dagId))) {
    const node = nodes.get(String(dagId));
    const attempts = Number(node.attempts) || 0;
    const rework = Number(node.reworkCount) || 0;
    if (attempts > 0 || rework > 0) {
      const max = 3;
      const pct = Math.min(100, Math.round(((attempts + rework) / max) * 100));
      return {
        label: `尝试 ${attempts} · 返工 ${rework}`,
        pct,
        tone: attempts + rework >= max ? 'bad' : attempts + rework > 0 ? 'warn' : '',
      };
    }
  }

  const round = Number(session.round);
  const maxRounds = Number(graph && graph.discussion && graph.discussion.maxRounds);
  if (round > 0 && maxRounds > 0) {
    const pct = Math.min(100, Math.round((round / maxRounds) * 100));
    return { label: `轮次 ${round}/${maxRounds}`, pct, tone: pct >= 100 ? 'warn' : '' };
  }

  return null;
}

function watchdogOf(session, graph) {
  if (!session) return null;
  if (session.killed) return { tone: 'bad', text: '看门狗：会话已被终止' };
  const attentions = Array.isArray(graph && graph.attentions) ? graph.attentions : [];
  const names = [session.name, session.alias, session.key].filter(Boolean).map(String);
  const hits = attentions.filter((item) => item && item.agent && names.includes(String(item.agent)));
  if (hits.length > 0) {
    const first = hits[0];
    const kind = first.kind ? String(first.kind) : '告警';
    const summary = first.summary ? `：${truncate(first.summary, 42)}` : '';
    return { tone: 'warn', text: `看门狗 ${hits.length} 条 · ${kind}${summary}` };
  }
  return null;
}

function stateOfTask(session, nodes) {
  const placement = session.placement || {};
  const main = placement.mainNode || session.dagNodeId || null;
  if (!main) return { label: '未映射', tone: 'warn' };
  const raw = String(main);
  if (raw === 'committee:chair') return { label: '书记席', tone: 'ice' };
  if (raw.startsWith('phase:')) return { label: `状态机 · ${raw.slice(6)}`, tone: 'ice' };
  if (nodes.has(raw)) {
    const node = nodes.get(raw);
    return { label: `DAG · ${raw}${node && node.status ? ` (${node.status})` : ''}`, tone: 'violet' };
  }
  return { label: raw, tone: 'ice' };
}

function sortSessions(list) {
  const weight = { working: 0, waiting: 1, queued: 2, idle: 3, stopped: 4, killed: 5 };
  return list.slice().sort((a, b) => {
    const wa = weight[statusKeyOf(a)] == null ? 9 : weight[statusKeyOf(a)];
    const wb = weight[statusKeyOf(b)] == null ? 9 : weight[statusKeyOf(b)];
    if (wa !== wb) return wa - wb;
    return sessionKeyOf(a).localeCompare(sessionKeyOf(b));
  });
}

function cardMarkup(session, graph, nodes, index) {
  const key = sessionKeyOf(session);
  const name = (session && (session.alias || session.name || session.key)) || `会话 ${index + 1}`;
  const roleRaw = String((session && session.role) || '').toLowerCase();
  const role = ROLE_LABEL[roleRaw] || (session && session.role) || '成员';
  const host = hostOf(session);
  const model = session && session.model ? String(session.model) : '';
  const statusKey = statusKeyOf(session);
  const sot = stateOfTask(session, nodes);
  const budget = budgetOf(session, graph, nodes);
  const watchdog = watchdogOf(session, graph);
  const phase = phaseOfSession(session, nodes);
  const unmapped = !session.placement || !session.placement.mainNode;
  const quiet = statusKey === 'stopped' || statusKey === 'idle';
  const round = Number(session.round) > 0 ? `R${session.round}` : '';

  const classes = ['ss-card'];
  if (unmapped) classes.push('is-unmapped');
  if (quiet) classes.push('is-quiet');
  if (statusKey === 'stopped' || statusKey === 'killed') classes.push('is-stopped');

  const budgetMarkup = budget
    ? `<div class="ss-budget">
         <span class="ss-budget-label">${esc(budget.label)}</span>
         <span class="ss-bar"><span class="ss-bar-fill${budget.tone ? ` is-${budget.tone}` : ''}" style="width:${budget.pct}%"></span></span>
       </div>`
    : `<div class="ss-budget">
         <span class="ss-budget-label">轮次预算未投影</span>
         <span class="ss-bar is-unknown"></span>
       </div>`;

  const tags = [];
  if (session.expertName) tags.push(`<span class="cm-pill is-violet" title="${esc(session.expertId || session.expertName)}">专家 · ${esc(truncate(session.expertName, 14))}</span>`);
  if (session.source === 'queue') tags.push('<span class="cm-pill is-warn">排队</span>');
  if (session.source === 'roster') tags.push('<span class="cm-pill">roster</span>');
  if (round) tags.push(`<span class="cm-pill is-mono">${esc(round)}</span>`);
  if (session.phase) tags.push(`<span class="cm-pill is-mono">${esc(session.phase)}</span>`);
  if (phase && !sot.label.includes(phase)) tags.push(`<span class="cm-pill is-ice">${esc(phase)}</span>`);

  const watchdogMarkup = watchdog
    ? `<div class="ss-wd${watchdog.tone === 'bad' ? ' is-bad' : ''}">⚠ ${esc(watchdog.text)}</div>`
    : '';

  return `
    <article class="${classes.join(' ')}" data-session-key="${esc(key)}" data-phase="${esc(phase || '')}" data-dag-node="${esc((session.placement && session.placement.dagNodeId) || session.dagNodeId || '')}" tabindex="0" role="button" aria-label="${esc(`${name} ${role} ${statusLabelOf(session)}`)}">
      <div class="ss-card-top">
        <span class="ss-dot is-${esc(statusKey)}" title="${esc(statusLabelOf(session))}"></span>
        <span class="ss-name" title="${esc(session.name || name)}">${esc(name)}</span>
        <span class="ss-role">${esc(role)}</span>
        <span class="ss-host ${host.cls}">${esc(host.label)}</span>
      </div>
      <div class="ss-row">
        <span class="ss-model" title="${esc(model || '模型未投影（封轮期或字段缺失）')}">${esc(model || '模型密封')}</span>
        <span class="ss-sot" title="${esc(sot.label)}">${esc(sot.label)}</span>
      </div>
      ${budgetMarkup}
      ${watchdogMarkup}
      ${tags.length ? `<div class="ss-tags">${tags.join('')}</div>` : ''}
    </article>
  `;
}

export function createSessionsView(options = {}) {
  const bus = options.bus || { emit() {} };
  const onSelect = typeof options.onSelect === 'function' ? options.onSelect : null;
  const root = document.createElement('div');
  root.className = 'ss-root';
  let lastGraph = null;
  let currentFocus = null;
  let sessions = [];
  let nodes = new Map();

  function applyFocus(focus) {
    root.querySelectorAll('.is-focus').forEach((el) => el.classList.remove('is-focus'));
    if (!focus || typeof focus !== 'object') return;
    const cards = root.querySelectorAll('[data-session-key]');
    if (focus.kind === 'session') {
      cards.forEach((card) => {
        if (card.getAttribute('data-session-key') === String(focus.key)) card.classList.add('is-focus');
      });
    } else if (focus.kind === 'phase') {
      cards.forEach((card) => {
        if (card.getAttribute('data-phase') === String(focus.key)) card.classList.add('is-focus');
      });
    } else if (focus.kind === 'dag') {
      cards.forEach((card) => {
        if (card.getAttribute('data-dag-node') === String(focus.key)) card.classList.add('is-focus');
      });
    }
  }

  function render(graph) {
    if (!graph) {
      root.innerHTML = '';
      sessions = [];
      return;
    }
    lastGraph = graph;
    nodes = dagNodeMap(graph);
    sessions = Array.isArray(graph.sessions) ? graph.sessions.slice() : [];
    if (sessions.length === 0) {
      root.innerHTML = '<div class="cm-empty">当前没有可展示的并发会话。<br>若委员会刚立项，会话将在 spawn 后出现。</div>';
      return;
    }

    const tiers = { 1: [], 2: [], 3: [] };
    const queued = [];
    const unmapped = [];
    for (const session of sessions) {
      const isQueued = String(session.status || '') === 'queued' || session.source === 'queue';
      const placement = session.placement || {};
      const isUnmapped = !placement.mainNode && !session.dagNodeId;
      if (isQueued) queued.push(session);
      else if (isUnmapped) unmapped.push(session);
      else tiers[tierOf(session)].push(session);
    }

    const counts = {
      working: sessions.filter((s) => statusKeyOf(s) === 'working').length,
      waiting: sessions.filter((s) => statusKeyOf(s) === 'waiting').length,
      queued: queued.length,
      stopped: sessions.filter((s) => ['stopped', 'killed'].includes(statusKeyOf(s))).length,
      unmapped: unmapped.length,
    };

    const parts = [];
    parts.push(`
      <div class="ss-summary">
        <span class="cm-pill is-ok">working ${counts.working}</span>
        <span class="cm-pill is-warn">waiting ${counts.waiting}</span>
        <span class="cm-pill is-ice">queued ${counts.queued}</span>
        <span class="cm-pill">stopped ${counts.stopped}</span>
        ${counts.unmapped ? `<span class="cm-pill is-warn">unmapped ${counts.unmapped}</span>` : ''}
      </div>
    `);

    const renderTier = (tier) => {
      const list = sortSessions(tiers[tier]);
      if (list.length === 0) return '';
      return `
        <section class="ss-tier" data-tier="${tier}">
          <div class="ss-tier-head">
            <span class="ss-tier-name">${esc(TIER_TITLE[tier])}</span>
            <span class="ss-tier-count">${list.length}</span>
          </div>
          <div class="ss-list">${list.map((session, index) => cardMarkup(session, graph, nodes, index)).join('')}</div>
        </section>
      `;
    };

    parts.push(renderTier(1));
    parts.push(renderTier(2));
    parts.push(renderTier(3));

    if (queued.length > 0) {
      const list = sortSessions(queued);
      parts.push(`
        <section class="ss-tier" data-tier="queue">
          <div class="ss-tier-head">
            <span class="ss-tier-name">排队会话 · queued</span>
            <span class="ss-tier-count">${list.length}</span>
          </div>
          <div class="ss-list">${list.map((session, index) => cardMarkup(session, graph, nodes, index)).join('')}</div>
        </section>
      `);
    }

    if (unmapped.length > 0) {
      parts.push(`
        <section class="ss-tier" data-tier="unmapped">
          <div class="ss-tier-head">
            <span class="ss-tier-name">未映射会话 · unmapped</span>
            <span class="ss-tier-count">${unmapped.length}</span>
          </div>
          <div class="ss-list">${unmapped.map((session, index) => cardMarkup(session, graph, nodes, index)).join('')}</div>
        </section>
      `);
    }

    root.innerHTML = parts.join('');
    applyFocus(currentFocus);
  }

  function findSession(key) {
    for (const session of sessions) {
      if (sessionKeyOf(session) === String(key)) return session;
    }
    return null;
  }

  function activate(key) {
    const session = findSession(key);
    if (!session) return;
    bus.emit('focus', { kind: 'session', key: String(key) });
    if (onSelect) onSelect(session, lastGraph);
  }

  function cardFromEvent(event) {
    return event.target && event.target.closest ? event.target.closest('[data-session-key]') : null;
  }

  function handleClick(event) {
    const card = cardFromEvent(event);
    if (!card) return;
    activate(card.getAttribute('data-session-key'));
  }

  function handleOver(event) {
    const card = cardFromEvent(event);
    if (!card) return;
    if (event.relatedTarget && card.contains(event.relatedTarget)) return;
    bus.emit('focus', { kind: 'session', key: card.getAttribute('data-session-key') });
  }

  function handleOut(event) {
    if (event.relatedTarget && root.contains(event.relatedTarget)) return;
    bus.emit('focus', null);
  }

  function handleKey(event) {
    if (event.key !== 'Enter' && event.key !== ' ') return;
    const card = cardFromEvent(event);
    if (!card) return;
    event.preventDefault();
    activate(card.getAttribute('data-session-key'));
  }

  root.addEventListener('click', handleClick);
  root.addEventListener('pointerover', handleOver);
  root.addEventListener('pointerout', handleOut);
  root.addEventListener('keydown', handleKey);

  return {
    el: root,
    render,
    setFocus(focus) {
      currentFocus = focus && focus.kind ? focus : null;
      applyFocus(currentFocus);
    },
    destroy() {
      root.removeEventListener('click', handleClick);
      root.removeEventListener('pointerover', handleOver);
      root.removeEventListener('pointerout', handleOut);
      root.removeEventListener('keydown', handleKey);
      root.remove();
      sessions = [];
      lastGraph = null;
    },
  };
}
