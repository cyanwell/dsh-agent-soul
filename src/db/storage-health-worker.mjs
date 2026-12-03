import { parentPort, workerData } from 'node:worker_threads';
import { inspectTieredStorageHealth } from './tiered-storage.mjs';

try {
  const report = inspectTieredStorageHealth({
    libraryDir: workerData && workerData.libraryDir,
    metaPath: workerData && workerData.metaPath,
    fast: true,
  });
  parentPort.postMessage({ ok: true, report });
} catch (err) {
  parentPort.postMessage({
    ok: false,
    code: (err && err.code) || 'STORAGE_HEALTH_ERROR',
    error: String((err && err.message) || err).slice(0, 200),
  });
}
