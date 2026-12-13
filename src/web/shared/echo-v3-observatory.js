// src/web/shared/echo-v3-observatory.js —— AgentSoul v3.1 ECHO 神经观测台（Web 模块化组件）
// ============================================================================
// 可视化呈现：
//   1. L0 / L1 / L2 三级反射弧统计 KPI + CRAG 降噪弃权率；
//   2. 交互式反射弧透视查询（实时展示阶段、耗时、CRAG 裁决、4 路通道贡献与门牌）；
//   3. 微观适应度生态位双栏（L0 金牌池 | L2 休眠池，支持一键 置顶/唤醒/休眠，强调全忆永不删）；
//   4. Darwin-ECHO 权重竞争进化实验室（历代客观分曲线 + 每周空闲自动进化开关 + 一键进化 + 20 代一键回滚）；
//   5. ECHO v3.1 脏库治理与元认知（历史脏库三分类可逆自净 / 条件级负路由 notApplicableWhen / 元认知盲区地图 self_check）；
//   6. 向量底座升级（512d bge-small-zh / 1024d Qwen3-Embedding-0.6B 双 model_key 零覆盖共存与零停机热过渡）。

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
        <div class="as-card" style="padding:14px 16px;display:flex;flex-wrap:wrap;align-items:center;justify-content:space-between;gap:10px">
          <div>
            <div style="font-size:15px;font-weight:700;color:var(--text-primary)">ECHO v3.1 神经观测台 · 反射弧 / 适应度 / 脏库治理与元认知</div>
            <div style="font-size:12px;color:var(--text-secondary);margin-top:2px">全忆永不删（Lossless Total Recall）· 自然选择与可逆隔离只裁决主动唤起权，原话永久可按门牌回溯</div>
          </div>
          <div style="display:flex;gap:8px;align-items:center">
            <span id="v3ObsBadge" class="as-badge" style="font-size:11px">echo/3.1</span>
            <button id="v3ObsRefreshBtn" class="as-btn as-btn-ghost as-btn-sm" type="button">刷新观测态</button>
          </div>
        </div>

        <div id="v3ObsKpiRow" style="display:grid;grid-template-columns:repeat(auto-fit,minmax(150px,1fr));gap:10px"></div>

        <!-- 1. 交互式反射弧透视台 -->
        <div class="as-card" style="padding:14px 16px">
          <div style="font-size:13px;font-weight:600;color:var(--text-primary);margin-bottom:8px">L0 / L1 / L2 三级神经反射弧透视查询</div>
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
              <strong style="font-size:13px;color:var(--text-primary)">L0 金牌记忆池（毫秒短路直达）</strong>
              <span id="v3L0Count" style="font-size:11px;color:var(--text-muted)">0 条</span>
            </div>
            <div id="v3L0List" style="display:flex;flex-direction:column;gap:8px;max-height:240px;overflow-y:auto;font-size:12px"></div>
          </div>
          <div class="as-card" style="padding:14px 16px">
            <div style="display:flex;justify-content:space-between;align-items:center;margin-bottom:8px">
              <strong style="font-size:13px;color:var(--text-primary)">L2 休眠降噪池（原话永不删，一键唤醒）</strong>
              <span id="v3L2Count" style="font-size:11px;color:var(--text-muted)">0 条</span>
            </div>
            <div id="v3L2List" style="display:flex;flex-direction:column;gap:8px;max-height:240px;overflow-y:auto;font-size:12px"></div>
          </div>
        </div>

        <!-- 3. Darwin-ECHO 权重竞争进化实验室 -->
        <div class="as-card" style="padding:14px 16px">
          <div style="display:flex;flex-wrap:wrap;justify-content:space-between;align-items:center;gap:10px;margin-bottom:10px">
            <div>
              <strong style="font-size:13px;color:var(--text-primary)">Darwin-ECHO 权重竞争进化实验室</strong>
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

        <!-- 4. ECHO v3.1 · 脏库治理与元认知 -->
        <div class="as-card" style="padding:14px 16px;display:flex;flex-direction:column;gap:12px">
          <div style="display:flex;flex-wrap:wrap;justify-content:space-between;align-items:center;gap:8px">
            <div>
              <strong style="font-size:14px;color:var(--text-primary)">ECHO v3.1 · 脏库治理与元认知</strong>
              <div style="font-size:12px;color:var(--text-secondary);margin-top:2px">历史脏库三分类可逆自净 · 条件级负路由（notApplicableWhen）· 元认知盲区地图（self_check）</div>
            </div>
            <span id="v31StatusBadge" class="as-badge" style="font-size:11px">echo/3.1</span>
          </div>

          <div id="v31Notice" style="display:none;padding:8px 10px;border-radius:8px;border:1px solid var(--status-warn-border);background:var(--status-warn-bg);color:var(--status-warn);font-size:12px"></div>

          <!-- 4.1 脏库可逆自净卡 -->
          <div style="padding:12px 14px;border-radius:var(--radius-md);border:1px solid var(--border-subtle);background:var(--bg-elevated)">
            <div style="display:flex;flex-wrap:wrap;justify-content:space-between;align-items:center;gap:8px;margin-bottom:8px">
              <div>
                <strong style="font-size:13px;color:var(--text-primary)">脏库可逆自净</strong>
                <span style="margin-left:8px;font-size:11px;color:var(--status-ok)">原话永不删除，隔离随时可逆</span>
              </div>
              <div style="display:flex;flex-wrap:wrap;gap:8px">
                <button id="v31HygieneScanBtn" class="as-btn as-btn-ghost as-btn-sm" type="button">扫描脏库</button>
                <button id="v31HygienePurifyBtn" class="as-btn as-btn-primary as-btn-sm" type="button">一键可逆自净</button>
                <button id="v31HygieneRestoreBtn" class="as-btn as-btn-ghost as-btn-sm" type="button">一键恢复隔离</button>
              </div>
            </div>
            <div id="v31HygieneMetrics" style="display:grid;grid-template-columns:repeat(auto-fit,minmax(140px,1fr));gap:8px"></div>
            <div id="v31HygieneMeta" style="margin-top:8px;font-size:11px;color:var(--text-muted)">等待拉取脏库治理状态…</div>
            <div id="v31HygieneSamples" style="margin-top:8px;display:flex;flex-direction:column;gap:6px"></div>
          </div>

          <!-- 4.2 条件级负路由卡 & 4.3 元认知盲区地图卡 -->
          <div style="display:grid;grid-template-columns:repeat(auto-fit,minmax(320px,1fr));gap:12px">
            <!-- 条件级负路由 -->
            <div style="padding:12px 14px;border-radius:var(--radius-md);border:1px solid var(--border-subtle);background:var(--bg-elevated);display:flex;flex-direction:column;gap:10px">
              <div style="display:flex;flex-wrap:wrap;justify-content:space-between;align-items:center;gap:6px">
                <strong style="font-size:13px;color:var(--text-primary)">条件级负路由（notApplicableWhen）</strong>
                <div style="display:flex;gap:6px;flex-wrap:wrap">
                  <span id="v31CondCountBadge" class="as-badge" style="font-size:11px">条件 0 条</span>
                  <span id="v31CondExcludedBadge" class="as-badge" style="font-size:11px">拦截 0 次</span>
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
                  <span id="v31BlindOpenBadge" class="as-badge" style="font-size:11px">待补齐 0</span>
                  <span id="v31BlindResolvedBadge" class="as-badge" style="font-size:11px">已补齐 0</span>
                </div>
              </div>
              <div style="font-size:11px;color:var(--text-secondary)">自动汇总高频 CRAG 弃权主题，帮助你定位知识库尚未覆盖的真实盲区。</div>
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
              <span id="v31EmbActiveBadge" class="as-badge" style="font-size:11px">活跃档位: —</span>
              <span id="v31EmbSearchBadge" class="as-badge" style="font-size:11px">实际热检索: —</span>
              <span id="v31EmbRecommendBadge" class="as-badge" style="display:none;font-size:11px;border-color:var(--status-ok-border);background:var(--status-ok-bg);color:var(--status-ok)">硬件推荐旗舰</span>
            </div>
          </div>

          <div id="v31EmbNotice" style="display:none;padding:8px 10px;border-radius:8px;border:1px solid var(--status-warn-border);background:var(--status-warn-bg);color:var(--status-warn);font-size:12px"></div>
          <div id="v31EmbHwMeta" style="font-size:11px;color:var(--text-muted)">正在检测本机向量底座与硬件推荐…</div>

          <div id="v31EmbTiersGrid" style="display:grid;grid-template-columns:repeat(auto-fit,minmax(300px,1fr));gap:10px"></div>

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
          <strong style="font-size:13px;color:var(--text-primary);display:block;margin-bottom:8px">最近反射弧决策流（echo_trace）</strong>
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
        outEl.innerHTML = `<span style="color:var(--status-bad)">透视失败：${esc(d.error || '未知错误')}</span>`;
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
    const r = await apiPost('/api/echo/kernel/fitness/action', { id, action });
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
      if (obsBadgeEl) obsBadgeEl.textContent = ver;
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
        <div style="font-size:11px;color:var(--text-muted)">${esc(title)}</div>
        <div style="font-size:17px;font-weight:700;color:${colorVar};margin-top:2px;font-variant-numeric:tabular-nums">${esc(val)}</div>
        <div style="font-size:11px;color:var(--text-secondary);margin-top:2px">${esc(sub)}</div>
      </div>
    `).join('');

    const scannedRows = Number(lastScan.scannedRows || 0);
    const scannedAt = lastScan.at ? String(lastScan.at) : '尚未扫描';
    rootEl.querySelector('#v31HygieneMeta').textContent = `最近扫描：${scannedAt} · 扫描行数 ${scannedRows} · 原话永不删除，隔离仅影响主动召回并可一键恢复。`;

    const samplesEl = rootEl.querySelector('#v31HygieneSamples');
    samplesEl.innerHTML = lastScanSamples.length
      ? lastScanSamples.map((s) => `
          <div style="padding:6px 10px;border-radius:var(--radius-sm);border:1px solid var(--border-subtle);background:var(--bg-input);font-size:11px;display:flex;justify-content:space-between;gap:8px;align-items:center">
            <span style="min-width:0;overflow:hidden;text-overflow:ellipsis;white-space:nowrap;color:var(--text-primary)">
              <span class="as-badge" style="font-size:11px;margin-right:6px">${esc(s.kind || 'suspect')}</span>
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
          const tagsHtml = notApps.map((t) => `<span class="as-badge" style="font-size:11px;border-color:var(--status-warn-border);background:var(--status-warn-bg);color:var(--status-warn)">排除: ${esc(t)}</span>`).join('');
          const appHtml = apps.map((t) => `<span class="as-badge" style="font-size:11px;border-color:var(--status-ok-border);background:var(--status-ok-bg);color:var(--status-ok)">适用: ${esc(t)}</span>`).join('');
          return `
            <div style="padding:8px 10px;border-radius:var(--radius-sm);border:1px solid var(--border-subtle);background:var(--bg-input);display:flex;flex-direction:column;gap:4px">
              <div style="display:flex;justify-content:space-between;align-items:center;gap:6px">
                <span style="font-family:var(--font-mono);font-size:11px;color:var(--accent-ice)">moId #${esc(it.moId)}</span>
                <span style="font-size:11px;color:var(--text-muted)">规则 #${esc(it.id)}</span>
              </div>
              <div style="display:flex;flex-wrap:wrap;gap:5px">${tagsHtml}${appHtml}</div>
              ${it.note ? `<div style="font-size:11px;color:var(--text-secondary)">${esc(it.note)}</div>` : ''}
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
                  <span class="as-badge" style="font-size:11px">${isResolved ? '已补齐' : '待补齐'}</span>
                </div>
                <div style="font-size:11px;color:var(--text-muted);margin-top:3px">弃权 ${Number(it.abstainCount || 0)} 次 · 最近提问 ${esc(it.lastQueriedAt || '—')}</div>
                ${samples.length ? `<div style="font-size:11px;color:var(--text-secondary);margin-top:3px">例问：${esc(samples.join(' / '))}</div>` : ''}
              </div>
              ${isResolved
                ? '<span style="font-size:11px;color:var(--status-ok);flex:none">已归档</span>'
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
        t.bundled ? '<span class="as-badge" style="font-size:11px">出厂内置</span>' : '',
        t.installed
          ? '<span class="as-badge" style="font-size:11px;border-color:var(--status-ok-border);background:var(--status-ok-bg);color:var(--status-ok)">已安装</span>'
          : '<span class="as-badge" style="font-size:11px">未安装</span>',
        isActive ? '<span class="as-badge" style="font-size:11px;border-color:var(--accent-ice);color:var(--accent-ice)">当前活跃</span>' : '',
        isEff ? '<span class="as-badge" style="font-size:11px">热检索生效</span>' : '',
        isRec ? '<span class="as-badge" style="font-size:11px;border-color:var(--status-ok-border);background:var(--status-ok-bg);color:var(--status-ok)">硬件推荐</span>' : '',
      ].filter(Boolean).join('');

      return `
        <div style="padding:12px 14px;border-radius:var(--radius-md);border:1px solid ${borderCol};background:var(--bg-elevated);display:flex;flex-direction:column;gap:8px">
          <div style="display:flex;flex-wrap:wrap;justify-content:space-between;align-items:flex-start;gap:6px">
            <div style="min-width:0">
              <strong style="font-size:13px;color:var(--text-primary)">${esc(t.displayName || tierId)}</strong>
              <div style="font-family:var(--font-mono);font-size:11px;color:var(--text-muted);margin-top:2px">${esc(t.modelId || tierId)}</div>
            </div>
            <div style="display:flex;flex-wrap:wrap;gap:5px">${badges}</div>
          </div>
          <div style="display:flex;flex-wrap:wrap;justify-content:space-between;gap:8px;font-size:11px;color:var(--text-secondary)">
            <span>维度: <strong style="color:var(--text-primary)">${Number(t.dimension || 0)}d</strong> · 体积约 ${Number(t.approxSizeMb || 0)} MB</span>
            <span style="font-variant-numeric:tabular-nums">已建句窗: <strong style="color:var(--text-primary)">${Number(t.windowCount || 0).toLocaleString()}</strong></span>
          </div>
          <div>
            <div style="display:flex;justify-content:space-between;font-size:11px;color:var(--text-muted);margin-bottom:4px">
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
        ${buildJob.lastError ? `<div style="font-size:11px;color:var(--status-warn);margin-top:4px">建窗提示：${esc(buildJob.lastError)}</div>` : ''}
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

  async function refresh() {
    const [stRes, trRes, fitRes, darRes, v31Res, embRes] = await Promise.all([
      apiGet('/api/echo/kernel/status'),
      apiGet('/api/echo/kernel/traces?limit=20'),
      apiGet('/api/echo/kernel/fitness?limit=30'),
      apiGet('/api/echo/darwin/status'),
      apiGet('/api/echo/v31/overview').catch((e) => ({ ok: false, error: String(e && e.message || e) })),
      apiGet('/api/echo/embedder/status').catch((e) => ({ ok: false, error: String(e && e.message || e) })),
    ]);
    const st = (stRes && stRes.data) || stRes || {};
    const tr = (trRes && trRes.data) || trRes || {};
    const fit = (fitRes && fitRes.data) || fitRes || {};
    const dar = (darRes && darRes.data) || darRes || {};
    const v31 = (v31Res && v31Res.data) || v31Res || { ok: false };
    const emb = (embRes && embRes.data) || embRes || { ok: false };

    renderKpis(st);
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
