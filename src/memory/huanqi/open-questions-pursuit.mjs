// src/memory/huanqi/open-questions-pursuit.mjs
// AgentSoul 4.5.1 — Finite-horizon stopping DP, deduplicated common-prerequisite &
// shared-batch economics, missing-safe pairedBounds, and potential-difference anti-farming reconcile.
// Pure, zero-dependency, zero-LLM mathematical primitives.

const prob = (x) => Number.isFinite(x) && x >= 0 && x <= 1;
const nonneg = (x) => Number.isFinite(x) && x >= 0;

function validatePeriod(x) {
  if (
    !x ||
    ![x.need, x.natural, x.expire, x.success].every(prob) ||
    x.need + x.natural + x.expire > 1 + 1e-12 ||
    !nonneg(x.saved) ||
    !nonneg(x.cost)
  ) {
    throw new Error('specify a coherent scenario');
  }
  return Math.max(0, 1 - x.need - x.natural - x.expire);
}

/**
 * Finite-horizon one-attempt optimal stopping DP:
 *   D_t = need_t * saved_t + gamma * survive_t * D_{t+1}
 *   A_t = success_t * D_t - cost_t
 *   W_t = gamma * survive_t * J_{t+1}
 *   J_t = max(0, A_t, W_t)
 * Pursues iff A_t > W_t + 1e-10 (comparing against the option value of waiting, not merely A_t > 0).
 */
export function stopTable(periods, gamma = 1) {
  if (!Array.isArray(periods) || !periods.length || !prob(gamma)) {
    throw new Error('missing horizon or invalid discount');
  }
  let ready = 0;
  let option = 0;
  const rows = Array(periods.length);
  for (let t = periods.length - 1; t >= 0; t--) {
    const s = periods[t];
    const survive = validatePeriod(s);
    ready = s.need * s.saved + gamma * survive * ready;
    const act = s.success * ready - s.cost;
    const wait = gamma * survive * option;
    option = Math.max(0, act, wait);
    rows[t] = {
      t,
      ready,
      act,
      wait,
      net: act - wait,
      option,
      decision: act > wait + 1e-10 ? 'pursue' : 'wait',
    };
  }
  return rows;
}

/**
 * Exact bounded subset optimization for shared authorized actions across goals:
 *   - Requires `a.allowed === true` on every candidate action;
 *   - Deduplicates payoffs per distinct goal (one payoff per goal; branch splitting cannot double-count);
 *   - Bounded at `limit <= 16` (default 12), returning `{ state: 'outside-local-budget' }` if exceeded.
 */
export function sharedBatch(actions, routes, budget, { limit = 12 } = {}) {
  if (!nonneg(budget) || !Number.isInteger(limit) || limit < 1 || limit > 16) {
    throw new Error('bad budget');
  }
  if (!Array.isArray(actions) || !Array.isArray(routes)) {
    throw new Error('invalid batch input');
  }
  if (actions.length > limit) return { state: 'outside-local-budget' };
  const index = new Map();
  for (const [i, a] of actions.entries()) {
    if (!a?.id || index.has(a.id) || !nonneg(a.cost) || a.allowed !== true) {
      throw new Error('invalid authorized action');
    }
    index.set(a.id, 1 << i);
  }
  const options = routes.map((plan) => {
    if (
      !plan?.goal ||
      !Number.isFinite(plan.benefit) ||
      !Array.isArray(plan.requires) ||
      !plan.requires.length
    ) {
      throw new Error('incomplete comparison');
    }
    let mask = 0;
    for (const k of plan.requires) {
      if (!index.has(k)) throw new Error('unknown prerequisite');
      mask |= index.get(k);
    }
    return { goal: plan.goal, mask, benefit: plan.benefit };
  });
  let winner = { state: 'wait', net: 0, expense: 0, actions: [], goals: [] };
  for (let mask = 1; mask < 1 << actions.length; mask++) {
    let expense = 0;
    for (let i = 0; i < actions.length; i++) {
      if ((mask >> i) & 1) expense += actions[i].cost;
    }
    if (expense > budget + 1e-10) continue;
    const distinct = new Map();
    for (const route of options) {
      if ((mask & route.mask) !== route.mask) continue;
      if (route.benefit > (distinct.get(route.goal) ?? 0)) {
        distinct.set(route.goal, route.benefit);
      }
    }
    const net = [...distinct.values()].reduce((a, b) => a + b, 0) - expense;
    if (
      net > winner.net + 1e-10 ||
      (net > 1e-10 && Math.abs(net - winner.net) <= 1e-10 && expense < winner.expense)
    ) {
      winner = {
        state: 'candidate',
        net,
        expense,
        actions: actions.filter((_, i) => (mask >> i) & 1).map((x) => x.id),
        goals: [...distinct.keys()],
      };
    }
  }
  return winner;
}

/**
 * Conservative finite-cohort interval bounds for paired replay differences in [-1, 1].
 * Missing outcomes (`null`) are NEVER zero-filled; each contributes [-1, +1].
 */
export function pairedBounds(differences, knownCost = 0) {
  if (!nonneg(knownCost)) throw new Error('bad cost');
  if (!Array.isArray(differences) || !differences.length) {
    return { decision: 'uncertain', range: null };
  }
  let observed = 0;
  let unknown = 0;
  for (const v of differences) {
    if (v === null) {
      unknown++;
    } else if (!Number.isFinite(v) || Math.abs(v) > 1) {
      throw new Error('bad paired utility');
    } else {
      observed += v;
    }
  }
  const lo = (observed - unknown) / differences.length - knownCost;
  const hi = (observed + unknown) / differences.length - knownCost;
  return {
    range: [lo, hi],
    unknown,
    decision: lo > 1e-10 ? 'pursue' : hi < -1e-10 ? 'wait' : 'uncertain',
  };
}

