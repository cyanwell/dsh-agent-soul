// state-machine-svg.mjs —— 委员会 14 态主状态机（零构建 SVG）
//
// 布局（viewBox 固定 0 0 1160 350）：
//   上排主干：OPEN → DELIBERATING → TALLYING →（DISCUSSING 拱桥）→ FINAL_VOTING
//            → AWAITING_USER → DECIDED → DAG_READY → EXECUTING → AUDITING
//            → ACCEPTANCE → DONE
//   异常底轨：ESCALATED / CLOSED
//   未映射区：placement.mainNode 解析不出时显式显示（绝不猜测）
//
// 只读约束：节点/胶囊仅做高亮与详情联动，不提供任何批准/否决动作。
// 颜色一律由 styles.css 绑定 AgentSoul tokens 语义变量；本文件不含任何色值。

const COMMITTEE_STATES = [
  'OPEN',
  'DELIBERATING',
  'TALLYING',
  'DISCUSSING',
  'FINAL_VOTING',
  'AWAITING_USER',
  'DECIDED',
  'DAG_READY',
  'EXECUTING',
  'AUDITING',
  'ESCALATED',
  'ACCEPTANCE',
  'DONE',
  'CLOSED',
];

const STATE_LABEL = {
  OPEN: '开启',
  DELIBERATING: '盲审',
  TALLYING: '计票',
  DISCUSSING: '讨论',
  FINAL_VOTING: '终投',
  AWAITING_USER: '待拍板',
  DECIDED: '已决',
  DAG_READY: 'DAG就绪',
  EXECUTING: '执行',
  AUDITING: '审计',
  ESCALATED: '升级',
  ACCEPTANCE: '验收',
  DONE: '完成',
  CLOSED: '关闭',
};

const MAIN_ORDER = [
  'OPEN',
  'DELIBERATING',
  'TALLYING',
  'FINAL_VOTING',
  'AWAITING_USER',
  'DECIDED',
  'DAG_READY',
  'EXECUTING',
  'AUDITING',
  'ACCEPTANCE',
  'DONE',
];

const GEOM = {
  x0: 22,
  pitch: 92,
  w: 84,
  h: 72,
  y: 140,
  arch: { x: 22 + 3 * 92, y: 30, w: 84, h: 72 },
  rail: {
    ESCALATED: { x: 250, y: 288, w: 84, h: 44 },
    CLOSED: { x: 980, y: 288, w: 84, h: 44 },
  },
  unmapped: { x: 470, y: 282, w: 420, h: 52 },
};

const MAIN_EDGES = [
  ['OPEN', 'DELIBERATING'],
  ['DELIBERATING', 'TALLYING'],
  ['TALLYING', 'DISCUSSING'],
  ['DISCUSSING', 'FINAL_VOTING'],
  ['FINAL_VOTING', 'AWAITING_USER'],
  ['AWAITING_USER', 'DECIDED'],
  ['DECIDED', 'DAG_READY'],
  ['DAG_READY', 'EXECUTING'],
  ['EXECUTING', 'AUDITING'],
  ['AUDITING', 'ACCEPTANCE'],
  ['ACCEPTANCE', 'DONE'],
];

const RETURN_EDGES = [
  ['FINAL_VOTING', 'TALLYING'],
  ['TALLYING', 'DELIBERATING'],
  ['DISCUSSING', 'DISCUSSING'],
  ['AUDITING', 'EXECUTING'],
  ['ACCEPTANCE', 'EXECUTING'],
  ['AWAITING_USER', 'DELIBERATING'],
];

const RAIL_EDGES = [
  ['DELIBERATING', 'ESCALATED'],
  ['EXECUTING', 'ESCALATED'],
  ['AUDITING', 'ESCALATED'],
  ['ACCEPTANCE', 'ESCALATED'],
  ['DONE', 'CLOSED'],
  ['ESCALATED', 'CLOSED'],
];

