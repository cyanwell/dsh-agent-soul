// src/db/echo-status-worker.mjs —— 在独立 Worker 线程执行只读 ECHO 权威源状态采样
// ============================================================================
// 为什么需要独立 Worker：
//   生产环境 meta.sqlite 可达十余 GB（数十万词条与 FTS5 索引），
//   store.echoSourceStatus() 对 FTS5 虚拟表做 GROUP BY 统计时可能耗时数十秒。
//   如果在 Node 主事件循环同步执行，会直接冻结 HTTP /api/health、MCP 与所有页面。
//   本 Worker 在子线程以 readonly 模式打开库：
//     - 小库（< 32MB）：直接跑精确 echoSourceStatus() 毫秒级返回；
//     - 大库（>= 32MB）：先用覆盖索引与 fts_docsize 毫秒级返回 fast 摘要，
//       再在子线程后台跑完精确 echoSourceStatus() 回填 exact，主线程全程 0ms 阻塞。

import fs from 'node:fs';
import { parentPort, workerData } from 'node:worker_threads';
import { openMetaStore } from './index.mjs';

const LARGE_DB_THRESHOLD_BYTES = 32 * 1024 * 1024;

function dbTotalBytes(dbPath) {
  let total = 0;
  for (const suffix of ['', '-wal']) {
    try {
      const st = fs.statSync(dbPath + suffix);
      if (st && Number.isFinite(st.size)) total += st.size;
    } catch {}
  }
  return total;
}

function readFastSnapshot(db) {
  const required = [
    'echo_index_sources',
    'echo_words',
    'echo_words_fts',
    'echo_summaries',
    'echo_summaries_fts',
    'echo_summary_src_seqs',
    'echo_source_builds',
  ];
  const present = new Set(
    db.prepare("SELECT name FROM sqlite_master WHERE type IN ('table','view')").all().map((r) => r.name)
  );
  if (!required.every((name) => present.has(name))) {
    return { available: null, aligned: null, rows: null };
  }

  db.exec('SAVEPOINT echo_source_status_fast');
  let baseRows;
  let totalWordsFts = null;
  let totalSummariesFts = null;
  try {
    baseRows = db.prepare([
      'SELECT s.echo_source_id AS source_id, s.namespace AS namespace, s.source_version AS source_version,',
      's.generation AS generation, s.state AS state, s.cursor_seq AS cursor_seq,',
      's.words_count AS declared_words, s.summaries_count AS declared_summaries, s.src_seq_count AS declared_src_seqs,',
      '(SELECT COUNT(*) FROM echo_words w WHERE w.echo_source_id=s.echo_source_id) AS words,',
      '(SELECT COUNT(*) FROM echo_summaries m WHERE m.echo_source_id=s.echo_source_id) AS summaries,',
      '(SELECT COALESCE(SUM(m.src_seq_count),0) FROM echo_summaries m WHERE m.echo_source_id=s.echo_source_id) AS declared_seq_rows,',
      '(SELECT COUNT(*) FROM echo_summary_src_seqs q WHERE q.echo_source_id=s.echo_source_id) AS seq_rows,',
      's.built_at AS built_at, s.imported_at AS imported_at',
      'FROM echo_index_sources s ORDER BY s.echo_source_id LIMIT 65',
    ].join(' ')).all();

    if (present.has('echo_words_fts_docsize')) {
      const r = db.prepare('SELECT COUNT(*) AS n FROM echo_words_fts_docsize').get();
      totalWordsFts = r ? Number(r.n) : null;
    }
    if (present.has('echo_summaries_fts_docsize')) {
      const r = db.prepare('SELECT COUNT(*) AS n FROM echo_summaries_fts_docsize').get();
      totalSummariesFts = r ? Number(r.n) : null;
    }
  } finally {
    db.exec('RELEASE echo_source_status_fast');
  }

  const truncated = baseRows.length > 64;
  const sliced = baseRows.slice(0, 64);
  const sumWords = sliced.reduce((acc, r) => acc + Number(r.words || 0), 0);
  const sumSummaries = sliced.reduce((acc, r) => acc + Number(r.summaries || 0), 0);

  // 快速阶段尚未完成按 source 分组的 FTS5 全表扫描，因此不声称已完全对齐（aligned 保持 null，
  // 仅当检测到明确基表计数违背时才标 false），等后台 exact 结果返回后再给出最终真值。
  const rows = sliced.map((row) => {
    const words = Number(row.words || 0);
    const summaries = Number(row.summaries || 0);
    const srcSeqs = Number(row.seq_rows || 0);
    const declaredWords = Number(row.declared_words || 0);
    const declaredSummaries = Number(row.declared_summaries || 0);
    const declaredSrcSeqs = Number(row.declared_src_seqs || 0);
    const declaredSeqRows = Number(row.declared_seq_rows || 0);

    const baseMismatch =
      words !== declaredWords ||
      summaries !== declaredSummaries ||
      srcSeqs !== declaredSrcSeqs ||
      declaredSeqRows !== srcSeqs;

    const singleSource = sliced.length === 1 && !truncated;
    const wordsFts = singleSource ? totalWordsFts : (totalWordsFts === sumWords ? words : null);
    const summariesFts = singleSource ? totalSummariesFts : (totalSummariesFts === sumSummaries ? summaries : null);

    let rowAligned = null;
    if (baseMismatch) {
      rowAligned = false;
    } else if (singleSource && totalWordsFts !== null && totalSummariesFts !== null) {
      if (totalWordsFts !== words || totalSummariesFts !== summaries) rowAligned = false;
    }

    return {
      sourceId: row.source_id,
      namespace: row.namespace,
      sourceVersion: row.source_version,
      generation: Number(row.generation),
      state: row.state,
      cursorSeq: Number(row.cursor_seq),
      counts: {
        words,
        wordsFts,
        summaries,
        summariesFts,
        srcSeqs,
        declaredSrcSeqs,
      },
      builtAt: row.built_at,
      importedAt: row.imported_at,
      aligned: rowAligned,
    };
  });

  const anyFalse = rows.some((r) => r.aligned === false);
  return {
    available: true,
    aligned: truncated ? null : (anyFalse ? false : null),
    truncated,
    rows,
    provisional: true,
  };
}

