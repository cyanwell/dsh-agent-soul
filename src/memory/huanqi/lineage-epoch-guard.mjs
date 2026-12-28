// src/memory/huanqi/lineage-epoch-guard.mjs
// Pure leaf module for Huanqi transitive derivation lineage gating (Theorem 5)
// and compaction epoch deduplication state machine (Theorem 6).
// Zero external dependencies; only imports node:crypto. No back-imports.

import { createHash } from 'node:crypto';

export function sha256RawBytes(text) {
  return createHash('sha256').update(String(text), 'utf8').digest('hex');
}

export function sha256LfHex(text) {
  return createHash('sha256').update(String(text).replace(/\r\n/g, '\n'), 'utf8').digest('hex');
}

function deepFreeze(value, seen = new WeakSet()) {
  if (value === null || typeof value !== 'object') return value;
  if (seen.has(value)) return value;
  seen.add(value);
  if (Array.isArray(value)) {
    for (let i = 0; i < value.length; i += 1) {
      deepFreeze(value[i], seen);
    }
  } else {
    for (const k of Object.keys(value)) {
      deepFreeze(value[k], seen);
    }
  }
  return Object.freeze(value);
}

function freezeResult(obj) {
  const out = structuredClone(obj);
  Object.defineProperty(out, 'grantsPermission', {
    value: false,
    writable: false,
    enumerable: true,
    configurable: false,
  });
  return deepFreeze(out);
}

const ARRAY_READ_METHODS = new Set([
  'forEach', 'map', 'filter', 'find', 'findIndex', 'findLast', 'findLastIndex',
  'some', 'every', 'reduce', 'reduceRight', 'slice', 'at', 'includes',
  'indexOf', 'lastIndexOf', 'entries', 'keys', 'values', 'join', 'flat', 'flatMap',
  'concat', 'toReversed', 'toSorted', 'toSpliced', 'with', 'toString', 'toLocaleString',
]);

/**
 * Proxy wrapper counting ALL storage reads including length, index access, Symbol.iterator,
 * ownKeys (Object.keys / for..in / Reflect.ownKeys), and native Array read/iteration methods.
 */
export function createCountReadsProxy(items) {
  let reads = 0;
  const proxy = new Proxy(items, {
    get(target, prop, receiver) {
      if (prop === 'readCount') return () => reads;
      if (prop === 'resetReadCount') return () => { reads = 0; };
      if (prop === 'length') {
        reads += 1;
        return Reflect.get(target, prop, target);
      }
      if (prop === Symbol.iterator) {
        return function countIter() {
          reads += 1;
          return Array.prototype[Symbol.iterator].call(target);
        };
      }
      if (typeof prop === 'string' && /^\d+$/.test(prop)) {
        reads += 1;
        return Reflect.get(target, prop, target);
      }
      if (typeof prop === 'string' && ARRAY_READ_METHODS.has(prop)) {
        return function countMethod(...args) {
          reads += 1;
          return Array.prototype[prop].apply(target, args);
        };
      }
      const val = Reflect.get(target, prop, receiver);
      return typeof val === 'function' ? val.bind(target) : val;
    },
    ownKeys(target) {
      reads += 1;
      return Reflect.ownKeys(target);
    },
  });
  return proxy;
}

/**
 * Theorem 5: Transitive Derivation Lineage Verification + Single-Read Snapshot Reassembly.
 * Every scalar field (scope, id, key, source, start, end, state, count, pending) and
 * parts/parents arrays are read exactly once into local variables to eliminate TOCTOU.
 */
