import fs from 'node:fs/promises';
import path from 'node:path';
import { randomUUID } from 'node:crypto';
import { Worker } from 'node:worker_threads';
import { readonlyEnabled } from '../security/write-manifest.mjs';

const running = new Set();
const reportPath = dir => path.resolve(dir, 'genesis', 'latest.json');

export async function readGenesisReport(dir) {
  let text;
  try {
    text = await fs.readFile(reportPath(dir), 'utf8');
  } catch (error) {
    if (error.code === 'ENOENT') return null;
    throw error;
  }
  const report = JSON.parse(text);
  if (report?.schema !== 1 || report.split !== 'dev' || report.promoted !== false ||
      !Array.isArray(report.rows) || !report.groups || !Number.isFinite(Date.parse(report.createdAt))) {
    throw new Error('Invalid Genesis report');
  }
  return report;
}

function evaluate() {
  return new Promise((resolve, reject) => {
    const worker = new Worker(new URL('./genesis-worker.mjs', import.meta.url), { execArgv: [] });
    let result;
    worker.once('message', data => { result = data; });
    worker.once('error', reject);
    worker.once('exit', code => {
      if (code === 0 && result?.split === 'dev' && result.promoted === false) resolve(result);
      else reject(new Error('Genesis experiment failed'));
    });
  });
}

export async function runGenesisReport(dir) {
  const file = reportPath(dir);
  if (running.has(file)) throw Object.assign(new Error('Experiment in progress'), { code: 'GENESIS_BUSY' });
  if (readonlyEnabled()) throw new Error('Read-only mode');
  running.add(file);
  const tmp = file + '.' + randomUUID() + '.tmp';
  try {
    const result = await evaluate();
    const report = { schema: 1, createdAt: new Date().toISOString(), ...result };
    await fs.mkdir(path.dirname(file), { recursive: true });
    await fs.writeFile(tmp, JSON.stringify(report), { flag: 'wx', mode: 0o600 });
    await fs.rename(tmp, file);
    return report;
  } finally {
    running.delete(file);
    await fs.rm(tmp, { force: true }).catch(() => {});
  }
}
