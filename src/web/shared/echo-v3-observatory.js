// src/web/shared/echo-v3-observatory.js —— AgentSoul v3.1 ECHO 神经观测台（Web 模块化组件）
// ============================================================================
// 可视化呈现：
//   1. L0 / L1 / L2 三级反射弧统计 KPI + CRAG 降噪弃权率；
//   2. 交互式反射弧透视查询（实时展示阶段、耗时、CRAG 裁决、4 路通道贡献与门牌）；
//   3. 微观适应度生态位双栏（L0 金牌池 | L2 休眠池，支持一键 置顶/唤醒/休眠，强调全忆永不删）；
//   4. Darwin-ECHO 权重竞争进化实验室（历代客观分曲线 + 每周空闲自动进化开关 + 一键进化 + 20 代一键回滚）；
//   5. ECHO v3.1 脏库治理与元认知（历史脏库三分类可逆自净 / 条件级负路由 notApplicableWhen / 元认知盲区地图 self_check）；
//   6. 向量底座升级（512d bge-small-zh / 1024d Qwen3-Embedding-0.6B 双 model_key 零覆盖共存与零停机热过渡）。

const ROLE_COPY = {
  off: '跳过向量',
  proposal: '只补充候选',
  hybrid: '参与排序',
};
const ROUTE_COPY = {
  'explicit-no-vector':'本次只查原文和规则。',
  'typed-evidence-complete':'原文已支持关键条件。',
  'incomplete-typed-evidence':'关键条件还要核对原文。',
  'named-subject-located':'已经找到指定的人名或名称。',
  'named-subject-budget':'原文已定位名称，按节算设置跳过语义候选。',
  'lexical-topic-located':'关键词已能定位主题。',
  'candidate-only':'语义只帮忙找线索。',
  'multiple-vector-spaces':'不同模型分别检索，回到原文核对。',
  'historical-or-explicit-deep':'本次查询涉及历史或深入检索。',
  'long-context-ambiguity':'多段长文本谈到相近主题。',
  'compatibility':'混合模式允许语义参与排序。',
  'fuzzy-recall':'关键词较少，尝试语义匹配。',
};
function routeLabel(vector) {
  if (!vector || !vector.role) return '未使用向量';
  if (vector.degraded && vector.role!=='off') return '语义检索不可用';
  return ROLE_COPY[vector.role] || '未报告用途';
}
function verdictLabel(d) {
  if (d.timedOut || d.stage==='DEGRADED') return '检索未完成';
  if (d.abstained || d.verdict==='abstain') return '证据不足，暂不推送';
  if (d.verdict==='ambiguous') return '只给线索，等你核实';
  if (d.verdict==='high'&&Array.isArray(d.results)&&d.results.some(it=>it.answerCaution)) return '已找到原文，部分关系待核实';
  if (d.verdict==='high') return '已找到相关原文';
  return '尚无判断';
}

export function renderRecallReceipt(d, esc) {
  const ch=d.channels || {};
  const vector=ch.vector;
  const partial=d.timedOut || d.stage==='DEGRADED';
  const items=Array.isArray(d.results) ? d.results : [];
  const offerText=d.verdict==='high' && !d.abstained && !partial;
  const flagged=offerText?items.filter(it=>it.answerCaution&&!it.hintOnly).length:0;
  const number=v=>Number.isFinite(Number(v)) && v!=null ? Number(v) : '—';
  const note = partial ? '可以缩小检索范围后重试。' : flagged ? `${flagged} 条线索待核实。分值反映话题相关度。` :
    (d.abstainReason || d.crag?.verificationHint || (d.verdict==='ambiguous'?'请打开来源核实。':'请以原文为准。'));
  const vectorNote = vector?.degraded && vector.role!=='off'
    ? ({vector_space_mismatch:'模型与索引的编码方式不一致。',dimension_mismatch:'模型与索引的维度不同。',
      no_vector_provider:'没有就绪的语义模型。',window_model_not_found:'没有匹配的句窗索引。'})[vector.reason]
        || '语义检索未完成，已保留其他来源。'
    : ROUTE_COPY[vector?.routingReason] || (d.stage==='L0'?'本次只查精确规则。':'服务没有返回分流说明。');
  const lane=(label,head,desc)=>`<div><span class="ion-lane-name">${esc(label)}</span><b>${esc(head)}</b><p>${esc(desc)}</p></div>`;
  return `<div class="ion-receipt-title" data-tone="${offerText&&!flagged?'ok':'warn'}">
    <strong>${esc(verdictLabel(d))}</strong><small>${esc(d.stage || '—')}　·　${number(d.ms)} ms</small>
  </div>
  <div class="ion-receipt-grid">
    ${lane('01　查原文',ch.fts?'原文 '+number(ch.fts.count)+' · 账本 '+number(ch.ledger?.count):'精确规则与账本',
      ch.fts?'各路可能命中同一条记录。':(d.stage==='L0'?'未进入深层检索。':'没有分路统计。'))}
    ${lane('02　查语义',routeLabel(vector),vectorNote)}
    ${lane('03　核对证据',partial?'等待重试':('返回 '+items.length+' 条'),note)}
  </div>
  ${items.map((it,ix)=>{
    const ptr=it.ptr||it.key||'未提供门牌';
    const src=it.echoSourceId||it.sourceId;
    const body=offerText&&!it.hintOnly ? String(it.snippet||it.text||'').slice(0,320) : '';
    const stamp=it.t && Number.isFinite(Date.parse(it.t)) ? new Date(it.t) : null;
    const when=stamp ? '记录于 '+(body ? stamp.toLocaleString('zh-CN',{hour12:false}) : stamp.toLocaleDateString('zh-CN')) : '';
    const context=[src && ('来源 '+src),when,it.superseded?'已被更新':null].filter(Boolean).join('　·　');
    return `<details class="ion-evidence-item" ${ix===0?'open':''}>
      <summary>第 ${ix+1} 条　<code>${esc(ptr)}</code>${body&&it.answerCaution?'　<span class="ion-evidence-check">待核实</span>':''}</summary>
      ${context?'<p class="ion-src">'+esc(context)+'</p>':''}
      ${body&&it.answerCaution?'<p class="ion-evidence-reason">'+esc(it.verificationHint||'请在原文中核对关系。')+'</p>':''}
      <p>${esc(body || '仅显示门牌。可到原文中核实人物、时间和条件。')}</p>
      ${/^(?:log:|v4log:|idx:)/.test(ptr)?'<button type="button" class="ion-source" data-open-evidence="'+ix+'">核对原文 ↗</button>':''}
    </details>`;
  }).join('')}`;
}

export function renderGenesisReport(report, esc) {
  if (!report) return '暂无实验报告。点击「运行对照实验」生成第一份报告。';
  const groups = new Map(Object.entries({
    exact_symbol: '精确符号', stale_fact_override: '事实更新', negation_constraint: '否定约束',
    multihop_2hop: '两跳检索', abstain: '应当拒答', spoken: '口述变体',
  }));
  const outcomes = new Map(Object.entries({
    rescued: '救回', regressed: '改错', bothCorrect: '都正确', bothWrong: '都错误', unscored: '未评分',
  }));
  const list = (items, fallback = '无结果') => esc(items?.join('、') || fallback);
  const cases = report.rows.filter(row => row.outcome !== 'bothCorrect');
  const label = key => esc(groups.get(key) || key);
  return `
    <div style="margin:10px 0">最近实验 · ${esc(new Date(report.createdAt).toLocaleString())} · ${Number(report.sources)} 道原题，口述变体单列</div>
    <div style="overflow:auto">
      <table aria-label="检索对照分组结果" style="width:100%;text-align:center;white-space:nowrap;line-height:2;font-variant-numeric:tabular-nums">
        <thead><tr><th scope="col">题组</th>${[...outcomes.values()].map(name => `<th scope="col">${name}</th>`).join('')}</tr></thead>
        <tbody>${Object.entries(report.groups).map(([group, counts]) => `
          <tr><th scope="row">${label(group)}</th>${[...outcomes.keys()].map(key => `<td>${Number(counts[key])}</td>`).join('')}</tr>
        `).join('')}</tbody>
      </table>
    </div>
    <div style="margin:8px 0;color:var(--text-muted)">救回指原先错误、扩展后正确。改错指原先正确、扩展后错误。</div>
    <details style="overflow-wrap:anywhere">
      <summary style="cursor:pointer;color:var(--text-primary)">错题与变化明细（${cases.length}）</summary>
      ${cases.map(row => `
        <div style="margin-top:8px;padding:10px;border:1px solid var(--border-subtle);border-radius:8px;line-height:1.8">
          <strong>${esc(outcomes.get(row.outcome) || row.outcome)} · ${label(row.group)} · ${esc(row.sourceId)}</strong>
          <div>${esc(row.query)}</div>
          <div>扩展符号 · ${list(row.symbols, '未扩展')}${row.reason ? ' · ' + esc(row.reason) : ''}</div>
          <div>预期 · ${list(row.expectedIds, '应当拒答')}</div>
          <div>原查询首条 · ${list(row.before.slice(0, 1))}</div>
          <div>并联后首条 · ${list(row.after.slice(0, 1))}</div>
        </div>`).join('')}
    </details>`;
}