export function verifyDerivationLineage(records, targetKey, opts = {}) {
  const { enabled = false, scope, at, budget = 512 } = opts || {};
  if (enabled !== true) {
    return freezeResult({ status: 'disabled', text: '', citations: [], pending: false });
  }
  const cleanScope = typeof scope === 'string' ? scope.trim() : '';
  const cleanTargetKey = typeof targetKey === 'string' ? targetKey.trim() : '';
  if (
    !cleanScope
    || !cleanTargetKey
    || !Number.isSafeInteger(at)
    || !Number.isSafeInteger(budget) || budget < 0
    || !records || typeof records[Symbol.iterator] !== 'function'
  ) {
    return freezeResult({ status: 'denied', text: '', citations: [], pending: false });
  }

  const byId = new Map();
  const headsByKey = new Map();

  for (const row of records) {
    if (!row || typeof row !== 'object') {
      return freezeResult({ status: 'invalid', text: '', citations: [], pending: false });
    }
    // Single-read snapshot of ALL scalar fields and parts/parents to prevent TOCTOU getter mutation.
    const rawScope = row.scope;
    if (typeof rawScope !== 'string' || rawScope.trim() !== cleanScope) continue;
    const rawId = row.id;
    const rawKey = row.key;
    const rawSource = row.source;
    const rawStart = row.start;
    const rawEnd = row.end;
    const rawState = row.state;
    const rawCount = row.count;
    const rawPending = row.pending;
    const rawParts = row.parts;
    const rawParents = row.parents;

    const id = typeof rawId === 'string' ? rawId.trim() : '';
    const key = typeof rawKey === 'string' ? rawKey.trim() : '';
    if (
      !id || byId.has(id)
      || !key
      || !Number.isSafeInteger(rawStart)
      || (rawEnd !== null && rawEnd !== undefined && (!Number.isSafeInteger(rawEnd) || rawEnd <= rawStart))
    ) {
      return freezeResult({ status: 'invalid', text: '', citations: [], pending: false });
    }

    let partsSnapshot = null;
    if (Array.isArray(rawParts)) {
      const partsLen = rawParts.length;
      partsSnapshot = [];
      for (let i = 0; i < partsLen; i += 1) {
        if (!(i in rawParts)) {
          partsSnapshot = null;
          break;
        }
        const entry = rawParts[i];
        if (!Array.isArray(entry) || entry.length !== 2) {
          partsSnapshot = null;
          break;
        }
        partsSnapshot.push([entry[0], entry[1]]);
      }
    }

    const parentsVal = rawParents ?? [];
    let parentsSnapshot = null;
    if (Array.isArray(parentsVal)) {
      const parentsLen = parentsVal.length;
      parentsSnapshot = [];
      for (let i = 0; i < parentsLen; i += 1) {
        if (!(i in parentsVal)) {
          parentsSnapshot = null;
          break;
        }
        parentsSnapshot.push(parentsVal[i]);
      }
    }

    const snap = {
      id,
      key,
      source: typeof rawSource === 'string' ? rawSource.trim() : '',
      parts: partsSnapshot,
      count: rawCount,
      start: rawStart,
      end: rawEnd ?? null,
      state: rawState,
      parents: parentsSnapshot,
      pending: rawPending === true,
    };
    byId.set(id, snap);
    if (snap.start <= at) {
      if (!headsByKey.has(key)) headsByKey.set(key, []);
      headsByKey.get(key).push(snap);
    }
  }

  for (const [k, list] of headsByKey.entries()) {
    let maxStart = -Infinity;
    for (const r of list) {
      if (r.start > maxStart) maxStart = r.start;
    }
    headsByKey.set(k, list.filter((r) => r.start === maxStart));
  }

  function localCheck(snap) {
    const headList = headsByKey.get(snap.key) ?? [];
    if (headList.length !== 1 || headList[0] !== snap) return 'conflict';
    if (snap.state !== 'active') return 'inactive';
    if (snap.end !== null && at >= snap.end) return 'inactive';
    if (!snap.source) return 'unsourced';
    if (snap.parents === null) return 'invalid';
    if (!Number.isSafeInteger(snap.count) || snap.count <= 0 || !Array.isArray(snap.parts) || snap.parts.length !== snap.count) {
      return 'incomplete';
    }
    const seenIdx = new Set();
    for (const [idx, frag] of snap.parts) {
      if (!Number.isSafeInteger(idx) || idx < 0 || idx >= snap.count || seenIdx.has(idx)) return 'incomplete';
      if (typeof frag !== 'string' || frag.trim().length === 0) return 'incomplete';
      seenIdx.add(idx);
    }
    if (seenIdx.size !== snap.count) return 'incomplete';
    return null;
  }

  const targetHeads = headsByKey.get(cleanTargetKey);
  if (!targetHeads || targetHeads.length === 0) {
    return freezeResult({ status: 'unavailable', text: '', citations: [], pending: false });
  }
  if (targetHeads.length > 1) {
    return freezeResult({ status: 'conflict', text: '', citations: [], pending: targetHeads.some((r) => r.pending) });
  }
  const target = targetHeads[0];
  let pendingFlag = target.pending;

  // Iterative DFS over snapshot graph (full-chain pending OR propagation).
  const onStack = new Set();
  const verified = new Set();
  const refs = new Set();
  const stack = [[target.id, false]];

  while (stack.length > 0) {
    const [rid, exiting] = stack.pop();
    if (exiting) {
      onStack.delete(rid);
      verified.add(rid);
      continue;
    }
    if (verified.has(rid)) continue;
    if (onStack.has(rid)) {
      return freezeResult({ status: 'lineage_cycle', text: '', citations: [], pending: pendingFlag });
    }
    if (!byId.has(rid)) {
      return freezeResult({ status: 'lineage_missing', text: '', citations: [], pending: pendingFlag });
    }
    const node = byId.get(rid);
    if (node.pending) pendingFlag = true;
    const localErr = localCheck(node);
    if (localErr !== null) {
      return freezeResult({
        status: rid === target.id ? localErr : `lineage_${localErr}`,
        text: '',
        citations: [],
        pending: pendingFlag,
      });
    }
    onStack.add(rid);
    refs.add(node.source);
    stack.push([rid, true]);
    for (const pId of node.parents) {
      if (typeof pId !== 'string' || !pId.trim()) {
        return freezeResult({ status: 'lineage_missing', text: '', citations: [], pending: pendingFlag });
      }
      stack.push([pId.trim(), false]);
    }
  }

  // Reassemble strictly from the already-validated target.parts snapshot.
  const orderedParts = [...target.parts].sort((a, b) => a[0] - b[0]);
  const assembled = orderedParts.map(([, s]) => s).join('');
  if (Buffer.byteLength(assembled, 'utf8') > budget) {
    return freezeResult({ status: 'budget', text: '', citations: [], pending: pendingFlag });
  }
  return freezeResult({
    status: 'ok',
    text: assembled,
    citations: [...refs].sort(),
    pending: pendingFlag,
  });
}

