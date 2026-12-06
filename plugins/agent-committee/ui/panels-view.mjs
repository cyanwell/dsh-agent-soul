// panels-view.mjs —— 阶段自适应信息面板 + .as-drawer 详情抽屉
//
// 面板：Commit-Reveal 密封进度 / 终投 voteDeltas 与从众预警 / Claim 注册表 /
//       0-Token Forensic Gate 与零上下文审计 / board.jsonl 实时流水（频道筛选）/ 未消告警。
// 抽屉：会话与 DAG 节点的只读详情（无任何审批动作）。
// 动态文本一律 escapeHtml；字段缺失逐级降级，不抛异常。

const STATUS_CLAIM = {
  open: { label: 'open', cls: 'is-warn' },
  accepted: { label: 'accepted', cls: 'is-ok' },
  rejected: { label: 'rejected', cls: 'is-bad' },
  merged: { label: 'merged', cls: 'is-info' },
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

function fmtDateTime(iso) {
  if (!iso) return '—';
  const date = new Date(iso);
  if (Number.isNaN(date.getTime())) return String(iso);
  return date.toLocaleString('zh-CN', { hour12: false });
}

function asArray(value) {
  if (Array.isArray(value)) return value;
  if (value && typeof value === 'object') return Object.values(value);
  return [];
}

function tallyPills(tally) {
  if (!tally || typeof tally !== 'object') return '<span class="pn-empty">暂无计票</span>';
  const items = [
    ['approve', tally.approve, 'is-ok'],
    ['limited', tally.limited, 'is-warn'],
    ['reject', tally.reject, 'is-bad'],
    ['abstain', tally.abstain, ''],
  ];
  return items.map(([label, count, cls]) => `
    <span class="pn-tally-item ${cls}">${label} <b>${esc(count == null ? 0 : count)}</b></span>
  `).join('');
}

function outcomePill(tally) {
  if (!tally || !tally.outcome) return '';
  const map = {
    passed: 'is-ok',
    rejected: 'is-bad',
    vetoed: 'is-bad',
    failed: 'is-bad',
    tie: 'is-warn',
  };
  return `<span class="cm-pill ${map[tally.outcome] || ''}">${esc(tally.outcome)}</span>`;
}

/* ── 详情抽屉 ─────────────────────────────────────────────────────────── */

let drawerSeq = 0;

export function createDrawer() {
  drawerSeq += 1;
  const id = `as-drawer-title-${drawerSeq}`;
  const el = document.createElement('div');
  el.className = 'as-drawer';
  el.hidden = true;
  el.innerHTML = `
    <button type="button" class="as-drawer-scrim" aria-label="关闭详情"></button>
    <aside class="as-drawer-panel" role="dialog" aria-modal="true" aria-labelledby="${id}">
      <div class="as-drawer-head">
        <div>
          <div class="as-drawer-title" id="${id}">详情</div>
          <div class="as-drawer-sub"></div>
        </div>
        <button type="button" class="as-drawer-close" aria-label="关闭详情">×</button>
      </div>
      <div class="as-drawer-body"></div>
    </aside>
  `;
  const titleEl = el.querySelector('.as-drawer-title');
  const subEl = el.querySelector('.as-drawer-sub');
  const bodyEl = el.querySelector('.as-drawer-body');
  const closeBtn = el.querySelector('.as-drawer-close');
  const scrim = el.querySelector('.as-drawer-scrim');
  let restoreFocus = null;

  function close() {
    if (el.hidden) return;
    el.hidden = true;
    if (typeof document !== 'undefined') document.removeEventListener('keydown', onKey);
    if (restoreFocus && typeof restoreFocus.focus === 'function') {
      try {
        restoreFocus.focus();
      } catch {
        /* 忽略焦点恢复失败 */
      }
    }
  }

  function onKey(event) {
    if (event.key === 'Escape') {
      event.preventDefault();
      close();
    }
  }

  closeBtn.addEventListener('click', close);
  scrim.addEventListener('click', close);

  return {
    el,
    mount(parent) {
      if (parent && parent.appendChild) parent.appendChild(el);
    },
    open({ title = '详情', subtitle = '', bodyHtml = '' } = {}) {
      if (typeof document !== 'undefined' && typeof document.activeElement === 'object') {
        restoreFocus = document.activeElement;
      }
      titleEl.textContent = String(title);
      subEl.textContent = String(subtitle || '');
      bodyEl.innerHTML = String(bodyHtml || '');
      el.hidden = false;
      bodyEl.scrollTop = 0;
      if (typeof document !== 'undefined') document.addEventListener('keydown', onKey);
      closeBtn.focus();
    },
    close,
    isOpen() {
      return !el.hidden;
    },
    destroy() {
      close();
      closeBtn.removeEventListener('click', close);
      scrim.removeEventListener('click', close);
      el.remove();
    },
  };
}

function kv(key, value, cls = '') {
  return `<div class="as-kv"><div class="as-kv-k">${esc(key)}</div><div class="as-kv-v ${cls}">${esc(value)}</div></div>`;
}

function kvHtml(key, html, cls = '') {
  return `<div class="as-kv"><div class="as-kv-k">${esc(key)}</div><div class="as-kv-v ${cls}">${html}</div></div>`;
}

export function renderSessionDetail(session, graph) {
  if (!session) return '<div class="cm-empty">会话不存在</div>';
  const placement = session.placement || {};
  const dagNodes = asArray(graph && graph.dag && graph.dag.nodes);
  const dagNode = dagNodes.find((node) => String(node.id) === String(placement.dagNodeId || session.dagNodeId));
  const attentions = asArray(graph && graph.attentions).filter((item) => {
    const names = [session.name, session.alias, session.key].filter(Boolean).map(String);
    return item && item.agent && names.includes(String(item.agent));
  });

  const parts = [];
  parts.push('<div class="as-section-title">会话</div>');
  parts.push(kv('key', session.key || '—', 'is-mono'));
  if (session.name) parts.push(kv('name', session.name, 'is-mono'));
  if (session.alias) parts.push(kv('alias', session.alias));
  if (session.expertName || session.expertId) parts.push(kv('AI 专家', `${session.expertName || ''}${session.expertId ? ` (${session.expertId})` : ''}`.trim()));
  parts.push(kv('role', session.role || '—'));
  parts.push(kv('tier', session.tier == null ? '—' : `Tier ${session.tier}`));
  parts.push(kv('status', session.status || '—', ['working'].includes(session.status) ? 'is-ok' : session.status === 'waiting' ? 'is-warn' : session.killed ? 'is-bad' : ''));
  parts.push(kv('source', session.source || '—', 'is-mono'));
  if (session.host) parts.push(kv('host', session.host));
  if (session.model) parts.push(kv('model', session.model, 'is-mono'));
  if (session.sessionId) parts.push(kv('sessionId', session.sessionId, 'is-mono'));
  if (session.parent) parts.push(kv('parent', session.parent, 'is-mono'));
  if (session.phase) parts.push(kv('phase', session.phase, 'is-mono'));
  if (session.round != null) parts.push(kv('round', session.round));

  parts.push('<div class="as-section-title">状态机放置（服务端权威）</div>');
  parts.push(kv('mainNode', placement.mainNode || '未映射（unmapped）', placement.mainNode ? 'is-mono' : 'is-warn'));
  parts.push(kv('dagNodeId', placement.dagNodeId || '—', 'is-mono'));
  parts.push(kv('placement.round', placement.round == null ? '—' : placement.round));
  parts.push(kv('reason', placement.reason || '—', 'is-mono'));

  if (dagNode) {
    parts.push('<div class="as-section-title">所属 DAG 节点</div>');
    parts.push(kv('title', dagNode.title || '—'));
    parts.push(kv('status', dagNode.status || '—'));
    parts.push(kv('ownerMember', dagNode.ownerMember || '—'));
    parts.push(kv('attempts / rework', `${dagNode.attempts || 0} / ${dagNode.reworkCount || 0}`));
    if (Array.isArray(dagNode.writeScope) && dagNode.writeScope.length) {
      parts.push(kv('writeScope', dagNode.writeScope.join(' , '), 'is-mono'));
    }
  }

  if (attentions.length) {
    parts.push('<div class="as-section-title">看门狗告警</div>');
    parts.push(`<ul class="pn-list">${attentions.map((item) => `<li class="pn-li is-warn"><span class="pn-li-i">${esc(item.kind || 'alert')}</span><span class="pn-li-t">${esc(item.summary || '（封轮期不展示详情）')}</span></li>`).join('')}</ul>`);
  }

  parts.push('<div class="as-section-title">原始投影（服务端已脱敏）</div>');
  parts.push(`<pre class="as-pre">${esc(JSON.stringify(session, null, 2))}</pre>`);
  return parts.join('');
}

export function renderDagNodeDetail(node, dag) {
  if (!node) return '<div class="cm-empty">节点不存在</div>';
  const locks = asArray(dag && dag.activeLocks);
  const heldLock = locks.find((lock) => String(lock.nodeId) === String(node.id));
  const waiting = asArray(dag && dag.waitingLock).find((item) => String(item.nodeId) === String(node.id));
  const parts = [];
  parts.push('<div class="as-section-title">DAG 节点</div>');
  parts.push(kv('id', node.id || '—', 'is-mono'));
  parts.push(kv('title', node.title || '—'));
  parts.push(kv('status', node.status || '—'));
  parts.push(kv('ownerMember', node.ownerMember || '—'));
  parts.push(kv('readOnly', node.readOnly ? '是' : '否'));
  parts.push(kv('attempts', node.attempts == null ? '—' : node.attempts));
  parts.push(kv('reworkCount', node.reworkCount == null ? '—' : node.reworkCount));
  if (node.assignedEngineer) parts.push(kv('assignedEngineer', node.assignedEngineer, 'is-mono'));
  if (node.updatedAt) parts.push(kv('updatedAt', fmtDateTime(node.updatedAt)));
  if (Array.isArray(node.dependsOn) && node.dependsOn.length) parts.push(kv('dependsOn', node.dependsOn.join(' , '), 'is-mono'));

  parts.push('<div class="as-section-title">写域</div>');
  if (Array.isArray(node.writeScope) && node.writeScope.length) {
    parts.push(`<pre class="as-pre">${esc(node.writeScope.join('\n'))}</pre>`);
  } else {
    parts.push('<div class="pn-empty">未声明 writeScope</div>');
  }

  if (heldLock) {
    parts.push('<div class="as-section-title">当前持有的写域锁</div>');
    parts.push(kv('scopes', asArray(heldLock.scopes).join(' , ') || '—', 'is-mono'));
    parts.push(kv('leasedAt', fmtDateTime(heldLock.leasedAt)));
    parts.push(kv('ageMs', heldLock.ageMs == null ? '—' : `${heldLock.ageMs} ms`));
    parts.push(kv('stale', heldLock.stale ? '是（超时）' : '否', heldLock.stale ? 'is-warn' : 'is-ok'));
    parts.push(kv('isWildcard', heldLock.isWildcard ? '是（* 全仓锁）' : '否', heldLock.isWildcard ? 'is-warn' : ''));
  }

  if (waiting) {
    parts.push('<div class="as-section-title">等待中的写域锁</div>');
    parts.push(kv('blockedBy', asArray(waiting.blockedBy).join(' , ') || '未知持有者', asArray(waiting.blockedBy).length ? 'is-warn' : ''));
    parts.push(kv('since', fmtDateTime(waiting.since)));
    parts.push(kv('writeScope', asArray(waiting.writeScope).join(' , ') || '—', 'is-mono'));
  }

  if (node.report) {
    parts.push('<div class="as-section-title">交付报告</div>');
    parts.push(kv('status', node.report.status || '—'));
    parts.push(kv('summary', node.report.summary || '—'));
    if (Array.isArray(node.report.artifacts) && node.report.artifacts.length) {
      parts.push(kv('artifacts', node.report.artifacts.join(' , '), 'is-mono'));
    }
    if (Array.isArray(node.report.verified) && node.report.verified.length) {
      parts.push(kv('verified', node.report.verified.join(' ; ')));
    }
    if (node.report.handoffConclusion) parts.push(kv('handoff.conclusion', node.report.handoffConclusion));
  }

  parts.push('<div class="as-section-title">原始投影（服务端已脱敏）</div>');
  parts.push(`<pre class="as-pre">${esc(JSON.stringify(node, null, 2))}</pre>`);
  return parts.join('');
}

const SEV_TONE = {
  critical: 'is-bad',
  high: 'is-bad',
  medium: 'is-warn',
  low: 'is-ice',
  info: '',
};

export function renderExpertReportDetail(report, { fullBody = null, loading = false, error = '' } = {}) {
  if (!report) return '<div class="cm-empty">报告不存在</div>';
  const parts = [];
  parts.push('<div class="as-section-title">AI 专家评审概览（只读）</div>');
  if (report.memberId) parts.push(kv('委员 ID', report.memberId, 'is-mono'));
  if (report.alias) parts.push(kv('匿名代号', report.alias));
  if (report.expertName || report.expertId) {
    parts.push(kv('AI 专家', `${report.expertName || ''}${report.expertId ? ` (${report.expertId})` : ''}`.trim()));
  }
  if (report.role) parts.push(kv('职责角色', report.role));
  if (report.model) parts.push(kv('模型', `${report.host ? `${report.host} / ` : ''}${report.model}`, 'is-mono'));
  if (Array.isArray(report.resolvedSkillNames) && report.resolvedSkillNames.length) {
    parts.push(kv('已装载技能', report.resolvedSkillNames.join(' , '), 'is-mono'));
  }
  parts.push(kv('投票 / 置信度', `${report.vote || '—'} · ${report.confidence || '—'}`));
  parts.push(kv('核心意见', report.opinion || '—'));

  const conditions = asArray(report.conditions);
  if (conditions.length) {
    parts.push('<div class="as-section-title">修正条件</div>');
    parts.push(`<ul class="pn-list">${conditions.map((c) => `<li class="pn-li is-warn"><span class="pn-li-i">·</span><span class="pn-li-t">${esc(c)}</span></li>`).join('')}</ul>`);
  }

  const blockers = asArray(report.blockers);
  if (blockers.length) {
    parts.push('<div class="as-section-title">阻断项</div>');
    parts.push(`<ul class="pn-list">${blockers.map((b) => `<li class="pn-li is-bad"><span class="pn-li-i">✕</span><span class="pn-li-t">${esc(b)}</span></li>`).join('')}</ul>`);
  }

  const findings = asArray(report.findings);
  if (findings.length) {
    parts.push(`<div class="as-section-title">结构化专家发现（${findings.length} 条）</div>`);
    parts.push(`<ul class="pn-list">${findings.map((f) => {
      const sev = String((f && f.severity) || 'medium').toLowerCase();
      const tone = SEV_TONE[sev] || '';
      const head = [
        f && f.id ? `${f.id}` : '',
        f && f.category && f.category !== 'general' ? `[${f.category}]` : '',
        f && f.title ? f.title : '',
        f && f.location ? `@ ${f.location}` : '',
      ].filter(Boolean).join(' ');
      const bodyLines = [];
      if (f && f.detail && f.detail !== f.title) bodyLines.push(f.detail);
      if (f && f.evidence) bodyLines.push(`证据：${f.evidence}`);
      if (f && f.suggestion) bodyLines.push(`建议：${f.suggestion}`);
      return `<li class="pn-li ${tone}">
        <span class="pn-li-i">${esc(sev.toUpperCase())}</span>
        <span class="pn-li-t"><strong>${esc(head || '发现')}</strong>${bodyLines.length ? `<br>${esc(bodyLines.join(' | '))}` : ''}</span>
      </li>`;
    }).join('')}</ul>`);
  }

  const artifacts = asArray(report.artifacts);
  if (artifacts.length) {
    parts.push('<div class="as-section-title">关联产物路径</div>');
    parts.push(`<pre class="as-pre">${esc(artifacts.join('\n'))}</pre>`);
  }

  const bodyText = typeof fullBody === 'string' && fullBody.length
    ? fullBody
    : (typeof report.reportBody === 'string' && report.reportBody.length ? report.reportBody : report.reportBodyPreview || '');
  if (loading || error || bodyText || (Number(report.reportBodyChars) || 0) > 0) {
    const chars = Number(report.reportBodyChars) || bodyText.length;
    parts.push(`<div class="as-section-title">完整专家评审报告${chars ? `（${chars} 字）` : ''}</div>`);
    if (error) {
      parts.push(`<div class="pn-warn">⚠ 拉取全文失败（展示已缓存预览）：${esc(error)}</div>`);
    } else if (loading) {
      parts.push('<div class="pn-empty">正在加载完整专家报告…</div>');
    }
    if (bodyText) {
      parts.push(`<pre class="as-pre">${esc(bodyText)}</pre>`);
    }
  }
  return parts.join('');
}

/* ── 阶段面板 ─────────────────────────────────────────────────────────── */

function section(title, sub, body) {
  return `
    <section class="pn-sec">
      <div class="pn-sec-head">
        <span class="pn-sec-title">${esc(title)}</span>
        <span class="pn-sec-sub">${esc(sub || '')}</span>
      </div>
      ${body}
    </section>
  `;
}

function sealedSection(graph) {
  const phase = String((graph.committee && graph.committee.phase) || '');
  const committee = graph.committee || {};
  let view = null;
  let label = 'Commit-Reveal';
  if (phase === 'DISCUSSING' && graph.discussion) {
    view = graph.discussion;
    label = '讨论轮';
  } else if (phase === 'ACCEPTANCE' && graph.acceptance) {
    view = graph.acceptance;
    label = '验收轮';
  } else if (graph.deliberation) {
    view = graph.deliberation;
    label = phase === 'FINAL_VOTING' ? '终投轮' : '锚定/复核轮';
  } else if (graph.acceptance) {
    view = graph.acceptance;
    label = '验收轮';
  } else if (graph.discussion) {
    view = graph.discussion;
    label = '讨论轮';
  }
  if (!view) return '';

  const sealed = Boolean(view.sealed);
  const reports = view.reports || view.finalReports || null;
  const submitted = sealed
    ? (Array.isArray(view.submittedMembers) ? view.submittedMembers.length : (Number(view.submittedCount) || 0))
    : (reports ? Object.keys(reports).length : 0);
  const pending = sealed && Array.isArray(view.pendingMembers) ? view.pendingMembers.length : null;
  const total = pending == null
    ? (Number(committee.memberCount) || submitted)
    : submitted + pending;
  const pct = total > 0 ? Math.min(100, Math.round((submitted / total) * 100)) : 0;
  const round = view.round != null ? view.round : (view.activeRound != null ? view.activeRound : null);

  const rows = [];
  rows.push(`<div class="pn-progress">
    <div class="pn-bar"><div class="pn-bar-fill${sealed ? '' : ' is-warn'}" style="width:${pct}%"></div></div>
    <div class="pn-progress-meta"><span>${esc(label)} · 已提交 ${submitted} / ${total || '?'}</span><span>${pct}%</span></div>
  </div>`);
  if (round != null) rows.push(`<div class="pn-row"><span class="pn-k">轮次</span><span class="pn-v is-mono">R${esc(round)}</span></div>`);
  if (pending != null) rows.push(`<div class="pn-row"><span class="pn-k">待提交</span><span class="pn-v ${pending > 0 ? 'is-warn' : 'is-ok'}">${pending} 位</span></div>`);
  rows.push(`<div class="pn-row"><span class="pn-k">密封状态</span><span class="pn-v ${sealed ? 'is-warn' : 'is-ok'}">${sealed ? '封轮前 · 票面/发言密封' : '已公开'}</span></div>`);
  if (view.tally) rows.push(`<div class="pn-row"><span class="pn-k">计票</span><span class="pn-v">${outcomePill(view.tally)}</span></div>`);
  if (view.earlyStopReason) rows.push(`<div class="pn-row"><span class="pn-k">提前收敛</span><span class="pn-v is-mono">${esc(view.earlyStopReason)}</span></div>`);

  return section('Commit-Reveal 密封进度', sealed ? 'SEALED' : 'REVEALED', rows.join(''));
}

function finalAnalysisSection(graph) {
  const fa = graph.finalAnalysis;
  if (!fa) {
    const phase = String((graph.committee && graph.committee.phase) || '');
    if (!['FINAL_VOTING', 'AWAITING_USER', 'DECIDED', 'DAG_READY'].includes(phase)) return '';
    return section('终投分析', 'PENDING', '<div class="pn-empty">终投尚未结算（等待 FINAL_VOTING 封轮）。</div>');
  }
  const rows = [];
  rows.push('<div class="as-section-title">锚定轮 vs 终投</div>');
  rows.push(`<div class="pn-tally"><span class="pn-k">锚定</span>${tallyPills(fa.anchorTally)}</div>`);
  rows.push(`<div class="pn-tally"><span class="pn-k">终投</span>${tallyPills(fa.finalTally)} ${outcomePill(fa.finalTally)}</div>`);

  const deltas = asArray(fa.voteDeltas);
  if (deltas.length) {
    rows.push('<div class="as-section-title">voteDeltas（改判追踪）</div>');
    rows.push(`<table class="pn-table">
      <thead><tr><th style="width:30%">alias</th><th style="width:26%">锚定→终投</th><th>依据</th></tr></thead>
      <tbody>${deltas.map((delta) => {
        const changed = Boolean(delta.changed);
        const missing = Boolean(delta.missingJustification);
        const from = delta.fromVote || '—';
        const to = delta.toVote || '—';
        const reason = delta.changeReason ? truncate(delta.changeReason, 46) : (changed ? '未提供 changeReason' : '—');
        return `<tr>
          <td title="${esc(delta.alias || delta.memberId || '')}">${esc(truncate(delta.alias || delta.memberId || '—', 16))}</td>
          <td class="${changed ? (missing ? 'is-bad' : 'is-warn') : ''}">${esc(from)} → ${esc(to)}${missing ? ' ⚠' : ''}</td>
          <td title="${esc(delta.changeReason || '')}">${esc(reason)}</td>
        </tr>`;
      }).join('')}</tbody>
    </table>`);
  }

  const warnings = asArray(fa.sycophancyWarnings);
  const vanished = asArray(fa.vanishedAnchorMinority);
  if (warnings.length || vanished.length) {
    rows.push('<div class="as-section-title">疑似从众 / 少数派消失预警</div>');
    rows.push('<div class="pn-warn-list">');
    for (const item of warnings) {
      const bad = String(item.kind || '').includes('unjustified');
      rows.push(`<div class="pn-warn${bad ? ' is-bad' : ''}">⚠ ${esc(item.summary || item.kind || '疑似从众')}</div>`);
    }
    for (const item of vanished) {
      rows.push(`<div class="pn-warn">⚠ 锚定少数派 ${esc(item.alias || item.memberId || '')} 在终投转向多数派（${esc(item.anchorVote || '')} → ${esc(item.finalVote || '')}）${item.changeReason ? `：${esc(truncate(item.changeReason, 60))}` : '，未提供改判依据'}</div>`);
    }
    rows.push('</div>');
  } else if (deltas.length) {
    rows.push('<div class="pn-row"><span class="pn-k">从众检测</span><span class="pn-v is-ok">未发现异常改判</span></div>');
  }

  const dissent = asArray(fa.dissent);
  if (dissent.length) {
    rows.push('<div class="as-section-title">终投异议</div>');
    rows.push(`<ul class="pn-list">${dissent.map((item) => `<li class="pn-li is-warn"><span class="pn-li-i">${esc(item.vote || '—')}</span><span class="pn-li-t">${esc(item.alias || item.memberId || '')}：${esc(truncate(item.opinion || '', 90))}</span></li>`).join('')}</ul>`);
  }

  return section('终投分析', fa.hasSycophancyRisk ? 'RISK' : 'CLEAR', rows.join(''));
}

function claimsSection(graph) {
  const discussion = graph.discussion;
  if (!discussion) return '';
  const claims = asArray(discussion.claims);
  if (!claims.length) return section('Claim 注册表', 'EMPTY', '<div class="pn-empty">本轮没有登记 Claim。</div>');
  const rows = claims.map((claim) => {
    const status = STATUS_CLAIM[String(claim.status || '').toLowerCase()] || { label: claim.status || '—', cls: '' };
    const text = claim.text || claim.claim || claim.summary || '（无摘要）';
    return `<tr>
      <td class="is-mono" title="${esc(claim.claimId || claim.id || '')}">${esc(truncate(claim.claimId || claim.id || '—', 10))}</td>
      <td><span class="cm-pill ${status.cls}">${esc(status.label)}</span></td>
      <td title="${esc(text)}">${esc(truncate(text, 56))}${claim.authorAlias ? ` · ${esc(truncate(claim.authorAlias, 10))}` : ''}</td>
    </tr>`;
  }).join('');
  return section('Claim 注册表', `${claims.length} 条`, `
    <table class="pn-table">
      <thead><tr><th style="width:18%">ID</th><th style="width:22%">状态</th><th>摘要</th></tr></thead>
      <tbody>${rows}</tbody>
    </table>
  `);
}

function forensicSection(graph) {
  const forensic = graph.forensic || (graph.committee && graph.committee.audit && graph.committee.audit.forensic) || null;
  const audit = (graph.committee && graph.committee.audit) || null;
  if (!forensic && !audit) return '';
  const rows = [];

  if (forensic) {
    const passed = Boolean(forensic.passed);
    rows.push(`<div class="pn-row"><span class="pn-k">0-Token Gate</span><span class="pn-v ${passed ? 'is-ok' : 'is-bad'}">${passed ? '通过' : '未通过'}${forensic.deterministicTestFailure ? ' · 确定性测试失败' : ''}</span></div>`);
    rows.push(`<div class="pn-row"><span class="pn-k">检查时间</span><span class="pn-v is-mono">${esc(fmtDateTime(forensic.checkedAt))}</span></div>`);
    if (forensic.baseCommit) rows.push(`<div class="pn-row"><span class="pn-k">baseCommit</span><span class="pn-v is-mono">${esc(truncate(forensic.baseCommit, 12))}</span></div>`);
    rows.push(`<div class="pn-row"><span class="pn-k">git / 变更文件</span><span class="pn-v is-mono">${forensic.gitAvailable ? 'git ok' : 'git 不可用'} · ${asArray(forensic.changedFiles).length} 个</span></div>`);

    const violations = asArray(forensic.scopeViolations);
    if (violations.length) {
      rows.push('<div class="as-section-title">写域越界</div>');
      rows.push(`<ul class="pn-list">${violations.map((item) => `<li class="pn-li is-bad"><span class="pn-li-i">✕</span><span class="pn-li-t">${esc(typeof item === 'string' ? item : JSON.stringify(item))}</span></li>`).join('')}</ul>`);
    }
    const cheats = asArray(forensic.cheatSignals);
    if (cheats.length) {
      rows.push('<div class="as-section-title">作弊信号</div>');
      rows.push(`<ul class="pn-list">${cheats.map((item) => `<li class="pn-li is-bad"><span class="pn-li-i">⚠</span><span class="pn-li-t">${esc(typeof item === 'string' ? item : JSON.stringify(item))}</span></li>`).join('')}</ul>`);
    }
    const commands = asArray(forensic.commandResults);
    if (commands.length) {
      rows.push('<div class="as-section-title">验证命令</div>');
      rows.push(`<ul class="pn-list">${commands.map((item) => `<li class="pn-li ${item.ok ? 'is-ok' : 'is-bad'}"><span class="pn-li-i">${item.ok ? '✓' : '✕'}</span><span class="pn-li-t">${esc(truncate(item.command || '—', 80))} <span class="pn-v is-mono">exit ${esc(item.exitCode == null ? '?' : item.exitCode)}</span></span></li>`).join('')}</ul>`);
    }
  } else {
    rows.push('<div class="pn-empty">尚未运行 0-Token 程序取证门。</div>');
  }

  if (audit) {
    rows.push('<div class="as-section-title">零上下文独立审计</div>');
    const report = audit.report || {};
    const verdict = String(report.verdict || '').toUpperCase();
    const cls = verdict === 'CONFIRMED' ? 'is-ok' : verdict === 'REJECTED' ? 'is-bad' : verdict === 'SUSPECT' ? 'is-warn' : '';
    rows.push(`<div class="pn-row"><span class="pn-k">档位 / 轮次</span><span class="pn-v is-mono">${esc(audit.profile || '—')} · R${esc(audit.round == null ? '—' : audit.round)}</span></div>`);
    rows.push(`<div class="pn-row"><span class="pn-k">结论</span><span class="pn-v ${cls}">${esc(verdict || '审计中/未提交')}</span></div>`);
    if (audit.auditorName) rows.push(`<div class="pn-row"><span class="pn-k">审计员</span><span class="pn-v is-mono">${esc(audit.auditorName)}</span></div>`);
    if (report.summary) rows.push(`<div class="pn-row"><span class="pn-k">摘要</span><span class="pn-v" title="${esc(report.summary)}">${esc(truncate(report.summary, 120))}</span></div>`);
    if (audit.reworkCount) rows.push(`<div class="pn-row"><span class="pn-k">返工次数</span><span class="pn-v is-warn">${esc(audit.reworkCount)}</span></div>`);
    const findings = asArray(report.findings);
    if (findings.length) {
      rows.push(`<ul class="pn-list">${findings.map((item) => `<li class="pn-li"><span class="pn-li-i">·</span><span class="pn-li-t">${esc(typeof item === 'string' ? item : JSON.stringify(item))}</span></li>`).join('')}</ul>`);
    }
    const repro = asArray(report.reproCommands);
    if (repro.length) {
      rows.push(`<pre class="as-pre">${esc(repro.join('\n'))}</pre>`);
    }
  }

  return section('0-Token 取证 / 零上下文审计', forensic ? (forensic.passed ? 'GATE PASS' : 'GATE FAIL') : 'NO RUN', rows.join(''));
}

function attentionsSection(graph) {
  const attentions = asArray(graph.attentions);
  const unacked = attentions.filter((item) => item && !item.acked);
  if (attentions.length === 0) {
    return section('未消告警', '0', '<div class="pn-empty">没有未消告警。</div>');
  }
  const list = attentions.slice(-6).reverse();
  return section('未消告警', `${unacked.length} open`, `
    <ul class="pn-list">
      ${list.map((item) => `<li class="pn-li ${item.acked ? '' : 'is-warn'}"><span class="pn-li-i">${esc(item.kind || 'alert')}</span><span class="pn-li-t">${esc(item.summary || '（封轮期仅显示元数据）')}${item.agent ? ` · ${esc(item.agent)}` : ''}</span></li>`).join('')}
    </ul>
  `);
}

function boardSection(graph, selectedChannel, onSelectChannel) {
  const board = asArray(graph.board);
  const sealedEntries = board.filter((entry) => !entry || !entry.text).length;
  const channels = [...new Set(board.map((entry) => entry && entry.channel).filter(Boolean))].map(String);
  const active = selectedChannel && selectedChannel !== 'all' ? selectedChannel : 'all';
  const filtered = board
    .filter((entry) => active === 'all' || String(entry.channel) === active)
    .slice()
    .reverse();

  const filters = ['all', ...channels].map((channel) => `
    <button type="button" class="pn-filter${active === channel ? ' is-active' : ''}" data-board-channel="${esc(channel)}">${channel === 'all' ? '全部' : esc(channel)}</button>
  `).join('');

  const entries = filtered.slice(0, 120).map((entry) => {
    const seq = entry.seq == null ? '—' : entry.seq;
    const kind = entry.kind ? String(entry.kind) : '';
    const agent = entry.agent ? String(entry.agent) : '';
    const hasText = Boolean(entry.text);
    return `
      <div class="pn-entry${hasText ? '' : ' is-sealed'}">
        <div class="pn-entry-head">
          <span class="pn-entry-seq">#${esc(seq)}</span>
          <span>${esc(fmtTime(entry.at))}</span>
          ${entry.channel ? `<span class="cm-pill is-mono">${esc(entry.channel)}</span>` : ''}
          ${kind ? `<span class="cm-pill">${esc(kind)}</span>` : ''}
          ${agent ? `<span class="pn-entry-meta">${esc(agent)}${entry.mentionsCount ? ` · @${esc(entry.mentionsCount)}` : ''}</span>` : '<span class="pn-entry-meta"></span>'}
        </div>
        <div class="pn-entry-text">${esc(hasText ? truncate(entry.text, 240) : '封轮期仅显示元数据（正文密封）')}</div>
      </div>
    `;
  }).join('');

  return section('board.jsonl 实时流水', `${filtered.length} 条${sealedEntries ? ` · ${sealedEntries} 条密封` : ''}`, `
    <div class="pn-filters">${filters}</div>
    <div class="pn-board" data-board-list>${entries || '<div class="pn-empty">暂无流水。</div>'}</div>
  `);
}

function expertReportsSection(graph) {
  const committee = graph && graph.committee;
  if (!committee || !committee.identityRevealed) return '';
  const members = asArray(committee.members);
  const memberById = new Map(members.filter((m) => m && m.id).map((m) => [String(m.id), m]));
  const del = graph.deliberation || null;
  const rawReports = (del && del.finalReports && Object.keys(del.finalReports).length)
    ? del.finalReports
    : ((del && del.reports) || {});
  const entries = Object.entries(rawReports || {});
  const hasExpertMembers = members.some((m) => m && (m.expertId || m.expertName || (Array.isArray(m.resolvedSkillNames) && m.resolvedSkillNames.length)));
  const hasRichReports = entries.some(([, rep]) => rep && (
    (Array.isArray(rep.findings) && rep.findings.length > 0)
    || (Number(rep.reportBodyChars) || 0) > 0
    || rep.expertId
    || rep.expertName
  ));
  if (!entries.length && !hasExpertMembers) return '';
  if (!hasExpertMembers && !hasRichReports) return '';

  const rows = (entries.length ? entries : members.map((m) => [m.id, null])).map(([mid, rep]) => {
    const m = memberById.get(String(mid)) || {};
    const expertLabel = (rep && rep.expertName) || m.expertName || m.role || '通用委员';
    const skills = asArray(m.resolvedSkillNames);
    const fs = (rep && rep.findingsSummary) || { total: asArray(rep && rep.findings).length, critical: 0, high: 0, medium: 0, low: 0, info: 0 };
    const badges = [];
    if (fs.critical) badges.push(`<span class="cm-pill is-bad">C:${esc(fs.critical)}</span>`);
    if (fs.high) badges.push(`<span class="cm-pill is-bad">H:${esc(fs.high)}</span>`);
    if (fs.medium) badges.push(`<span class="cm-pill is-warn">M:${esc(fs.medium)}</span>`);
    if (fs.low || fs.info) badges.push(`<span class="cm-pill is-ice">L:${esc((fs.low || 0) + (fs.info || 0))}</span>`);
    const chars = Number(rep && rep.reportBodyChars) || 0;
    const actionBtn = rep
      ? `<button type="button" class="pn-filter" data-expert-report="${esc(mid)}">查看报告${chars ? ` (${esc(chars)}字)` : ''}</button>`
      : '<span class="pn-empty">—</span>';
    return `<tr>
      <td><div class="is-mono">${esc(truncate(mid, 18))}</div><div class="pn-k">${esc(truncate(expertLabel, 22))}${skills.length ? ` · ${esc(truncate(skills.join(','), 20))}` : ''}</div></td>
      <td>${rep ? `<span class="cm-pill">${esc(rep.vote || '—')}</span>` : '—'}</td>
      <td>${badges.length ? badges.join(' ') : `<span class="pn-k">${fs.total ? `${fs.total} 条` : '0 条'}</span>`}</td>
      <td>${actionBtn}</td>
    </tr>`;
  }).join('');

  return section('AI 专家评审与结构化发现', `${entries.length || members.length} 位`, `
    <table class="pn-table">
      <thead><tr><th>委员 / 专家视角</th><th style="width:16%">票型</th><th style="width:24%">findings</th><th style="width:22%">详情</th></tr></thead>
      <tbody>${rows}</tbody>
    </table>
  `);
}

export function createPanelsView(options = {}) {
  const bus = options.bus || { emit() {} };
  const root = document.createElement('div');
  root.className = 'pn-root';
  let lastGraph = null;
  let selectedChannel = 'all';

  function render(graph) {
    if (!graph) {
      root.innerHTML = '<div class="cm-empty">等待委员会图数据…</div>';
      return;
    }
    lastGraph = graph;
    const phase = String((graph.committee && graph.committee.phase) || '—');
    const sealed = Boolean(graph.committee && graph.committee.sealed);
    const mode = (graph.committee && graph.committee.deliberationMode) || '—';
    const profile = (graph.committee && graph.committee.acceptanceProfile) || '—';

    const summary = `
      <div class="pn-sec">
        <div class="pn-sec-head">
          <span class="pn-sec-title">阶段概览</span>
          <span class="pn-sec-sub">${esc(phase)}</span>
        </div>
        <div class="pn-row"><span class="pn-k">审议模式</span><span class="pn-v is-mono">${esc(mode)}</span></div>
        <div class="pn-row"><span class="pn-k">验收档位</span><span class="pn-v is-mono">${esc(profile)}</span></div>
        <div class="pn-row"><span class="pn-k">密封</span><span class="pn-v ${sealed ? 'is-warn' : 'is-ok'}">${sealed ? 'SEALED（票面/发言已脱敏）' : '已公开 / 身份可见'}</span></div>
        <div class="pn-row"><span class="pn-k">更新时间</span><span class="pn-v is-mono">${esc(fmtTime(graph.generatedAt))}</span></div>
      </div>
    `;

    const sections = [summary];
    const sealedMarkup = sealedSection(graph);
    if (sealedMarkup) sections.push(sealedMarkup);
    const expertMarkup = expertReportsSection(graph);
    if (expertMarkup) sections.push(expertMarkup);
    const claimsMarkup = claimsSection(graph);
    if (claimsMarkup) sections.push(claimsMarkup);
    const faMarkup = finalAnalysisSection(graph);
    if (faMarkup) sections.push(faMarkup);
    const forensicMarkup = forensicSection(graph);
    if (forensicMarkup) sections.push(forensicMarkup);
    sections.push(attentionsSection(graph));

    const board = boardSection(graph, selectedChannel, (channel) => {
      selectedChannel = channel;
      if (lastGraph) render(lastGraph);
    });

    root.innerHTML = `<div class="pn-grid">${sections.join('')}</div>${board}`;
  }

  function handleClick(event) {
    const reportBtn = event.target && event.target.closest ? event.target.closest('[data-expert-report]') : null;
    if (reportBtn && lastGraph && lastGraph.committee) {
      const memberId = reportBtn.getAttribute('data-expert-report') || '';
      const del = lastGraph.deliberation || {};
      const pool = (del.finalReports && Object.keys(del.finalReports).length) ? del.finalReports : (del.reports || {});
      const rep = pool[memberId] || null;
      const member = asArray(lastGraph.committee.members).find((m) => String(m.id) === String(memberId)) || {};
      if (rep) {
        bus.emit('open', {
          kind: 'expert-report',
          committeeId: lastGraph.committee.committeeId,
          memberId,
          report: {
            ...rep,
            memberId,
            alias: member.alias || rep.alias || null,
            role: member.role || null,
            host: member.reviewHost || member.host || null,
            model: member.reviewModel || member.model || null,
            resolvedSkillNames: member.resolvedSkillNames || [],
          },
        });
      }
      return;
    }
    const target = event.target && event.target.closest ? event.target.closest('[data-board-channel]') : null;
    if (!target) return;
    selectedChannel = target.getAttribute('data-board-channel') || 'all';
    if (lastGraph) render(lastGraph);
  }

  root.addEventListener('click', handleClick);

  return {
    el: root,
    render,
    setFocus() {
      /* 面板不参与跨区高亮，保留统一接口 */
    },
    getSelectedChannel() {
      return selectedChannel;
    },
    destroy() {
      root.removeEventListener('click', handleClick);
      root.remove();
      lastGraph = null;
    },
  };
}
