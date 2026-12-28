import {isMainThread,parentPort,workerData} from 'node:worker_threads';
import {evaluateIsolatedCompaction} from './context-manager.mjs';

// This worker has no append path. The caller retains the live source,
// verifies its revision and owns all durable changes.
if(!isMainThread && parentPort) {
  try {parentPort.postMessage(evaluateIsolatedCompaction(workerData))}
  catch {parentPort.postMessage({skipped:'compaction-worker-failed'})}
}