function normalizeEntry(entry, label) {
  if (!entry || typeof entry !== 'object') {
    throw new TypeError(`INVALID_EPOCH_ENTRY: ${label} must be an object`);
  }
  if (typeof entry.sourceId !== 'string' || !entry.sourceId.trim()) {
    throw new RangeError(`INVALID_SOURCE_ID: ${label} requires non-empty string sourceId`);
  }
  if (typeof entry.ptr !== 'string' || !entry.ptr.trim()) {
    throw new RangeError(`INVALID_PTR: ${label} requires non-empty string ptr`);
  }
  const normalized={sourceId:entry.sourceId.trim(),ptr:entry.ptr.trim()};
  // Preserve revision and access scope when provided. A legacy pointer by
  // itself can never establish that this exact new revision has been seen.
  for (const field of ['revision','scope','grantEpoch']) {
    if (!Object.hasOwn(entry,field)) continue;
    const value=entry[field];
    if (typeof value==='string' && value.trim()) normalized[field]=value.trim();
    else if (Number.isSafeInteger(value) && value>=0) normalized[field]=value;
    else throw new TypeError('INVALID_EPOCH_ENTRY: '+label+' '+field);
  }
  return normalized;
}

function entryKey(entry, label = 'entry') {
  const norm = normalizeEntry(entry, label);
  return JSON.stringify([norm.sourceId,norm.ptr,norm.revision??null,norm.scope??null,norm.grantEpoch??null]);
}

