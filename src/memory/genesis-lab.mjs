import { DEFAULT_ECHO_GENOME as genome } from '../db/echo-evolution.mjs';
import { withGenesisDevelopmentFixture } from './darwin-evaluator.mjs';
import { buildSymbolIndex } from './genesis-symbols.mjs';

// Handwritten development probes share their source question. Never pool as independent evidence.
const spoken = new Map([
  ['Q-EX-02', '报了 echo vector stale，什么情况下会出现？'],
  ['Q-EX-04', '帮我看看 compute effective context budget 是怎么算的'],
  ['Q-EX-05', '编译参数 remap path prefix 有啥用？'],
  ['Q-EX-06', 'echo summary src seqs 表有什么约束？'],
  ['Q-EX-07', '设置 soul privacy no autofix 之后会怎么样？'],
  ['Q-EX-10', 'search vectors two stage 怎么检索？'],
]);

export function fuseRanks(original, extra) {
  if (!extra.length) return original;
  const scores = new Map();
  for (const [list, weight] of [[original, 1], [extra, 0.02]]) {
    [...new Set(list)].forEach((id, i) => {
      scores.set(id, (scores.get(id) ?? 0) + weight / (genome.rrfK + i + 1));
    });
  }
  return [...scores.keys()].sort((a, b) => scores.get(b) - scores.get(a)).slice(0, 10);
}

export function classifyRanks(q, before, after) {
  if (!q.shouldAbstain && !q.expectedIds?.length) return 'unscored';
  const ok = ids => q.shouldAbstain ? !ids.length : q.expectedIds.includes(ids[0]);
  return ok(before) ? (ok(after) ? 'bothCorrect' : 'regressed') : (ok(after) ? 'rescued' : 'bothWrong');
}

const ids = res => res.abstained ? [] : res.results.map(x => x.docId);

export async function compareQuery(query, index, search) {
  const { symbols, reason } = index.match(query);
  const original = await search(query, genome);
  const before = ids(original);
  if (!symbols.length) return { before, after: before, reason, symbols };
  try {
    const extra = await search(symbols.join(' '), genome);
    return { before, after: fuseRanks(before, ids(extra)), reason, symbols };
  } catch {
    return { before, after: before, reason: 'expansion_failed', symbols: [] };
  }
}

export async function runGenesisLab(options = {}) {
  if (!options || Object.getPrototypeOf(options) !== Object.prototype || Reflect.ownKeys(options).length) {
    throw new Error('G1 only permits the built-in development fixture and fixed template');
  }
  return withGenesisDevelopmentFixture(async (dev, words, search) => {
    const index = buildSymbolIndex(words.flatMap(w =>
      w.text.match(/(?:--)?[A-Za-z][A-Za-z0-9]*(?:[_.-][A-Za-z0-9]+)*/g) ?? []));
    const rows = [];
    const groups = {};
    for (const q of dev) {
      const variants = [[q.shouldAbstain ? 'abstain' : q.category, q.query]];
      if (spoken.has(q.id)) variants.push(['spoken', spoken.get(q.id)]);
      for (const [group, query] of variants) {
        const start = performance.now();
        const pair = await compareQuery(query, index, search);
        const outcome = classifyRanks(q, pair.before, pair.after);
        const counts = groups[group] ??= { bothCorrect: 0, bothWrong: 0, rescued: 0, regressed: 0, unscored: 0 };
        counts[outcome]++;
        rows.push({ sourceId: q.id, group, query, expectedIds: q.expectedIds ?? [],
          outcome, ...pair, elapsedMs: performance.now() - start });
      }
    }
    return { split: 'dev', promoted: false, sources: dev.length, groups, rows };
  });
}
