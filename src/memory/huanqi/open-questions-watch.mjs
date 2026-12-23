// src/memory/huanqi/open-questions-watch.mjs
// AgentSoul 4.5.1 — k-of-n minimal watch certificate router & domain-scoped EvidenceView.
// Pure, zero-dependency, zero-LLM routing primitives:
//   - Inputs are *already scoped* facts about the presence of admissible evidence.
//   - A zero bit is never a negative real-world claim (missing != false).
//   - One writer commits a whole versioned batch before subscriptions move.
//   - Same-revision mismatched payloads fail closed into `quarantined` (no stale resurrection).
//   - Live read tickets bind content stamps, never auto-authorizing answers or user notifications.

function slotOK(x, n) {
  return Number.isSafeInteger(x) && x >= 0 && x < n;
}

const bit = (v) => v === 0 || v === 1;

/**
 * Compute a minimal k-of-n threshold witness set:
 *   - Ready (1): any k inputs equal to 1 (size k).
 *   - Not ready (0): any n - k + 1 inputs equal to 0 (size n - k + 1).
 * Inputs are ordered cheapest / lowest-churn first; order affects watch churn
 * only and never changes the Boolean readiness verdict.
 */
export function certificate(values, inputs, k) {
  if (!Array.isArray(inputs) || !inputs.length || !Number.isInteger(k) || k < 1 || k > inputs.length) {
    throw new Error('invalid threshold');
  }
  const yes = [];
  const no = [];
  for (const i of inputs) {
    (values[i] === 1 ? yes : no).push(i);
    if (yes.length === k) return { value: 1, watch: yes };
    if (no.length === inputs.length - k + 1) return { value: 0, watch: no };
  }
  throw new Error('invalid threshold');
}

function ready(values, inputs, k) {
  let yes = 0;
  let no = 0;
  for (const i of inputs) {
    if (values[i]) {
      if (++yes === k) return 1;
    } else if (++no === inputs.length - k + 1) {
      return 0;
    }
  }
  throw new Error('invalid input');
}

/**
 * Inverted listener router supporting three exact modes:
 *   - 'certificate' (default): watches only a minimal k-of-n witness per question;
 *   - 'all': watches every input slot of every question;
 *   - 'scan': full scan baseline for equivalence & scale benchmarks.
 * Note: For localized updates, certificate routing dramatically lowers re-checks,
 * while shared-bottleneck fan-out remains O(|affected|).
 */
export class Router {
  constructor(initial, { mode = 'certificate' } = {}) {
    if (
      !['certificate', 'all', 'scan'].includes(mode) ||
      !initial ||
      !initial.length ||
      !Array.from(initial).every(bit)
    ) {
      throw new Error('invalid model');
    }
    this.mode = mode;
    this.values = Uint8Array.from(initial);
    this.listeners = mode === 'scan' ? null : new Map();
    this.nodes = [];
    this.links = 0;
    this.epoch = 0;
  }

  attach(id, list) {
    for (const x of list) {
      let ids = this.listeners.get(x);
      if (!ids) {
        ids = new Set();
        this.listeners.set(x, ids);
      }
      ids.add(id);
      this.links++;
    }
  }

  detach(id, list) {
    for (const x of list) {
      const ids = this.listeners.get(x);
      if (!ids) continue;
      ids.delete(id);
      if (!ids.size) this.listeners.delete(x);
      this.links--;
    }
  }

  add(inputs, k = inputs.length) {
    if (
      !Array.isArray(inputs) ||
      !inputs.length ||
      !Number.isInteger(k) ||
      k < 1 ||
      k > inputs.length ||
      inputs.some((i) => !slotOK(i, this.values.length)) ||
      inputs.length !== new Set(inputs).size
    ) {
      throw new Error('each input must be a different valid slot');
    }
    const fields = [...inputs];
    const id = this.nodes.length;
    const proof = certificate(this.values, fields, k);
    const watch = this.mode === 'certificate' ? proof.watch : this.mode === 'all' ? fields : [];
    this.nodes.push({ fields, k, watch, value: proof.value });
    if (watch.length) this.attach(id, watch);
    return id;
  }

  read(id) {
    return this.nodes[id].value;
  }