// Keep user queries out of HTML strings, including stale drafts after a scope change.
export function bindGenesisResearch(panel, { apiGet, apiPost }) {
  const el = name => panel.querySelector('#g2' + name);
  const session = el('Session'), mode = el('Mode'), query = el('Query'), correction = el('Correction');
  const status = el('Status');
  const buttons = [...panel.querySelectorAll('button[data-action]')];
  let state, busy = false;
  function clearInput() {
    query.value = correction.value = '';
  }
  function controls() {
    const enabled = state?.enabled === true;
    session.disabled = busy || !state || enabled;
    mode.disabled = busy || !state;
    el('Independent').hidden = mode.value !== 'independent';
    el('Editor').hidden = !enabled;
    el('Editor').disabled = busy || !!state?.paused;
    el('Enable').textContent = enabled ? '保存模式' : '开启';
    const visible = {
      refresh: true, enable: !!state, revoke: enabled,
      pause: enabled && !state.paused, resume: enabled && state.paused,
      apply: enabled && state.ready && !state.paused, rollback: enabled && state.active,
      discard: enabled && state.pending > 0,
      confirm: enabled, dismiss: enabled && state.clue, use: enabled && state.clue,
    };
    for (const button of buttons) {
      const action = button.dataset.action;
      button.style.display = visible[action] ? '' : 'none';
      button.disabled = busy || !visible[action] || (action === 'enable' && mode.value === (enabled && !state.paused ? state.mode : 'off'));
    }
  }
  function render(next) {
    if (!next?.enabled || next.sessionId !== state?.sessionId) clearInput();
    state = next;
    session.value = state?.sessionId || '';
    mode.value = state?.enabled && !state.paused ? state.mode : 'off';
    el('Progress').textContent = state?.enabled
      ? [state.paused ? '研究已暂停' : '已授权', state.progress, !state.paused && state.active && '已启用纠偏', state.ready && '有候选待应用'].filter(Boolean).join(' · ')
      : '';
    el('Summary').textContent = state?.enabled ? state.summary || '暂无研究简报。' : '';
    el('Clue').textContent = state?.enabled && state.clue ? '待确认问题　' + state.clue : '';
  }
  async function send(action) {
    if (busy) return;
    if (action === 'use') {
      query.value = state.clue;
      correction.value = '';
      correction.focus();
      return;
    }
    if (action === 'enable' && mode.value === 'off') {
      if (!state.enabled || state.paused) return;
      action = 'pause';
    }
    const body = { action };
    if (action === 'enable') {
      body.sessionId = session.value.trim();
      body.revision = state.revision;
      body.mode = mode.value;
      if (!body.sessionId) { status.textContent = '请填写要授权的会话 ID。'; return; }
    } else if (action !== 'refresh') {
      body.sessionId = state.sessionId;
      body.revision = state.revision;
      if (action === 'confirm') {
        body.query = query.value.trim();
        body.correction = correction.value.trim();
        if (body.query.length < 2 || body.query.length > 160 || !body.correction) {
          status.textContent = '请填写 2 至 160 字的原问题和正确的标识符。';
          return;
        }
      }
      if (action === 'revoke' && !window.confirm('撤销此会话的研究授权并清除纠偏记录？')) return;
    }
    busy = true;
    controls();
    status.textContent = '正在同步…';
    try {
      const response = action === 'refresh' ? await apiGet('/api/echo/genesis/state')
        : await apiPost('/api/echo/genesis/action', body);
      const data = response?.data ?? response;
      if (!data?.ok || !data.state) throw new Error(data?.error || '无法获取研究状态');
      if (action === 'confirm' || action === 'dismiss') clearInput();
      render(data.state);
      status.textContent = action === 'confirm' ? '已提交研究。刷新可查看进度。' : '';
    } catch (error) {
      render(null);
      status.textContent = String(error.message || error) + '，请刷新后重试。';
    } finally {
      busy = false;
      controls();
    }
  }
  mode.addEventListener('change', controls);
  for (const button of buttons) button.addEventListener('click', () => send(button.dataset.action));
  return () => send('refresh');
}

