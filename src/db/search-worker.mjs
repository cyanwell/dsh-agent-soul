// src/db/search-worker.mjs —— 大库非阻塞会话帧检索 Worker
// 避免对十余 GB 的 meta.sqlite 做英文/符号 raw-scan 时在 Node 主事件循环同步冻结数百秒。

import { parentPort, workerData } from 'node:worker_threads';
import { openMetaStore } from './index.mjs';

function main() {
  const { dbPath, q, limit } = workerData || {};
  if (!dbPath || !q) {
    parentPort.postMessage({ ok: false, code: 'INVALID_INPUT', error: 'dbPath and q are required' });
    return;
  }
  let store = null;
  try {
    store = openMetaStore({ path: dbPath, mode: 'readonly' });
    const r = store.search(q, { limit });
    const hits = (r.results || []).slice(0, limit).map((h) => ({
      ptr: h.ptr,
      sessionId: h.sessionId,
      seq: h.seq,
      snippet: h.snippet,
      sourceId: h.sourceId,
    }));
    parentPort.postMessage({
      ok: true,
      hits,
      counts: { hits: hits.length, candidates: r.candidates, scanned: r.scanned },
      index: r.index || null,
      scanPath: r.scanPath || null,
      exhausted: r.exhausted === true,
    });
  } catch (e) {
    parentPort.postMessage({
      ok: false,
      code: (e && typeof e.code === 'string' && e.code) || 'SEARCH_FAILED',
      error: String((e && e.message) || e).slice(0, 300),
    });
  } finally {
    if (store) {
      try { store.close(); } catch {}
    }
  }
}

main();
