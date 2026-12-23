import { createProofSupportIndex } from './echo-proof.mjs';

const VALID = new Set(['active', 'proposed', 'withdrawn', 'unresolved']);

const WITHDRAWN_PREFIX_RE = /^(?:撤回|撤销|废止|已废止|废弃|取消|(?:withdrawn|revoked|cancelled)\b)/i;
const PROPOSED_PREFIX_RE = /^(?:拟|提议|建议|待确认|草案|暂定|计划|(?:proposed|draft|pending|tentative)\b)/i;
const UNRESOLVED_PREFIX_RE = /^(?:未决|待定|存疑|冲突|(?:unresolved|disputed|tbd)\b)/i;
const PLAN_PREFIX_RE = /^(?:计划|拟|打算|准备|(?:plan|planned|draft)\b)/i;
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

function readingKindOf(row, status) {
  const raw = String(row?.value ?? row?.text ?? '').trim();
  if (status === 'withdrawn') return 'withdrawal';
  if (status === 'unresolved') return 'dispute';
  if (status === 'proposed') return PLAN_PREFIX_RE.test(raw) ? 'plan' : 'proposal';
  return 'assertion';
}

function extractExplicitConditions(group) {
  const pickLast = (keys) => {
    for (let i = group.length - 1; i >= 0; i--) {
      const r = group[i];
      if (!r || typeof r !== 'object') continue;
      for (const k of keys) {
        if (r[k] != null && String(r[k]).trim() !== '') return r[k];
      }
      if (r.conditions && typeof r.conditions === 'object') {
        for (const k of keys) {
          if (r.conditions[k] != null && String(r.conditions[k]).trim() !== '') return r.conditions[k];
        }
      }
    }
    return null;
  };
  return {
    scope: pickLast(['scope']),
    audience: pickLast(['audience']),
    scene: pickLast(['scene']),
    validFrom: pickLast(['validFrom', 'valid_from', 'effective']),
    validUntil: pickLast(['validUntil', 'valid_until', 'expires']),
    version: pickLast(['version']),
    network: pickLast(['network']),
  };
}

function buildTopicProofLayer(name, group, withdrawnRoots = []) {
  const alternatives = [];
  for (const r of group) {
    if (!r || r.status !== 'active') continue;
    if (Array.isArray(r.proofAlternatives) && r.proofAlternatives.length) {
      for (const alt of r.proofAlternatives) {
        const clean = Array.isArray(alt) ? alt.map((x) => String(x || '').trim()).filter(Boolean) : [];
        if (clean.length) alternatives.push(clean);
      }
    } else if (Array.isArray(r.proofRoots) && r.proofRoots.length) {
      const clean = r.proofRoots.map((x) => String(x || '').trim()).filter(Boolean);
      if (clean.length) alternatives.push(clean);
    } else {
      const ptrs = rowPointers(r);
      const fallback = ptrs.length ? [ptrs[0]] : (r.rowId != null ? ['墨:' + Number(r.rowId)] : []);
      if (fallback.length) alternatives.push(fallback);
    }
  }
  const withdrawnClean = [...new Set((Array.isArray(withdrawnRoots) ? withdrawnRoots : []).map((x) => String(x || '').trim()).filter(Boolean))];
  if (!alternatives.length) {
    return {
      hasProofIndex: false,
      survivingProofs: [],
      invalidatedRoots: withdrawnClean,
      proofStatus: 'none',
    };
  }
  try {
    const idx = createProofSupportIndex({ [name]: alternatives });
    const invalidated = [];
    let lastStatus = 'supported';
    for (const root of withdrawnClean) {
      const transitions = idx.invalidate(root);
      if (Object.hasOwn(transitions, name)) {
        invalidated.push(root);
        lastStatus = transitions[name];
      }
    }
    const survivingProofs = idx.surviving(name);
    return {
      hasProofIndex: true,
      survivingProofs,
      invalidatedRoots: invalidated,
      proofStatus: survivingProofs.length === 0 ? 'review' : (invalidated.length > 0 ? lastStatus : 'supported'),
    };
  } catch {
    return {
      hasProofIndex: false,
      survivingProofs: [],
      invalidatedRoots: withdrawnClean,
      proofStatus: 'review',
    };
  }
}