function setFromEntries(list, label) {
  if (!Array.isArray(list)) throw new TypeError(`INVALID_EPOCH_LIST: ${label}`);
  const map = new Map();
  for (const raw of list) {
    const norm = normalizeEntry(raw, label);
    map.set(entryKey(norm),norm);
  }
  return map;
}

// Denial stays conservative across a re-index or permission epoch. A new
// revision alone cannot revive access. Only an explicit new access decision
// outside this monotone transition can do so.
const originKey = e => JSON.stringify([e.sourceId,e.ptr]);
/**
 * Theorem 6: Necessary-and-sufficient Huanqi Compaction Epoch Transition:
 *   D_{e+1} = D_e ∪ D_new
 *   P_{e+1} = (P_e ∩ H_{e+1}) \ D_{e+1}
 */
export function transitionCompactionEpoch({
  prevPresented = [],
  prevDenied = [],
  nextHotWindow = [],
  newDenied = [],
} = {}) {
  const pPrev = setFromEntries(prevPresented, 'prevPresented');
  const dPrev = setFromEntries(prevDenied, 'prevDenied');
  const hot = setFromEntries(nextHotWindow, 'nextHotWindow');
  const dNew = setFromEntries(newDenied, 'newDenied');

  const dNext = new Map([...dPrev, ...dNew]);
  const pNext = new Map();
  const blocked=new Set([...dNext.values()].map(originKey));
  for (const [k, norm] of pPrev.entries()) {
    if (hot.has(k) && !blocked.has(originKey(norm))) {
      pNext.set(k, norm);
    }
  }
  return {
    nextPresented: [...pNext.values()].sort((a, b) => entryKey(a).localeCompare(entryKey(b))),
    nextDenied: [...dNext.values()].sort((a, b) => entryKey(a).localeCompare(entryKey(b))),
  };
}

/**
 * Exact set-equality verifier for Theorem 6.
 */
export function verifyCompactionTransition({
  prevPresented = [],
  prevDenied = [],
  nextHotWindow = [],
  newDenied = [],
  nextPresented = [],
  nextDenied = [],
} = {}) {
  const pPrev = setFromEntries(prevPresented, 'prevPresented');
  const dPrev = setFromEntries(prevDenied, 'prevDenied');
  const hot = setFromEntries(nextHotWindow, 'nextHotWindow');
  const dNew = setFromEntries(newDenied, 'newDenied');
  const pNext = setFromEntries(nextPresented, 'nextPresented');
  const dNext = setFromEntries(nextDenied, 'nextDenied');

  const expectedD = new Set([...dPrev.keys(), ...dNew.keys()]);
  const blocked=new Set([...dPrev.values(),...dNew.values()].map(originKey));
  const expectedP = new Set([...pPrev.keys()].filter((k) => hot.has(k) && !blocked.has(originKey(pPrev.get(k)))));

  for (const k of expectedD) {
    if (!dNext.has(k)) throw new Error(`DENIED_DROPPED_OR_MISSING: ${k}`);
  }
  for (const k of dNext.keys()) {
    if (!expectedD.has(k)) throw new Error(`FABRICATED_DENIED: ${k}`);
  }
  for (const k of pNext.keys()) {
    if (blocked.has(originKey(pNext.get(k)))) throw new Error(`PRESENTED_DENIED_OVERLAP: ${k}`);
    if (!hot.has(k)) throw new Error(`COMPACTION_BLACK_HOLE: ${k}`);
    if (!pPrev.has(k)) throw new Error(`FABRICATED_PRESENTED: ${k}`);
  }
  for (const k of expectedP) {
    if (!pNext.has(k)) throw new Error(`HOT_DEDUP_LOST: ${k}`);
  }
  return { ok: true, blackHoles: 0, resurrectedDenied: 0, missedHotDedup: 0, overlap: 0 };
}