export function mountEchoV3Observatory(rootEl, deps = {}) {
  if (!rootEl) return { refresh: async () => {} };
  const { apiGet, apiPost, toast, escapeHtml } = deps;
  const esc = escapeHtml || ((s) => String(s ?? '').replace(/[&<>"']/g, (c) => ({ '&': '&amp;', '<': '&lt;', '>': '&gt;', '"': '&quot;', "'": '&#39;' }[c])));
  const notify = (msg, kind = 'info') => { if (typeof toast === 'function') toast(msg, kind); };
  let lastScanSamples = [];
  let embedderState = null;
  let embedderBusy = false;
  let embedderUseMirror = true;
  let embedderPollTimer = null;
  let embedderPrevDlState = 'idle';
  let embedderPrevBuildRunning = false;

  const formatBytes = (bytes) => {
    const n = Number(bytes) || 0;
    if (n <= 0) return '0 B';
    const mb = 1024 * 1024;
    if (n >= mb) return `${(n / mb).toFixed(1)} MB`;
    if (n >= 1024) return `${(n / 1024).toFixed(1)} KB`;
    return `${n} B`;
  };

  const clearEmbedderPoll = () => {
    if (embedderPollTimer) {
      clearTimeout(embedderPollTimer);
      embedderPollTimer = null;
    }
  };

  if (!rootEl.dataset.v3Mounted) {
    rootEl.dataset.v3Mounted = '1';
    rootEl.innerHTML = `
      <div class="v3-obs-grid" style="display:flex;flex-direction:column;gap:14px">
        <section class="ion-observation" aria-labelledby="ionObsName">
          <header class="ion-observe-head">
            <div>
              <div class="ion-eyebrow">ECHO　 /　 04.03.03　 ·　 MEMORY</div>
              <h2 id="ionObsName">它为什么想起这件事？</h2>
              <p>输入一个问题，看看 ECHO 找到了哪些原文，哪些线索还需要核实。</p>
            </div>
            <svg class="ion-constellation" width="214" height="82" viewBox="0 0 214 82" fill="none" aria-hidden="true" focusable="false">
              <path d="M0 60 C65 12 105 91 212 16 M0 71 C72 16 136 88 211 4" stroke="currentColor" opacity=".27"/>
              <path d="M9 53 L54 39 L87 56 L114 25 L155 31 L200 11" stroke="currentColor"/>
              <g fill="currentColor"><circle cx="9" cy="53" r="3"/><circle cx="54" cy="39" r="3"/><circle cx="87" cy="56" r="2.5"/><circle cx="114" cy="25" r="3"/><circle cx="155" cy="31" r="2"/><circle cx="200" cy="11" r="3"/></g>
              <circle cx="114" cy="25" r="9" stroke="currentColor" opacity=".6"/>
              <path d="m114 14 2 9 9 2-9 2-2 9-2-9-9-2 9-2z" fill="var(--ion-sand)"/>
            </svg>
          </header>
          <form class="ion-recall-form" id="ionRecallForm" role="search" aria-label="记忆检索试算">
            <label>本次问题
              <input id="v3RecallInput" type="search" autocomplete="off" required maxlength="4000"
                placeholder="上次说的放映会，几点签到？" />
            </label>
            <label>检索范围
              <select id="v3RecallStage">
                <option value="auto">自动选择</option>
                <option value="L0">只查规则</option>
                <option value="L2">深入检索</option>
              </select>
            </label>
            <label>向量的作用
              <select id="ionRecallMode" aria-describedby="ionRouteHint">
                <option value="adaptive">按证据决定</option>
                <option value="proposal">只补充候选</option>
                <option value="lexical">不用向量</option>
                <option value="hybrid">参与排序</option>
              </select>
            </label>
            <button id="v3RecallRunBtn" type="submit">试一次 <span aria-hidden="true">↗</span></button>
          </form>
          <p id="ionRouteHint">原文够明确时，跳过向量查询。模糊问法可以借助语义相似度。</p>
          <div id="v3RecallOut" role="status" aria-live="polite" aria-atomic="false"></div>
        </section>
        <header class="ion-obs-totals">
          <div>
            <strong>本次启动以来</strong>
            <span id="v3ObsBadge" class="as-badge">ECHO</span>
          </div>
          <button id="v3ObsRefreshBtn" class="as-btn as-btn-ghost as-btn-sm" type="button">刷新统计</button>
        </header>
        <div id="v3ObsKpiRow" class="ion-obs-figures"></div>

        <!-- 2. 微观适应度生态位双栏 -->
        <div style="display:grid;grid-template-columns:repeat(auto-fit,minmax(min(100%,300px),1fr));gap:12px">
          <div class="as-card" style="padding:14px 16px">
            <div style="display:flex;justify-content:space-between;align-items:center;margin-bottom:8px">
              <strong style="font-size:13px;color:var(--text-primary)">L0 置顶规则</strong>
              <span id="v3L0Count" style="font-size:11.5px;color:var(--text-muted)">0 条</span>
            </div>
            <div id="v3L0List" style="display:flex;flex-direction:column;gap:8px;max-height:240px;overflow-y:auto;font-size:12px"></div>
          </div>
          <div class="as-card" style="padding:14px 16px">
            <div style="display:flex;justify-content:space-between;align-items:center;margin-bottom:8px">
              <strong style="font-size:13px;color:var(--text-primary)">L2 休眠记录</strong>
              <span id="v3L2Count" style="font-size:11.5px;color:var(--text-muted)">0 条</span>
            </div>
            <div id="v3L2List" style="display:flex;flex-direction:column;gap:8px;max-height:240px;overflow-y:auto;font-size:12px"></div>
          </div>
        </div>

        <section class="as-card" style="padding:14px 16px;min-width:0;font-size:12px;color:var(--text-secondary)">
          <div style="display:flex;align-items:center;justify-content:space-between;flex-wrap:wrap;gap:8px">
            <strong style="font-size:13px;color:var(--text-primary)">记忆检索对照实验</strong>
            <div style="display:flex;gap:8px;flex-wrap:wrap">
              <button id="genesisLoad" type="button" class="as-btn as-btn-ghost as-btn-sm">查看上次报告</button>
              <button id="genesisRun" type="button" class="as-btn as-btn-primary as-btn-sm">运行对照实验</button>
            </div>
          </div>
          <p>用内置开发题比较原查询和符号扩展。实验在临时库运行，不读取个人记忆，不更换现用参数。</p>
          <div id="genesisStatus" role="status"></div>
          <div id="genesisReport"></div>
        </section>

        <section id="g2Research" class="as-card" style="padding:14px 16px;min-width:0;font-size:12px;color:var(--text-secondary);overflow-wrap:anywhere">
          <div style="display:flex;align-items:center;justify-content:space-between">
            <strong style="font-size:13px;color:var(--text-primary)">会话记忆检索纠偏</strong>
            <button type="button" class="as-btn as-btn-ghost as-btn-sm" data-action="refresh">刷新研究状态</button>
          </div>
          <p>默认关闭。开启后仅在本机保存指定会话的未命中问题与纠偏记录，不调用大模型。可随时关闭，关闭后不再进行后台研究。节能和常驻模式需桌面端在线。</p>
          <div style="display:flex;gap:8px;flex-wrap:wrap;align-items:center">
            <label>会话 ID <input id="g2Session" class="as-input" autocomplete="off" placeholder="输入一个会话 ID"></label>
            <label>研究模式 <select id="g2Mode">
              <option value="off">关闭</option><option value="energy">节能</option><option value="tray">常驻</option><option value="independent">独立研究</option>
            </select></label>
            <button id="g2Enable" type="button" class="as-btn as-btn-primary as-btn-sm" data-action="enable">授权此会话</button>
            <button type="button" class="as-btn as-btn-ghost as-btn-sm" data-action="pause">暂停研究</button>
            <button type="button" class="as-btn as-btn-ghost as-btn-sm" data-action="resume">继续研究</button>
            <button type="button" class="as-btn as-btn-ghost as-btn-sm" data-action="revoke">撤销并清除</button>
          </div>
          <p id="g2Independent" hidden>独立模式需另启研究进程。源码目录中运行 <code>node tools/genesis-research.mjs --data-dir "&lt;数据目录&gt;"</code>，请替换为当前数据目录。</p>
          <p id="g2Status" role="status"></p>
          <div id="g2Progress"></div>
          <p id="g2Summary" style="white-space:pre-wrap"></p>
          <button type="button" class="as-btn as-btn-primary as-btn-sm" data-action="apply">试用本条纠偏</button>
          <button type="button" class="as-btn as-btn-ghost as-btn-sm" data-action="discard">放弃当前课题</button>
          <button type="button" class="as-btn as-btn-ghost as-btn-sm" data-action="rollback">回滚纠偏</button>
          <fieldset id="g2Editor" hidden style="min-width:0;border:0;padding:0;margin:10px 0 0">
            <div id="g2Clue"></div>
            <button type="button" class="as-btn as-btn-ghost as-btn-sm" data-action="use">填入此问题</button>
            <button type="button" class="as-btn as-btn-ghost as-btn-sm" data-action="dismiss">忽略线索</button>
            <div style="display:flex;gap:8px;flex-wrap:wrap;align-items:center;margin-top:8px">
              <label style="flex:1;min-width:180px">原问题 <input id="g2Query" class="as-input" style="width:100%" autocomplete="off" maxlength="160" placeholder="echo vector stale 怎么办"></label>
              <label>正确标识符 <input id="g2Correction" class="as-input" autocomplete="off" placeholder="ECHO_VECTOR_STALE"></label>
              <button type="button" class="as-btn as-btn-primary as-btn-sm" data-action="confirm">确认纠偏并研究</button>
            </div>
            <p>请将问题中以空格拆开的词还原为唯一标识符，保留原问题的其他内容。</p>
          </fieldset>
        </section>

        <!-- 3. Darwin-ECHO 权重竞争进化实验室 -->
        <div class="as-card" style="padding:14px 16px">
          <div style="display:flex;flex-wrap:wrap;justify-content:space-between;align-items:center;gap:10px;margin-bottom:10px">
            <div>
              <strong style="font-size:13px;color:var(--text-primary)">Darwin-ECHO 权重竞争进化实验室</strong>
              <span id="v3DarwinGen" style="margin-left:8px;font-size:11.5px;color:var(--text-muted)">Gen #0</span>
            </div>
            <div style="display:flex;flex-wrap:wrap;gap:8px;align-items:center">
              <label style="display:inline-flex;align-items:center;gap:6px;font-size:12px;color:var(--text-secondary);cursor:pointer">
                <input id="v3DarwinWeeklyChk" type="checkbox" />
                <span>每周空闲自动进化（默认关）</span>
              </label>
              <button id="v3DarwinRunOffline" class="as-btn as-btn-primary as-btn-sm" type="button">离线 6 代进化</button>
              <button id="v3DarwinRollback" class="as-btn as-btn-ghost as-btn-sm" type="button">一键回滚上一代</button>
            </div>
          </div>
          <div id="v3DarwinBody" style="font-size:12px;color:var(--text-secondary)">加载中…</div>
        </div>

        <!-- 4. ECHO v3.1 · 脏库治理与元认知 -->
        <div class="as-card" style="padding:14px 16px;display:flex;flex-direction:column;gap:12px">
          <div style="display:flex;flex-wrap:wrap;justify-content:space-between;align-items:center;gap:8px">
            <div>
              <strong style="font-size:14px;color:var(--text-primary)">ECHO v3.1 · 脏库治理与元认知</strong>
              <div style="font-size:12px;color:var(--text-secondary);margin-top:2px">历史脏库三分类可逆自净 · 条件级负路由（notApplicableWhen）· 元认知盲区地图（self_check）</div>
            </div>
            <span id="v31StatusBadge" class="as-badge" style="font-size:11.5px">echo/3.1</span>
          </div>

          <div id="v31Notice" style="display:none;padding:8px 10px;border-radius:8px;border:1px solid var(--status-warn-border);background:var(--status-warn-bg);color:var(--status-warn);font-size:12px"></div>

          <!-- 4.1 脏库可逆自净卡 -->
          <div style="padding:12px 14px;border-radius:var(--radius-md);border:1px solid var(--border-subtle);background:var(--bg-elevated)">
            <div style="display:flex;flex-wrap:wrap;justify-content:space-between;align-items:center;gap:8px;margin-bottom:8px">
              <div>
                <strong style="font-size:13px;color:var(--text-primary)">脏库可逆自净</strong>
                <span style="margin-left:8px;font-size:11.5px;color:var(--status-ok)">原话永不删除，隔离随时可逆</span>
              </div>
              <div style="display:flex;flex-wrap:wrap;gap:8px">
                <button id="v31HygieneScanBtn" class="as-btn as-btn-ghost as-btn-sm" type="button">扫描脏库</button>
                <button id="v31HygienePurifyBtn" class="as-btn as-btn-primary as-btn-sm" type="button">一键可逆自净</button>
                <button id="v31HygieneRestoreBtn" class="as-btn as-btn-ghost as-btn-sm" type="button">一键恢复隔离</button>
              </div>
            </div>
            <div id="v31HygieneMetrics" style="display:grid;grid-template-columns:repeat(auto-fit,minmax(140px,1fr));gap:8px"></div>
            <div id="v31HygieneMeta" style="margin-top:8px;font-size:11.5px;color:var(--text-muted)">等待拉取脏库治理状态…</div>
            <div id="v31HygieneSamples" style="margin-top:8px;display:flex;flex-direction:column;gap:6px"></div>
          </div>

          <!-- 4.2 条件级负路由卡 & 4.3 元认知盲区地图卡 -->
          <div style="display:grid;grid-template-columns:repeat(auto-fit,minmax(min(100%,320px),1fr));gap:12px">
            <!-- 条件级负路由 -->
            <div style="padding:12px 14px;border-radius:var(--radius-md);border:1px solid var(--border-subtle);background:var(--bg-elevated);display:flex;flex-direction:column;gap:10px">
              <div style="display:flex;flex-wrap:wrap;justify-content:space-between;align-items:center;gap:6px">
                <strong style="font-size:13px;color:var(--text-primary)">条件级负路由（notApplicableWhen）</strong>
                <div style="display:flex;gap:6px;flex-wrap:wrap">
                  <span id="v31CondCountBadge" class="as-badge" style="font-size:11.5px">条件 0 条</span>
                  <span id="v31CondExcludedBadge" class="as-badge" style="font-size:11.5px">拦截 0 次</span>
                </div>
              </div>
              <div style="display:flex;flex-wrap:wrap;gap:6px;align-items:center">
                <input id="v31CondMoId" class="as-input" type="number" min="1" step="1" placeholder="moId（如 100）" style="width:118px;font-size:12px" />
                <input id="v31CondNotApp" class="as-input" type="text" placeholder="不适用条件，逗号分隔（如：测试环境, 旧版本）" style="flex:1;min-width:170px;font-size:12px" />
              </div>
              <div style="display:flex;flex-wrap:wrap;gap:6px;align-items:center">
                <input id="v31CondNote" class="as-input" type="text" placeholder="备注说明（可选）" style="flex:1;min-width:160px;font-size:12px" />
                <button id="v31CondSubmitBtn" class="as-btn as-btn-primary as-btn-sm" type="button">挂载负路由</button>
              </div>
              <div id="v31CondList" style="display:flex;flex-direction:column;gap:6px;max-height:230px;overflow-y:auto;font-size:12px"></div>
            </div>

            <!-- 元认知盲区地图 -->
            <div style="padding:12px 14px;border-radius:var(--radius-md);border:1px solid var(--border-subtle);background:var(--bg-elevated);display:flex;flex-direction:column;gap:10px">
              <div style="display:flex;flex-wrap:wrap;justify-content:space-between;align-items:center;gap:6px">
                <strong style="font-size:13px;color:var(--text-primary)">元认知盲区地图（self_check）</strong>
                <div style="display:flex;gap:6px;flex-wrap:wrap">
                  <span id="v31BlindOpenBadge" class="as-badge" style="font-size:11.5px">待补齐 0</span>
                  <span id="v31BlindResolvedBadge" class="as-badge" style="font-size:11.5px">已补齐 0</span>
                </div>
              </div>
              <div style="font-size:11.5px;color:var(--text-secondary)">自动汇总高频 CRAG 弃权主题，帮助你定位知识库尚未覆盖的真实盲区。</div>
              <div id="v31BlindList" style="display:flex;flex-direction:column;gap:6px;max-height:270px;overflow-y:auto;font-size:12px"></div>
            </div>
          </div>
        </div>

        <!-- 4.5 向量底座升级 · 512d / 1024d 旗舰 -->
        <div class="as-card" style="padding:14px 16px;display:flex;flex-direction:column;gap:12px">
          <div style="display:flex;flex-wrap:wrap;justify-content:space-between;align-items:center;gap:8px">
            <div>
              <strong style="font-size:14px;color:var(--text-primary)">向量底座升级 · 512d / 1024d 旗舰</strong>
              <div style="font-size:12px;color:var(--text-secondary);margin-top:2px">双 model_key 零覆盖共存 · 后台增量建窗零停机热过渡 · 随时一键无损切回轻量档</div>
            </div>
            <div style="display:flex;flex-wrap:wrap;gap:6px;align-items:center">
              <span id="v31EmbActiveBadge" class="as-badge" style="font-size:11.5px">活跃档位: —</span>
              <span id="v31EmbSearchBadge" class="as-badge" style="font-size:11.5px">实际热检索: —</span>
              <span id="v31EmbRecommendBadge" class="as-badge" style="display:none;font-size:11.5px;border-color:var(--status-ok-border);background:var(--status-ok-bg);color:var(--status-ok)">硬件推荐旗舰</span>
            </div>
          </div>

          <div id="v31EmbNotice" style="display:none;padding:8px 10px;border-radius:8px;border:1px solid var(--status-warn-border);background:var(--status-warn-bg);color:var(--status-warn);font-size:12px"></div>
          <div id="v31EmbHwMeta" style="font-size:11.5px;color:var(--text-muted)">正在检测本机向量底座与硬件推荐…</div>

          <div id="v31EmbTiersGrid" style="display:grid;grid-template-columns:repeat(auto-fit,minmax(min(100%,300px),1fr));gap:10px"></div>

          <div id="v31EmbDownloadBox" style="display:none;padding:10px 12px;border-radius:var(--radius-md);border:1px solid var(--border-subtle);background:var(--bg-elevated)"></div>
          <div id="v31EmbBuildBox" style="display:none;padding:10px 12px;border-radius:var(--radius-md);border:1px solid var(--border-subtle);background:var(--bg-elevated)"></div>

          <div style="display:flex;flex-wrap:wrap;justify-content:space-between;align-items:center;gap:10px">
            <label style="display:inline-flex;align-items:center;gap:6px;font-size:12px;color:var(--text-secondary);cursor:pointer">
              <input id="v31EmbMirrorChk" type="checkbox" checked />
              <span>国内镜像加速 (hf-mirror)</span>
            </label>
            <div id="v31EmbActions" style="display:flex;flex-wrap:wrap;gap:8px;align-items:center"></div>
          </div>
        </div>

        <!-- 5. 最近反射弧遥测流 -->
        <div class="as-card" style="padding:14px 16px">
          <strong style="font-size:13px;color:var(--text-primary);display:block;margin-bottom:8px">最近的检索记录</strong>
          <div id="v3TraceList" style="display:flex;flex-direction:column;gap:6px;max-height:220px;overflow-y:auto;font-size:12px"></div>
        </div>
      </div>
    `;

    rootEl.querySelector('#v3ObsRefreshBtn').addEventListener('click', () => refresh());

    const input=rootEl.querySelector('#v3RecallInput');
    const mode=rootEl.querySelector('#ionRecallMode');
    const stageChoice=rootEl.querySelector('#v3RecallStage');
    const outEl=rootEl.querySelector('#v3RecallOut');
    const run=rootEl.querySelector('#v3RecallRunBtn');
    const explain=()=>{
      mode.disabled=stageChoice.value==='L0';
      rootEl.querySelector('#ionRouteHint').textContent=mode.disabled
        ? '仅匹配已知规则，不查询向量。'
        : (mode.value==='adaptive' && stageChoice.value==='L2' ? '深入检索允许语义参与排序。' : ({
          adaptive:'原文够明确时，跳过向量查询。模糊问法可以借助语义相似度。',
          proposal:'用向量补充可能遗漏的片段，按原文证据排序。',
          lexical:'本次不查向量。适合核对文件名、版本号和端口。',
          hybrid:'用关键词、向量和账本联合排序，适合做对照。',
        })[mode.value]);
    };
    for (const el of [stageChoice,mode]) el.addEventListener('change',()=>{explain();outEl.replaceChildren();});
    input.addEventListener('input',()=>outEl.replaceChildren());
    rootEl.querySelector('#ionRecallForm').addEventListener('submit', async (event) => {
      event.preventDefault();
      const q = input.value.trim();
      if (run.disabled) return;
      if (!q) { notify('请输入测试问题', 'warn'); input.focus(); return; }
      const stage=stageChoice.value;
      const evidenceRoute=mode.disabled?'lexical':mode.value;
      outEl.textContent='正在查询本机记忆…';
      outEl.setAttribute('aria-busy','true');
      for (const el of [run,stageChoice,mode]) el.disabled=true;
      input.readOnly=true;
      try {
        const r=await apiPost('/api/echo/kernel/recall',{query:q,stage,limit:5,evidenceRoute},{timeoutMs:stage==='L2'?60000:16000});
        const d=r?.data||r||{};
        if (!d.ok) throw new Error(d.error || d.why || d.code || '检索服务未就绪');
        outEl.innerHTML=renderRecallReceipt(d,esc);
        for(const button of outEl.querySelectorAll('[data-open-evidence]')){
          if (typeof deps.openEvidence!=='function') { button.remove();continue; }
          const item=d.results[Number(button.dataset.openEvidence)];
          button.addEventListener('click',()=>deps.openEvidence(item));
        }
        refresh();
      } catch (e) {
        outEl.textContent='未完成检索。'+String(e.message||e).slice(0,240);
      } finally {
        for (const el of [run,stageChoice,mode]) el.disabled=false;
        input.readOnly=false;
        explain();
        outEl.removeAttribute('aria-busy');
      }
    });

    const genesisRun = rootEl.querySelector('#genesisRun');
    const genesisLoad = rootEl.querySelector('#genesisLoad');
    const genesisStatus = rootEl.querySelector('#genesisStatus');
    async function showGenesis(run) {
      if (genesisRun.disabled) return;
      genesisRun.disabled = genesisLoad.disabled = true;
      genesisStatus.textContent = run ? '正在运行隔离对照实验…' : '正在读取上次报告…';
      try {
        const response = run ? await apiPost('/api/echo/genesis/run', {}) : await apiGet('/api/echo/genesis/report');
        const data = response?.data ?? response;
        if (!data?.ok) throw new Error(data?.error || response?.error || '请求失败');
        rootEl.querySelector('#genesisReport').innerHTML = renderGenesisReport(data.report, esc);
        genesisStatus.textContent = run ? '实验已完成，仅供研究。' : '';
      } catch (error) {
        genesisStatus.textContent = (run ? '实验未完成，' : '读取失败，') + error.message;
      } finally {
        genesisRun.disabled = genesisLoad.disabled = false;
      }
    }
    genesisRun.addEventListener('click', () => showGenesis(true));
    genesisLoad.addEventListener('click', () => showGenesis(false));

    rootEl.querySelector('#v3DarwinWeeklyChk').addEventListener('change', async (e) => {
      const enabled = Boolean(e.target.checked);
      const r = await apiPost('/api/echo/darwin/policy', { autoWeeklyEnabled: enabled });
      const d = (r && r.data) || r || {};
      if (d.ok) notify(enabled ? '已开启每周空闲自动进化（强脱敏上限 20 题）' : '已关闭自动进化（仅手动触发）', 'ok');
      else { e.target.checked = !enabled; notify(d.error || '更新策略失败', 'error'); }
    });

    rootEl.querySelector('#v3DarwinRunOffline').addEventListener('click', async () => {
      const btn = rootEl.querySelector('#v3DarwinRunOffline');
      btn.disabled = true;
      btn.textContent = '进化竞选中…';
      try {
        const r = await apiPost('/api/echo/darwin/evolve', { generations: 6, withLlmJudge: false });
        const d = (r && r.data) || r || {};
        if (d.ok) {
          notify(d.promoted ? '已切换到通过审核的参数' : d.qualifiesForPromotion ? '候选评测通过，等待签认。当前参数保持不变。' : '离线评测完成，当前参数保持不变。','ok');
          refresh();
        } else {
          notify(d.error || '进化失败', 'error');
        }
      } finally {
        btn.disabled = false;
        btn.textContent = '离线 6 代进化';
      }
    });

    rootEl.querySelector('#v3DarwinRollback').addEventListener('click', async () => {
      if (!window.confirm('要将检索参数回滚到上一个可用版本吗？')) return;
      const r = await apiPost('/api/echo/darwin/rollback', {});
      const d = (r && r.data) || r || {};
      if (d.ok) { notify('已原子回滚至上一代基因组', 'ok'); refresh(); }
      else notify(d.error || '暂无可回滚的历史代', 'warn');
    });

    // ── ECHO v3.1 交互绑定 ──
    rootEl.querySelector('#v31HygieneScanBtn').addEventListener('click', async () => {
      const btn = rootEl.querySelector('#v31HygieneScanBtn');
      btn.disabled = true;
      btn.textContent = '扫描中…';
      try {
        const r = await apiPost('/api/echo/v31/hygiene/scan', {});
        const d = (r && r.data) || r || {};
        if (d.ok) {
          lastScanSamples = Array.isArray(d.samples) ? d.samples.slice(0, 6) : [];
          const f = d.findings || {};
          const hitTotal = (Number(f.injection) || 0) + (Number(f.secondhand_transcript) || 0) + (Number(f.duplicate_mo) || 0);
          notify(`扫描完成：共扫描 ${Number(d.scannedRows || 0)} 条，发现疑似污染 ${hitTotal} 条`, 'ok');
          refresh();
        } else {
          notify(d.error || '扫描脏库失败', 'error');
        }
      } finally {
        btn.disabled = false;
        btn.textContent = '扫描脏库';
      }
    });

    rootEl.querySelector('#v31HygienePurifyBtn').addEventListener('click', async () => {
      const btn = rootEl.querySelector('#v31HygienePurifyBtn');
      btn.disabled = true;
      btn.textContent = '自净中…';
      try {
        const r = await apiPost('/api/echo/v31/hygiene/purify', { dryRun: false, limit: 500, verifiedHumanAction: true });
        const d = (r && r.data) || r || {};
        if (d.ok) {
          notify(`可逆自净完成：新增隔离 ${Number(d.quarantinedAdded || 0)} 条，降权 ${Number(d.demotedCount || 0)} 条（总隔离 ${Number(d.totalQuarantined || 0)} 条）`, 'ok');
          refresh();
        } else {
          notify(d.error || '可逆自净失败', 'error');
        }
      } finally {
        btn.disabled = false;
        btn.textContent = '一键可逆自净';
      }
    });

    rootEl.querySelector('#v31HygieneRestoreBtn').addEventListener('click', async () => {
      const btn = rootEl.querySelector('#v31HygieneRestoreBtn');
      btn.disabled = true;
      btn.textContent = '恢复中…';
      try {
        const r = await apiPost('/api/echo/v31/hygiene/restore', { all: true });
        const d = (r && r.data) || r || {};
        if (d.ok) {
          lastScanSamples = [];
          notify(`已恢复隔离条目 ${Number(d.restoredCount || 0)} 条，当前剩余隔离 ${Number(d.totalQuarantined || 0)} 条`, 'ok');
          refresh();
        } else {
          notify(d.error || '恢复隔离失败', 'error');
        }
      } finally {
        btn.disabled = false;
        btn.textContent = '一键恢复隔离';
      }
    });

    rootEl.querySelector('#v31CondSubmitBtn').addEventListener('click', async () => {
      const moIdRaw = rootEl.querySelector('#v31CondMoId').value.trim();
      const notAppRaw = rootEl.querySelector('#v31CondNotApp').value.trim();
      const note = rootEl.querySelector('#v31CondNote').value.trim();
      const moId = Number(moIdRaw);
      if (!Number.isInteger(moId) || moId <= 0) {
        notify('请输入有效的正整数 moId', 'warn');
        return;
      }
      const notApplicableWhen = notAppRaw
        .split(/[,，\n]+/)
        .map((s) => s.trim())
        .filter(Boolean);
      if (!notApplicableWhen.length) {
        notify('请至少填写一个不适用条件（多个条件可用逗号分隔）', 'warn');
        return;
      }
      const btn = rootEl.querySelector('#v31CondSubmitBtn');
      btn.disabled = true;
      btn.textContent = '挂载中…';
      try {
        const r = await apiPost('/api/echo/v31/conditions', {
          moId,
          notApplicableWhen,
          applicableWhen: [],
          note,
        });
        const d = (r && r.data) || r || {};
        if (d.ok) {
          rootEl.querySelector('#v31CondMoId').value = '';
          rootEl.querySelector('#v31CondNotApp').value = '';
          rootEl.querySelector('#v31CondNote').value = '';
          notify(`已为 moId=#${moId} 挂载 ${notApplicableWhen.length} 条负路由条件`, 'ok');
          refresh();
        } else {
          notify(d.error || '挂载负路由条件失败', 'error');
        }
      } finally {
        btn.disabled = false;
        btn.textContent = '挂载负路由';
      }
    });

    rootEl.querySelector('#v31EmbMirrorChk').addEventListener('change', (e) => {
      embedderUseMirror = Boolean(e.target.checked);
    });
  }

  async function doFitnessAction(id, action) {
    const verb=action==='dormant'?'暂停主动推送':'恢复主动推送';
    if (!window.confirm('确认'+verb+'这条记录？\n'+id)) return;
    const r = await apiPost('/api/echo/kernel/fitness/action', { id, action, verifiedHumanAction:true });
    const d = (r && r.data) || r || {};
    if (d.ok) { notify(`已执行 ${action}: ${id}`, 'ok'); refresh(); }
    else notify(d.error || '操作失败', 'error');
  }

  async function resolveBlindspot(topic) {
    const clean = String(topic || '').trim();
    if (!clean) return;
    const r = await apiPost('/api/echo/v31/blindspots/resolve', { topic: clean });
    const d = (r && r.data) || r || {};
    if (d.ok) {
      notify(`已将盲区「${clean}」标记为已补齐`, 'ok');
      refresh();
    } else {
      notify(d.error || '标记盲区失败', 'error');
    }
  }

  function renderKpis(status) {
    const c = (status && status.counters) || {};
    const f = (status && status.fitness) || {};
    const total = Number(c.totalRecalls) || 0;
    const absRate = total > 0 ? Math.round(((c.cragAbstain || 0) / total) * 100) : 0;
    const cards = [
      ['L0 规则直达', c.l0ShortCircuits || 0, '无需深入搜索'],
      ['L1 快速检索', c.l1Recalls || 0, '按原文和主题找线索'],
      ['L2 深入检索', c.l2DeepRecalls || 0, '可按需精排'],
      ['未推送', `${c.cragAbstain || 0} (${absRate}%)`, '没有足够的证据'],
      ['去重 / 申请回页', `${c.dedupedByActivePtrs || 0} / ${c.coldPageIns || 0}`, '去除重复，按需读回'],
      ['置顶 / 休眠', `${f.l0Reflex || 0} / ${f.l2Dormant || 0}`, '记忆的主动推送状态'],
    ];
    rootEl.querySelector('#v3ObsKpiRow').innerHTML = cards.map(([title, val, sub]) => `
      <div class="as-card" style="padding:10px 12px">
        <div style="font-size:11.5px;color:var(--text-muted)">${esc(title)}</div>
        <div style="font-size:18px;font-weight:700;color:var(--text-primary);margin-top:3px;font-variant-numeric:tabular-nums">${esc(val)}</div>
        <div style="font-size:11.5px;color:var(--text-secondary);margin-top:2px">${esc(sub)}</div>
      </div>
    `).join('');
  }

  function renderV31(v31) {
    const noticeEl = rootEl.querySelector('#v31Notice');
    const badgeEl = rootEl.querySelector('#v31StatusBadge');
    const obsBadgeEl = rootEl.querySelector('#v3ObsBadge');

    if (!v31 || v31.ok === false) {
      noticeEl.style.display = 'block';
      noticeEl.textContent = (v31 && v31.error)
        ? `当前 Core 暂未响应 ECHO v3.1 治理接口（${v31.error}），v3.0 观测能力不受影响。`
        : '当前 Core 暂未启用 ECHO v3.1 治理接口（向后兼容降级展示）。';
      badgeEl.textContent = 'echo/3.1 · 离线兼容';
    } else {
      noticeEl.style.display = 'none';
      const ver = v31.version || 'echo/3.1';
      badgeEl.textContent = ver;
      if (obsBadgeEl) obsBadgeEl.textContent = 'ECHO';
    }

    const hy = (v31 && v31.hygiene) || {};
    const byKind = hy.byKind || {};
    const lastScan = hy.lastScan || {};
    const scanFindings = lastScan.findings || {};
    const hygieneCards = [
      ['已隔离条目', Number(hy.quarantinedCount || 0), '原话保留，随时可逆', 'var(--accent-ice)'],
      ['注入面 (injection)', Number(byKind.injection || 0), `最近扫描检出 ${Number(scanFindings.injection || 0)}`, 'var(--status-bad)'],
      ['二手群聊转录', Number(byKind.secondhand_transcript || 0), `最近扫描检出 ${Number(scanFindings.secondhand_transcript || 0)}`, 'var(--status-warn)'],
      ['重复《墨》', Number(byKind.duplicate_mo || 0), `最近扫描检出 ${Number(scanFindings.duplicate_mo || 0)}`, 'var(--accent-violet)'],
    ];
    rootEl.querySelector('#v31HygieneMetrics').innerHTML = hygieneCards.map(([title, val, sub, colorVar]) => `
      <div style="padding:8px 10px;border-radius:var(--radius-sm);border:1px solid var(--border-subtle);background:var(--bg-input)">
        <div style="font-size:11.5px;color:var(--text-muted)">${esc(title)}</div>
        <div style="font-size:17px;font-weight:700;color:${colorVar};margin-top:2px;font-variant-numeric:tabular-nums">${esc(val)}</div>
        <div style="font-size:11.5px;color:var(--text-secondary);margin-top:2px">${esc(sub)}</div>
      </div>
    `).join('');

    const scannedRows = Number(lastScan.scannedRows || 0);
    const scannedAt = lastScan.at ? String(lastScan.at) : '尚未扫描';
    rootEl.querySelector('#v31HygieneMeta').textContent = `最近扫描：${scannedAt} · 扫描行数 ${scannedRows} · 原话永不删除，隔离仅影响主动召回并可一键恢复。`;

    const samplesEl = rootEl.querySelector('#v31HygieneSamples');
    samplesEl.innerHTML = lastScanSamples.length
      ? lastScanSamples.map((s) => `
          <div style="padding:6px 10px;border-radius:var(--radius-sm);border:1px solid var(--border-subtle);background:var(--bg-input);font-size:11.5px;display:flex;justify-content:space-between;gap:8px;align-items:center">
            <span style="min-width:0;overflow:hidden;text-overflow:ellipsis;white-space:nowrap;color:var(--text-primary)">
              <span class="as-badge" style="font-size:11.5px;margin-right:6px">${esc(s.kind || 'suspect')}</span>
              <code>${esc(s.ptr || s.id || '-')}</code>
              ${s.snippet ? ' · ' + esc(String(s.snippet).slice(0, 80)) : ''}
            </span>
          </div>`).join('')
      : '';

    // 条件级负路由
    const cond = (v31 && v31.conditions) || {};
    const condItems = Array.isArray(cond.items) ? cond.items : [];
    rootEl.querySelector('#v31CondCountBadge').textContent = `条件 ${Number(cond.count ?? condItems.length)} 条`;
    rootEl.querySelector('#v31CondExcludedBadge').textContent = `本会话拦截 ${Number(cond.recentExcludedCount || 0)} 次`;

    const condListEl = rootEl.querySelector('#v31CondList');
    condListEl.innerHTML = condItems.length
      ? condItems.map((it) => {
          const notApps = Array.isArray(it.notApplicableWhen) ? it.notApplicableWhen : [];
          const apps = Array.isArray(it.applicableWhen) ? it.applicableWhen : [];
          const tagsHtml = notApps.map((t) => `<span class="as-badge" style="font-size:11.5px;border-color:var(--status-warn-border);background:var(--status-warn-bg);color:var(--status-warn)">排除: ${esc(t)}</span>`).join('');
          const appHtml = apps.map((t) => `<span class="as-badge" style="font-size:11.5px;border-color:var(--status-ok-border);background:var(--status-ok-bg);color:var(--status-ok)">适用: ${esc(t)}</span>`).join('');
          return `
            <div style="padding:8px 10px;border-radius:var(--radius-sm);border:1px solid var(--border-subtle);background:var(--bg-input);display:flex;flex-direction:column;gap:4px">
              <div style="display:flex;justify-content:space-between;align-items:center;gap:6px">
                <span style="font-family:var(--font-mono);font-size:11.5px;color:var(--accent-ice)">moId #${esc(it.moId)}</span>
                <span style="font-size:11.5px;color:var(--text-muted)">规则 #${esc(it.id)}</span>
              </div>
              <div style="display:flex;flex-wrap:wrap;gap:5px">${tagsHtml}${appHtml}</div>
              ${it.note ? `<div style="font-size:11.5px;color:var(--text-secondary)">${esc(it.note)}</div>` : ''}
            </div>`;
        }).join('')
      : '<div style="color:var(--text-muted);padding:8px 0">暂无已挂载的负路由条件，可在上方填入 moId 与不适用场景挂载。</div>';

    // 元认知盲区地图
    const blind = (v31 && v31.blindspots) || {};
    const blindItems = Array.isArray(blind.items) ? blind.items : [];
    rootEl.querySelector('#v31BlindOpenBadge').textContent = `待补齐 ${Number(blind.openCount || 0)}`;
    rootEl.querySelector('#v31BlindResolvedBadge').textContent = `已补齐 ${Number(blind.resolvedCount || 0)}`;

    const blindListEl = rootEl.querySelector('#v31BlindList');
    blindListEl.innerHTML = blindItems.length
      ? blindItems.map((it) => {
          const isResolved = String(it.status || '').toLowerCase() === 'resolved';
          const samples = Array.isArray(it.sampleQueries) ? it.sampleQueries.slice(0, 2) : [];
          return `
            <div style="padding:8px 10px;border-radius:var(--radius-sm);border:1px solid var(--border-subtle);background:var(--bg-input);display:flex;justify-content:space-between;align-items:flex-start;gap:8px">
              <div style="min-width:0;flex:1">
                <div style="display:flex;align-items:center;gap:6px;flex-wrap:wrap">
                  <strong style="font-size:12px;color:var(--text-primary)">${esc(it.topic)}</strong>
                  <span class="as-badge" style="font-size:11.5px">${isResolved ? '已补齐' : '待补齐'}</span>
                </div>
                <div style="font-size:11.5px;color:var(--text-muted);margin-top:3px">弃权 ${Number(it.abstainCount || 0)} 次 · 最近提问 ${esc(it.lastQueriedAt || '—')}</div>
                ${samples.length ? `<div style="font-size:11.5px;color:var(--text-secondary);margin-top:3px">例问：${esc(samples.join(' / '))}</div>` : ''}
              </div>
              ${isResolved
                ? '<span style="font-size:11.5px;color:var(--status-ok);flex:none">已归档</span>'
                : `<button class="as-btn as-btn-ghost as-btn-sm v31-resolve-btn" data-topic="${esc(it.topic)}" type="button" style="flex:none">标记已补齐</button>`}
            </div>`;
        }).join('')
      : '<div style="color:var(--text-muted);padding:8px 0">当前无待补齐的知识盲区（高频 CRAG 弃权主题会自动汇入此处）。</div>';

    blindListEl.querySelectorAll('.v31-resolve-btn').forEach((btn) => {
      btn.addEventListener('click', () => resolveBlindspot(btn.dataset.topic));
    });
  }

  async function refreshEmbedderOnly() {
    if (!rootEl.isConnected) {
      clearEmbedderPoll();
      return;
    }
    const res = await apiGet('/api/echo/embedder/status').catch((e) => ({ ok: false, error: String(e && e.message || e) }));
    const emb = (res && res.data) || res || { ok: false };
    renderEmbedder(emb);
  }

  function scheduleEmbedderPoll(emb) {
    clearEmbedderPoll();
    if (!rootEl.isConnected || !emb || emb.ok === false) return;
    const dlState = String((emb.download && emb.download.state) || 'idle');
    const buildRunning = Boolean(emb.buildJob && emb.buildJob.running);
    if (dlState === 'downloading' || buildRunning) {
      embedderPollTimer = setTimeout(() => {
        embedderPollTimer = null;
        refreshEmbedderOnly();
      }, 1800);
    }
  }

  async function runEmbedderAction(kind, payload) {
    if (embedderBusy) return;
    embedderBusy = true;
    renderEmbedder(embedderState);
    try {
      let endpoint = '/api/echo/embedder/install';
      if (kind === 'activate') endpoint = '/api/echo/embedder/activate';
      else if (kind === 'build') endpoint = '/api/echo/embedder/build-windows';
      const r = await apiPost(endpoint, payload);
      const d = (r && r.data) || r || {};
      if (d.ok) {
        if (kind === 'install') {
          notify(`已启动 ${payload.tier} 按需下载（${payload.useMirror ? '国内镜像' : 'HuggingFace 官方源'}）`, 'ok');
        } else if (kind === 'activate') {
          const suffix = d.buildStarted ? '，后台已同步启动增量建窗' : '';
          notify(`已切换活跃向量底座至 ${d.activeTier || payload.tier}（实际热检索: ${d.effectiveSearchTier || d.activeTier || payload.tier}）${suffix}`, 'ok');
        } else if (kind === 'build') {
          notify(d.message || `已启动 ${payload.tier} 后台增量建窗（${payload.maxWords || 2000} 词）`, 'ok');
        }
        await refreshEmbedderOnly();
      } else {
        notify(d.error || '向量底座操作失败', 'error');
      }
    } finally {
      embedderBusy = false;
      renderEmbedder(embedderState);
    }
  }

  function renderEmbedder(emb) {
    embedderState = emb;
    const activeBadge = rootEl.querySelector('#v31EmbActiveBadge');
    const searchBadge = rootEl.querySelector('#v31EmbSearchBadge');
    const recBadge = rootEl.querySelector('#v31EmbRecommendBadge');
    const noticeEl = rootEl.querySelector('#v31EmbNotice');
    const hwMetaEl = rootEl.querySelector('#v31EmbHwMeta');
    const tiersEl = rootEl.querySelector('#v31EmbTiersGrid');
    const dlBox = rootEl.querySelector('#v31EmbDownloadBox');
    const buildBox = rootEl.querySelector('#v31EmbBuildBox');
    const actionsEl = rootEl.querySelector('#v31EmbActions');

    if (!emb || emb.ok === false) {
      noticeEl.style.display = 'block';
      noticeEl.textContent = (emb && emb.error)
        ? `当前 Core 暂未响应向量底座接口（${emb.error}），已保持出厂 512d 兼容视图。`
        : '当前 Core 暂未启用向量底座管理接口（向后兼容降级展示）。';
      activeBadge.textContent = '活跃档位: 离线兼容';
      searchBadge.textContent = '实际热检索: —';
      recBadge.style.display = 'none';
      hwMetaEl.textContent = '升级 Core 至 v3.1.1+ 后可一键按需下载并切换 Qwen3-Embedding-0.6B (1024d)。';
      tiersEl.innerHTML = '';
      dlBox.style.display = 'none';
      buildBox.style.display = 'none';
      actionsEl.innerHTML = '';
      clearEmbedderPoll();
      return;
    }

    noticeEl.style.display = 'none';
    const activeTier = String(emb.activeTier || 'bge-small-zh');
    const effectiveTier = String(emb.effectiveSearchTier || activeTier);
    const recommendedTier = String(emb.recommendedTier || 'bge-small-zh');
    const hw = emb.hardware || {};
    const tiers = Array.isArray(emb.tiers) ? emb.tiers : [];
    const dl = emb.download || {};
    const buildJob = emb.buildJob || {};
    const dlState = String(dl.state || 'idle');
    const isDownloading = dlState === 'downloading';
    const isBuilding = Boolean(buildJob.running);

    if (embedderPrevDlState === 'downloading' && (dlState === 'ready' || dlState === 'idle')) {
      const qwenReady = tiers.some((t) => t.tier === 'qwen3-0.6b' && t.installed);
      if (qwenReady) notify('Qwen3-Embedding-0.6B (1024d) 下载完成，可随时一键切换激活', 'ok');
    } else if (embedderPrevDlState === 'downloading' && dlState === 'error') {
      notify(`向量底座下载失败：${dl.error || '网络异常'}`, 'error');
    }
    if (embedderPrevBuildRunning && !isBuilding) {
      if (buildJob.lastError) notify(`后台建窗结束但有告警：${buildJob.lastError}`, 'warn');
      else notify(`后台增量建窗本批完成：已处理 ${Number(buildJob.processedWords || 0)} 词，写入 ${Number(buildJob.writtenWindows || 0)} 句窗`, 'ok');
    }
    embedderPrevDlState = dlState;
    embedderPrevBuildRunning = isBuilding;

    activeBadge.textContent = `活跃档位: ${activeTier}`;
    searchBadge.textContent = `实际热检索: ${effectiveTier}`;
    recBadge.style.display = recommendedTier === 'qwen3-0.6b' ? 'inline-flex' : 'none';

    const gpuText = hw.gpuName ? `${hw.gpuName}${hw.hasDiscreteGpu ? ' (独显)' : ''}` : (hw.hasDiscreteGpu ? '独立显卡' : '核显 / CPU');
    const ramText = Number(hw.totalRamGb) > 0 ? `${Number(hw.totalRamGb).toFixed(1)} GB 内存` : '内存未知';
    const hotHint = activeTier !== effectiveTier
      ? ` · 当前处于零停机热过渡（覆盖率达标前自动由 ${effectiveTier} 兜底热检索）`
      : '';
    hwMetaEl.textContent = `硬件探测：${gpuText} · ${ramText} · 推荐档位 ${recommendedTier}${hotHint}`;

    tiersEl.innerHTML = tiers.map((t) => {
      const tierId = String(t.tier || '');
      const isQwen = tierId === 'qwen3-0.6b';
      const isRec = tierId === recommendedTier && isQwen;
      const isActive = Boolean(t.active) || tierId === activeTier;
      const isEff = tierId === effectiveTier;
      const covPct = Math.max(0, Math.min(100, Number(t.coveragePct || 0)));
      const borderCol = isActive ? 'var(--accent-ice)' : (isRec ? 'var(--status-ok-border)' : 'var(--border-subtle)');
      const barCol = isQwen ? 'var(--accent-violet)' : 'var(--accent-ice)';
      const badges = [
        t.bundled ? '<span class="as-badge" style="font-size:11.5px">出厂内置</span>' : '',
        t.installed
          ? '<span class="as-badge" style="font-size:11.5px;border-color:var(--status-ok-border);background:var(--status-ok-bg);color:var(--status-ok)">已安装</span>'
          : '<span class="as-badge" style="font-size:11.5px">未安装</span>',
        isActive ? '<span class="as-badge" style="font-size:11.5px;border-color:var(--accent-ice);color:var(--accent-ice)">当前活跃</span>' : '',
        isEff ? '<span class="as-badge" style="font-size:11.5px">热检索生效</span>' : '',
        isRec ? '<span class="as-badge" style="font-size:11.5px;border-color:var(--status-ok-border);background:var(--status-ok-bg);color:var(--status-ok)">硬件推荐</span>' : '',
      ].filter(Boolean).join('');

      return `
        <div style="padding:12px 14px;border-radius:var(--radius-md);border:1px solid ${borderCol};background:var(--bg-elevated);display:flex;flex-direction:column;gap:8px">
          <div style="display:flex;flex-wrap:wrap;justify-content:space-between;align-items:flex-start;gap:6px">
            <div style="min-width:0">
              <strong style="font-size:13px;color:var(--text-primary)">${esc(t.displayName || tierId)}</strong>
              <div style="font-family:var(--font-mono);font-size:11.5px;color:var(--text-muted);margin-top:2px">${esc(t.modelId || tierId)}</div>
            </div>
            <div style="display:flex;flex-wrap:wrap;gap:5px">${badges}</div>
          </div>
          <div style="display:flex;flex-wrap:wrap;justify-content:space-between;gap:8px;font-size:11.5px;color:var(--text-secondary)">
            <span>维度: <strong style="color:var(--text-primary)">${Number(t.dimension || 0)}d</strong> · 体积约 ${Number(t.approxSizeMb || 0)} MB</span>
            <span style="font-variant-numeric:tabular-nums">已建句窗: <strong style="color:var(--text-primary)">${Number(t.windowCount || 0).toLocaleString()}</strong></span>
          </div>
          <div>
            <div style="display:flex;justify-content:space-between;font-size:11.5px;color:var(--text-muted);margin-bottom:4px">
              <span>句窗覆盖率</span>
              <span style="font-family:var(--font-mono);color:var(--text-primary)">${covPct.toFixed(covPct % 1 === 0 ? 0 : 1)}%</span>
            </div>
            <div style="height:7px;border-radius:999px;background:var(--bg-input);overflow:hidden;border:1px solid var(--border-subtle)">
              <div style="height:100%;width:${covPct}%;background:${barCol};transition:width 240ms ease"></div>
            </div>
          </div>
        </div>
      `;
    }).join('');

    if (isDownloading || (dlState === 'error' && dl.error)) {
      const pct = Math.max(0, Math.min(100, Number(dl.pct || 0)));
      dlBox.style.display = 'block';
      dlBox.innerHTML = isDownloading
        ? `
          <div style="display:flex;justify-content:space-between;align-items:center;gap:8px;font-size:12px">
            <span style="color:var(--text-primary)">正在后台下载 <strong>${esc(dl.activeTier || 'qwen3-0.6b')}</strong>（${esc(formatBytes(dl.bytesDownloaded))}${Number(dl.bytesTotal) > 0 ? ' / ' + esc(formatBytes(dl.bytesTotal)) : ''}）</span>
            <span style="font-family:var(--font-mono);color:var(--accent-ice)">${pct}%</span>
          </div>
          <div style="height:7px;border-radius:999px;background:var(--bg-input);overflow:hidden;margin-top:6px;border:1px solid var(--border-subtle)">
            <div style="height:100%;width:${pct}%;background:var(--accent-ice);transition:width 240ms ease"></div>
          </div>
        `
        : `<div style="font-size:12px;color:var(--status-bad)">上次下载失败：${esc(dl.error)}</div>`;
    } else {
      dlBox.style.display = 'none';
      dlBox.innerHTML = '';
    }

    if (isBuilding || buildJob.lastError || Number(buildJob.writtenWindows || 0) > 0) {
      buildBox.style.display = 'block';
      const statusText = isBuilding
        ? `后台增量建窗进行中（${esc(buildJob.tier || activeTier)}）· 已处理 ${Number(buildJob.processedWords || 0)} 词 · 新写 ${Number(buildJob.writtenWindows || 0)} 句窗`
        : `最近建窗记录（${esc(buildJob.tier || activeTier)}）· 已处理 ${Number(buildJob.processedWords || 0)} 词 · 写入 ${Number(buildJob.writtenWindows || 0)} 句窗`;
      buildBox.innerHTML = `
        <div style="font-size:12px;color:${isBuilding ? 'var(--accent-ice)' : 'var(--text-secondary)'}">${statusText}</div>
        ${buildJob.lastError ? `<div style="font-size:11.5px;color:var(--status-warn);margin-top:4px">建窗提示：${esc(buildJob.lastError)}</div>` : ''}
      `;
    } else {
      buildBox.style.display = 'none';
      buildBox.innerHTML = '';
    }

    const qwenTier = tiers.find((t) => t.tier === 'qwen3-0.6b');
    const qwenInstalled = Boolean(qwenTier && qwenTier.installed);
    const qwenSize = Number((qwenTier && qwenTier.approxSizeMb) || 596);
    const btns = [];

    if (!qwenInstalled) {
      btns.push(`<button id="v31EmbInstallBtn" class="as-btn as-btn-primary as-btn-sm" type="button" ${embedderBusy || isDownloading ? 'disabled' : ''}>${isDownloading ? `下载中 ${Number(dl.pct || 0)}%…` : `一键下载 Qwen3-0.6B (~${qwenSize} MB)`}</button>`);
    } else if (activeTier !== 'qwen3-0.6b') {
      btns.push(`<button id="v31EmbActivateQwenBtn" class="as-btn as-btn-primary as-btn-sm" type="button" ${embedderBusy ? 'disabled' : ''}>切换激活 (双库共存零覆盖)</button>`);
    } else {
      btns.push(`<button id="v31EmbBuildBtn" class="as-btn as-btn-primary as-btn-sm" type="button" ${embedderBusy || isBuilding ? 'disabled' : ''}>${isBuilding ? '后台增量建窗中…' : '后台增量建窗 (2000 词)'}</button>`);
      btns.push(`<button id="v31EmbSwitchBgeBtn" class="as-btn as-btn-ghost as-btn-sm" type="button" ${embedderBusy ? 'disabled' : ''}>一键切回 bge-small-zh (512d)</button>`);
    }
    actionsEl.innerHTML = btns.join('');

    const installBtn = rootEl.querySelector('#v31EmbInstallBtn');
    if (installBtn) {
      installBtn.addEventListener('click', () => runEmbedderAction('install', { tier: 'qwen3-0.6b', useMirror: embedderUseMirror }));
    }
    const actQwenBtn = rootEl.querySelector('#v31EmbActivateQwenBtn');
    if (actQwenBtn) {
      actQwenBtn.addEventListener('click', () => runEmbedderAction('activate', { tier: 'qwen3-0.6b', startBuild: true }));
    }
    const buildBtn = rootEl.querySelector('#v31EmbBuildBtn');
    if (buildBtn) {
      buildBtn.addEventListener('click', () => runEmbedderAction('build', { tier: 'qwen3-0.6b', maxWords: 2000 }));
    }
    const switchBgeBtn = rootEl.querySelector('#v31EmbSwitchBgeBtn');
    if (switchBgeBtn) {
      switchBgeBtn.addEventListener('click', () => runEmbedderAction('activate', { tier: 'bge-small-zh', startBuild: false }));
    }

    scheduleEmbedderPoll(emb);
  }

  const refreshResearch = bindGenesisResearch(rootEl.querySelector('#g2Research'), deps);
  let refreshEpoch=0;
  async function refresh() {
    void refreshResearch();
    const epoch=++refreshEpoch;
    const [stRes, trRes, fitRes, darRes, v31Res, embRes] = await Promise.all([
      apiGet('/api/echo/kernel/status'),
      apiGet('/api/echo/kernel/traces?limit=20'),
      apiGet('/api/echo/kernel/fitness?limit=30'),
      apiGet('/api/echo/darwin/status'),
      apiGet('/api/echo/v31/overview').catch((e) => ({ ok: false, error: String(e && e.message || e) })),
      apiGet('/api/echo/embedder/status').catch((e) => ({ ok: false, error: String(e && e.message || e) })),
    ].map(p=>Promise.resolve(p).catch(e=>({ok:false,error:e?.message || '暂无数据'}))));
    if (epoch!==refreshEpoch) return;
    const st = (stRes && stRes.data) || stRes || {};
    const tr = (trRes && trRes.data) || trRes || {};
    const fit = (fitRes && fitRes.data) || fitRes || {};
    const dar = (darRes && darRes.data) || darRes || {};
    const v31 = (v31Res && v31Res.data) || v31Res || { ok: false };
    const emb = (embRes && embRes.data) || embRes || { ok: false };

    if (st.ok===false || !st.counters) {
      rootEl.querySelector('#v3ObsKpiRow').textContent='统计暂不可用，稍后可刷新。';
    } else renderKpis(st);
    renderV31(v31);
    renderEmbedder(emb);

    const l0List = Array.isArray(fit.l0Reflex) ? fit.l0Reflex : [];
    const l2List = Array.isArray(fit.l2Dormant) ? fit.l2Dormant : [];
    rootEl.querySelector('#v3L0Count').textContent = `${l0List.length} 条`;
    rootEl.querySelector('#v3L2Count').textContent = `${l2List.length} 条`;

    const l0El = rootEl.querySelector('#v3L0List');
    l0El.innerHTML = l0List.length
      ? l0List.map((x) => `
          <div style="padding:8px 10px;border-radius:8px;border:1px solid var(--border-subtle);display:flex;justify-content:space-between;align-items:center;gap:8px">
            <div style="min-width:0">
              <div style="font-family:var(--font-mono);font-size:11.5px;color:var(--text-primary)">${esc(x.id)}</div>
              <div style="font-size:11.5px;color:var(--text-muted)">fitness=${Number(x.fitness || 0).toFixed(2)} · 胜场=${x.wins || 0}</div>
            </div>
            <button class="as-btn as-btn-ghost as-btn-sm v3-act-btn" data-id="${esc(x.id)}" data-act="dormant" type="button">休眠</button>
          </div>`).join('')
      : '<div style="color:var(--text-muted);padding:10px 0">暂无置顶规则。查看原文不会更改推送级别。</div>';

    const l2El = rootEl.querySelector('#v3L2List');
    l2El.innerHTML = l2List.length
      ? l2List.map((x) => `
          <div style="padding:8px 10px;border-radius:8px;border:1px solid var(--border-subtle);display:flex;justify-content:space-between;align-items:center;gap:8px">
            <div style="min-width:0">
              <div style="font-family:var(--font-mono);font-size:11.5px;color:var(--text-primary)">${esc(x.id)}</div>
              <div style="font-size:11.5px;color:var(--text-muted)">fitness=${Number(x.fitness || 0).toFixed(2)} · 连续忽略=${x.missStreak || 0}</div>
            </div>
            <button class="as-btn as-btn-ghost as-btn-sm v3-act-btn" data-id="${esc(x.id)}" data-act="wake" type="button">一键唤醒</button>
          </div>`).join('')
      : '<div style="color:var(--text-muted);padding:10px 0">暂无沉降休眠的噪声记忆</div>';

    rootEl.querySelectorAll('.v3-act-btn').forEach((btn) => {
      btn.addEventListener('click', () => doFitnessAction(btn.dataset.id, btn.dataset.act));
    });

    rootEl.querySelector('#v3DarwinGen').textContent = `当前现役 Gen #${dar.generation || 0} (${dar.source || 'default'})`;
    rootEl.querySelector('#v3DarwinWeeklyChk').checked = Boolean(dar.policy && dar.policy.autoWeeklyEnabled);
    const hist = Array.isArray(dar.history) ? dar.history : [];
    rootEl.querySelector('#v3DarwinBody').innerHTML = hist.length
      ? `<div style="display:flex;flex-wrap:wrap;gap:8px">${hist.slice(-8).map((h) => `
          <div style="padding:6px 10px;border-radius:8px;border:1px solid var(--border-subtle);font-size:11.5px">
            Gen #${esc(h.generation)} · Score <strong>${Number(h.objectiveFitness || h.score || 0).toFixed(2)}</strong>
          </div>`).join('')}</div>`
      : '<div>本机尚无历史评测。可用 80 道固定回归题比较候选参数，通过签认后才会更换现用参数。</div>';

    const traces = Array.isArray(tr.traces) ? tr.traces : [];
    rootEl.querySelector('#v3TraceList').innerHTML = tr.ok===false ? '检索记录暂不可用' : traces.length
      ? traces.map((t) => `
          <div style="padding:6px 10px;border-radius:8px;border:1px solid var(--border-subtle);display:flex;justify-content:space-between;gap:10px;align-items:center">
            <div style="min-width:0;overflow:hidden;text-overflow:ellipsis;white-space:nowrap">
              <span class="as-badge" style="font-size:11.5px;margin-right:6px">${esc(t.stage)}</span>
              <span class="as-badge" style="font-size:11.5px;margin-right:6px">${esc(verdictLabel(t))}</span>
              <span class="ion-route">${esc(ROLE_COPY[t.vectorRole] || '—')}　</span>
              <span style="color:var(--text-primary)">${esc(t.queryPreview)}</span>
            </div>
            <span style="flex:none;font-family:var(--font-mono);font-size:11.5px;color:var(--text-muted)">${Number(t.ms || 0)}ms · 命中 ${t.returnedCount || 0}</span>
          </div>`).join('')
      : '<div style="color:var(--text-muted);padding:8px 0">暂无本轮会话反射弧遥测，可在上方透视测试或在对话中自然触发。</div>';
  }

  refresh();
  return { refresh };
}
