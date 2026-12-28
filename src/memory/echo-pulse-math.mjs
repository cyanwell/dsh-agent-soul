// AgentSoul 4.5.1 · ECHO Codex Issue 03 (Pulse Math: Join-Tree Cost, Delta Ledger, Fair Sweep, Block Peel)
// Pure zero-dependency mathematical primitives.
// Scores are local read costs, never trust or factual probability.
// Structural route counts are BigInt and never evidence votes.

const INF = Number.POSITIVE_INFINITY;
const MAX_SWEEP_ORIGINS_HARD_CAP = 4096;

const isCleanStr = (x) => typeof x === 'string' && x.trim().length > 0;
const isSymbol = (x) => isCleanStr(x) || Number.isSafeInteger(x);
const safePlus = (a, b) => {
  const s = a + b;
  if (!Number.isSafeInteger(s)) throw new Error('non-exact sum');
  return s;
};
const stopTree = (reason) => ({ status: reason, conclusion: 'unverified', write: false });

/**
 * Acyclic join-tree minimum-cost message passing (Codex Issue 03 tree-cost.mjs).
 * Enforces running-intersection property, exact safe-integer addition, explicit
 * missing-neighbor accounting (never Infinity - Infinity), and root-consistency checks.
 */
export function treeCosts(bags, edges, { complete = true, maxRows = 100000, readBudget = INF } = {}) {
  if (complete !== true) return stopTree('incomplete');
  if (!Array.isArray(bags) || !bags.length || !Array.isArray(edges) || edges.length !== bags.length - 1) {
    return stopTree('requires-joint-check');
  }
  if (
    !Number.isSafeInteger(maxRows) || maxRows < 0
    || !(readBudget === INF || (Number.isSafeInteger(readBudget) && readBudget >= 0))
  ) {
    throw new Error('invalid budget');
  }

  const n = bags.length;
  const graph = bags.map(() => []);
  const domains = new Map();
  const rows = bags.map(() => []);
  const rootSeen = new Map();
  const variables = [];
  let visited = 0;

  for (let v = 0; v < n; v++) {
    const { keys, facts } = bags[v] || {};
    if (!Array.isArray(keys) || new Set(keys).size !== keys.length || !keys.every(isCleanStr) || !Array.isArray(facts)) {
      throw new Error('invalid factor schema');
    }
    variables.push(new Set(keys));
    for (const key of keys) domains.set(key, (domains.get(key) ?? 0) + 1);
    for (const row of facts) {
      if (++visited > maxRows) return stopTree('incomplete');
      if (!row || row.allowed !== true || row.current !== true) continue;
      if (!isCleanStr(row.id) || !isCleanStr(row.revision) || !Number.isSafeInteger(row.cost) || row.cost < 0) {
        throw new Error('invalid authorized record');
      }
      if (!Array.isArray(row.values) || row.values.length !== keys.length || !Array.from(row.values).every(isSymbol)) {
        return stopTree('unbound-key');
      }
      const fingerprint = JSON.stringify([v, row.revision, row.values, row.cost]);
      if (rootSeen.has(row.id)) {
        if (rootSeen.get(row.id) !== fingerprint) return stopTree('shared-root-or-revision');
        continue;
      }
      rootSeen.set(row.id, fingerprint);
      rows[v].push({ id: row.id, values: row.values, cost: row.cost });
    }
  }

  const sharedCount = new Map();
  for (const edge of edges) {
    if (
      !Array.isArray(edge) || edge.length !== 2
      || edge.some((i) => !Number.isInteger(i) || i < 0 || i >= n) || edge[0] === edge[1]
    ) {
      return stopTree('requires-joint-check');
    }
    const [v, w] = edge;
    const sep = bags[v].keys.filter((k) => variables[w].has(k));
    for (const key of sep) sharedCount.set(key, (sharedCount.get(key) ?? 0) + 1);
    const fw = new Map();
    const bw = new Map();
    const connect = (from, to, outside, inside) => {
      const indices = sep.map((k) => bags[from].keys.indexOf(k));
      graph[from].push({ to, outside, inside, key: (row) => JSON.stringify(indices.map((ix) => row.values[ix])) });
    };
    connect(v, w, fw, bw);
    connect(w, v, bw, fw);
  }

  const order = [0];
  const parent = Array(n).fill(-2);
  parent[0] = -1;
  for (let h = 0; h < order.length; h++) {
    const v = order[h];
    for (const { to } of graph[v]) {
      if (parent[to] === -2) {
        parent[to] = v;
        order.push(to);
      }
    }
  }
  if (order.length !== n || [...domains].some(([key, num]) => (sharedCount.get(key) ?? 0) !== num - 1)) {
    return stopTree('requires-joint-check');
  }

  let probes = 0;
  const lookup = (edge, row) => {
    probes++;
    return edge.inside.get(edge.key(row));
  };
  function relax(edge, row, cost) {
    probes++;
    const k = edge.key(row);
    const prior = edge.outside.get(k);
    if (!prior || cost < prior.cost || (cost === prior.cost && row.id < prior.row.id)) {
      edge.outside.set(k, { cost, row });
    }
  }

  for (let h = order.length - 1; h > 0; h--) {
    const v = order[h];
    const up = graph[v].find((e) => e.to === parent[v]);
    const children = graph[v].filter((e) => e !== up);
    for (const row of rows[v]) {
      let cost = row.cost;
      let ok = true;
      for (const edge of children) {
        const value = lookup(edge, row);
        if (!value) {
          ok = false;
          break;
        }
        cost = safePlus(cost, value.cost);
      }
      if (ok) relax(up, row, cost);
    }
  }

  const marginal = new Map();
  let best = INF;
  let chosen = null;
  for (const v of order) {
    for (const row of rows[v]) {
      let sum = row.cost;
      let missing = 0;
      const incoming = graph[v].map((edge) => {
        const value = lookup(edge, row);
        if (value) sum = safePlus(sum, value.cost);
        else missing++;
        return value;
      });
      const total = missing ? INF : sum;
      marginal.set(row.id, total);
      if (v === 0 && total !== INF && (total < best || (total === best && row.id < chosen.id))) {
        best = total;
        chosen = row;
      }
      for (let i = 0; i < incoming.length; i++) {
        const edge = graph[v][i];
        const value = incoming[i];
        if (edge.to !== parent[v] && missing === Number(!value)) {
          relax(edge, row, sum - (value?.cost ?? 0));
        }
      }
    }
  }

  const plan = [];
  if (chosen && best <= readBudget) {
    const selected = [chosen];
    for (const v of order) {
      const row = selected[v];
      plan[v] = row.id;
      for (const edge of graph[v]) {
        if (edge.to === parent[v]) continue;
        selected[edge.to] = lookup(edge, row).row;
      }
    }
  }
  return {
    status: !chosen ? 'no-local-plan' : best > readBudget ? 'over-budget' : 'candidate',
    minimum: best,
    through: marginal,
    plan,
    probes,
    visited,
    conclusion: 'unverified',
    write: false,
  };
}