  change(batch) {
    const edits = new Map();
    for (const [i, v] of batch) {
      if (!slotOK(i, this.values.length) || !bit(v) || edits.has(i)) {
        throw new Error('need one final bit per valid input');
      }
      edits.set(i, v);
    }
    for (const [i, v] of edits) {
      if (this.values[i] === v) edits.delete(i);
    }
    const dirty = this.listeners ? new Set() : null;
    let hits = 0;
    let rewired = 0;
    for (const [i, v] of edits) {
      this.values[i] = v;
      const bucket = this.listeners?.get(i);
      if (bucket) {
        for (const id of bucket) {
          hits++;
          dirty.add(id);
        }
      }
    }
    // Always evaluate against the committed final snapshot.
    const opened = [];
    const closed = [];
    for (const id of dirty ?? this.nodes.keys()) {
      const q = this.nodes[id];
      let answer;
      if (this.mode === 'certificate') {
        const next = certificate(this.values, q.fields, q.k);
        this.detach(id, q.watch);
        this.attach(id, next.watch);
        rewired += q.watch.length + next.watch.length;
        answer = next.value;
        q.watch = next.watch;
      } else {
        answer = ready(this.values, q.fields, q.k);
      }
      if (answer !== q.value) {
        (answer ? opened : closed).push(id);
        q.value = answer;
      }
    }
    this.epoch++;
    return {
      epoch: this.epoch,
      examined: dirty ? dirty.size : this.nodes.length,
      hits,
      rewired,
      opened,
      closed,
    };
  }

  clear() {
    this.listeners?.clear();
    this.nodes.length = 0;
    this.links = 0;
    this.values.fill(0);
    this.epoch = 0;
  }
}

/**
 * Domain-scoped evidence ledger backing Router:
 *   - Every newer source revision retires its own previous slot contribution first.
 *   - Withdrawal leaves only identity + revision.
 *   - Same-revision mismatched payloads fail closed into `quarantined` (neither wins,
 *     and stale copies can never reactivate it; only an explicit higher revision resolves it).
 *   - `ticket(id)` captures `[slot, stamp]` signatures so `status(ticket)` returns `'reopen'`
 *     whenever any underlying source changed even if Boolean readiness remained 1, and
 *     `'requires-source-and-policy-check'` otherwise (never auto-authorizing).
 */
export class EvidenceView {
  constructor(size, domain, { maxRevisions = 4096 } = {}) {
    if (!Number.isSafeInteger(size) || size < 1 || typeof domain !== 'string' || !domain) {
      throw new Error('scope required');
    }
    this.domain = domain;
    this.maxRevisions = Number.isSafeInteger(maxRevisions) && maxRevisions > 0 ? maxRevisions : 4096;
    this.router = new Router(new Uint8Array(size));
    this.counts = new Uint32Array(size);
    this.stamps = new Float64Array(size);
    this.revisions = new Map();
  }

  commit(record) {
    if (!record || record.domain !== this.domain) return { status: 'outside' };
    if (typeof record.root !== 'string' || !record.root || !Number.isSafeInteger(record.rev) || record.rev < 1) {
      throw new Error('need scoped root and order');
    }
    const prev = this.revisions.get(record.root);
    if (prev && record.rev < prev.rev) return { status: 'stale' };
    if (!prev && this.revisions.size >= this.maxRevisions) {
      return { status: 'capacity_exceeded' };
    }
    let enabled = record.allowed === true && record.current === true;
    let slots = enabled ? [...new Set(Array.isArray(record.slots) ? record.slots : [])].sort((a, b) => a - b) : [];
    if (slots.some((i) => !slotOK(i, this.counts.length))) throw new Error('invalid evidence');
    let status = enabled ? 'current' : 'withdrawn';
    if (prev && prev.rev === record.rev) {
      if (prev.status === 'quarantined') return { status: 'quarantined' };
      if (
        enabled === prev.enabled &&
        String(prev.slots) === String(slots) &&
        (!enabled || prev.version === record.version)
      ) {
        return { status: 'duplicate' };
      }
      // Mismatched same-revision payloads: neither wins; fail closed until a higher revision resolves.
      slots = [];
      enabled = false;
      status = 'quarantined';
    }
    if (enabled && (!record.version || typeof record.version !== 'string')) {
      throw new Error('source version required');
    }
    const touched = new Set([...(prev?.slots ?? []), ...slots]);
    for (const i of prev?.slots ?? []) this.counts[i]--;
    for (const i of slots) this.counts[i]++;
    const edits = [];
    for (const i of touched) {
      this.stamps[i]++;
      edits.push([i, Number(this.counts[i] > 0)]);
    }
    this.revisions.set(record.root, {
      rev: record.rev,
      enabled,
      version: enabled ? record.version : null,
      slots,
      status,
    });
    return { status, ...this.router.change(edits) };
  }

  ticket(id) {
    const node = this.router.nodes[id];
    if (!node || !node.value) return null;
    return {
      id,
      domain: this.domain,
      signatures: node.fields.map((i) => [i, this.stamps[i]]),
    };
  }

  status(ticket) {
    if (!ticket || ticket.domain !== this.domain) return 'unknown';
    const node = this.router.nodes[ticket.id];
    if (
      !node?.value ||
      !Array.isArray(ticket.signatures) ||
      ticket.signatures.length !== node.fields.length ||
      !ticket.signatures.every(([s, v], j) => s === node.fields[j] && v === this.stamps[s])
    ) {
      return 'reopen';
    }
    return 'requires-source-and-policy-check';
  }

  clear() {
    this.router.clear();
    this.counts.fill(0);
    this.stamps.fill(0);
    this.revisions.clear();
  }
}