const DAG_STATUS_PHASE = {
  pending: 'DAG_READY',
  ready: 'EXECUTING',
  dispatched: 'EXECUTING',
  running: 'EXECUTING',
  working: 'EXECUTING',
  waiting_lock: 'EXECUTING',
  submitted: 'AUDITING',
  reviewing: 'AUDITING',
  auditing: 'AUDITING',
  verified: 'DONE',
  done: 'DONE',
  accepted: 'DONE',
  failed: 'ESCALATED',
  escalated: 'ESCALATED',
  blocked: 'ESCALATED',
  rework: 'EXECUTING',
  cancelled: 'CLOSED',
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

function boxOf(state) {
  if (state === 'DISCUSSING') {
    return { ...GEOM.arch, row: 'arch' };
  }
  if (GEOM.rail[state]) {
    return { ...GEOM.rail[state], row: 'rail' };
  }
  const index = MAIN_ORDER.indexOf(state);
  if (index < 0) return null;
  return { x: GEOM.x0 + index * GEOM.pitch, y: GEOM.y, w: GEOM.w, h: GEOM.h, row: 'main' };
}

function centerOf(box) {
  return { x: box.x + box.w / 2, y: box.y + box.h / 2 };
}

/** 任意两节点之间的连线（骨架与实走共用几何，保证高亮完全贴合）。 */
function edgePath(from, to) {
  const a = boxOf(from);
  const b = boxOf(to);
  if (!a || !b) return '';
  const ac = centerOf(a);
  const bc = centerOf(b);

  if (a.row === 'main' && b.row === 'main' && a.y === b.y) {
    if (b.x > a.x) {
      if (Math.abs(b.x - a.x) <= GEOM.pitch + 1) {
        return `M${a.x + a.w},${ac.y} L${b.x},${bc.y}`;
      }
      return `M${a.x + a.w},${ac.y} C${a.x + a.w + 22},${ac.y - 56} ${b.x - 22},${bc.y - 56} ${b.x},${bc.y}`;
    }
    return `M${a.x},${ac.y} C${a.x - 20},${ac.y + 60} ${b.x + b.w + 20},${bc.y + 60} ${b.x + b.w},${bc.y}`;
  }

  if (b.row === 'arch' || a.row === 'arch') {
    const vertical = b.y < a.y ? { sx: ac.x, sy: a.y, ex: bc.x, ey: b.y + b.h } : { sx: ac.x, sy: a.y + a.h, ex: bc.x, ey: b.y };
    const my = (vertical.sy + vertical.ey) / 2;
    return `M${vertical.sx},${vertical.sy} C${vertical.sx},${my} ${vertical.ex},${my} ${vertical.ex},${vertical.ey}`;
  }

  if (Math.abs(bc.y - ac.y) < 12) {
    if (bc.x > ac.x) {
      return `M${a.x + a.w},${ac.y} C${a.x + a.w + 40},${ac.y - 34} ${b.x - 40},${bc.y - 34} ${b.x},${bc.y}`;
    }
    return `M${a.x},${ac.y} C${a.x - 40},${ac.y + 40} ${b.x + b.w + 40},${bc.y + 40} ${b.x + b.w},${bc.y}`;
  }

  const below = bc.y > ac.y;
  const sx = ac.x;
  const sy = below ? a.y + a.h : a.y;
  const ex = bc.x;
  const ey = below ? b.y : b.y + b.h;
  const mid = below ? Math.min(sy + 64, ey - 28) : Math.max(sy - 64, ey + 28);
  return `M${sx},${sy} C${sx},${mid} ${ex},${mid} ${ex},${ey}`;
}

function selfLoopPath(state) {
  const box = boxOf(state);
  if (!box) return '';
  const c = centerOf(box);
  return `M${c.x - 15},${box.y} C${c.x - 38},${box.y - 30} ${c.x + 38},${box.y - 30} ${c.x + 15},${box.y}`;
}

function normalizeHistory(stateMachine) {
  const history = Array.isArray(stateMachine && stateMachine.phaseHistory) ? stateMachine.phaseHistory : [];
  const edges = [];
  const seen = new Set();
  const visited = new Set();
  const selfCounts = {};
  let prev = null;

  for (const item of history) {
    if (!item || typeof item !== 'object') continue;
    const to = item.to ? String(item.to) : null;
    if (!to) continue;
    let from = item.from ? String(item.from) : null;
    if (!from && prev) from = prev;
    visited.add(to);
    if (from) visited.add(from);
    if (from && to) {
      if (from === to) {
        selfCounts[to] = (selfCounts[to] || 0) + 1;
      } else {
        const key = `${from}->${to}`;
        if (!seen.has(key)) {
          seen.add(key);
          edges.push({ from, to, at: item.at || null });
        }
      }
    }
    prev = to;
  }
  return { edges, visited, selfCounts };
}

function sessionKeyOf(session) {
  return String((session && (session.key || session.name || session.alias)) || '');
}

function dagPhaseOfNode(node) {
  if (!node) return null;
  return DAG_STATUS_PHASE[node.status] || 'EXECUTING';
}

function buildStateIndex(graph) {
  const sessions = Array.isArray(graph && graph.sessions) ? graph.sessions : [];
  const dagNodes = new Map();
  const dag = graph && graph.dag;
  if (dag && Array.isArray(dag.nodes)) {
    for (const node of dag.nodes) {
      if (node && node.id) dagNodes.set(String(node.id), node);
    }
  }

  const byState = new Map();
  const unmapped = [];
  for (const session of sessions) {
    const placement = (session && session.placement) || {};
    let main = placement.mainNode || session.dagNodeId || null;
    if (!main && session && session.dagNodeId) main = session.dagNodeId;
    let state = null;
    if (main) {
      const raw = String(main);
      if (raw.startsWith('phase:')) state = raw.slice(6);
      else if (COMMITTEE_STATES.includes(raw)) state = raw;
      else if (dagNodes.has(raw)) state = dagPhaseOfNode(dagNodes.get(raw));
      else if (raw === 'committee:chair') state = 'OPEN';
    }
    if (!state || !COMMITTEE_STATES.includes(state)) {
      unmapped.push(session);
      continue;
    }
    if (!byState.has(state)) byState.set(state, []);
    byState.get(state).push(session);
  }
  return { byState, unmapped, dagNodes };
}

function capsuleMarkup(session, x, y, width, index) {
  const key = sessionKeyOf(session);
  const alias = (session && (session.alias || session.name || session.key)) || '会话';
  const label = truncate(alias, 7);
  const dagNode = (session && session.placement && session.placement.dagNodeId) || '';
  const title = `${alias}${session && session.role ? ` · ${session.role}` : ''}${session && session.status ? ` · ${session.status}` : ''}`;
  return `<g class="sm-cap" data-session-key="${esc(key)}" data-dag-node="${esc(dagNode)}" data-index="${index}" role="button" tabindex="0" aria-label="${esc(title)}"><title>${esc(title)}</title><rect x="${x}" y="${y}" width="${width}" height="10" rx="5"></rect><text x="${x + width / 2}" y="${y + 7.4}">${esc(label)}</text></g>`;
}

export function createStateMachineView(options = {}) {
  const bus = options.bus || { emit() {} };
  const root = document.createElement('div');
  root.className = 'sm-root';
  root.innerHTML = `
    <div class="sm-svg-wrap">
      <svg class="sm-svg" viewBox="0 0 1160 350" preserveAspectRatio="xMidYMid meet" role="img" aria-label="委员会 14 态主状态机"></svg>
    </div>
    <div class="sm-caption">
      <span class="sm-key"><i></i>phaseHistory 实走</span>
      <span class="sm-key"><i class="dash"></i>状态机既定路径</span>
      <span class="sm-key"><i class="rail"></i>异常/关闭底轨</span>
      <span class="sm-key">点击会话胶囊可联动下方会话树与 DAG</span>
    </div>
  `;
  const svg = root.querySelector('svg');
  let lastGraph = null;
  let currentFocus = null;
  let stateIndex = { byState: new Map(), unmapped: [], dagNodes: new Map() };

  function applyFocus(focus) {
    if (!svg) return;
    svg.querySelectorAll('.is-focus').forEach((el) => el.classList.remove('is-focus'));
    if (!focus || typeof focus !== 'object') return;
    const nodes = svg.querySelectorAll('[data-state]');
    const caps = svg.querySelectorAll('[data-session-key]');
    if (focus.kind === 'session') {
      caps.forEach((cap) => {
        if (cap.getAttribute('data-session-key') === String(focus.key)) {
          cap.classList.add('is-focus');
          const owner = cap.closest('[data-state]');
          if (owner) owner.classList.add('is-focus');
        }
      });
    } else if (focus.kind === 'phase') {
      nodes.forEach((node) => {
        if (node.getAttribute('data-state') === String(focus.key)) node.classList.add('is-focus');
      });
    } else if (focus.kind === 'dag') {
      caps.forEach((cap) => {
        if (cap.getAttribute('data-dag-node') === String(focus.key)) cap.classList.add('is-focus');
      });
    }
  }

  function render(graph) {
    if (!graph || !svg) return;
    lastGraph = graph;
    const stateMachine = graph.stateMachine || {};
    const currentPhase = stateMachine.currentPhase || (graph.committee && graph.committee.phase) || 'OPEN';
    const { edges, visited, selfCounts } = normalizeHistory(stateMachine);
    if (stateMachine.currentPhase || (graph.committee && graph.committee.phase)) {
      visited.add(currentPhase);
    }
    stateIndex = buildStateIndex(graph);
    const walked = new Map(edges.map((edge) => [`${edge.from}->${edge.to}`, edge]));

    const parts = [];
    parts.push('<rect x="0" y="0" width="1160" height="350" fill="none"></rect>');

    // 骨架边（虚线）：既定路径 + 返回环 + 异常轨
    for (const [from, to] of MAIN_EDGES) {
      parts.push(`<path class="sm-edge" d="${edgePath(from, to)}"></path>`);
    }
    for (const [from, to] of RETURN_EDGES) {
      if (from === to) {
        parts.push(`<path class="sm-edge is-return" d="${selfLoopPath(from)}"></path>`);
      } else {
        parts.push(`<path class="sm-edge is-return" d="${edgePath(from, to)}"></path>`);
      }
    }
    for (const [from, to] of RAIL_EDGES) {
      parts.push(`<path class="sm-edge is-rail" d="${edgePath(from, to)}"></path>`);
    }

    // 实走边（实线发光，仅 phaseHistory 真正走过的边）
    for (const edge of edges) {
      if (edge.from === edge.to) continue;
      const intoCurrent = edge.to === currentPhase;
      parts.push(
        `<path class="sm-edge is-walked${intoCurrent ? ' is-into-current' : ''}" data-edge="${esc(edge.from)}->${esc(edge.to)}" d="${edgePath(edge.from, edge.to)}"><title>${esc(edge.from)} → ${esc(edge.to)}</title></path>`,
      );
    }

    // 节点
    const renderNode = (state) => {
      const box = boxOf(state);
      if (!box) return;
      const isCurrent = state === String(currentPhase);
      const isVisited = visited.has(state);
      const isRail = box.row === 'rail' || state === 'ESCALATED';
      const sessions = stateIndex.byState.get(state) || [];
      const shown = sessions.slice(0, 3);
      const more = sessions.length - shown.length;
      const isFocus = currentFocus && currentFocus.kind === 'phase' && currentFocus.key === state;
      const classes = ['sm-node'];
      if (isCurrent) classes.push('is-current');
      if (isVisited) classes.push('is-visited');
      if (isRail) classes.push('is-rail');
      if (isFocus) classes.push('is-focus');
      const cx = box.x + box.w / 2;
      const capW = more > 0 ? box.w - 28 : box.w - 12;

      let caps = '';
      if (shown.length > 0) {
        caps = '<g class="sm-caps">';
        shown.forEach((session, index) => {
          const y = box.y + 38 + index * 11;
          caps += capsuleMarkup(session, box.x + 6, y, capW, index);
        });
        if (more > 0) {
          caps += `<text class="sm-more" x="${box.x + box.w - 7}" y="${box.y + 46}" text-anchor="end">+${more}</text>`;
        }
        caps += '</g>';
      }

      const selfCount = selfCounts[state] || 0;
      const selfBadge = selfCount > 1
        ? `<text class="sm-self-badge" x="${box.x + box.w - 6}" y="${box.y + 12}" text-anchor="end">×${selfCount}</text>`
        : '';
      const railBadge = isRail && state === 'ESCALATED' && sessions.length > 0
        ? `<text class="sm-self-badge" x="${box.x + box.w - 6}" y="${box.y + 12}" text-anchor="end">!</text>`
        : '';

      parts.push(`
        <g class="${classes.join(' ')}" data-state="${esc(state)}" role="button" tabindex="0" aria-label="${esc(state)} ${esc(STATE_LABEL[state] || '')}${isCurrent ? '（当前）' : ''}">
          <title>${esc(state)} · ${esc(STATE_LABEL[state] || '')}${isCurrent ? ' · 当前阶段' : ''}${sessions.length ? ` · ${sessions.length} 个会话` : ''}</title>
          <rect class="sm-halo" x="${box.x - 3}" y="${box.y - 3}" width="${box.w + 6}" height="${box.h + 6}" rx="14"></rect>
          <rect class="sm-box" x="${box.x}" y="${box.y}" width="${box.w}" height="${box.h}" rx="11"></rect>
          <text class="sm-label" x="${cx}" y="${box.y + 21}">${esc(STATE_LABEL[state] || state)}</text>
          <text class="sm-code" x="${cx}" y="${box.y + 32}">${esc(state)}</text>
          ${selfBadge}${railBadge}
          ${caps}
        </g>
      `);
    };

    for (const state of COMMITTEE_STATES) renderNode(state);

    // 未映射会话区（显式，不猜测归属）
    const unmapped = stateIndex.unmapped;
    const u = GEOM.unmapped;
    if (unmapped.length > 0) {
      const shown = unmapped.slice(0, 4);
      const more = unmapped.length - shown.length;
      let caps = '';
      let capX = u.x + 8;
      const capW = 88;
      shown.forEach((session, index) => {
        const key = sessionKeyOf(session);
        const alias = truncate((session && (session.alias || session.name || session.key)) || '会话', 8);
        caps += `<g class="sm-cap" data-session-key="${esc(key)}" data-dag-node="" data-index="${index}" role="button" tabindex="0" aria-label="${esc(alias)}"><title>${esc(alias)} · 未映射到状态机</title><rect x="${capX}" y="${u.y + 22}" width="${capW}" height="12" rx="6"></rect><text x="${capX + capW / 2}" y="${u.y + 30.5}">${esc(alias)}</text></g>`;
        capX += capW + 5;
      });
      parts.push(`
        <g class="sm-unmapped" data-unmapped="1">
          <rect class="sm-unmapped-box" x="${u.x}" y="${u.y}" width="${u.w}" height="${u.h}" rx="9"></rect>
          <text class="sm-unmapped-title" x="${u.x + 8}" y="${u.y + 15}">UNMAPPED · 未映射会话 ${unmapped.length}</text>
          ${caps}
          ${more > 0 ? `<text class="sm-more" x="${u.x + u.w - 8}" y="${u.y + 30}" text-anchor="end">+${more}</text>` : ''}
        </g>
      `);
    }

    svg.innerHTML = parts.join('');
    applyFocus(currentFocus);
  }

  function clear() {
    if (svg) svg.innerHTML = '';
    stateIndex = { byState: new Map(), unmapped: [], dagNodes: new Map() };
  }

  function findSession(key) {
    const sessions = Array.isArray(lastGraph && lastGraph.sessions) ? lastGraph.sessions : [];
    for (const session of sessions) {
      if (sessionKeyOf(session) === String(key)) return session;
    }
    for (const list of stateIndex.byState.values()) {
      for (const session of list) {
        if (sessionKeyOf(session) === String(key)) return session;
      }
    }
    return null;
  }

  function activateSession(key) {
    const session = findSession(key);
    if (!session) return;
    bus.emit('focus', { kind: 'session', key: String(key) });
    bus.emit('open', { kind: 'session', session });
  }

  function handleClick(event) {
    const target = event.target && event.target.closest ? event.target.closest('[data-session-key]') : null;
    if (target) {
      event.stopPropagation();
      activateSession(target.getAttribute('data-session-key'));
      return;
    }
    const stateNode = event.target && event.target.closest ? event.target.closest('[data-state]') : null;
    if (stateNode) {
      const state = stateNode.getAttribute('data-state');
      bus.emit('focus', { kind: 'phase', key: state });
    }
  }

  function handleOver(event) {
    const target = event.target && event.target.closest ? event.target.closest('[data-session-key],[data-state]') : null;
    if (!target) return;
    if (target.hasAttribute('data-session-key')) {
      bus.emit('focus', { kind: 'session', key: target.getAttribute('data-session-key') });
    } else {
      bus.emit('focus', { kind: 'phase', key: target.getAttribute('data-state') });
    }
  }

  function handleOut(event) {
    if (!svg) return;
    const next = event.relatedTarget;
    if (next && svg.contains(next)) return;
    bus.emit('focus', null);
  }

  function handleKey(event) {
    if (event.key !== 'Enter' && event.key !== ' ') return;
    const target = event.target && event.target.closest ? event.target.closest('[data-session-key],[data-state]') : null;
    if (!target) return;
    event.preventDefault();
    if (target.hasAttribute('data-session-key')) activateSession(target.getAttribute('data-session-key'));
    else bus.emit('focus', { kind: 'phase', key: target.getAttribute('data-state') });
  }

  function onThemeChange() {
    const theme = (typeof document !== 'undefined' && document.documentElement.getAttribute('data-theme')) || 'dark';
    root.setAttribute('data-theme', theme);
    if (lastGraph) render(lastGraph);
  }

  if (svg) {
    svg.addEventListener('click', handleClick);
    svg.addEventListener('pointerover', handleOver);
    svg.addEventListener('pointerout', handleOut);
    svg.addEventListener('keydown', handleKey);
  }
  if (typeof window !== 'undefined' && typeof window.addEventListener === 'function') {
    window.addEventListener('as-theme-change', onThemeChange);
  }
  if (typeof document !== 'undefined' && typeof document.addEventListener === 'function') {
    document.addEventListener('as-theme-change', onThemeChange);
  }

  return {
    el: root,
    render,
    clear,
    setFocus(focus) {
      currentFocus = focus && focus.kind ? focus : null;
      applyFocus(currentFocus);
    },
    destroy() {
      if (typeof window !== 'undefined' && typeof window.removeEventListener === 'function') {
        window.removeEventListener('as-theme-change', onThemeChange);
      }
      if (typeof document !== 'undefined' && typeof document.removeEventListener === 'function') {
        document.removeEventListener('as-theme-change', onThemeChange);
      }
      if (svg) {
        svg.removeEventListener('click', handleClick);
        svg.removeEventListener('pointerover', handleOver);
        svg.removeEventListener('pointerout', handleOut);
        svg.removeEventListener('keydown', handleKey);
        svg.innerHTML = '';
      }
      root.remove();
      lastGraph = null;
    },
  };
}

export { COMMITTEE_STATES, STATE_LABEL };