function deriveUsageDecision(state, pointerCount, proofStatus) {
  if (proofStatus === 'review') {
    return { action: 'review', reason: 'proof-invalidated' };
  }
  if (state === 'conflict') {
    return pointerCount >= 2
      ? { action: 'contrast', reason: 'conflicting-live-values' }
      : { action: 'review', reason: 'conflict-needs-independent-originals' };
  }
  if (state === 'unresolved') return { action: 'review', reason: 'unresolved' };
  if (state === 'withdrawn') return { action: 'quiet', reason: 'withdrawn' };
  if (state === 'proposed') return { action: 'review', reason: 'proposed-not-active' };
  return { action: 'single', reason: 'active-supported' };
}

// Read-only projection of authorized ledger rows. Conflicting live values stay unresolved.
export function projectTopicCard(rows, { authorized = false, topic = null, withdrawnRoots = [] } = {}) {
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
    const originals = [];
    const readings = [];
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
      originals.push({
        ...(r.rowId != null ? { rowId: Number(r.rowId) } : {}),
        ptr: r.ptr ?? ptrs[0] ?? null,
        ref: r.ref ?? ptrs[0] ?? null,
        t: r.t ?? null,
        pointers: ptrs,
      });
      readings.push({
        kind: readingKindOf(r, st),
        status: st,
        value: val,
        ptr: r.ptr ?? ptrs[0] ?? null,
      });
    }
    const proofLayer = buildTopicProofLayer(name, group, withdrawnRoots);
    const values = new Set(group.filter((r) => ['active', 'proposed'].includes(r.status)).map((r) => String(r.value ?? r.text ?? '')));
    const conflict = values.size > 1 || group.some((r) => r.status === 'unresolved');
    const statuses = group.map((r) => (VALID.has(r.status) ? r.status : 'unresolved'));
    let state = conflict ? 'conflict' : statuses.at(-1) ?? 'unresolved';
    // Codex Issue 07 §8: if all positive proofs of an active claim are invalidated,
    // pause as unresolved instead of reviving a retired assertion or pretending active.
    if (state === 'active' && proofLayer.hasProofIndex && proofLayer.proofStatus === 'review') {
      state = 'unresolved';
    }
    if (Object.prototype.hasOwnProperty.call(counts, state)) counts[state] += 1;
    const conditions = extractExplicitConditions(group);
    const usageDecision = deriveUsageDecision(state, pointerSet.size, proofLayer.proofStatus);
    items.push({
      topic: name,
      state,
      values: [...values],
      pointers: [...pointerSet],
      byStatus,
      layers: {
        originals,
        readings,
        conditions,
        rule: {
          state,
          survivingProofs: proofLayer.survivingProofs,
          invalidatedRoots: proofLayer.invalidatedRoots,
          proofStatus: proofLayer.proofStatus,
        },
        usageDecision,
      },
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
    ...(row.scope != null ? { scope: row.scope } : {}),
    ...(row.audience != null ? { audience: row.audience } : {}),
    ...(row.scene != null ? { scene: row.scene } : {}),
    ...(row.version != null ? { version: row.version } : {}),
    ...(row.network != null ? { network: row.network } : {}),
    ...(row.conditions && typeof row.conditions === 'object' ? { conditions: row.conditions } : {}),
    ...(Array.isArray(row.proofRoots) ? { proofRoots: row.proofRoots } : {}),
    ...(Array.isArray(row.proofAlternatives) ? { proofAlternatives: row.proofAlternatives } : {}),
  };
}

export function buildTopicCardFromLedger(ledgerRows, { authorized = false, topic = null, supersededMap = null, withdrawnRoots = [] } = {}) {
  if (!authorized) return projectTopicCard([], { authorized: false, topic });
  const topicFilter = topic == null || String(topic).trim() === '' ? null : String(topic).trim();
  const mapped = [];
  for (const row of (Array.isArray(ledgerRows) ? ledgerRows : [])) {
    const item = classifyLedgerRowForTopicCard(row, { supersededSet: supersededMap, topicFilter });
    if (item) mapped.push(item);
  }
  return projectTopicCard(mapped, { authorized: true, topic: topicFilter, withdrawnRoots });
}
