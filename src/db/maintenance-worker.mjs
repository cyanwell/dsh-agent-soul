// src/db/maintenance-worker.mjs — Off-thread SQLite maintenance helper
// Keeps POST /api/storage/maintain from blocking the HTTP main thread / /api/health.
import { isMainThread, parentPort, workerData, Worker } from 'node:worker_threads';
import { openDatabase } from './engine.mjs';
import { runDatabaseMaintenance } from './tiered-storage.mjs';

if (!isMainThread && parentPort && workerData?.__maintenanceWorker === true) {
  try {
    const db = openDatabase(workerData.metaPath, { readOnly: false });
    try {
      const result = runDatabaseMaintenance(db, {
        readonly: false,
        vacuum: Boolean(workerData.vacuum),
      });
      parentPort.postMessage({ ok: true, result });
    } finally {
      try { db.close(); } catch { /* ignore */ }
    }
  } catch (err) {
    parentPort.postMessage({
      ok: false,
      error: String((err && err.message) || err).slice(0, 200),
    });
  }
}

export function runDatabaseMaintenanceOffThread(metaPath, { vacuum = false, timeoutMs = 60_000 } = {}) {
  return new Promise((resolve, reject) => {
    let settled = false;
    const worker = new Worker(new URL(import.meta.url), {
      workerData: { __maintenanceWorker: true, metaPath, vacuum },
      execArgv: [],
    });
    const timer = setTimeout(() => {
      if (settled) return;
      settled = true;
      worker.terminate().catch(() => {});
      reject(new Error('database maintenance worker timed out'));
    }, timeoutMs);
    if (typeof timer.unref === 'function') timer.unref();
    const done = (fn, val) => {
      if (settled) return;
      settled = true;
      clearTimeout(timer);
      fn(val);
    };
    worker.once('message', (msg) => {
      if (msg && msg.ok) done(resolve, msg.result || {});
      else done(reject, new Error((msg && msg.error) || 'database maintenance failed'));
    });
    worker.once('error', (err) => done(reject, err));
    worker.once('exit', (code) => {
      if (!settled) done(reject, new Error(`database maintenance worker exited with code ${code}`));
    });
  });
}
