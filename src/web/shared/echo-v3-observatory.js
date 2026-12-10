// src/web/shared/echo-v3-observatory.js —— AgentSoul v3.0 ECHO 神经观测台（Web 模块化组件）
// ============================================================================
// 可视化呈现：
//   1. L0 / L1 / L2 三级反射弧统计 KPI + CRAG 降噪弃权率；
//   2. 交互式反射弧透视查询（实时展示阶段、耗时、CRAG 裁决、4 路通道贡献与门牌）；
//   3. 微观适应度生态位双栏（L0 金牌池 | L2 休眠池，支持一键 置顶/唤醒/休眠，强调全忆永不删）；
//   4. Darwin-ECHO 权重竞争进化实验室（历代客观分曲线 + 每周空闲自动进化开关 + 一键进化 + 20 代一键回滚）。

export function mountEchoV3Observatory(rootEl, deps = {}) {
  if (!rootEl) return { refresh: async () => {} };
  const { apiGet, apiPost, toast, escapeHtml } = deps;
  const esc = escapeHtml || ((s) => String(s ?? '').replace(/[&<>"']/g, (c) => ({ '&': '&amp;', '<': '&lt;', '>': '&gt;', '"': '&quot;', "'": '&#39;' }[c])));
  const notify = (msg, kind = 'info') => { if (typeof toast === 'function') toast(msg, kind); };

  if (!rootEl.dataset.v3Mounted) {
    rootEl.dataset.v3Mounted = '1';
    rootEl.innerHTML = `
      <div class="v3-obs-grid" style="display:flex;flex-direction:column;gap:14px">
        <div class="as-card" style="padding:14px 16px;display:flex;flex-wrap:wrap;align-items:center;justify-content:space-between;gap:10px">
          <div>
            <div style="font-size:15px;font-weight:700;color:var(--text-primary)">ECHO v3.0 神经观测台 · 反射弧 / 适应度 / Darwin 进化</div>
            <div style="font-size:12px;color:var(--text-secondary);margin-top:2px">全忆永不删（Lossless Total Recall）· 自然选择只裁决主动唤起权，原话永久可按门牌回溯</div>
          </div>
          <div style="display:flex;gap:8px;align-items:center">
            <span id="v3ObsBadge" class="as-badge" style="font-size:11px">echo-kernel/3.0</span>
            <button id="v3ObsRefreshBtn" class="as-btn as-btn-ghost as-btn-sm" type="button">刷新观测态</button>
          </div>
        </div>

        <div id="v3ObsKpiRow" style="display:grid;grid-template-columns:repeat(auto-fit,minmax(150px,1fr));gap:10px"></div>

        <!-- 1. 交互式反射弧透视台 -->
        <div class="as-card" style="padding:14px 16px">
          <div style="font-size:13px;font-weight:600;color:var(--text-primary);margin-bottom:8px">⚡ L0 / L1 / L2 三级神经反射弧透视查询</div>
          <div style="display:flex;gap:8px;flex-wrap:wrap">
            <input id="v3RecallInput" class="as-input" type="text" placeholder="输入问题测试反射弧分流与 CRAG 门控（例：ECONNREFUSED 3002 / budgetRatio）…" style="flex:1;min-width:220px;font-size:12px" />
            <select id="v3RecallStage" class="as-input" style="width:130px;font-size:12px">
              <option value="auto">自动 (L0→L1)</option>
              <option value="L0">仅 L0 脊髓</option>
              <option value="L2">L2 深潜+精排</option>
            </select>
            <button id="v3RecallRunBtn" class="as-btn as-btn-primary as-btn-sm" type="button">透视测试</button>
          </div>
          <div id="v3RecallOut" style="margin-top:10px;font-size:12px;color:var(--text-secondary)">点击「透视测试」实时观察反射层级、毫秒耗时、四路 RRF 命中与 CRAG 裁决。</div>
        </div>

        <!-- 2. 微观适应度生态位双栏 -->
        <div style="display:grid;grid-template-columns:repeat(auto-fit,minmax(300px,1fr));gap:12px">
          <div class="as-card" style="padding:14px 16px">
            <div style="display:flex;justify-content:space-between;align-items:center;margin-bottom:8px">
              <strong style="font-size:13px;color:var(--text-primary)">🏅 L0 金牌记忆池（毫秒短路直达）</strong>
              <span id="v3L0Count" style="font-size:11px;color:var(--text-muted)">0 条</span>
            </div>
            <div id="v3L0List" style="display:flex;flex-direction:column;gap:8px;max-height:240px;overflow-y:auto;font-size:12px"></div>
          </div>
          <div class="as-card" style="padding:14px 16px">
            <div style="display:flex;justify-content:space-between;align-items:center;margin-bottom:8px">
              <strong style="font-size:13px;color:var(--text-primary)">🌙 L2 休眠降噪池（原话永不删，一键唤醒）</strong>
              <span id="v3L2Count" style="font-size:11px;color:var(--text-muted)">0 条</span>
            </div>
            <div id="v3L2List" style="display:flex;flex-direction:column;gap:8px;max-height:240px;overflow-y:auto;font-size:12px"></div>
          </div>
        </div>

        <!-- 3. Darwin-ECHO 权重竞争进化实验室 -->
        <div class="as-card" style="padding:14px 16px">
          <div style="display:flex;flex-wrap:wrap;justify-content:space-between;align-items:center;gap:10px;margin-bottom:10px">
            <div>
              <strong style="font-size:13px;color:var(--text-primary)">🧬 Darwin-ECHO 权重竞争进化实验室</strong>
              <span id="v3DarwinGen" style="margin-left:8px;font-size:11px;color:var(--text-muted)">Gen #0</span>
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

        <!-- 4. 最近反射弧遥测流 -->
        <div class="as-card" style="padding:14px 16px">
          <strong style="font-size:13px;color:var(--text-primary);display:block;margin-bottom:8px">📡 最近反射弧决策流（echo_trace）</strong>
          <div id="v3TraceList" style="display:flex;flex-direction:column;gap:6px;max-height:220px;overflow-y:auto;font-size:12px"></div>
        </div>
      </div>
    `;

    rootEl.querySelector('#v3ObsRefreshBtn').addEventListener('click', () => refresh());

    rootEl.querySelector('#v3RecallRunBtn').addEventListener('click', async () => {
      const q = rootEl.querySelector('#v3RecallInput').value.trim();
      const stage = rootEl.querySelector('#v3RecallStage').value;
      const outEl = rootEl.querySelector('#v3RecallOut');
      if (!q) { notify('请输入测试问题', 'warn'); return; }
      outEl.textContent = '正在执行神经反射透视…';
      const r = await apiPost('/api/echo/kernel/recall', { query: q, stage, limit: 5 });
      const d = (r && r.data) || r || {};
      if (!d.ok) {
        outEl.innerHTML = `<span style="color:var(--status-bad,#f87171)">透视失败：${esc(d.error || '未知错误')}</span>`;
        return;
      }
      const ch = d.channels || {};
      const itemsHtml = (d.results || []).length
        ? d.results.map((it, idx) => `
            <div style="padding:8px 10px;border-radius:8px;border:1px solid var(--border-subtle);background:var(--bg-input);margin-top:6px">
              <div style="display:flex;justify-content:space-between;gap:8px;font-size:11px;color:var(--text-muted)">
                <span>#${idx + 1} · <code>${esc(it.ptr || it.key)}</code> · ${esc((it.channels || []).join('+'))}${it.bridgedVia && it.bridgedVia.length ? ' · 2-hop:' + esc(it.bridgedVia[0]) : ''}</span>
                <span>score ${Number(it.score || 0).toFixed(4)}</span>
              </div>
              <div style="margin-top:4px;color:var(--text-primary);line-height:1.45">${esc(String(it.snippet || it.text || '').slice(0, 220))}</div>
            </div>`).join('')
        : `<div style="margin-top:6px;color:var(--text-muted)">CRAG 判定弃权静默（0 噪音）：${esc(d.abstainReason || '无足够证据')}</div>`;
      outEl.innerHTML = `
        <div style="display:flex;flex-wrap:wrap;gap:8px;align-items:center;font-size:12px">
          <span class="as-badge">阶段 ${esc(d.stage)}</span>
          <span class="as-badge">CRAG ${esc(d.verdict)} (conf=${Number(d.confidence || 0).toFixed(2)})</span>
          <span class="as-badge">耗时 ${Number(d.ms || 0)} ms</span>
          <span style="color:var(--text-muted)">FTS:${ch.fts?.count || 0} · Vec:${ch.vector?.count || 0} · 墨:${ch.ledger?.count || 0} · 2-Hop:${ch.bridge?.count || 0}</span>
        </div>
        ${itemsHtml}
      `;
      refresh();
    });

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
          notify(d.promoted ? `进化晋级成功！Objective Δ=+${Number(d.objectiveDelta || 0).toFixed(2)}` : '本轮未发现显著更优基因，保持现役冠军', 'ok');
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
      const r = await apiPost('/api/echo/darwin/rollback', {});
      const d = (r && r.data) || r || {};
      if (d.ok) { notify('已原子回滚至上一代基因组', 'ok'); refresh(); }
      else notify(d.error || '暂无可回滚的历史代', 'warn');
    });
  }

  async function doFitnessAction(id, action) {
    const r = await apiPost('/api/echo/kernel/fitness/action', { id, action });
    const d = (r && r.data) || r || {};
    if (d.ok) { notify(`已执行 ${action}: ${id}`, 'ok'); refresh(); }
    else notify(d.error || '操作失败', 'error');
  }

  function renderKpis(status) {
    const c = (status && status.counters) || {};
    const f = (status && status.fitness) || {};
    const total = Number(c.totalRecalls) || 0;
    const absRate = total > 0 ? Math.round(((c.cragAbstain || 0) / total) * 100) : 0;
    const cards = [
      ['L0 脊髓短路', c.l0ShortCircuits || 0, '<5ms 确定性直达'],
      ['L1 直觉召回', c.l1Recalls || 0, '四路 RRF + CRAG'],
      ['L2 海马深潜', c.l2DeepRecalls || 0, '含按需 ONNX 精排'],
      ['CRAG 降噪弃权', `${c.cragAbstain || 0} (${absRate}%)`, '宁缺毋滥闭嘴'],
      ['换气去重 / 回页', `${c.dedupedByActivePtrs || 0} / ${c.coldPageIns || 0}`, '双向虚拟内存契约'],
      ['金牌 / 休眠生态位', `${f.l0Reflex || 0} / ${f.l2Dormant || 0}`, '微观自然选择'],
    ];
    rootEl.querySelector('#v3ObsKpiRow').innerHTML = cards.map(([title, val, sub]) => `
      <div class="as-card" style="padding:10px 12px">
        <div style="font-size:11px;color:var(--text-muted)">${esc(title)}</div>
        <div style="font-size:18px;font-weight:700;color:var(--text-primary);margin-top:3px;font-variant-numeric:tabular-nums">${esc(val)}</div>
        <div style="font-size:11px;color:var(--text-secondary);margin-top:2px">${esc(sub)}</div>
      </div>
    `).join('');
  }

  async function refresh() {
    const [stRes, trRes, fitRes, darRes] = await Promise.all([
      apiGet('/api/echo/kernel/status'),
      apiGet('/api/echo/kernel/traces?limit=20'),
      apiGet('/api/echo/kernel/fitness?limit=30'),
      apiGet('/api/echo/darwin/status'),
    ]);
    const st = (stRes && stRes.data) || stRes || {};
    const tr = (trRes && trRes.data) || trRes || {};
    const fit = (fitRes && fitRes.data) || fitRes || {};
    const dar = (darRes && darRes.data) || darRes || {};

    renderKpis(st);

    const l0List = Array.isArray(fit.l0Reflex) ? fit.l0Reflex : [];
    const l2List = Array.isArray(fit.l2Dormant) ? fit.l2Dormant : [];
    rootEl.querySelector('#v3L0Count').textContent = `${l0List.length} 条`;
    rootEl.querySelector('#v3L2Count').textContent = `${l2List.length} 条`;

    const l0El = rootEl.querySelector('#v3L0List');
    l0El.innerHTML = l0List.length
      ? l0List.map((x) => `
          <div style="padding:8px 10px;border-radius:8px;border:1px solid var(--border-subtle);display:flex;justify-content:space-between;align-items:center;gap:8px">
            <div style="min-width:0">
              <div style="font-family:var(--font-mono);font-size:11px;color:var(--text-primary)">${esc(x.id)}</div>
              <div style="font-size:11px;color:var(--text-muted)">fitness=${Number(x.fitness || 0).toFixed(2)} · 胜场=${x.wins || 0}</div>
            </div>
            <button class="as-btn as-btn-ghost as-btn-sm v3-act-btn" data-id="${esc(x.id)}" data-act="dormant" type="button">休眠</button>
          </div>`).join('')
      : '<div style="color:var(--text-muted);padding:10px 0">暂无晋升的 L0 金牌记忆（随对话采纳自动晋升）</div>';

    const l2El = rootEl.querySelector('#v3L2List');
    l2El.innerHTML = l2List.length
      ? l2List.map((x) => `
          <div style="padding:8px 10px;border-radius:8px;border:1px solid var(--border-subtle);display:flex;justify-content:space-between;align-items:center;gap:8px">
            <div style="min-width:0">
              <div style="font-family:var(--font-mono);font-size:11px;color:var(--text-primary)">${esc(x.id)}</div>
              <div style="font-size:11px;color:var(--text-muted)">fitness=${Number(x.fitness || 0).toFixed(2)} · 连续忽略=${x.missStreak || 0}</div>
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
          <div style="padding:6px 10px;border-radius:8px;border:1px solid var(--border-subtle);font-size:11px">
            Gen #${esc(h.generation)} · Score <strong>${Number(h.objectiveFitness || h.score || 0).toFixed(2)}</strong>
          </div>`).join('')}</div>`
      : '<div>尚未运行本机离线竞争进化，当前使用 v3.0 均衡冠军基因。点击「离线 6 代进化」可对着 80 题 Golden Benchmark 实时寻优（零联网零费用）。</div>';

    const traces = Array.isArray(tr.traces) ? tr.traces : [];
    rootEl.querySelector('#v3TraceList').innerHTML = traces.length
      ? traces.map((t) => `
          <div style="padding:6px 10px;border-radius:8px;border:1px solid var(--border-subtle);display:flex;justify-content:space-between;gap:10px;align-items:center">
            <div style="min-width:0;overflow:hidden;text-overflow:ellipsis;white-space:nowrap">
              <span class="as-badge" style="font-size:11px;margin-right:6px">${esc(t.stage)}</span>
              <span class="as-badge" style="font-size:11px;margin-right:6px">${esc(t.verdict)}</span>
              <span style="color:var(--text-primary)">${esc(t.queryPreview)}</span>
            </div>
            <span style="flex:none;font-family:var(--font-mono);font-size:11px;color:var(--text-muted)">${Number(t.ms || 0)}ms · 命中 ${t.returnedCount || 0}</span>
          </div>`).join('')
      : '<div style="color:var(--text-muted);padding:8px 0">暂无本轮会话反射弧遥测，可在上方透视测试或在对话中自然触发。</div>';
  }

  refresh();
  return { refresh };
}
