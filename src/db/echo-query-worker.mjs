// src/db/echo-query-worker.mjs —— 大库非阻塞 ECHO 真索引检索 Worker
// 避免在十余 GB 生产 meta.sqlite 上，每次 /api/echo/search 都在 Node 主线程触发
// echo_words_fts 全表 GROUP BY 扫描（耗时 14–107 秒），彻底消除主线程冻结。

import { parentPort, workerData } from 'node:worker_threads';
import { openMetaStore, buildQueryPlan, containsNeedle, makePtr } from './index.mjs';

const DEFAULT_SNIPPET_CHARS = 280;
const ECHO_SEARCH_BATCH = 64;
const ECHO_SUMMARY_PTR_PREFIX = 'idx';

const ECHO_WORD_MATCH_SQL = [
  'select f.echo_source_id as echo_source_id, f.word_ord as word_ord, f.session as session, f.seq as seq,',
  '       w.t as t, w.kind as kind, w.role as role, w.turn as turn, w.log as log,',
  '       w.len as len, w.truncated as truncated, w.text as raw_text, s.namespace as namespace,',
  '       bm25(echo_words_fts) as score',
  'from echo_words_fts f',
  'join echo_words w on w.echo_source_id = f.echo_source_id and w.word_ord = f.word_ord',
  'join echo_index_sources s on s.echo_source_id = w.echo_source_id',
  'where echo_words_fts match ?',
  '  and (? is null or w.echo_source_id = ?)',
  '  and (? is null or julianday(w.t) >= julianday(?))',
  '  and (? is null or julianday(w.t) <= julianday(?))',
  "  and (? = 1 or w.content_class = 'dialogue')",
  'order by score, w.echo_source_id, w.word_ord',
  'limit ? offset ?',
].join(' ');

const ECHO_WORD_RAW_SQL = [
  'select w.rowid as rid, w.echo_source_id as echo_source_id, w.word_ord as word_ord, w.session as session,',
  '       w.seq as seq, w.t as t, w.kind as kind, w.role as role, w.turn as turn, w.log as log,',
  '       w.len as len, w.truncated as truncated, w.text as raw_text, s.namespace as namespace',
  'from echo_words w join echo_index_sources s on s.echo_source_id = w.echo_source_id',
  'where w.rowid > ?',
  '  and (? is null or w.echo_source_id = ?)',
  '  and (? is null or julianday(w.t) >= julianday(?))',
  '  and (? is null or julianday(w.t) <= julianday(?))',
  "  and (? = 1 or w.content_class = 'dialogue')",
  'order by w.rowid limit ?',
].join(' ');

const ECHO_SUMMARY_MATCH_SQL = [
  'select f.echo_source_id as echo_source_id, f.cmp_id as cmp_id, m.t as t, m.session as session,',
  '       m.shadowed_tokens as shadowed_tokens, m.shadowed_chars as shadowed_chars, m.status as status,',
  '       m.summary as raw_text, s.namespace as namespace,',
  '       bm25(echo_summaries_fts) as score',
  'from echo_summaries_fts f',
  'join echo_summaries m on m.echo_source_id = f.echo_source_id and m.cmp_id = f.cmp_id',
  'join echo_index_sources s on s.echo_source_id = m.echo_source_id',
  'where echo_summaries_fts match ?',
  '  and (? is null or m.echo_source_id = ?)',
  '  and (? is null or julianday(m.t) >= julianday(?))',
  '  and (? is null or julianday(m.t) <= julianday(?))',
  'order by score, m.echo_source_id, m.cmp_id',
  'limit ? offset ?',
].join(' ');

const ECHO_SUMMARY_RAW_SQL = [
  'select m.rowid as rid, m.echo_source_id as echo_source_id, m.cmp_id as cmp_id, m.t as t, m.session as session,',
  '       m.shadowed_tokens as shadowed_tokens, m.shadowed_chars as shadowed_chars, m.status as status,',
  '       m.summary as raw_text, s.namespace as namespace',
  'from echo_summaries m join echo_index_sources s on s.echo_source_id = m.echo_source_id',
  'where m.rowid > ?',
  '  and (? is null or m.echo_source_id = ?)',
  '  and (? is null or julianday(m.t) >= julianday(?))',
  '  and (? is null or julianday(m.t) <= julianday(?))',
  'order by m.rowid limit ?',
].join(' ');