/**
 * Incremental BigInt structural chain delta ledger (Codex Issue 03 delta.mjs)
 * with long-running daemon hard memory caps (maxRoots=512, maxBuckets=256, maxUnpairedPerKey=64).
 * Same-revision content/permission disagreement quarantines the scope fail-closed.
 */
export function makeChainDeltaLedger(
  scope,
  { maxRoots = 512, maxBuckets = 256, maxUnpairedPerKey = 64 } = {},
) {
  if (typeof scope !== 'string' || !scope.length) {
    throw new Error('one explicit provisional scope required');
  }
  const rootCap = Number.isSafeInteger(maxRoots) && maxRoots > 0 ? Math.min(512, maxRoots) : 512;
  const bucketCap = Number.isSafeInteger(maxBuckets) && maxBuckets > 0 ? Math.min(256, maxBuckets) : 256;
  const unpairedCap = Number.isSafeInteger(maxUnpairedPerKey) && maxUnpairedPerKey > 0
    ? Math.min(64, maxUnpairedPerKey)
    : 64;

  const slots = new Map();
  const live = new Map();
  let totals = 0n;
  let pairs = 0n;
  let frozen = false;
  let incomplete = false;

  const count = () => totals * pairs;

  function adjust(record, sign) {
    if (record.role === 'T') {
      totals += sign;
      return;
    }
    const key = record.name;
    const value = slots.get(key) ?? { P: 0n, D: 0n };
    pairs += sign * (record.role === 'P' ? value.D : value.P);
    value[record.role] += sign;
    slots.delete(key);
    if (value.P > 0n || value.D > 0n) slots.set(key, value);
  }

  function evictOneRootLru() {
    // Prefer evicting an inactive tombstone first, then oldest root.
    let victimId = null;
    for (const [k, rec] of live.entries()) {
      if (!rec.active) {
        victimId = k;
        break;
      }
    }
    if (victimId == null) {
      victimId = live.keys().next().value;
    }
    if (victimId == null) return;
    const victim = live.get(victimId);
    if (victim?.active) adjust(victim, -1n);
    live.delete(victimId);
    incomplete = true;
  }

  function update(incoming) {
    if (frozen) return { state: 'review', autoPush: false };
    if (!incoming || incoming.scope !== scope) return { state: 'foreign', autoPush: false };
    const { id, rev } = incoming;
    if (typeof id !== 'string' || !id.length || !Number.isSafeInteger(rev) || rev < 0) {
      throw new Error('root and monotone version required');
    }
    const active = incoming.current === true && incoming.allowed === true;
    const record = active
      ? { rev, active, role: incoming.role, name: incoming.role === 'T' ? null : incoming.name }
      : { rev, active };
    if (
      active
      && (!['T', 'P', 'D'].includes(record.role)
        || (record.role !== 'T' && !(typeof record.name === 'string' && record.name.length)))
    ) {
      throw new Error('unknown role or unbound candidate');
    }

    const old = live.get(id);
    if (old?.rev > rev) return { state: 'stale', autoPush: false };
    if (old?.rev === rev) {
      if (JSON.stringify(old) === JSON.stringify(record)) return { state: 'copy', autoPush: false };
      slots.clear();
      live.clear();
      totals = 0n;
      pairs = 0n;
      frozen = true;
      return { state: 'review', autoPush: false };
    }

    // Check bucket & unpaired-per-key hard caps before mutating state for new active P/D entries.
    if (active && record.role !== 'T') {
      const existingSlot = slots.get(record.name);
      if (!existingSlot && slots.size >= bucketCap) {
        incomplete = true;
        return { state: 'incomplete', incomplete: true, chains: count(), autoPush: false };
      }
      if (existingSlot) {
        const isUnpairedP = record.role === 'P' && existingSlot.D === 0n && existingSlot.P >= BigInt(unpairedCap);
        const isUnpairedD = record.role === 'D' && existingSlot.P === 0n && existingSlot.D >= BigInt(unpairedCap);
        if (isUnpairedP || isUnpairedD) {
          incomplete = true;
          return { state: 'incomplete', incomplete: true, chains: count(), autoPush: false };
        }
      }
    }

    if (!old && live.size >= rootCap) {
      evictOneRootLru();
    }

    const was = count();
    if (old?.active) adjust(old, -1n);
    if (active) adjust(record, 1n);
    live.delete(id);
    live.set(id, record);
    const now = count();
    return {
      state: !was && now ? 'candidate' : was && !now ? 'reopen' : 'updated',
      chains: now,
      incomplete,
      autoPush: false,
    };
  }

  function status() {
    if (frozen) return { state: 'review', incomplete, autoPush: false };
    return {
      state: count() ? 'recheck' : 'pending',
      chains: count(),
      pairs,
      totals,
      incomplete,
      roots: live.size,
      buckets: slots.size,
      autoPush: false,
    };
  }

  function route(name) {
    if (frozen) return null;
    const s = slots.get(name) ?? { P: 0n, D: 0n };
    return {
      T: pairs,
      P: totals * s.D,
      D: totals * s.P,
      unpairedP: s.D === 0n ? s.P : 0n,
      unpairedD: s.P === 0n ? s.D : 0n,
    };
  }

  function clear() {
    slots.clear();
    live.clear();
    totals = 0n;
    pairs = 0n;
    frozen = false;
    incomplete = false;
  }

  function stats() {
    return {
      scope,
      roots: live.size,
      buckets: slots.size,
      maxRoots: rootCap,
      maxBuckets: bucketCap,
      maxUnpairedPerKey: unpairedCap,
      frozen,
      incomplete,
    };
  }

  return { update, status, route, clear, stats };
}

