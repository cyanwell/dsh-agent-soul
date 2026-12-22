const VALID = new Set(['active', 'proposed', 'withdrawn', 'unresolved']);

const WITHDRAWN_PREFIX_RE = /^(?:撤回|撤销|废止|已废止|废弃|取消|(?:withdrawn|revoked|cancelled)\b)/i;
const PROPOSED_PREFIX_RE = /^(?:拟|提议|建议|待确认|草案|暂定|计划|(?:proposed|draft|pending|tentative)\b)/i;
const UNRESOLVED_PREFIX_RE = /^(?:未决|待定|存疑|冲突|(?:unresolved|disputed|tbd)\b)/i;
const TOPIC_BRACKET_RE = /^(?:【([^】\r\n]{1,32})】|\[([^\]\r\n]{1,32})\])\s*(.+)$/u;
const TOPIC_COLON_RE = /^([^\s:：\r\n]{1,32})\s*[:：]\s*(.+)$/u;
const NON_TOPIC_SCHEME_RE = /^(?:https?|ftp|file|log|v4log|idx|session|echo|墨|mo|ledger)$/i;

function rowPointers(row) {
  const out = [];
  const push = (p) => {
    const s = typeof p === 'string' ? p.trim() : '';
    if (s && !out.includes(s)) out.push(s);
  };
  if (Array.isArray(row?.pointers)) {
    for (const p of row.pointers) push(p);
  }
  push(row?.ref);
  push(row?.ptr);
  return out;
}

// Read-only projection of authorized ledger rows. Conflicting live values stay unresolved.
export function projectTopicCard(rows, { authorized = false, topic = null } = {}) {
  if (!authorized) return { ok: false, code: 'AUTH_REQUIRED', items: [] };
  const topicFilter = topic == null || String(topic).trim() === '' ? null : String(topic).trim();
  const selected = (Array.isArray(rows) ? rows : []).filter((r) => {
    if (!r) return false;
    if (!topicFilter) return true;
    const key = String(r.topic ?? r.subject ?? '');
    return key === topicFilter;
  });
  const groups = new Map();
  for (const row of selected) {
    const key = String(row.topic ?? row.subject ?? '');
    if (!key) continue;
    if (!groups.has(key)) groups.set(key, []);
    groups.get(key).push(row);
  }
  const items = [];
  const counts = { active: 0, proposed: 0, withdrawn: 0, unresolved: 0, conflict: 0 };
  for (const [name, group] of groups) {
    const byStatus = { active: [], proposed: [], withdrawn: [], unresolved: [] };
    const pointerSet = new Set();
    for (const r of group) {
      const st = VALID.has(r.status) ? r.status : 'unresolved';
      const val = String(r.value ?? r.text ?? '');
      const ptrs = rowPointers(r);
      for (const p of ptrs) pointerSet.add(p);
      byStatus[st].push({
        value: val,
        ...(r.rowId != null ? { rowId: Number(r.rowId) } : {}),
        ...(r.t != null ? { t: r.t } : {}),
        pointers: ptrs,
      });
    }
    const values = new Set(group.filter(r => ['active', 'proposed'].includes(r.status)).map(r => String(r.value ?? r.text ?? '')));
    const conflict = values.size > 1 || group.some(r => r.status === 'unresolved');
    const statuses = group.map(r => VALID.has(r.status) ? r.status : 'unresolved');
    const state = conflict ? 'conflict' : statuses.at(-1) ?? 'unresolved';
    if (Object.prototype.hasOwnProperty.call(counts, state)) counts[state] += 1;
    items.push({
      topic: name,
      state,
      values: [...values],
      pointers: [...pointerSet],
      byStatus,
    });
  }
  return { ok: true, source: 'mo_ledger', readOnly: true, counts, items };
}

export function classifyLedgerRowForTopicCard(row, { supersededSet = null, topicFilter = null } = {}) {
  if (!row || typeof row !== 'object') return null;
  const rowId = row.rowId != null ? Number(row.rowId) : (row.row_id != null ? Number(row.row_id) : null);
  const rawText = String(row.text ?? row.value ?? '').trim();
  if (!rawText) return null;

  let topic = row.topic ? String(row.topic).trim() : (row.subject ? String(row.subject).trim() : '');
  let value = rawText;
  if (!topic) {
    const bm = TOPIC_BRACKET_RE.exec(rawText);
    if (bm) {
      topic = (bm[1] || bm[2] || '').trim();
      value = bm[3].trim();
    } else {
      const cm = TOPIC_COLON_RE.exec(rawText);
      if (cm && !NON_TOPIC_SCHEME_RE.test(cm[1].trim())) {
        topic = cm[1].trim();
        value = cm[2].trim();
      }
    }
  }
  if (!topic && topicFilter && rawText.toLowerCase().includes(String(topicFilter).toLowerCase())) {
    topic = String(topicFilter).trim();
  }
  if (!topic) {
    topic = String(row.type || 'general').trim() || 'general';
  }

  let status = VALID.has(row.status) ? row.status : null;
  if (!status) {
    const isSuperseded = Boolean(
      row.superseded === true
      || (supersededSet && rowId != null && (supersededSet instanceof Map ? supersededSet.has(rowId) : supersededSet.has(rowId))),
    );
    if (isSuperseded || row.type === 'shelved' || row.type === 'loss' || WITHDRAWN_PREFIX_RE.test(rawText) || WITHDRAWN_PREFIX_RE.test(value)) {
      status = 'withdrawn';
    } else if (PROPOSED_PREFIX_RE.test(rawText) || PROPOSED_PREFIX_RE.test(value)) {
      status = 'proposed';
    } else if (UNRESOLVED_PREFIX_RE.test(rawText) || UNRESOLVED_PREFIX_RE.test(value)) {
      status = 'unresolved';
    } else {
      status = 'active';
    }
  }

  const pointers = [];
  if (row.ref && String(row.ref).trim()) pointers.push(String(row.ref).trim());
  if (rowId != null && Number.isSafeInteger(rowId) && rowId > 0) pointers.push('墨:' + rowId);
  if (row.ptr && String(row.ptr).trim() && !pointers.includes(String(row.ptr).trim())) {
    pointers.push(String(row.ptr).trim());
  }

  return {
    topic,
    value,
    status,
    rowId,
    t: row.t ?? null,
    ref: pointers[0] ?? null,
    ptr: rowId != null ? ('墨:' + rowId) : (pointers[0] ?? null),
    pointers,
  };
}

export function buildTopicCardFromLedger(ledgerRows, { authorized = false, topic = null, supersededMap = null } = {}) {
  if (!authorized) return projectTopicCard([], { authorized: false, topic });
  const topicFilter = topic == null || String(topic).trim() === '' ? null : String(topic).trim();
  const mapped = [];
  for (const row of (Array.isArray(ledgerRows) ? ledgerRows : [])) {
    const item = classifyLedgerRowForTopicCard(row, { supersededSet: supersededMap, topicFilter });
    if (item) mapped.push(item);
  }
  return projectTopicCard(mapped, { authorized: true, topic: topicFilter });
}