function verifyFastAlignment(db) {
  const required = [
    'echo_index_sources',
    'echo_words',
    'echo_words_fts',
    'echo_summaries',
    'echo_summaries_fts',
    'echo_summary_src_seqs',
  ];
  const present = new Set(
    db.prepare("SELECT name FROM sqlite_master WHERE type IN ('table','view')").all().map((r) => r.name)
  );
  const missing = required.filter((name) => !present.has(name));
  if (missing.length > 0) {
    return { ok: false, code: 'ECHO_INDEX_MISSING', error: 'missing ECHO tables: ' + missing.join(', ') };
  }

  const sources = db.prepare([
    'SELECT s.echo_source_id AS sid, s.words_count AS dw, s.summaries_count AS ds, s.src_seq_count AS dq,',
    '(SELECT COUNT(*) FROM echo_words w WHERE w.echo_source_id=s.echo_source_id) AS w,',
    '(SELECT COUNT(*) FROM echo_summaries m WHERE m.echo_source_id=s.echo_source_id) AS sm,',
    '(SELECT COALESCE(SUM(m.src_seq_count),0) FROM echo_summaries m WHERE m.echo_source_id=s.echo_source_id) AS dsq,',
    '(SELECT COUNT(*) FROM echo_summary_src_seqs q WHERE q.echo_source_id=s.echo_source_id) AS sq',
    'FROM echo_index_sources s',
  ].join(' ')).all();

  let sumW = 0;
  let sumS = 0;
  for (const s of sources) {
    const w = Number(s.w || 0);
    const sm = Number(s.sm || 0);
    const sq = Number(s.sq || 0);
    const dsq = Number(s.dsq || 0);
    if (w !== Number(s.dw || 0) || sm !== Number(s.ds || 0) || sq !== Number(s.dq || 0) || sq !== dsq) {
      return { ok: false, code: 'ECHO_INDEX_STALE', error: 'ECHO source base counts differ from declared counts' };
    }
    sumW += w;
    sumS += sm;
  }

  if (present.has('echo_words_fts_docsize')) {
    const wf = Number(db.prepare('SELECT COUNT(*) AS n FROM echo_words_fts_docsize').get().n);
    if (wf !== sumW) {
      return { ok: false, code: 'ECHO_INDEX_STALE', error: 'echo_words_fts docsize mismatch' };
    }
  }
  if (present.has('echo_summaries_fts_docsize')) {
    const sf = Number(db.prepare('SELECT COUNT(*) AS n FROM echo_summaries_fts_docsize').get().n);
    if (sf !== sumS) {
      return { ok: false, code: 'ECHO_INDEX_STALE', error: 'echo_summaries_fts docsize mismatch' };
    }
  }

  return { ok: true, aligned: true, sourceIds: sources.map((s) => String(s.sid)) };
}

function parseIsoBound(value, field) {
  if (!value) return null;
  const ms = Date.parse(String(value));
  if (!Number.isFinite(ms)) {
    const err = new Error(field + ' is not a valid ISO-8601 time');
    err.code = 'INVALID_INPUT';
    throw err;
  }
  return new Date(ms).toISOString();
}

function capSnippet(raw) {
  const txt = String(raw || '');
  return txt.length > DEFAULT_SNIPPET_CHARS ? txt.slice(0, DEFAULT_SNIPPET_CHARS) + '…' : txt;
}