/**
 * Potential-difference anti-farming reconciliation:
 *   provisional[t] = D[t+1] - D[t] - costs[t]
 *   correction     = verified - D[T]
 *   settled        = verified - sum(costs)
 * Exact telescoping guarantees splitting steps or oscillating back-and-forth
 * can NEVER inflate cumulative credit and strictly pays extra cost.
 */
export function reconcile(D, costs, verified) {
  if (
    !Array.isArray(D) ||
    !Array.isArray(costs) ||
    D.length !== costs.length + 1 ||
    D[0] !== 0 ||
    !D.every(Number.isFinite) ||
    !costs.every(nonneg) ||
    !(verified === null || Number.isFinite(verified))
  ) {
    throw new Error('incomplete potential history');
  }
  const provisional = costs.map((c, t) => D[t + 1] - D[t] - c);
  const spent = costs.reduce((s, c) => s + c, 0);
  const correction = verified === null ? null : verified - D.at(-1);
  return {
    provisional,
    spent,
    correction,
    settled: verified === null ? null : verified - spent,
  };
}

/**
 * Bounded finite-horizon multi-step local control DP.
 * Returns `{ status: 'incomplete' }` cleanly if state exploration hits `maxStates`.
 */
export function shortPlan(stages, start = 0, { bits = 10, gamma = 1, maxStates = 8192 } = {}) {
  if (
    !Array.isArray(stages) ||
    !stages.length ||
    stages.length > 16 ||
    !prob(gamma) ||
    !Number.isInteger(bits) ||
    bits < 1 ||
    bits > 16 ||
    !Number.isInteger(maxStates) ||
    maxStates < 1
  ) {
    throw new Error('invalid local component');
  }
  const mask = (x) => Number.isInteger(x) && x >= 0 && x < 2 ** bits;
  const holds = (state, m) => (state & m) === m;
  if (!mask(start)) throw new Error('initial facts');
  const wait = { id: 'wait', cost: 0, needs: 0, add: 0 };
  for (const stage of stages) {
    const names = new Set(['wait']);
    for (const action of stage.actions) {
      if (
        !action?.id ||
        names.has(action.id) ||
        !nonneg(action.cost) ||
        !mask(action.needs) ||
        !mask(action.add)
      ) {
        throw new Error('invalid local action');
      }
      names.add(action.id);
    }
    let p = 0;
    for (const e of stage.outcomes) {
      if (
        !prob(e.p) ||
        !mask(e.add) ||
        !mask(e.drop) ||
        typeof e.terminal !== 'boolean' ||
        !Array.isArray(e.uses) ||
        (!e.terminal && e.uses.length)
      ) {
        throw new Error('invalid common outcome');
      }
      for (const g of e.uses) {
        if (!g?.goal || !mask(g.needs) || !nonneg(g.value)) throw new Error('invalid goal');
      }
      p += e.p;
    }
    if (Math.abs(p - 1) > 1e-12) throw new Error('probabilities must sum to one');
  }
  const memo = new Map();
  function price(t, x) {
    if (t === stages.length) return { value: 0 };
    const key = t * 2 ** bits + x;
    if (memo.has(key)) return memo.get(key);
    if (memo.size >= maxStates) return null;
    memo.set(key, null);
    const stage = stages[t];
    const scores = [];
    let best = -Infinity;
    let selected = null;
    for (const a of [wait, ...stage.actions]) {
      if (!holds(x, a.needs)) continue;
      let net = -a.cost;
      for (const e of stage.outcomes) {
        if (!e.p) continue;
        const y = (x | a.add | e.add) & ~e.drop;
        if (e.terminal) {
          const distinct = new Map();
          for (const row of e.uses) {
            if (holds(y, row.needs)) {
              distinct.set(row.goal, Math.max(distinct.get(row.goal) ?? 0, row.value));
            }
          }
          net += e.p * [...distinct.values()].reduce((s, n) => s + n, 0);
        } else {
          const next = price(t + 1, y);
          if (!next) return null;
          net += e.p * gamma * next.value;
        }
      }
      scores.push({ action: a.id, net });
      if (net > best + 1e-10) {
        best = net;
        selected = a.id;
      }
    }
    const result = { value: best, action: selected, scores };
    memo.set(key, result);
    return result;
  }
  const root = price(0, start);
  return root ? { status: 'scenario', ...root, checked: memo.size } : { status: 'incomplete' };
}

/**
 * Shared common-prerequisite check over top-`capacity` distinct positive goals.
 * Duplicate goals are substitutes (max value kept per distinct goal ID).
 */
export function commonPrerequisite(goals, { capacity, p, cost }) {
  if (!Array.isArray(goals) || !Number.isSafeInteger(capacity) || capacity < 0 || !prob(p) || !nonneg(cost)) {
    throw new Error('invalid scenario');
  }
  const map = new Map();
  for (const item of goals) {
    const goal = item?.goal;
    const value = item?.value;
    if (typeof goal !== 'string' || !goal || !Number.isFinite(value)) {
      throw new Error('invalid goal');
    }
    if (value > (map.get(goal) ?? 0)) map.set(goal, value);
  }
  const choice = [...map]
    .sort((a, b) => b[1] - a[1] || (a[0] < b[0] ? -1 : 1))
    .slice(0, capacity);
  const future = choice.reduce((sum, [, v]) => sum + v, 0);
  const now = future - cost;
  const wait = p * future;
  const gap = now - wait;
  return {
    future,
    now,
    wait,
    gap,
    choice: choice.map((x) => x[0]),
    threshold: future > 0 ? 1 - cost / future : null,
    decision: gap > 1e-10 ? 'pursue' : 'wait',
  };
}
