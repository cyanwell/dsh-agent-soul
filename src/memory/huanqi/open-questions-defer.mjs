// src/memory/huanqi/open-questions-defer.mjs
// AgentSoul 4.5.1 — Conservative logical skip-round clock, indexed DueIndex min-heap,
// and economicWatch second-layer sleep certificate.
// Pure, zero-dependency, zero-OS-polling primitives:
//   - Margin (`upper`) and rise rate (`maxRise`) are conservative integers (BigInt overflow-safe).
//   - Permissions, revisions, vetoes, deadlines, and benefit-cohort changes ALWAYS preempt sleep.

const tick = (t) => Number.isSafeInteger(t) && t >= 0;

/**
 * Compute conservative next logical check tick:
 *   tau = now + ceil(-upper / maxRise), clamped by deadline.
 * Returns `now` immediately if `upper >= 0` or `deadline <= now`.
 */
export function nextCheck({ now, upper, maxRise, deadline = Infinity }) {
  if (
    !tick(now) ||
    !Number.isSafeInteger(upper) ||
    !tick(maxRise) ||
    !(deadline === Infinity || tick(deadline))
  ) {
    throw new Error('invalid envelope');
  }
  if (upper >= 0 || deadline <= now) return now;
  if (!maxRise) return deadline;
  const delay = (BigInt(-upper) + BigInt(maxRise) - 1n) / BigInt(maxRise);
  const later = BigInt(now) + delay;
  if (later > BigInt(Number.MAX_SAFE_INTEGER)) return Math.min(now, deadline);
  return Math.min(Number(later), deadline);
}

/**
 * Indexed binary min-heap for open-question logical wakeup ticks:
 *   - At most one active due entry per question ID;
 *   - O(log Q) schedule/remove, O(1) peek;
 *   - Bounded batch extraction `take(now, limit)` reporting `{ ids, backlog }`.
 */
export class DueIndex {
  constructor({ maxItems = 4096 } = {}) {
    this.heap = [];
    this.pos = new Map();
    this.maxItems = Number.isSafeInteger(maxItems) && maxItems > 0 ? maxItems : 4096;
  }

  get size() {
    return this.heap.length;
  }

  peek() {
    return this.heap.length ? { ...this.heap[0] } : null;
  }

  earlier(i, j) {
    const a = this.heap[i];
    const b = this.heap[j];
    return a.due < b.due || (a.due === b.due && a.id < b.id);
  }

  swap(i, j) {
    const h = this.heap;
    [h[i], h[j]] = [h[j], h[i]];
    this.pos.set(h[i].id, i);
    this.pos.set(h[j].id, j);
  }

  fix(i) {
    const h = this.heap;
    while (i > 0) {
      const p = Math.floor((i - 1) / 2);
      if (!this.earlier(i, p)) break;
      this.swap(i, p);
      i = p;
    }
    for (;;) {
      let j = i;
      for (const child of [2 * i + 1, 2 * i + 2]) {
        if (child < h.length && this.earlier(child, j)) j = child;
      }
      if (i === j) return;
      this.swap(i, j);
      i = j;
    }
  }

  remove(id) {
    if (!this.pos.has(id)) return false;
    const i = this.pos.get(id);
    const tail = this.heap.pop();
    this.pos.delete(id);
    if (i < this.heap.length) {
      this.heap[i] = tail;
      this.pos.set(tail.id, i);
      this.fix(i);
    }
    return true;
  }

  schedule(id, due) {
    if (typeof id !== 'string' || !id || !(due === Infinity || tick(due))) {
      throw new Error('invalid reminder key');
    }
    if (due === Infinity) {
      this.remove(id);
      return;
    }
    if (this.pos.has(id)) {
      const i = this.pos.get(id);
      this.heap[i].due = due;
      this.fix(i);
      return;
    }
    if (this.heap.length >= this.maxItems) {
      throw new Error('due index capacity exceeded');
    }
    const i = this.heap.length;
    this.pos.set(id, i);
    this.heap.push({ id, due });
    this.fix(i);
  }

  take(now, limit) {
    if (!tick(now) || !tick(limit)) throw new Error('invalid epoch or batch');
    const ids = [];
    while (ids.length < limit && this.heap.length && this.heap[0].due <= now) {
      const id = this.heap[0].id;
      this.remove(id);
      ids.push(id);
    }
    return {
      ids,
      backlog: Boolean(this.heap.length && this.heap[0].due <= now),
    };
  }

  clear() {
    this.heap.length = 0;
    this.pos.clear();
  }
}

/**
 * Second-layer economic sleep certificate (strictly separate from logical readiness):
 *   - `influence[j]` bounds the TOTAL upward impact of input j across all relevant contexts.
 *   - Greedily watches largest-influence slots until:
 *       upper + maxRise * (through - now) + sum_{j not in W} influence[j] < 0
 *   - Permissions, revisions, vetoes, and cohort changes ALWAYS preempt sleep.
 */
export function economicWatch({
  now,
  upper,
  maxRise,
  through,
  influence,
  deadline = Infinity,
  preempted = false,
}) {
  if (
    !tick(now) ||
    !Number.isSafeInteger(upper) ||
    !tick(maxRise) ||
    !tick(through) ||
    through < now ||
    !Array.isArray(influence) ||
    !influence.every(tick) ||
    !(deadline === Infinity || tick(deadline))
  ) {
    throw new Error('need conservative integer bounds');
  }
  if (preempted === true) {
    return { state: 'shorten-or-recheck', reason: 'preempted' };
  }
  const all = influence
    .map((size, index) => ({ size, index }))
    .sort((a, b) => b.size - a.size || a.index - b.index);
  let slack = all.reduce((s, v) => s + BigInt(v.size), 0n);
  const trend = BigInt(maxRise) * BigInt(through - now);
  const watch = [];
  while (BigInt(upper) + trend + slack >= 0n && watch.length < all.length) {
    const slot = all[watch.length];
    watch.push(slot.index);
    slack -= BigInt(slot.size);
  }
  if (BigInt(upper) + trend + slack >= 0n || deadline <= through) {
    return { state: 'shorten-or-recheck' };
  }
  const worstBig = BigInt(upper) + slack;
  if (worstBig < BigInt(Number.MIN_SAFE_INTEGER) || worstBig > BigInt(Number.MAX_SAFE_INTEGER)) {
    return { state: 'shorten-or-recheck' };
  }
  const due = nextCheck({ now, upper: Number(worstBig), maxRise, deadline });
  if (due <= through) return { state: 'shorten-or-recheck' };
  return { state: 'sleep', watch, residual: Number(slack), due };
}