export const makeLedger = makeChainDeltaLedger;

// ── Fair non-repeating sweep analytics & cursor (Codex Issue 03 rotation.mjs) ──

function validateSweepParams(n, b, k, t) {
  if (
    ![n, b, k, t].every(Number.isSafeInteger)
    || n < 1 || b < 1 || b > n || k < 1 || k > n || k > 32 || t < 0 || t > 250000
  ) {
    throw new Error('finite pool and bounded experiment required');
  }
}

function choose(n, k) {
  if (k > n || k < 0) return 0;
  let p = 1;
  for (let i = 0; i < k; i++) p = (p * (n - i)) / (i + 1);
  return p;
}

function fallingRatio(m, n, k) {
  if (m < k) return 0;
  let p = 1;
  for (let i = 0; i < k; i++) p *= (m - i) / (n - i);
  return p;
}

function hyperJump(n, b, u, j) {
  if (j > b || u - j > n - b) return 0;
  let p = choose(u, j);
  for (let i = 0; i < j; i++) p *= (b - i) / (n - i);
  for (let i = 0; i < u - j; i++) p *= (n - b - i) / (n - j - i);
  return p;
}

export function chances(n, b, k, t) {
  validateSweepParams(n, b, k, t);
  if (t * k * k > 10000000) throw new Error('use a smaller analytical grid');
  const draw = fallingRatio(b, n, k);
  const end = Math.ceil(n / b);
  const visited = t >= end ? n : t * b;
  const full = Math.floor(visited / b);
  const tail = visited % b;
  const independentReset = t === 0 ? 0 : draw === 1 ? 1 : -Math.expm1(t * Math.log1p(-draw));
  const disjointReset = full * draw + fallingRatio(tail, n, k);
  const keep = fallingRatio(visited, n, k);
  let any = 0;
  if (visited > n - k) {
    any = 1;
  } else {
    let logMiss = 0;
    for (let j = 0; j < k; j++) logMiss += Math.log1p(-visited / (n - j));
    any = -Math.expm1(logMiss) || 0;
  }
  const matrix = Array.from({ length: k + 1 }, (_, u) => Array.from({ length: u + 1 }, (__, j) => hyperJump(n, b, u, j)));
  let state = new Float64Array(k + 1);
  state[k] = 1;
  for (let i = 0; i < t; i++) {
    const next = new Float64Array(k + 1);
    for (let u = 0; u <= k; u++) {
      for (let j = 0; j <= u; j++) next[u - j] += state[u] * matrix[u][j];
    }
    state = next;
  }
  return {
    independentReset,
    independentKeep: Math.min(1, state[0]),
    disjointReset: Math.min(1, disjointReset),
    disjointKeep: keep,
    anyDoor: any,
    visited,
    roundsForFullSweep: end,
  };
}

