import { parentPort, workerData } from 'node:worker_threads';
const { sab, flatOff, normsSab, normsOff, dim, scoresSab, ctrlSab } = workerData;
const flat = new Float32Array(sab, flatOff);
const norms = new Float64Array(normsSab, normsOff);
const ctrl = new Int32Array(ctrlSab);
const scores = new Float64Array(scoresSab);
parentPort.on('message', (msg) => {
  const q = msg.q;
  const start = msg.start;
  const end = msg.end;
  let qn = 0;
  for (let i = 0; i < dim; i += 1) qn += q[i] * q[i];
  const qnorm = Math.sqrt(qn) || 1;
  for (let k = start; k < end; k += 1) {
    const off = k * dim;
    let dot = 0;
    for (let i = 0; i < dim; i += 1) dot += q[i] * flat[off + i];
    const vnorm = norms[k];
    scores[k] = vnorm === 0 ? 0 : dot / (qnorm * vnorm);
  }
  Atomics.add(ctrl, 0, 1);
  Atomics.notify(ctrl, 0);
});
