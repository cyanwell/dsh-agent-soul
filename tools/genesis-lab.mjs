import os from 'node:os';
import { runGenesisLab, compareQuery } from '../src/memory/genesis-lab.mjs';
import { withGenesisDevelopmentFixture } from '../src/memory/darwin-evaluator.mjs';
import { buildSymbolIndex } from '../src/memory/genesis-symbols.mjs';

function stats(times) {
  times.sort((a,b) => a-b);
  const at = p => times[Math.ceil(times.length * p) - 1];
  return { n: times.length, p50: at(.5), p95: at(.95), p99: at(.99) };
}

async function benchmark() {
  const symbols = Array.from({ length: 99999 }, (_, i) => 'ECHO_ITEM_' + i);
  symbols.push('ECHO_VECTOR_STALE');
  const start = performance.now();
  const index = buildSymbolIndex(symbols);
  const buildMs = performance.now() - start;
  const queries = ['查 echo vector stale', 'echo item 99998', '普通查询', 'echo item 2 '.repeat(20)];
  const times = [];
  let fallback = 0;
  for (let i = -1000; i < 10000; i++) {
    const query = queries[(i + 1000) % queries.length];
    const t = performance.now();
    const result = index.match(query);
    if (i < 0) continue;
    times.push(performance.now() - t);
    if (result.reason) fallback++;
  }
  const full = [];
  await withGenesisDevelopmentFixture(async (_, __, search) => {
    for (let i = 0; i < 104; i++) {
      const t = performance.now();
      await compareQuery(queries[i % queries.length], index, search);
      if (i >= 4) full.push(performance.now() - t);
    }
  });
  return { node: process.version, cpu: os.cpus()[0].model, concurrency: 1, dictionary: 'echo-item-v1',
    size: symbols.length, queryLengths: queries.map(q => q.length), buildMs, peakRSSKiB: process.resourceUsage().maxRSS,
    scanWarmup: 1000, scanMs: stats(times), fullWarmup: 4, fullMs: stats(full), fallbackRate: fallback / times.length };
}

const args = process.argv.slice(2);
if (args.length > 1 || (args.length && args[0] !== '--bench')) throw new Error('Usage: node tools/genesis-lab.mjs [--bench]');
console.log(JSON.stringify(args.length ? await benchmark() : await runGenesisLab(), null, 2));