function scanWords(db, plan, filters, limit) {
  const out = { results: [], candidates: 0, scanned: 0, batches: 0, exhausted: false };
  if (plan.matchMode === 'bigram') {
    const stmt = db.prepare(ECHO_WORD_MATCH_SQL);
    let offset = 0;
    for (;;) {
      const rows = stmt.all(
        plan.expression,
        filters.echoSourceId, filters.echoSourceId,
        filters.since, filters.since,
        filters.until, filters.until,
        filters.includeNonDialogue ? 1 : 0,
        ECHO_SEARCH_BATCH, offset
      );
      out.batches += 1;
      if (rows.length === 0) { out.exhausted = true; return out; }
      out.candidates += rows.length;
      out.scanned += rows.length;
      offset += rows.length;
      for (const row of rows) {
        if (!containsNeedle(row.raw_text, plan.needle)) continue;
        out.results.push({
          surface: 'words',
          ptr: makePtr(row.namespace, row.session, Number(row.seq)),
          echoSourceId: row.echo_source_id,
          namespace: row.namespace,
          session: row.session,
          seq: Number(row.seq),
          wordOrd: Number(row.word_ord),
          cmpId: null,
          t: row.t,
          role: row.role !== undefined ? row.role : null,
          kind: row.kind !== undefined ? row.kind : null,
          status: null,
          truncated: Number(row.truncated) === 1,
          snippet: capSnippet(row.raw_text),
          score: row.score === undefined ? null : row.score,
          matchMode: plan.matchMode,
        });
        if (out.results.length >= limit) return out;
      }
      if (rows.length < ECHO_SEARCH_BATCH) { out.exhausted = true; return out; }
    }
  }
  const stmt = db.prepare(ECHO_WORD_RAW_SQL);
  let cursor = -1;
  for (;;) {
    const rows = stmt.all(
      cursor,
      filters.echoSourceId, filters.echoSourceId,
      filters.since, filters.since,
      filters.until, filters.until,
      filters.includeNonDialogue ? 1 : 0,
      ECHO_SEARCH_BATCH
    );
    out.batches += 1;
    if (rows.length === 0) { out.exhausted = true; return out; }
    out.candidates += rows.length;
    out.scanned += rows.length;
    for (const row of rows) {
      cursor = row.rid;
      if (!containsNeedle(row.raw_text, plan.needle)) continue;
      out.results.push({
        surface: 'words',
        ptr: makePtr(row.namespace, row.session, Number(row.seq)),
        echoSourceId: row.echo_source_id,
        namespace: row.namespace,
        session: row.session,
        seq: Number(row.seq),
        wordOrd: Number(row.word_ord),
        cmpId: null,
        t: row.t,
        role: row.role !== undefined ? row.role : null,
        kind: row.kind !== undefined ? row.kind : null,
        status: null,
        truncated: Number(row.truncated) === 1,
        snippet: capSnippet(row.raw_text),
        score: null,
        matchMode: plan.matchMode,
      });
      if (out.results.length >= limit) return out;
    }
    if (rows.length < ECHO_SEARCH_BATCH) { out.exhausted = true; return out; }
  }
}

function scanSummaries(db, plan, filters, limit) {
  const out = { results: [], candidates: 0, scanned: 0, batches: 0, exhausted: false };
  const push = (row, score) => {
    out.results.push({
      surface: 'summaries',
      ptr: ECHO_SUMMARY_PTR_PREFIX + ':' + row.cmp_id,
      echoSourceId: row.echo_source_id,
      namespace: row.namespace,
      session: row.session,
      seq: null,
      wordOrd: null,
      cmpId: row.cmp_id,
      t: row.t,
      role: null,
      kind: null,
      status: row.status !== undefined ? row.status : null,
      truncated: false,
      snippet: capSnippet(row.raw_text),
      score: score === undefined ? null : score,
      matchMode: plan.matchMode,
    });
  };
  if (plan.matchMode === 'bigram') {
    const stmt = db.prepare(ECHO_SUMMARY_MATCH_SQL);
    let offset = 0;
    for (;;) {
      const rows = stmt.all(
        plan.expression,
        filters.echoSourceId, filters.echoSourceId,
        filters.since, filters.since,
        filters.until, filters.until,
        ECHO_SEARCH_BATCH, offset
      );
      out.batches += 1;
      if (rows.length === 0) { out.exhausted = true; return out; }
      out.candidates += rows.length;
      out.scanned += rows.length;
      offset += rows.length;
      for (const row of rows) {
        if (!containsNeedle(row.raw_text, plan.needle)) continue;
        push(row, row.score);
        if (out.results.length >= limit) return out;
      }
      if (rows.length < ECHO_SEARCH_BATCH) { out.exhausted = true; return out; }
    }
  }
  const stmt = db.prepare(ECHO_SUMMARY_RAW_SQL);
  let cursor = -1;
  for (;;) {
    const rows = stmt.all(
      cursor,
      filters.echoSourceId, filters.echoSourceId,
      filters.since, filters.since,
      filters.until, filters.until,
      ECHO_SEARCH_BATCH
    );
    out.batches += 1;
    if (rows.length === 0) { out.exhausted = true; return out; }
    out.candidates += rows.length;
    out.scanned += rows.length;
    for (const row of rows) {
      cursor = row.rid;
      if (!containsNeedle(row.raw_text, plan.needle)) continue;
      push(row, null);
      if (out.results.length >= limit) return out;
    }
    if (rows.length < ECHO_SEARCH_BATCH) { out.exhausted = true; return out; }
  }
}

