#!/usr/bin/env node
import assert from 'node:assert/strict';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { register } from 'node:module';
import { fileURLToPath, pathToFileURL } from 'node:url';

const ROOT = fs.mkdtempSync(path.join(os.tmpdir(), 'echo-window-worker-constructor-'));
const POOL = fileURLToPath(new URL('../src/db/echo-window-scan-pool.mjs', import.meta.url));
const workerPath = path.join(ROOT, 'mock-worker.mjs');
const osPath = path.join(ROOT, 'mock-os.mjs');
const loaderPath = path.join(ROOT, 'loader.mjs');

fs.writeFileSync(workerPath, [
  'export const workerState={constructed:0,terminated:0,listenersRemoved:0};',
  "export class Worker{constructor(){workerState.constructed+=1;if(workerState.constructed===2)throw new Error('simulated second Worker constructor failure');}on(){return this;}unref(){}removeAllListeners(){workerState.listenersRemoved+=1;return this;}terminate(){workerState.terminated+=1;return Promise.resolve(0);}}"
].join('\n'));
fs.writeFileSync(osPath, "export default {availableParallelism(){return 3;},cpus(){return [{}, {}, {}];}};");
const loaderSource = [
  'const poolUrl=' + JSON.stringify(pathToFileURL(POOL).href) + ';',
  'const workerUrl=' + JSON.stringify(pathToFileURL(workerPath).href) + ';',
  'const osUrl=' + JSON.stringify(pathToFileURL(osPath).href) + ';',
  "export async function resolve(specifier,context,nextResolve){if(context.parentURL===poolUrl&&specifier==='node:worker_threads')return {url:workerUrl,shortCircuit:true};if(context.parentURL===poolUrl&&specifier==='node:os')return {url:osUrl,shortCircuit:true};return nextResolve(specifier,context);}"
].join('\n');
fs.writeFileSync(loaderPath, loaderSource);

try {
  process.env.AGENT_SOUL_WINDOW_WORKERS = '2';
  const { workerState } = await import(pathToFileURL(workerPath).href);
  register(pathToFileURL(loaderPath).href, pathToFileURL(import.meta.url));
  const { parallelScores, scanPoolStats, shutdownScanPool } = await import(pathToFileURL(POOL).href);
  const n = 10000, dim = 4;
  const flat = new Float32Array(new SharedArrayBuffer(n * dim * 4));
  const norms = new Float64Array(new SharedArrayBuffer(n * 8));
  const q = new Float64Array(dim);
  q[0] = 1;
  const result = parallelScores(flat, norms, n, dim, q);
  console.log('constructor_failure_state=' + JSON.stringify({ resultIsNull: result === null, ...workerState, pool: scanPoolStats() }));
  assert.equal(result, null);
  assert.equal(workerState.constructed, 2, 'second constructor must fail after one worker exists');
  assert.equal(workerState.terminated, 1, 'every created worker must be terminated');
  assert.equal(workerState.listenersRemoved, 1, 'created worker listeners must be removed');
  assert.equal(scanPoolStats(), null, 'partial pool must not be published');
  shutdownScanPool();
  console.log(JSON.stringify({ ok: true, constructorThrowsMidPool: true, terminated: workerState.terminated, listenersRemoved: workerState.listenersRemoved }));
} finally {
  delete process.env.AGENT_SOUL_WINDOW_WORKERS;
  fs.rmSync(ROOT, { recursive: true, force: true });
}
