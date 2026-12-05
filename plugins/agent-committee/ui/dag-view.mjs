// dag-view.mjs —— DAG 拓扑（waves 列 + ownerMember 分组）+ writeScope 写域锁槽条
//
// 只读：节点/锁只做高亮与详情抽屉，不提供 dispatch/review/rollback 等写操作。
// 动态文本一律 escapeHtml；dag / waves / activeLocks 缺失时逐级兜底。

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
  cancelled: 'CLOSED',
};

const STATUS_LABEL = {
  pending: '待就绪',
  ready: '就绪',
  dispatched: '已派发',
  running: '执行中',
  working: '执行中',
  waiting_lock: '等锁',
  submitted: '已提交',
  reviewing: '复核中',
  auditing: '审计中',
  verified: '已验收',
  done: '完成',
  failed: '失败',
  escalated: '升级',
  blocked: '阻塞',
  rework: '返工',
  cancelled: '取消',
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

function fmtTime(iso) {
  if (!iso) return '—';
  const date = new Date(iso);
  if (Number.isNaN(date.getTime())) return String(iso);
  return date.toLocaleTimeString('zh-CN', { hour12: false });
}

function fmtAge(ms) {
  const value = Number(ms);
  if (!Number.isFinite(value) || value < 0) return '—';
  const minutes = Math.floor(value / 60000);
  if (minutes < 1) return '<1 分钟';
  if (minutes < 60) return `${minutes} 分钟`;
  const hours = Math.floor(minutes / 60);
  if (hours < 24) return `${hours} 小时 ${minutes % 60} 分`;
  return `${Math.floor(hours / 24)} 天 ${hours % 24} 小时`;
}

function toneOf(status) {
  const key = String(status || '');
  if (['done', 'verified'].includes(key)) return 'done';
  if (['failed', 'escalated', 'blocked', 'cancelled'].includes(key)) return 'bad';
  if (['waiting_lock', 'rework'].includes(key)) return 'waiting';
  if (['running', 'working', 'submitted', 'reviewing', 'auditing', 'dispatched'].includes(key)) return 'running';
  return 'idle';
}

function ownerOf(node) {
  return node && node.ownerMember ? String(node.ownerMember) : '未分组';
}

export function createDagView(options = {}) {
  const bus = options.bus || { emit() {} };
  const onSelect = typeof options.onSelect === 'function' ? options.onSelect : null;
  const root = document.createElement('div');
  root.className = 'dg-root';
  let lastGraph = null;
  let lastDag = null;
  let currentFocus = null;
  let nodeIndex = new Map();

  function applyFocus(focus) {
    root.querySelectorAll('.is-focus').forEach((el) => el.classList.remove('is-focus'));
    if (!focus || typeof focus !== 'object') return;
    const targets = root.querySelectorAll('[data-node-id]');
    if (focus.kind === 'dag') {
      targets.forEach((el) => {
        if (el.getAttribute('data-node-id') === String(focus.key)) el.classList.add('is-focus');
      });
    } else if (focus.kind === 'phase') {
      targets.forEach((el) => {
        if (el.getAttribute('data-phase') === String(focus.key)) el.classList.add('is-focus');
      });
    } else if (focus.kind === 'session') {
      const sessions = Array.isArray(lastGraph && lastGraph.sessions) ? lastGraph.sessions : [];
      const matched = sessions.find((s) => String((s && s.key) || '') === String(focus.key));
      const dagId = matched && matched.placement ? matched.placement.dagNodeId : null;
      if (dagId) {
        targets.forEach((el) => {
          if (el.getAttribute('data-node-id') === String(dagId)) el.classList.add('is-focus');
        });
      }
    }
  }

  function lockNodes() {
    if (!lastDag || !Array.isArray(lastDag.activeLocks)) return [];
    return lastDag.activeLocks;
  }

  function renderLocks(dag) {
    const locks = lockNodes();
    const waiting = Array.isArray(dag.waitingLock) ? dag.waitingLock : [];
    const parts = [];

    if (locks.length === 0) {
      parts.push('<div class="cm-empty">当前没有活动 writeScope 写域锁。</div>');
    } else {
      const items = locks.map((lock) => {
        const nodeId = String(lock.nodeId || '');
        const scopes = Array.isArray(lock.scopes) ? lock.scopes : [];
        const classes = ['dg-lock'];
        if (lock.stale) classes.push('is-stale');
        if (lock.isWildcard) classes.push('is-wild');
        if (currentFocus && currentFocus.kind === 'dag' && String(currentFocus.key) === nodeId) classes.push('is-focus');
        const wildcardBadge = lock.isWildcard
          ? '<span class="cm-pill is-warn is-mono">* 全仓锁</span>'
          : '';
        const staleBadge = lock.stale
          ? '<span class="cm-pill is-warn">STALE</span>'
          : '<span class="cm-pill is-ok">有效</span>';
        const scopeText = scopes.length ? scopes.join(' , ') : '（未声明写域）';
        return `
          <div class="${classes.join(' ')}" data-node-id="${esc(nodeId)}" data-phase="EXECUTING" tabindex="0" role="button" title="${esc(`锁持有节点 ${nodeId} · 写域 ${scopeText}`)}">
            <div class="dg-lock-head">
              <span>🔒 ${esc(nodeId)}</span>
              ${wildcardBadge}
              ${staleBadge}
            </div>
            <div class="dg-lock-scope" title="${esc(scopeText)}">${esc(scopeText)}</div>
            <div class="dg-lock-meta">leased ${esc(fmtTime(lock.leasedAt))} · 已持有 ${esc(fmtAge(lock.ageMs))}${lock.ownerMember ? ` · ${esc(lock.ownerMember)}` : ''}</div>
          </div>
        `;
      });
      parts.push(`<div class="dg-locks">${items.join('')}</div>`);
    }

    if (waiting.length > 0) {
      const items = waiting.map((item) => {
        const blockedBy = Array.isArray(item.blockedBy) && item.blockedBy.length
          ? item.blockedBy.map((x) => String(x)).join(' , ')
          : '未知持有者';
        return `
          <div class="dg-wait-item" data-node-id="${esc(item.nodeId || '')}" data-phase="EXECUTING">
            <span class="cm-pill is-warn">等待锁</span>
            <span>${esc(item.nodeId || '')} 被 <b>${esc(blockedBy)}</b> 阻塞 · since ${esc(fmtTime(item.since))}</span>
          </div>
        `;
      });
      parts.push(`<div class="dg-wait">${items.join('')}</div>`);
    }

    return parts.join('');
  }

  function renderNode(node) {
    const id = String(node.id || '');
    const status = String(node.status || 'pending');
    const tone = toneOf(status);
    const phase = DAG_STATUS_PHASE[status] || 'EXECUTING';
    const classes = ['dg-node', `is-${tone}`];
    if (currentFocus && currentFocus.kind === 'dag' && String(currentFocus.key) === id) classes.push('is-focus');
    const waiting = (Array.isArray(lastDag && lastDag.waitingLock) ? lastDag.waitingLock : [])
      .find((item) => String(item.nodeId) === id);
    const blockedBy = waiting && Array.isArray(waiting.blockedBy) && waiting.blockedBy.length
      ? waiting.blockedBy.map((x) => String(x)).join(' , ')
      : (status === 'waiting_lock' ? '未知持有者' : '');
    const scopes = Array.isArray(node.writeScope) ? node.writeScope : [];
    const dependsOn = Array.isArray(node.dependsOn) ? node.dependsOn : [];
    const meta = [];
    if (node.readOnly) meta.push('<span class="cm-pill is-ice">只读</span>');
    if (Number(node.attempts) > 0) meta.push(`<span class="cm-pill is-warn is-mono">尝试 ${esc(node.attempts)}</span>`);
    if (Number(node.reworkCount) > 0) meta.push(`<span class="cm-pill is-warn is-mono">返工 ${esc(node.reworkCount)}</span>`);
    if (node.assignedEngineer) meta.push(`<span class="cm-pill is-mono">${esc(truncate(node.assignedEngineer, 18))}</span>`);
    if (dependsOn.length) meta.push(`<span class="cm-pill is-mono">← ${esc(dependsOn.join(', '))}</span>`);

    return `
      <article class="${classes.join(' ')}" data-node-id="${esc(id)}" data-phase="${esc(phase)}" tabindex="0" role="button" aria-label="${esc(`${node.title || id} ${status}`)}">
        <div class="dg-node-top">
          <span class="cm-pill ${tone === 'done' ? 'is-ok' : tone === 'bad' ? 'is-bad' : tone === 'waiting' ? 'is-warn' : tone === 'running' ? 'is-info' : ''}">${esc(STATUS_LABEL[status] || status)}</span>
          <span class="dg-node-title" title="${esc(node.title || id)}">${esc(node.title || id)}</span>
          <span class="dg-node-id">${esc(id)}</span>
        </div>
        ${meta.length ? `<div class="dg-node-meta">${meta.join('')}</div>` : ''}
        ${scopes.length ? `<div class="dg-scope" title="${esc(scopes.join(' , '))}">writeScope: ${esc(scopes.join(' , '))}</div>` : ''}
        ${blockedBy ? `<div class="dg-wait-badge">⏳ 等待锁持有节点：${esc(blockedBy)}</div>` : ''}
      </article>
    `;
  }

  function render(graph) {
    if (!graph) {
      root.innerHTML = '';
      return;
    }
    lastGraph = graph;
    const dag = graph.dag;
    lastDag = dag;
    nodeIndex = new Map();
    if (dag && Array.isArray(dag.nodes)) {
      for (const node of dag.nodes) {
        if (node && node.id) nodeIndex.set(String(node.id), node);
      }
    }

    if (!dag || !Array.isArray(dag.nodes) || dag.nodes.length === 0) {
      const phase = (graph.committee && graph.committee.phase) || '—';
      root.innerHTML = `<div class="cm-empty"><strong>DAG 尚未规划</strong><br>当前阶段 ${esc(phase)}，committee_plan_dag 提交后此处显示 waves 拓扑与写域锁。</div>`;
      return;
    }

    const nodes = dag.nodes;
    const counts = {
      total: nodes.length,
      done: nodes.filter((n) => toneOf(n.status) === 'done').length,
      running: nodes.filter((n) => toneOf(n.status) === 'running').length,
      waiting: nodes.filter((n) => toneOf(n.status) === 'waiting').length,
      bad: nodes.filter((n) => toneOf(n.status) === 'bad').length,
    };
    const locks = lockNodes();
    const staleCount = locks.filter((lock) => lock.stale).length;
    const wildCount = locks.filter((lock) => lock.isWildcard).length;

    const stats = `
      <div class="dg-stats">
        <span class="cm-pill is-ok">done ${counts.done}/${counts.total}</span>
        <span class="cm-pill is-ice">running ${counts.running}</span>
        <span class="cm-pill is-warn">waiting ${counts.waiting}</span>
        <span class="cm-pill ${counts.bad ? 'is-bad' : ''}">failed ${counts.bad}</span>
        <span class="cm-pill is-mono">locks ${locks.length}${staleCount ? ` · stale ${staleCount}` : ''}${wildCount ? ` · * ${wildCount}` : ''}</span>
      </div>
    `;

    const waves = Array.isArray(dag.waves) && dag.waves.length
      ? dag.waves
      : [{ wave: 0, nodes: nodes.map((n) => n.id) }];

    const waveMarkup = waves.map((wave) => {
      const ids = Array.isArray(wave.nodes) ? wave.nodes : [];
      const groups = new Map();
      for (const id of ids) {
        const node = nodeIndex.get(String(id));
        if (!node) continue;
        const owner = ownerOf(node);
        if (!groups.has(owner)) groups.set(owner, []);
        groups.get(owner).push(node);
      }
      if (groups.size === 0) return '';
      const groupsMarkup = [...groups.entries()].map(([owner, list]) => `
        <div class="dg-group">
          <div class="dg-group-head" title="${esc(owner)}">◈ <strong>${esc(truncate(owner, 26))}</strong> · ${list.length}</div>
          ${list.map(renderNode).join('')}
        </div>
      `).join('');
      return `
        <section class="dg-wave" data-wave="${esc(wave.wave)}">
          <div class="dg-wave-head"><span>WAVE ${esc(wave.wave)}</span><span>${ids.length} nodes</span></div>
          ${groupsMarkup}
        </section>
      `;
    }).join('');

    root.innerHTML = `${stats}${renderLocks(dag)}<div class="dg-waves">${waveMarkup || '<div class="cm-empty">waves 为空</div>'}</div>`;
    applyFocus(currentFocus);
  }

  function nodeFromEvent(event) {
    return event.target && event.target.closest ? event.target.closest('[data-node-id]') : null;
  }

  function activate(nodeId) {
    const node = nodeIndex.get(String(nodeId));
    if (!node) return;
    bus.emit('focus', { kind: 'dag', key: String(nodeId) });
    if (onSelect) onSelect(node, lastDag);
  }

  function handleClick(event) {
    const el = nodeFromEvent(event);
    if (!el) return;
    const id = el.getAttribute('data-node-id');
    if (!id) return;
    if (!nodeIndex.has(String(id))) return;
    activate(id);
  }

  function handleOver(event) {
    const el = nodeFromEvent(event);
    if (!el) return;
    if (event.relatedTarget && el.contains(event.relatedTarget)) return;
    if (nodeIndex.has(String(el.getAttribute('data-node-id')))) {
      bus.emit('focus', { kind: 'dag', key: el.getAttribute('data-node-id') });
    }
  }

  function handleOut(event) {
    if (event.relatedTarget && root.contains(event.relatedTarget)) return;
    bus.emit('focus', null);
  }

  function handleKey(event) {
    if (event.key !== 'Enter' && event.key !== ' ') return;
    const el = nodeFromEvent(event);
    if (!el) return;
    const id = el.getAttribute('data-node-id');
    if (!id || !nodeIndex.has(String(id))) return;
    event.preventDefault();
    activate(id);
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
      lastGraph = null;
      lastDag = null;
      nodeIndex = new Map();
    },
  };
}