/**
 * Snapshot sweep cursor over eligible originals (opaque { id, revision } only; zero raw text cached).
 * Enforces hard cap <= 4096 origins per cursor, immediate invalidation on epoch/permission/revision drift,
 * and mandatory final-use recheck.
 */
export function beginSweep(origins, stamp, { maxOrigins = MAX_SWEEP_ORIGINS_HARD_CAP } = {}) {
  if (typeof stamp !== 'string' || !stamp) throw new Error('scope and revision required');
  const cap = Number.isSafeInteger(maxOrigins) && maxOrigins > 0
    ? Math.min(MAX_SWEEP_ORIGINS_HARD_CAP, maxOrigins)
    : MAX_SWEEP_ORIGINS_HARD_CAP;

  const fixed = new Map();
  let truncated = false;
  for (const r of (Array.isArray(origins) ? origins : [])) {
    if (!r || r.allowed !== true || r.current !== true) continue;
    if (typeof r.id !== 'string' || !r.id || !r.revision) throw new Error('missing original or version');
    if (fixed.has(r.id)) {
      if (fixed.get(r.id) !== r.revision) throw new Error('revision changed');
      continue;
    }
    if (fixed.size >= cap) {
      truncated = true;
      continue;
    }
    fixed.set(r.id, r.revision);
  }

  const queue = [...fixed];
  const index = new Map();
  let cursor = 0;
  let stale = false;

  function invalidate() {
    index.clear();
    stale = true;
    return { state: 'invalidated', examined: 0, refs: [], truncated };
  }

  return {
    step(limit, now, reopen) {
      if (stale || now !== stamp) return invalidate();
      if (!Number.isSafeInteger(limit) || limit < 1) throw new Error('positive read budget required');
      const start = cursor;
      const delta = [];
      for (; cursor < queue.length && cursor - start < limit; cursor++) {
        const [id, revision] = queue[cursor];
        let r;
        try { r=reopen(id); } catch { return invalidate(); }
        if (!r || r.id !== id || r.revision !== revision || r.current !== true || r.allowed !== true) {
          return invalidate();
        }
        index.set(id, { id, revision });
        delta.push({ id, revision });
      }
      return {
        state: cursor === queue.length ? (truncated ? 'partial' : 'covered') : 'pending',
        examined: cursor - start,
        seen: index.size,
        total: queue.length,
        truncated,
        refs: delta,
      };
    },
    recheck(ids, now, reopen) {
      if (stale || now !== stamp) return invalidate();
      if (!Array.isArray(ids) || !ids.length) return { state: 'pending', automaticPush: false };
      for (const id of ids) {
        if (!index.has(id)) return { state: 'pending', automaticPush: false };
        let r;
        try { r=reopen(id); } catch { return invalidate(); }
        if (!r || r.id !== id || r.allowed !== true || r.current !== true || r.revision !== index.get(id).revision) {
          return invalidate();
        }
      }
      return { state: 'check-content', automaticPush: false };
    },
    invalidate,
    stats() {
      return {
        stamp,
        total: queue.length,
        cursor,
        seen: index.size,
        stale,
        truncated,
        maxOrigins: cap,
      };
    },
  };
}

