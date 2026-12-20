// Paired, cluster-resampled audit for echo-route-audit.mjs. No model or private
// transcripts are required here. Treat missing labels as zero in the primary
// comparison and also show the subset supported by explicit references.
import { readFileSync } from 'node:fs';
import { resolve, join } from 'node:path';
import { pathToFileURL } from 'node:url';

const read = file => JSON.parse(readFileSync(file, 'utf8'));
const fraction = x => Number(x.toFixed(7));
const valid = x => Number.isFinite(x) && x >= 0 && x <= 1;

function randomSource(seed) {
  let state = seed >>> 0;
  return () => {
    state = (Math.imul(state, 1664525) + 1013904223) >>> 0;
    return state / 4294967296;
  };
}

function indexRows(rows) {
  const map = new Map();
  for (const row of rows) {
    if (!row?.id || map.has(row.id)) throw new Error('Missing or duplicate question ID');
    if (!row.cluster || typeof row.unanswerable !== 'boolean') throw new Error('Missing cluster or label');
    if (typeof row.abstained !== 'boolean') throw new Error('Missing gate decision');
    if (row.recall !== null && !valid(row.recall)) throw new Error('Invalid recall');
    if (!valid(row.mrr)) throw new Error('Invalid reciprocal rank');
    map.set(row.id, row);
  }
  return map;
}

function estimate(pairs, score, draws, seed) {
  const blocks = new Map();
  let sum = 0, base = 0, wins = 0, losses = 0;
  for (const [a, b] of pairs) {
    const block = blocks.get(a.cluster) || { sum: 0, n: 0 };
    const oldValue = score(a);
    const delta = score(b) - oldValue;
    if (!valid(oldValue) || !valid(score(b))) throw new Error('Non-finite paired outcome');
    sum += delta;
    base += oldValue;
    wins += Number(delta > 0);
    losses += Number(delta < 0);
    block.sum += delta;
    block.n++;
    blocks.set(a.cluster, block);
  }
  const n = pairs.length;
  if (n === 0) return null;
  const groups = Array.from(blocks.values());
  const result = {
    n, clusters: groups.length,
    before: fraction(base / n), after: fraction((base + sum) / n),
    delta: fraction(sum / n), wins, losses, ties: n - wins - losses,
    ci95: null, leaveOneClusterOut: null,
  };
  if (blocks.size < 2) return result;
  const leaveOut = groups.map(g => (sum - g.sum) / (n - g.n));
  result.leaveOneClusterOut = [fraction(Math.min(...leaveOut)), fraction(Math.max(...leaveOut))];
  const rng = randomSource(seed);
  const sample = new Float64Array(draws);
  for (let i = 0; i < draws; i++) {
    let count = 0, diff = 0;
    for (let j = 0; j < groups.length; j++) {
      const chosen = groups[Math.floor(rng() * groups.length)];
      diff += chosen.sum;
      count += chosen.n;
    }
    sample[i] = diff / count;
  }
  sample.sort();
  const quantile = p => fraction(sample[Math.floor((draws - 1) * p)]);
  result.ci95 = [quantile(.025), quantile(.975)];
  return result;
}

export function comparePaired(before, after, { draws = 10000, seed = 433 } = {}) {
  if (!Number.isSafeInteger(draws) || draws < 200 || draws > 100000) throw new Error('Invalid draw count');
  const a = indexRows(before);
  const b = indexRows(after);
  if (!a.size || a.size !== b.size) throw new Error('Question set size mismatch');
  const pairs = [...a.keys()].sort().map(id => {
    const x = a.get(id), y = b.get(id);
    if (!y || x.cluster !== y.cluster || x.unanswerable !== y.unanswerable ||
        Boolean(x.weakReference) !== Boolean(y.weakReference) ||
        (x.recall == null) !== (y.recall == null)) throw new Error('Unpaired question or reference mismatch');
    return [x, y];
  });
  const pos = pairs.filter(([x]) => !x.unanswerable);
  const negative = pairs.filter(([x]) => x.unanswerable);
  const explicit = pos.filter(([x]) => x.recall != null && !x.weakReference);
  const calc = (subset, score) => estimate(subset, score, draws, seed);
  return {
    positive: pos.length, negative: negative.length,
    missing: pos.filter(([x]) => x.recall === null).length,
    weak: pos.filter(([x]) => x.weakReference).length,
    recall: calc(pos, r => r.recall ?? 0),
    explicitRecall: calc(explicit, r => r.recall),
    mrr: calc(pos, r => r.mrr),
    abstainOnMissing: calc(negative, r => Number(r.abstained)),
    abstainOnPresent: calc(pos, r => Number(r.abstained)),
  };
}

export function summariseDirectory(dir) {
  const report = read(join(dir, 'summary.json'));
  const stats = {holdout:report.holdout, corpusHash:report.corpusHash, sample:report.questionSampleSeed,
    seed:433, draws:10000, comparisons:{}};
  for (const [name, values] of Object.entries(report.tracks)) {
    // T4 is a fixed set of cases, reported as counts. Its grading contract
    // is different from the three question-answering datasets.
    if (!['t1', 't2', 't5'].includes(name)) continue;
    if (!values.v432 || !values.adaptive) throw new Error('Need v432 and adaptive rows');
    const current = read(join(dir, name + '-adaptive.json'));
    stats.comparisons[name] = {};
    for (const arm of ['v432', 'hybrid', 'lexical', 'proposal']) {
      if (!values[arm]) continue;
      const previous = read(join(dir, name + '-' + arm + '.json'));
      const comparison = comparePaired(previous, current);
      const expected = values.adaptive.recallAtK;
      if (!valid(expected) || !comparison.recall || Math.abs(comparison.recall.after - expected) > .00011 ||
          Math.abs(comparison.recall.before - values[arm].recallAtK) > .00011) {
        throw new Error('Inconsistent primary recall for ' + name + '/' + arm);
      }
      stats.comparisons[name][arm] = comparison;
    }
  }
  return stats;
}

if (process.argv[1] && pathToFileURL(resolve(process.argv[1])).href === import.meta.url) {
  if (!process.argv[2]) throw new Error('Pass a directory created with echo-route-audit.mjs and --baseline-root');
  console.log(JSON.stringify(summariseDirectory(resolve(process.argv[2])), null, 2));
}
