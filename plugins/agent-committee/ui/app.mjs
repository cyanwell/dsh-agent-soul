// app.mjs —— 委员会动态监控台装配入口（零构建原生 ES Module）
//
// 用法：
//   import { mountCommitteeMonitor } from './app.mjs';
//   mountCommitteeMonitor(document.getElementById('committee-monitor'));
//
// 只读：本文件不发起任何委员会写操作，只消费 /overview、/committees/:id/graph 与 /stream。
// 主题：颜色全部来自 AgentSoul tokens.css；监听 as-theme-change 与 data-theme 变更。
// 降级：/graph、/stream 可能尚未接线（404/403），逐级容错并显示可操作的空态文案。

import { createSseClient } from './sse-client.mjs';
import { createStateMachineView } from './state-machine-svg.mjs';
import { createSessionsView } from './sessions-view.mjs';
import { createDagView } from './dag-view.mjs';
import { createPanelsView, createDrawer, renderSessionDetail, renderDagNodeDetail, renderExpertReportDetail } from './panels-view.mjs';

const OVERVIEW_URL = '/api/p/agent-committee/overview';
const PHASE_TONE = {
  DONE: 'is-ok',
  CLOSED: '',
  ESCALATED: 'is-bad',
  AWAITING_USER: 'is-warn',
  EXECUTING: 'is-ice',
  AUDITING: 'is-ice',
  ACCEPTANCE: 'is-violet',
  FINAL_VOTING: 'is-violet',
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

function fmtClock(date) {
  const d = date instanceof Date ? date : new Date(date);
  if (Number.isNaN(d.getTime())) return '—';
  return d.toLocaleTimeString('zh-CN', { hour12: false });
}

function createBus() {
  const map = new Map();
  return {
    on(type, fn) {
      if (typeof fn !== 'function') return () => {};
      if (!map.has(type)) map.set(type, new Set());
      map.get(type).add(fn);
      return () => {
        const set = map.get(type);
        if (set) set.delete(fn);
      };
    },
    emit(type, payload) {
      const set = map.get(type);
      if (!set) return;
      for (const fn of [...set]) {
        try {
          fn(payload);
        } catch (e) {
          if (typeof console !== 'undefined' && console.error) console.error('[committee-ui] 联动处理失败', e);
        }
      }
    },
    clear() {
      map.clear();
    },
  };
}

function normalizeOverview(payload) {
  let list = [];
  if (Array.isArray(payload)) list = payload;
  else if (payload && Array.isArray(payload.committees)) list = payload.committees;
  else if (payload && Array.isArray(payload.list)) list = payload.list;
  else if (payload && Array.isArray(payload.items)) list = payload.items;
  else if (payload && payload.committees && typeof payload.committees === 'object') list = Object.values(payload.committees);
  else if (payload && Array.isArray(payload.data)) list = payload.data;

  return list
    .map((item) => {
      if (!item || typeof item !== 'object') return null;
      const id = item.committeeId || item.id || item.committee_id || null;
      if (!id) return null;
      return {
        id: String(id),
        topic: String(item.topic || item.question || item.title || id),
        phase: item.phase ? String(item.phase) : null,
        updatedAt: item.updatedAt || item.createdAt || null,
        memberCount: item.memberCount == null ? null : Number(item.memberCount),
        sealed: item.sealed == null ? null : Boolean(item.sealed),
      };
    })
    .filter(Boolean)
    .sort((a, b) => {
      const ta = Date.parse(a.updatedAt || '') || 0;
      const tb = Date.parse(b.updatedAt || '') || 0;
      if (tb !== ta) return tb - ta;
      return String(b.id).localeCompare(String(a.id));
    });
}

async function fetchJson(url, timeoutMs = 7000) {
  if (typeof fetch !== 'function') {
    const err = new Error('当前环境不支持 fetch');
    err.code = 'NO_FETCH';
    throw err;
  }
  const controller = typeof AbortController === 'function' ? new AbortController() : null;
  const timer = controller ? setTimeout(() => {
    try {
      controller.abort();
    } catch {
      /* 忽略 abort 异常 */
    }
  }, timeoutMs) : null;
  try {
    const res = await fetch(url, {
      method: 'GET',
      headers: { Accept: 'application/json' },
      cache: 'no-store',
      credentials: 'same-origin',
      signal: controller ? controller.signal : undefined,
    });
    if (!res || !res.ok) {
      const err = new Error(`GET ${url} → HTTP ${res ? res.status : 'N/A'}`);
      err.code = `HTTP_${res ? res.status : 'NA'}`;
      err.status = res ? res.status : 0;
      throw err;
    }
    return await res.json();
  } finally {
    if (timer) clearTimeout(timer);
  }
}

export function mountCommitteeMonitor(rootEl) {
  if (!rootEl || typeof rootEl.appendChild !== 'function') {
    throw new TypeError('mountCommitteeMonitor(rootEl) 需要一个有效的 DOM 根元素');
  }
  if (rootEl.__cmMonitor) return rootEl.__cmMonitor;

  rootEl.classList.add('cm-root');
  rootEl.innerHTML = `
    <header class="cm-top">
      <div class="cm-brand">
        <div class="cm-brand-title"><span class="cm-mark"></span>委员会监控<span class="cm-pill is-ice">只读</span></div>
        <div class="cm-brand-sub" data-role="topic">正在加载委员会列表…</div>
      </div>
      <div class="cm-controls">
        <select class="cm-select" data-role="committee" aria-label="选择委员会" disabled>
          <option value="">加载中…</option>
        </select>
        <span class="cm-badge is-connecting" data-role="badge" title="实时通道状态">
          <span class="cm-badge-dot"></span>
          <span class="cm-badge-text">CONNECTING</span>
        </span>
        <button type="button" class="cm-refresh" data-role="refresh" title="重新同步（只读）" aria-label="重新同步">↻</button>
      </div>
    </header>

    <div class="cm-metrics">
      <div class="cm-metric"><span class="cm-metric-k">PHASE</span><span class="cm-metric-v" data-k="phase">—</span></div>
      <div class="cm-metric"><span class="cm-metric-k">ROUND</span><span class="cm-metric-v" data-k="round">—</span></div>
      <div class="cm-metric"><span class="cm-metric-k">SEALED</span><span class="cm-metric-v" data-k="sealed">—</span></div>
      <div class="cm-metric"><span class="cm-metric-k">SESSIONS</span><span class="cm-metric-v" data-k="sessions">—</span></div>
      <div class="cm-metric"><span class="cm-metric-k">DAG</span><span class="cm-metric-v" data-k="dag">—</span></div>
      <div class="cm-metric"><span class="cm-metric-k">LOCKS</span><span class="cm-metric-v" data-k="locks">—</span></div>
    </div>

    <section class="cm-card">
      <div class="cm-card-head">
        <span class="cm-card-title">14 态主状态机</span>
        <span class="cm-card-sub" data-role="svg-sub">—</span>
      </div>
      <div class="cm-card-body" data-role="svg-body">
        <div class="cm-empty" data-role="svg-empty">正在连接 /graph…</div>
      </div>
    </section>

    <div class="cm-grid">
      <section class="cm-card">
        <div class="cm-card-head">
          <span class="cm-card-title">三级并发会话树</span>
          <span class="cm-card-sub" data-role="sessions-sub">—</span>
        </div>
        <div class="cm-card-body cm-scroll-body" data-role="sessions-body">
          <div class="cm-empty" data-role="sessions-empty">正在加载会话…</div>
        </div>
      </section>
      <section class="cm-card">
        <div class="cm-card-head">
          <span class="cm-card-title">DAG 拓扑与写域锁</span>
          <span class="cm-card-sub" data-role="dag-sub">—</span>
        </div>
        <div class="cm-card-body cm-scroll-body" data-role="dag-body">
          <div class="cm-empty" data-role="dag-empty">正在加载 DAG…</div>
        </div>
      </section>
    </div>

    <section class="cm-card">
      <div class="cm-card-head">
        <span class="cm-card-title">阶段面板</span>
        <span class="cm-card-sub" data-role="panels-sub">—</span>
      </div>
      <div class="cm-card-body" data-role="panels-body">
        <div class="cm-empty" data-role="panels-empty">正在加载阶段数据…</div>
      </div>
    </section>
  `;

  const el = {
    topic: rootEl.querySelector('[data-role="topic"]'),
    select: rootEl.querySelector('[data-role="committee"]'),
    badge: rootEl.querySelector('[data-role="badge"]'),
    badgeText: rootEl.querySelector('.cm-badge-text'),
    refresh: rootEl.querySelector('[data-role="refresh"]'),
    metrics: rootEl.querySelector('.cm-metrics'),
    svgSub: rootEl.querySelector('[data-role="svg-sub"]'),
    svgBody: rootEl.querySelector('[data-role="svg-body"]'),
    svgEmpty: rootEl.querySelector('[data-role="svg-empty"]'),
    sessionsSub: rootEl.querySelector('[data-role="sessions-sub"]'),
    sessionsBody: rootEl.querySelector('[data-role="sessions-body"]'),
    sessionsEmpty: rootEl.querySelector('[data-role="sessions-empty"]'),
    dagSub: rootEl.querySelector('[data-role="dag-sub"]'),
    dagBody: rootEl.querySelector('[data-role="dag-body"]'),
    dagEmpty: rootEl.querySelector('[data-role="dag-empty"]'),
    panelsSub: rootEl.querySelector('[data-role="panels-sub"]'),
    panelsBody: rootEl.querySelector('[data-role="panels-body"]'),
    panelsEmpty: rootEl.querySelector('[data-role="panels-empty"]'),
  };

  const bus = createBus();
  const drawer = createDrawer();
  drawer.mount(rootEl);

  let graph = null;
  let currentId = null;
  let overviewItems = [];
  let client = null;
  let destroyed = false;
  let lastError = null;
  let lastStatus = 'idle';

  const svgView = createStateMachineView({ bus });
  const sessionsView = createSessionsView({
    bus,
    onSelect(session) {
      bus.emit('open', { kind: 'session', session });
    },
  });
  const dagView = createDagView({
    bus,
    onSelect(node, dag) {
      bus.emit('open', { kind: 'dag', node, dag });
    },
  });
  const panelsView = createPanelsView({ bus });

  el.svgBody.appendChild(svgView.el);
  el.sessionsBody.appendChild(sessionsView.el);
  el.dagBody.appendChild(dagView.el);
  el.panelsBody.appendChild(panelsView.el);

  const emptyEls = [el.svgEmpty, el.sessionsEmpty, el.dagEmpty, el.panelsEmpty];

  function showEmpty(message) {
    for (const target of emptyEls) {
      if (!target) continue;
      target.hidden = false;
      target.innerHTML = message;
    }
  }

  function hideEmpty() {
    for (const target of emptyEls) {
      if (!target) continue;
      target.hidden = true;
    }
  }

  function setMetric(key, text, tone) {
    const node = el.metrics && el.metrics.querySelector(`[data-k="${key}"]`);
    if (!node) return;
    node.textContent = text == null ? '—' : String(text);
    node.className = `cm-metric-v${tone ? ` ${tone}` : ''}`;
  }

  function setBadge(status, meta = {}) {
    lastStatus = status;
    const map = {
      live: { cls: 'is-live', text: 'LIVE' },
      connecting: { cls: 'is-connecting', text: 'CONNECTING' },
      reconnecting: { cls: 'is-reconnecting', text: 'RECONNECTING' },
      polling: { cls: 'is-polling', text: 'POLLING 5s' },
      offline: { cls: 'is-offline', text: 'OFFLINE' },
      idle: { cls: 'is-offline', text: 'IDLE' },
    };
    const entry = map[status] || map.idle;
    if (!el.badge) return;
    el.badge.className = `cm-badge ${entry.cls}`;
    if (el.badgeText) el.badgeText.textContent = entry.text;
    const bits = [];
    if (meta.polling) bits.push('SSE 连续失败 ≥2，已降级 5s 轮询');
    if (meta.lastUpdateAt) bits.push(`最后更新 ${fmtClock(meta.lastUpdateAt)}`);
    if (lastError) bits.push(`最近错误：${lastError.message || lastError}`);
    el.badge.title = bits.join(' · ') || '实时通道状态';
  }

  function showError(message) {
    el.svgEmpty.hidden = false;
    el.sessionsEmpty.hidden = false;
    el.dagEmpty.hidden = false;
    el.panelsEmpty.hidden = false;
    for (const target of emptyEls) {
      if (target) target.innerHTML = message;
    }
    if (el.topic && !graph) el.topic.textContent = '未取得委员会数据';
  }

  function ensureOption(item) {
    if (!el.select || !item || !item.id) return;
    const exists = [...el.select.options].some((opt) => opt.value === item.id);
    if (!exists) {
      const option = document.createElement('option');
      option.value = item.id;
      option.textContent = `${truncate(item.topic || item.id, 34)}${item.phase ? ` · ${item.phase}` : ''}`;
      el.select.appendChild(option);
    }
    if (!currentId || currentId === 'latest' || el.select.options.length === 1) {
      currentId = item.id;
      el.select.value = item.id;
    }
  }

  function fillSelect(items) {
    if (!el.select) return;
    el.select.innerHTML = '';
    if (items.length === 0) {
      const option = document.createElement('option');
      option.value = 'latest';
      option.textContent = '最近委员会（latest）';
      el.select.appendChild(option);
      el.select.disabled = false;
      el.select.value = 'latest';
      currentId = 'latest';
      return;
    }
    for (const item of items) {
      const option = document.createElement('option');
      option.value = item.id;
      option.textContent = `${truncate(item.topic || item.id, 34)}${item.phase ? ` · ${item.phase}` : ''}`;
      el.select.appendChild(option);
    }
    el.select.disabled = false;
    el.select.value = currentId && items.some((item) => item.id === currentId) ? currentId : items[0].id;
    currentId = el.select.value;
  }

  function applyGraph(data) {
    if (destroyed) return;
    if (!data || !data.committee) return;
    graph = data;
    const committee = data.committee;
    lastError = null;
    hideEmpty();

    if (committee.committeeId) {
      ensureOption({ id: String(committee.committeeId), topic: committee.topic || committee.question || '', phase: committee.phase });
    }
    if (el.topic) {
      const chair = committee.chair && committee.chair.id ? ` · 书记 ${committee.chair.id}` : '';
      el.topic.textContent = `${truncate(committee.topic || committee.committeeId || '未命名委员会', 46)}${chair}`;
    }
    el.svgSub.textContent = `${committee.committeeId || '—'} · ${committee.phase || '—'}`;
    el.panelsSub.textContent = `${committee.deliberationMode || '—'} · ${committee.acceptanceProfile || '—'}`;

    const safeRender = (name, fn) => {
      try {
        fn();
      } catch (e) {
        if (typeof console !== 'undefined' && console.error) console.error(`[committee-ui] ${name} 渲染失败`, e);
      }
    };
    safeRender('state-machine', () => svgView.render(data));
    safeRender('sessions', () => sessionsView.render(data));
    safeRender('dag', () => dagView.render(data));
    safeRender('panels', () => panelsView.render(data));

    const sessions = Array.isArray(data.sessions) ? data.sessions : [];
    const working = sessions.filter((s) => String(s.status || '') === 'working').length;
    const waiting = sessions.filter((s) => String(s.status || '') === 'waiting').length;
    const queued = sessions.filter((s) => String(s.status || '') === 'queued').length;
    const unmapped = sessions.filter((s) => !s.placement || !s.placement.mainNode).length;
    el.sessionsSub.textContent = `${working} working · ${waiting} waiting · ${queued} queued${unmapped ? ` · ${unmapped} unmapped` : ''}`;

    const dag = data.dag;
    const dagNodes = dag && Array.isArray(dag.nodes) ? dag.nodes : [];
    const dagDone = dagNodes.filter((n) => ['done', 'verified'].includes(String(n.status || ''))).length;
    const waves = dag && Array.isArray(dag.waves) ? dag.waves.length : 0;
    const locks = dag && Array.isArray(dag.activeLocks) ? dag.activeLocks : [];
    const stale = locks.filter((lock) => lock.stale).length;
    const wild = locks.filter((lock) => lock.isWildcard).length;
    el.dagSub.textContent = dag ? `${dag.dagId || '—'} · ${waves} waves · ${locks.length} locks` : '尚未规划 DAG';

    setMetric('phase', committee.phase || '—', PHASE_TONE[committee.phase] || '');
    const round = (committee.deliberation && committee.deliberation.round != null)
      ? committee.deliberation.round
      : (data.discussion && data.discussion.activeRound != null ? data.discussion.activeRound : null);
    setMetric('round', round == null ? '—' : `R${round}`, '');
    setMetric('sealed', committee.sealed ? 'SEALED' : 'OPEN', committee.sealed ? 'is-warn' : 'is-ok');
    setMetric('sessions', `${working}/${sessions.length}`, working > 0 ? 'is-ok' : '');
    setMetric('dag', dagNodes.length ? `${dagDone}/${dagNodes.length}` : '—', dagNodes.length && dagDone === dagNodes.length ? 'is-ok' : '');
    setMetric('locks', locks.length ? `${locks.length}${stale ? ` · ${stale} stale` : ''}${wild ? ' · *' : ''}` : '0', stale > 0 || wild > 0 ? 'is-warn' : '');

    if (lastStatus === 'polling') setBadge('polling', { polling: true, lastUpdateAt: Date.now() });
  }

  bus.on('focus', (focus) => {
    svgView.setFocus(focus);
    sessionsView.setFocus(focus);
    dagView.setFocus(focus);
  });

  let reportFetchSeq = 0;

  bus.on('open', (payload) => {
    if (!payload) return;
    if (payload.kind === 'session' && payload.session) {
      const session = payload.session;
      drawer.open({
        title: session.alias || session.name || session.key || '会话详情',
        subtitle: `只读 · 会话 ${session.key || ''}`,
        bodyHtml: renderSessionDetail(session, graph),
      });
      return;
    }
    if (payload.kind === 'dag' && payload.node) {
      drawer.open({
        title: payload.node.title || payload.node.id || 'DAG 节点',
        subtitle: `只读 · DAG 节点 ${payload.node.id || ''}`,
        bodyHtml: renderDagNodeDetail(payload.node, payload.dag || (graph && graph.dag) || null),
      });
      return;
    }
    if (payload.kind === 'expert-report' && payload.report) {
      const rep = payload.report;
      const cid = payload.committeeId || (graph && graph.committee && graph.committee.committeeId) || '';
      const mid = payload.memberId || rep.memberId || '';
      const title = `${rep.expertName || rep.role || mid || 'AI 专家'} · 评审报告`;
      const subtitle = `只读 · ${mid}${rep.vote ? ` · ${rep.vote}` : ''}`;
      const needFetch = Boolean(cid && mid && (Number(rep.reportBodyChars) || 0) > 0);
      drawer.open({
        title,
        subtitle,
        bodyHtml: renderExpertReportDetail(rep, { loading: needFetch }),
      });
      if (needFetch) {
        const mySeq = ++reportFetchSeq;
        const url = `/api/p/agent-committee/committees/${encodeURIComponent(cid)}/reports/${encodeURIComponent(mid)}`;
        fetchJson(url).then((data) => {
          if (destroyed || mySeq !== reportFetchSeq || !drawer.isOpen()) return;
          const loaded = (data && data.report) || rep;
          drawer.open({
            title,
            subtitle,
            bodyHtml: renderExpertReportDetail({ ...rep, ...loaded }, { fullBody: loaded.reportBody || '' }),
          });
        }).catch((err) => {
          if (destroyed || mySeq !== reportFetchSeq || !drawer.isOpen()) return;
          drawer.open({
            title,
            subtitle,
            bodyHtml: renderExpertReportDetail(rep, { error: err && err.message ? err.message : '请求失败' }),
          });
        });
      }
    }
  });

  function handleGraphError(error) {
    lastError = error instanceof Error ? error : new Error(String(error));
    if (graph) {
      if (el.badge) el.badge.title = `数据可能已过期：${lastError.message}`;
      return;
    }
    const code = String((lastError && lastError.code) || '');
    const status = Number(lastError && lastError.status) || 0;
    let message;
    if (code === 'HTTP_404' || code === 'HTTP_403' || status === 404 || status === 403) {
      message = `<strong>服务端 /graph 路由尚未接线（HTTP ${status || 404}）</strong><br>UI 已就绪，路由注册后会自动恢复；若 /stream 也未就绪，将停留在当前空态。`;
    } else if (code === 'COMMITTEE_NOT_FOUND') {
      message = '<strong>没有可展示的委员会</strong><br>尚未 convene，或该委员会已被清理。';
    } else if (code === 'HTTP_429') {
      message = '<strong>实时通道连接数已达上限（HTTP 429）</strong><br>请关闭其它监控页后重试。';
    } else if (code === 'BAD_JSON') {
      message = '<strong>服务端返回了非 JSON 响应</strong><br>请检查插件路由是否被其它中间件改写。';
    } else {
      message = `<strong>暂时读不到委员会图</strong><br>${esc(lastError ? lastError.message : '未知错误')}<br>将持续自动重试。`;
    }
    showError(message);
  }

  async function loadOverview() {
    try {
      const payload = await fetchJson(OVERVIEW_URL);
      overviewItems = normalizeOverview(payload);
      if (overviewItems.length > 0) {
        fillSelect(overviewItems);
      } else {
        fillSelect([]);
        if (el.topic) el.topic.textContent = '委员会列表为空 · 将尝试 latest';
      }
    } catch (error) {
      lastError = error instanceof Error ? error : new Error(String(error));
      fillSelect([]);
      if (el.topic) el.topic.textContent = '委员会列表不可用 · 直接尝试 latest';
    }
    if (destroyed) return;
    client = createSseClient({
      committeeId: currentId && currentId !== 'latest' ? currentId : null,
      onGraph: (data) => applyGraph(data),
      onStatus: (status, meta) => setBadge(status, meta),
      onError: (error) => handleGraphError(error),
    });
  }

  function onSelectChange() {
    if (!el.select || !client) return;
    const nextId = el.select.value;
    if (!nextId || nextId === currentId) return;
    currentId = nextId;
    graph = null;
    lastError = null;
    showEmpty('正在切换委员会…');
    svgView.clear();
    sessionsView.render(null);
    dagView.render(null);
    panelsView.render(null);
    drawer.close();
    client.setCommittee(nextId === 'latest' ? null : nextId);
  }

  function onRefresh() {
    if (client) client.refreshNow(true);
    else loadOverview();
  }

  if (el.select) el.select.addEventListener('change', onSelectChange);
  if (el.refresh) el.refresh.addEventListener('click', onRefresh);

  function applyTheme() {
    const theme = (typeof document !== 'undefined' && document.documentElement.getAttribute('data-theme')) || 'dark';
    rootEl.setAttribute('data-theme', theme);
  }
  applyTheme();
  const onThemeEvent = () => applyTheme();
  if (typeof window !== 'undefined' && typeof window.addEventListener === 'function') {
    window.addEventListener('as-theme-change', onThemeEvent);
  }
  if (typeof document !== 'undefined' && typeof document.addEventListener === 'function') {
    document.addEventListener('as-theme-change', onThemeEvent);
  }
  let themeObserver = null;
  if (typeof MutationObserver === 'function' && typeof document !== 'undefined' && document.documentElement) {
    themeObserver = new MutationObserver(applyTheme);
    themeObserver.observe(document.documentElement, { attributes: true, attributeFilter: ['data-theme'] });
  }

  showEmpty('正在拉取委员会列表与 /graph…');
  loadOverview();

  const api = {
    refresh() {
      onRefresh();
    },
    setCommittee(id) {
      if (!id || !client) return;
      currentId = String(id);
      if (el.select) el.select.value = currentId;
      graph = null;
      svgView.clear();
      sessionsView.render(null);
      dagView.render(null);
      panelsView.render(null);
      showEmpty('正在切换委员会…');
      client.setCommittee(currentId === 'latest' ? null : currentId);
    },
    getGraph() {
      return graph;
    },
    getStatus() {
      return lastStatus;
    },
    destroy() {
      if (destroyed) return;
      destroyed = true;
      if (client) client.destroy();
      if (el.select) el.select.removeEventListener('change', onSelectChange);
      if (el.refresh) el.refresh.removeEventListener('click', onRefresh);
      if (typeof window !== 'undefined' && typeof window.removeEventListener === 'function') {
        window.removeEventListener('as-theme-change', onThemeEvent);
      }
      if (typeof document !== 'undefined' && typeof document.removeEventListener === 'function') {
        document.removeEventListener('as-theme-change', onThemeEvent);
      }
      if (themeObserver) themeObserver.disconnect();
      svgView.destroy();
      sessionsView.destroy();
      dagView.destroy();
      panelsView.destroy();
      drawer.destroy();
      bus.clear();
      rootEl.classList.remove('cm-root');
      rootEl.removeAttribute('data-theme');
      rootEl.innerHTML = '';
      delete rootEl.__cmMonitor;
    },
  };

  rootEl.__cmMonitor = api;
  return api;
}