/**
 * Balanced block-deletion inclusion-minimal explanation extractor (Codex Issue 03 blocks.mjs).
 * Requires an explicitly monotone feasibility oracle over positive candidate support.
 */
export function peel(n, evaluate, { budget = 10000, monotone = false } = {}) {
  if (!Number.isSafeInteger(n) || n < 1 || !Number.isSafeInteger(budget) || budget < 1) {
    throw new Error('invalid size or budget');
  }
  if (monotone !== true) return { state: 'unsupported', calls: 0, automaticPush: false };

  let calls = 0;
  let aborted = false;
  const blocks = [];
  const answer = [];

  function inside(id) {
    let lo = 0;
    let hi = blocks.length;
    while (lo < hi) {
      const mid = Math.floor((lo + hi) / 2);
      if (blocks[mid][1] <= id) lo = mid + 1;
      else hi = mid;
    }
    return lo >= blocks.length || blocks[lo][0] > id;
  }

  function ask(test) {
    if (calls >= budget) {
      aborted = true;
      return null;
    }
    calls++;
    const value = evaluate(test);
    if (typeof value !== 'boolean') {
      aborted = true;
      return null;
    }
    return value;
  }

  const unknown = () => ({ state: 'incomplete', calls, automaticPush: false });

  function visit(lo, hi) {
    if (aborted) return;
    const pass = ask((id) => inside(id) && (id < lo || id >= hi));
    if (aborted) return;
    if (pass) {
      if (blocks.length && blocks.at(-1)[1] === lo) blocks.at(-1)[1] = hi;
      else blocks.push([lo, hi]);
      return;
    }
    if (hi - lo === 1) {
      answer.push(lo);
      return;
    }
    const mid = lo + Math.floor((hi - lo) / 2);
    visit(lo, mid);
    visit(mid, hi);
  }

  const positive = ask(() => true);
  if (aborted) return unknown();
  if (!positive) return { state: 'no-local-plan', calls, automaticPush: false };
  visit(0, n);
  if (aborted) return unknown();
  return { state: 'candidate', calls, answer, automaticPush: false };
}