function main() {
  const dbPath = workerData && workerData.dbPath;
  if (!dbPath || typeof dbPath !== 'string') {
    parentPort.postMessage({ kind: 'error', error: 'dbPath is required' });
    return;
  }

  let store = null;
  try {
    const bytes = dbTotalBytes(dbPath);
    const threshold = Number(workerData.largeDbThresholdBytes) > 0
      ? Number(workerData.largeDbThresholdBytes)
      : LARGE_DB_THRESHOLD_BYTES;

    store = openMetaStore({ path: dbPath, mode: 'readonly' });
    store.assertOpen();
    store.ensureReady();
    if (workerData.op === 'deep-stats') {
      const stats=store.echoStats({deep:true,includeCursorJson:workerData.includeCursorJson===true});
      parentPort.postMessage({kind:'stats',data:stats});
      return;
    }

    if (bytes >= threshold) {
      try {
        const fast = readFastSnapshot(store.db);
        parentPort.postMessage({ kind: 'fast', data: fast });
      } catch {
        // fast 失败不影响继续执行精确统计
      }
    }

    const exact = store.echoSourceStatus();
    parentPort.postMessage({ kind: 'exact', data: exact });
  } catch (err) {
    parentPort.postMessage({
      kind: 'error',
      ...(workerData?.op==='deep-stats' ? {code:err?.code||'ECHO_QUERY_FAILED'} : {}),
      error: workerData?.op==='deep-stats' ? 'ECHO deep audit unavailable' :
        String((err && err.message) || err || 'worker failed').slice(0, 240),
    });
  } finally {
    if (store) {
      try { store.close(); } catch {}
    }
  }
}

main();
