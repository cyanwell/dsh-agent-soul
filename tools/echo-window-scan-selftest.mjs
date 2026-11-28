// Exact-parity and resource-lifecycle test for the window scan pool. No DB/model needed.
process.env.AGENT_SOUL_WINDOW_WORKERS = '2';
process.env.AGENT_SOUL_WINDOW_WORKERS_IDLE_MS = '10000';
const { parallelScores, scanPoolStats, shutdownScanPool } = await import('../src/db/echo-window-scan-pool.mjs');
const n = 10001, dim = 32;
const flatSab = new SharedArrayBuffer(n * dim * 4);
const normSab = new SharedArrayBuffer(n * 8);
const flat = new Float32Array(flatSab);
const norms = new Float64Array(normSab);
const q = new Float64Array(dim);
for (let i = 0; i < dim; i += 1) q[i] = Math.sin(i * 0.37) / 7 + i / 10000;
for (let k = 0; k < n; k += 1) {
  const off = k * dim; let vn = 0;
  for (let i = 0; i < dim; i += 1) { const v = Math.fround(Math.sin((k + 1) * (i + 3) * 0.013)); flat[off + i] = v; vn += v * v; }
  norms[k] = Math.sqrt(vn);
}
function serial() { let qn = 0; for (let i = 0; i < dim; i += 1) qn += q[i] * q[i]; const qnorm = Math.sqrt(qn) || 1; const out = new Float64Array(n); for (let k = 0; k < n; k += 1) { const off = k * dim; let dot = 0; for (let i = 0; i < dim; i += 1) dot += q[i] * flat[off + i]; const vnorm = norms[k]; out[k] = vnorm === 0 ? 0 : dot / (qnorm * vnorm); } return out; }
try {
  const expected = serial();
  const actual = parallelScores(flat, norms, n, dim, q);
  if (!actual) throw new Error('parallel path not used');
  let mismatch = -1; for (let k = 0; k < n; k += 1) if (!Object.is(actual[k], expected[k])) { mismatch = k; break; }
  if (mismatch >= 0) throw new Error('score bit mismatch at row ' + mismatch + ': ' + actual[mismatch] + ' vs ' + expected[mismatch]);
  const st = scanPoolStats(); if (!st || st.workers !== 2) throw new Error('worker cap not honored: ' + JSON.stringify(st));
  if (parallelScores(flat, norms, 9999, dim, q) !== null) throw new Error('small matrix should use serial path');
  console.log(JSON.stringify({ ok: true, rows: n, dim, workers: st.workers, scoreParity: 'bit-identical', smallMatrixFallback: true }));
  await new Promise((resolve) => setTimeout(resolve, 10500));
  if (scanPoolStats() !== null) throw new Error('idle pool was not reclaimed');
  console.log(JSON.stringify({ idlePoolReclaimed: true }));
} finally { shutdownScanPool(); }