function main() {
  const { dbPath, q, surface = 'all', limit = 20, includeNonDialogue = false, echoSourceId = null, since = null, until = null } = workerData || {};
  if (!dbPath || !q) {
    parentPort.postMessage({ ok: false, code: 'INVALID_INPUT', error: 'dbPath and q are required' });
    return;
  }
  let store = null;
  try {
    const plan = buildQueryPlan(q);
    const sinceIso = parseIsoBound(since, 'since');
    const untilIso = parseIsoBound(until, 'until');
    if (sinceIso && untilIso && sinceIso > untilIso) {
      parentPort.postMessage({ ok: false, code: 'INVALID_INPUT', error: 'since is later than until' });
      return;
    }
    store = openMetaStore({ path: dbPath, mode: 'readonly' });
    store.assertOpen();
    store.ensureReady();

    const align = verifyFastAlignment(store.db);
    if (!align.ok) {
      parentPort.postMessage({ ok: false, code: align.code, error: align.error });
      return;
    }
    if (echoSourceId && !align.sourceIds.includes(echoSourceId)) {
      parentPort.postMessage({ ok: false, code: 'ECHO_SOURCE_NOT_FOUND', error: 'no ECHO source indexed with id ' + echoSourceId });
      return;
    }

    const filters = { echoSourceId: echoSourceId || null, since: sinceIso, until: untilIso, includeNonDialogue: Boolean(includeNonDialogue) };
    const wantWords = surface !== 'summaries';
    const wantSummaries = surface !== 'words';

    if (plan.matchMode === 'empty') {
      parentPort.postMessage({
        ok: true,
        query: plan.query,
        scanPath: 'raw-scan',
        matchMode: 'empty',
        exhausted: true,
        aligned: true,
        counts: { total: 0, words: 0, summaries: 0, candidates: 0, scanned: 0, batches: 0 },
        results: [],
      });
      return;
    }

    const wRes = wantWords ? scanWords(store.db, plan, filters, limit) : { results: [], candidates: 0, scanned: 0, batches: 0, exhausted: true };
    const sRes = wantSummaries ? scanSummaries(store.db, plan, filters, limit) : { results: [], candidates: 0, scanned: 0, batches: 0, exhausted: true };
    const results = wRes.results.concat(sRes.results);
    parentPort.postMessage({
      ok: true,
      query: plan.query,
      scanPath: plan.matchMode === 'bigram' ? 'bigram-fts' : 'raw-scan',
      matchMode: plan.matchMode,
      exhausted: wRes.exhausted && sRes.exhausted,
      aligned: true,
      counts: {
        total: results.length,
        words: wRes.results.length,
        summaries: sRes.results.length,
        candidates: wRes.candidates + sRes.candidates,
        scanned: wRes.scanned + sRes.scanned,
        batches: wRes.batches + sRes.batches,
      },
      results,
    });
  } catch (e) {
    parentPort.postMessage({
      ok: false,
      code: (e && typeof e.code === 'string' && e.code) || 'ECHO_SEARCH_FAILED',
      error: String((e && e.message) || e).slice(0, 300),
    });
  } finally {
    if (store) {
      try { store.close(); } catch {}
    }
  }
}

main();
