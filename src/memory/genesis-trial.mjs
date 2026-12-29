import { parentPort, workerData } from 'node:worker_threads';
import { withGenesisDevelopmentFixture } from './darwin-evaluator.mjs';
import { DEFAULT_ECHO_GENOME } from '../db/echo-evolution.mjs';
import { buildSymbolIndex } from './genesis-symbols.mjs';

// Match against the allowed corpus only. Never use a model, production history or holdout.
export function trial({ query, correction, phase }) {
  return withGenesisDevelopmentFixture(async (_, words, search) => {
    const tokens = w => w.text.match(/(?:--)?[A-Za-z][A-Za-z0-9]*(?:[_.-][A-Za-z0-9]+)*/g) ?? [];
    const targets = words.filter(w => tokens(w).includes(correction));
    const { symbols } = buildSymbolIndex(words.flatMap(tokens)).match(query);
    if (targets.length !== 1 || symbols.length !== 1 || symbols[0] !== correction) return 'unsupported';
    const text = phase === 'baseline' ? query : query+' '+correction;
    const result = await search(text, DEFAULT_ECHO_GENOME);
    return !result.abstained && result.results[0]?.docId === targets[0].id ? 'hit' : 'miss';
  });
}
if (parentPort && workerData?.genesisTrial) parentPort.postMessage(await trial(workerData.genesisTrial));
