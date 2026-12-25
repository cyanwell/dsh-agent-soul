// src/db/echo.mjs —— v9「ECHO 派生索引」的**只读**面：检索 / 指针 / 统计。
// ============================================================================
// 这一层只做三件事，且只做读：
//   searchEcho(db, { terms, surface, limit, sources, since, until })
//   openEchoPtr(db, ptr)
//   echoStatsFor(db)
//
// ★ 为什么单独一个模块，而不是全塞进 store.mjs：
//   store.mjs 是门面（只做 ensureReady + 委派 + 错误翻译），实现按面拆——
//   artifacts / relocate / search 都是这个形状，ECHO 面照同一套。
//
// ★★ 语义**不在这里发明**：能复用的全部从 tools/echo-index-import.mjs 复用
//   （parseEchoPtr / resolveEchoPtr / echoIndexInfoFor / verifyEchoIntegrity /
//    listEchoSources / ECHO_SEARCH_BATCH / EchoImportRefusal）。理由只有一个：
//   指针语法、歧义判据、对齐判据各自只许有一个定义，抄一遍迟早分叉。
//
//   这里**新增**的只有三样，且都是「超集」而不是「另一套」：
//     1. 多词 AND（ECHO 的 terms 语义）：每个词都必须原串出现在 raw_text 里。
//     2. 来源过滤（sources）与时间过滤（since / until）—— 落在**扫描的 WHERE 里**，
//        不是取回之后再筛。取回后筛会让 limit / exhausted 变成假话。
//     3. 命中带门牌（ptr）：words → log|v4log:<session>#seq=<n>，summaries → idx:<cmpId>。
//
//   ★ 与 CLI 的关系说清楚（免得被当成两套实现）：CLI 的 searchEchoWords /
//     searchEchoSummaries 是**本模块没有过滤条件、只有一个词时的特例**。
//     tools/echo-mcp-selftest.mjs 拿同一份语料逐条断言两者回执相同（顺序、字段、计数）。
//     若将来 CLI 也要过滤，它应当改调本模块 —— 那一步不在本任务范围内（tools/ 未授权）。
//
// ★★ 对齐（aligned）的判据仍然只有一处：echoIndexInfoFor。本模块只做两件事——
//   检索前**闸**（不一致就抛 ECHO_INDEX_STALE，绝不回一份看着正常、实际缺行的结果）；
//   统计里**报**（ok:false + 差在哪）。
//   ★ 一个刻意的非对称：**open 不闸对齐**。它读的是 echo_words / echo_summaries 行，
//     一次 FTS 都不查；拿 FTS 的毛病去拒绝一条真实存在的行，等于把「索引旧了」
//     说成「原文不在了」—— 那是另一种谎。诊断路径在 stats。
//
// ★★ 命名空间铁律（v9 schema 头注释的原话，这里再落一遍）：
//   log: / v4log: 是**帧流**命名空间，idx: **只**指向 L4 摘要；
//   idx: 永远不会被当成 log: 解析，也永远不会去开一条帧。
//   ★ 旧语法 log:<sid>#seq=<n> 一个字节都不改；@stream16 之类扩展一律拒（见 parseEchoPtr）。
// ============================================================================

import fs from 'node:fs';
import path from 'node:path';
import { StringDecoder } from 'node:string_decoder';
import {
  EchoImportRefusal,
  EXIT,
  ECHO_SEARCH_BATCH,
  resolveEchoPtr,
  echoIndexInfoFor,
  verifyEchoIntegrity,
  listEchoSources,
} from '../../tools/echo-index-import.mjs';
import { ECHO_PTR_NAMESPACES, ECHO_SUMMARY_PTR_PREFIX } from './schema.mjs';
import { buildQueryPlan, buildSearchText, containsNeedle } from './search.mjs';
import { expandChineseLexical, extractChineseExpansionGrams, lexicalExpandEnabled } from './echo-lexical-expansion.mjs';
import { makePtr } from './ptr.mjs';
import { fail, CODES } from './errors.mjs';
import {
  listArchiveShards,
  queryWithArchives,
  resolveColdPtr,
  resolveLibraryDirFromMetaDb,
} from './archive-shard.mjs';
import {
  allowed,
  isPrivilegedViewer,
  redactForViewer,
  resolveViewerOrDefault,
  inferAudienceFromStorageRow,
} from '../security/audience-policy.mjs';

export const ECHO_SURFACES = Object.freeze(['words', 'summaries', 'both']);
export const ECHO_SEARCH_LIMIT_MAX = 500;
export const ECHO_SEARCH_LIMIT_DEFAULT = 50;

// ── 输入归一（只做表示层，不改语义）────────────────────────────────────────

// ECHO 的 terms 是数组且语义是 AND。这里只做三件表示层的事：
// 允许单个字符串（= 一个词）、trim、丢空词、去重（保留首次出现的顺序）。
// ★ 去重不改变结果集：同一个词判两次和判一次等价；写在回执里是为了可核对。
export function normalizeEchoTerms(terms) {
  const raw = terms === undefined || terms === null ? [] : (Array.isArray(terms) ? terms : [terms]);
  const out = [];
  for (const item of raw) {
    if (typeof item !== 'string') {
      fail(CODES.INVALID_INPUT, 'each search term must be a string', { got: item === null ? 'null' : typeof item });
    }
    const t = item.trim();
    if (t === '') continue;
    if (out.indexOf(t) === -1) out.push(t);
  }
  return out;
}

function clampLimit(value) {
  const n = typeof value === 'number' && Number.isFinite(value) ? Math.floor(value) : ECHO_SEARCH_LIMIT_DEFAULT;
  if (n < 1) return 1;
  return n > ECHO_SEARCH_LIMIT_MAX ? ECHO_SEARCH_LIMIT_MAX : n;
}

function parseTimeBound(value, name) {
  if (value === undefined || value === null || value === '') return null;
  if (typeof value !== 'string') fail(CODES.INVALID_INPUT, name + ' must be an ISO-8601 string', { name, got: typeof value });
  const ms = Date.parse(value.trim());
  if (Number.isNaN(ms)) {
    fail(CODES.INVALID_INPUT, name + ' is not a parseable ISO-8601 timestamp: ' + JSON.stringify(value), { name, value });
  }
  // 归一到 UTC ISO：库里的 t 可能是 'Z'、可能是 '+08:00'、可能没有毫秒，
  // 所以比较交给 SQLite 的 julianday()（它认这几种写法），而不是拿字符串比大小。
  return new Date(ms).toISOString();
}

function parseFilters(filters) {
  const f = filters || {};
  let sources = null;
  if (f.sources !== undefined && f.sources !== null) {
    if (!Array.isArray(f.sources)) fail(CODES.INVALID_INPUT, 'sources must be an array of echo source ids', { got: typeof f.sources });
    if (f.sources.length === 0) {
      // ★ 显式空集 = 一个来源都不选 = 结果必然为空。这种「看起来像没给」的输入最容易
      //   被读成「不过滤」，于是调用方以为范围收窄了，实际查了全库。所以直接拒。
      fail(CODES.INVALID_INPUT, 'sources is an empty array: omit it to search every source (an explicit empty filter matches nothing)', { sources: [] });
    }
    sources = [];
    for (const s of f.sources) {
      if (typeof s !== 'string' || s.trim() === '') fail(CODES.INVALID_INPUT, 'each entry of sources must be a non-empty string', { got: s === null ? 'null' : typeof s });
      const v = s.trim();
      if (sources.indexOf(v) === -1) sources.push(v);
    }
  }
  const since = parseTimeBound(f.since, 'since');
  const until = parseTimeBound(f.until, 'until');
  const includeNonDialogue = f.includeNonDialogue === undefined ? false : f.includeNonDialogue;
  if (typeof includeNonDialogue !== 'boolean') fail(CODES.INVALID_INPUT, 'includeNonDialogue must be a boolean', { includeNonDialogue });
  if (since !== null && until !== null && Date.parse(until) < Date.parse(since)) {
    fail(CODES.INVALID_INPUT, 'until is before since', { since, until });
  }
  return { sources, since, until, includeNonDialogue };
}

function filterSql(alias, filters) {
  const parts = [];
  const params = [];
  if (filters.sources) {
    parts.push('and ' + alias + '.echo_source_id in (' + filters.sources.map(function () { return '?'; }).join(',') + ')');
    for (const s of filters.sources) params.push(s);
  }
  if (filters.since) { parts.push('and julianday(' + alias + '.t) >= julianday(?)'); params.push(filters.since); }
  if (filters.until) { parts.push('and julianday(' + alias + '.t) <= julianday(?)'); params.push(filters.until); }
  // ★ 2026-12-02：`content_class` **不再进 SQL**。
  //   加了它之后优化器会放弃 `w.rowid IN (...)` 主键查找，改走 idx_echo_words_content_class，
  //   而 'dialogue' 覆盖几乎整表 → 全表扫：实测 331 ms vs 38 ms（同一批 200 行，结果完全一致）。
  //   改由 scanSurface 在取回的这一批上按行过滤（见 contentOk）。
  return { sql: parts.join(' '), params };
}

// ── 对齐闸（判据在 echoIndexInfoFor，一处）──────────────────────────────────
export function assertEchoAligned(db) {
  const info = echoIndexInfoFor(db);
  if (info.aligned) return info;
  // ★ 码与语义照 CLI 的 assertEchoIndexAligned（同一句话、同一个码），
  //   但它没有被导出，所以这里重建 —— 定义仍然只有 echoIndexInfoFor 一处。
  throw new EchoImportRefusal(
    'ECHO_INDEX_STALE',
    'echo derived index is out of sync (per-source counts differ between rows / FTS / srcSeqs); refusing to return a partial result',
    { index: info },
    EXIT.refused,
  );
}

// ── 检索计划：每个词一份 plan，全部 bigram 才能用 FTS 当超集预筛 ─────────────
// ★ 判据与 buildQueryPlan 的同一条：只有**全是 bigram** 时 FTS 才是子串语义的超集。
//   任何一个词落在 token / mixed / substring，就整体走 raw 扫描 —— 宁可慢，不许漏。
// ★ AND 的超集性：若每个词都作为子串出现，则每个词的 bigram 都出现在索引里，
//   于是 'expr1 expr2 ...'（FTS 的隐式 AND）必然命中。方向是对的（超集）。
function planTerms(terms) {
  const plans = terms.map(function (t) {
    const p = buildQueryPlan(t);
    return { term: t, needle: p.needle, matchMode: p.matchMode, expression: p.expression, tokens: p.tokens };
  });
  const fts = plans.length > 0 && plans.every(function (p) { return p.matchMode === 'bigram' && p.expression; });
  // ★ 混合词预筛（2026-12-24）：只要查询里含有 bigram 词，就用这些 bigram 的 FTS AND 做超集预筛。
  //   子串命中 => 其所有 bigram 必命中 => 所有 bigram 的 FTS AND 是严格超集（零漏报），
  //   剩下的非 bigram 词（英文/单字等）仍由 scanSurface 里的 allTermsMatch 逐条精确核对。
  //   没有可用 bigram 时才退回 raw-scan。
  const bigramExprs = [];
  for (const p of plans) {
    if (p.matchMode === 'bigram' && p.expression) {
      if (bigramExprs.indexOf(p.expression) === -1) bigramExprs.push(p.expression);
      continue;
    }
    if (Array.isArray(p.tokens)) {
      for (const tok of p.tokens) {
        if (tok && tok.kind === 'bigram' && tok.t) {
          const expr = '"' + String(tok.t).replace(/"/g, '""') + '"';
          if (bigramExprs.indexOf(expr) === -1) bigramExprs.push(expr);
        }
      }
    }
  }
  return {
    plans,
    fts,
    prefilterOnly: !fts && bigramExprs.length > 0,
    expression: fts ? plans.map(function (p) { return p.expression; }).join(' ') : (bigramExprs.length > 0 ? bigramExprs.join(' ') : null),
  };
}

// ── 扫描器（两种分页形状，照 CLI 同一套）───────────────────────────────────
// bigram：FTS 按 bm25 排序、offset 分页；raw：按 rowid keyset 分页（并发写入时不跳行）。
// ★ 候选永不截断：扫到「取够 limit」或「候选耗尽」。exhausted=false 的含义是
//   **未证明完整**，不是「还有」。
const SURFACE_SPECS = Object.freeze({
  words: {
    surface: 'words',
    alias: 'w',
    // ★ 2026-12-02 重构（两级扫描）：**只在 FTS 层排序，join 只发生在取回的这一批上**。
    //   旧写法是「FTS join 正文 join 来源 → 再 order by → limit」。ORDER BY 一旦落在那个多表
    //   join 之后，SQLite 必须把**全部命中行**物化出来才能排序：实测「Agent」命中 60,826 行，
    //   单批 6.7–9.5 s，且每翻一页重排一次（offset=20000 时 33.5 s）。
    //   改成先取键、再取正文：同一批 261 ms（30×）；bm25 分也从 -0.0000019 恢复成 -2.69
    //   （在 join 上下文里算糊了 —— 所以旧排序其实一直在排噪声）。
    //   ★ 语义不变：仍按 bm25 顺序逐行检查过滤与子串，够数就停、候选耗尽才 exhausted。
    ftsSql: [
      'select f.rowid as rid, f.echo_source_id as echo_source_id, f.word_ord as word_ord,',
      '       f.session as session, f.seq as seq, rank as score',
      'from echo_words_fts f where echo_words_fts match ?',
    ].join(' '),
    ftsOrder: 'rank, f.rowid',
    // 这一批命中的正文（按 rowid 取；实测 echo_words_fts.rowid 与 echo_words.rowid 逐行对齐）。
    // ★ 来源状态与 filters 仍在**这一层**判，所以批次内部的语义与旧写法完全一致。
    rowSql: [
      'select w.rowid as rid, w.echo_source_id as echo_source_id, w.word_ord as word_ord,',
      '       w.session as session, w.ws as ws, w.seq as seq, w.t as t, w.kind as kind, w.content_class as content_class,',
      '       w.text as raw_text%AUDIENCE_COLS%',
      'from echo_words w join echo_index_sources src on src.echo_source_id = w.echo_source_id and src.state=\'committed\'',
      'where w.rowid in (%RIDS%)',
    ].join(' '),
    rawSql: [
      'select w.rowid as rid, w.echo_source_id as echo_source_id, w.word_ord as word_ord, w.session as session, w.ws as ws,',
      '       w.seq as seq, w.t as t, w.kind as kind, w.content_class as content_class, w.text as raw_text%AUDIENCE_COLS%',
      'from echo_words w join echo_index_sources src on src.echo_source_id = w.echo_source_id and src.state=\'committed\' where w.rowid > ?',
    ].join(' '),
    rawOrder: 'w.rowid',
    table: 'echo_words',
  },
  summaries: {
    surface: 'summaries',
    alias: 's',
    // 同上：摘要面同样先取键、再取正文。
    ftsSql: [
      'select f.rowid as rid, f.echo_source_id as echo_source_id, f.cmp_id as cmp_id,',
      '       rank as score',
      'from echo_summaries_fts f where echo_summaries_fts match ?',
    ].join(' '),
    ftsOrder: 'rank, f.rowid',
    rowSql: [
      'select s.rowid as rid, s.echo_source_id as echo_source_id, s.cmp_id as cmp_id, s.t as t, s.session as session, s.ws as ws,',
      '       s.status as status, s.shadowed_tokens as shadowed_tokens, s.shadowed_chars as shadowed_chars,',
      '       s.summary as raw_text, s.full_json as full_json%AUDIENCE_COLS%',
      'from echo_summaries s join echo_index_sources src on src.echo_source_id = s.echo_source_id and src.state=\'committed\'',
      'where s.rowid in (%RIDS%)',
    ].join(' '),
    rawSql: [
      'select s.rowid as rid, s.echo_source_id as echo_source_id, s.cmp_id as cmp_id, s.t as t, s.session as session, s.ws as ws,',
      '       s.status as status, s.shadowed_tokens as shadowed_tokens, s.shadowed_chars as shadowed_chars,',
      '       s.summary as raw_text, s.full_json as full_json%AUDIENCE_COLS%',
      'from echo_summaries s join echo_index_sources src on src.echo_source_id = s.echo_source_id and src.state=\'committed\' where s.rowid > ?',
    ].join(' '),
    rawOrder: 's.rowid',
    table: 'echo_summaries',
  },
});

function authorityFromSourceRow(row, snapshotId) {
  return { sourceId: row.echo_source_id, generation: Number(row.generation), state: row.state, snapshotId };
}

function readCommittedAuthority(db, sourceId, snapshotId) {
  const row = db.prepare('select echo_source_id, generation, state, source_sha256, cursor_seq from echo_index_sources where echo_source_id=?').get(sourceId);
  if (!row) fail('ECHO_SOURCE_NOT_FOUND', 'ECHO source is not indexed', { sourceId, observedState: 'missing', generation: null });
  if (row.state !== 'committed') fail('ECHO_SOURCE_NOT_COMMITTED', 'ECHO source is not committed; refusing query', { sourceId, observedState: row.state, generation: Number(row.generation) });
  return Object.assign(authorityFromSourceRow(row, snapshotId), { sourceSha256: row.source_sha256, cursorSeq: Number(row.cursor_seq) });
}

function sourceIndex(db, snapshotId) {
  const rows = db.prepare(
    "select echo_source_id, namespace, source_path, source_version, generation, state from echo_index_sources where state='committed'"
  ).all();
  const byId = new Map();
  for (const r of rows) byId.set(r.echo_source_id, { namespace: r.namespace, sourcePath: r.source_path, sourceVersion: r.source_version, generation: Number(r.generation), state: r.state, authority: authorityFromSourceRow(r, snapshotId) });
  return byId;
}

function selectedAuthorities(db, sourceIds, snapshotId, sources) {
  if (sourceIds && sourceIds.length) return sourceIds.map((id) => readCommittedAuthority(db, id, snapshotId));
  return Array.from(sources.values()).filter((s) => s.state === 'committed').map((s) => s.authority);
}

function optionalAudienceSelectCols(db, table, alias) {
  try {
    const cols = new Set(db.prepare('PRAGMA table_info(' + table + ')').all().map((c) => c.name));
    let extra = '';
    if (cols.has('audience')) extra += ', ' + alias + '.audience as audience';
    if (cols.has('scene')) extra += ', ' + alias + '.scene as scene';
    return extra;
  } catch {
    return '';
  }
}

function resolveRowPolicy(row, surface, ctx) {
  if (ctx && typeof ctx.recordAudienceResolver === 'function') {
    const custom = ctx.recordAudienceResolver(row, surface);
    if (custom && typeof custom === 'object') return custom;
  }
  return inferAudienceFromStorageRow(row);
}

function mapHit(spec, row, ctx, score) {
  const src = ctx.sources.get(row.echo_source_id) || { namespace: null, sourcePath: null, sourceVersion: null, generation: null, state: null, authority: null };
  const rawTextVal = ctx.nonOwner ? redactForViewer(row.raw_text, ctx.viewer) : row.raw_text;
  const sourcePathVal = ctx.nonOwner && src.sourcePath ? redactForViewer(src.sourcePath, ctx.viewer) : src.sourcePath;
  const base = {
    surface: spec.surface,
    echoSourceId: row.echo_source_id,
    sourcePath: sourcePathVal,
    sourceVersion: src.sourceVersion,
    t: row.t,
    session: row.session,
    snippet: String(rawTextVal).slice(0, 200),
    rawText: rawTextVal,
    score: score === undefined ? null : score,
    matchMode: ctx.matchMode,
  };
  if (spec.surface === 'words') {
    // ★ 门牌用**来源自己的命名空间**拼：同一 sid+seq 在 log 与 v4log 两份流里
    //   是两个命名空间里的两条门牌，绝不互相冒充。
    return Object.assign(base, {
      ptr: makePtr(src.namespace, row.session, Number(row.seq)),
      namespace: src.namespace,
      wordOrd: Number(row.word_ord),
      seq: Number(row.seq),
      kind: row.kind,
    });
  }
  return Object.assign(base, {
    ptr: ECHO_SUMMARY_PTR_PREFIX + ':' + row.cmp_id,
    cmpId: row.cmp_id,
    status: row.status,
    shadowedTokens: Number(row.shadowed_tokens),
    shadowedChars: Number(row.shadowed_chars),
  });
}

function allTermsMatch(rawText, needles) {
  for (const n of needles) {
    if (!containsNeedle(rawText, n)) return false;
  }
  return true;
}

function prepareFtsKeyStmt(db, spec) {
  try {
    return db.prepare(spec.ftsSql + ' order by ' + spec.ftsOrder + ' limit ? offset ?');
  } catch (err) {
    // 兼容极简 External-Content FTS5（仅保留 rowid + search_text 列）
    if (spec.surface === 'words' && /no such column/i.test(String((err && err.message) || err))) {
      return db.prepare(
        'select f.rowid as rid, bm25(echo_words_fts) as score from echo_words_fts f where echo_words_fts match ? order by rank, f.rowid limit ? offset ?',
      );
    }
    throw err;
  }
}

function extractMultiTerms(normTerms) {
  const out = [];
  for (const t of normTerms) {
    for (const part of String(t).trim().split(/\s+/)) {
      const p = part.trim();
      if (p && out.indexOf(p) === -1) out.push(p);
    }
  }
  return out;
}

function buildFallbackMeta(used, from, to, reason, matchedCount, complete) {
  return {
    used: Boolean(used),
    from: from || 'strict_and',
    to: to || null,
    reason: reason || null,
    matchedCount: Number(matchedCount) || 0,
    complete: Boolean(complete),
  };
}

function scanSurface(db, spec, plans, needles, filters, limit, out, ctx, deadlineAt = 0) {
  const flt = filterSql(spec.alias, filters);
  const tail = flt.sql === '' ? '' : ' ' + flt.sql;
  const audienceCols = optionalAudienceSelectCols(db, spec.table, spec.alias);
  const rowSqlBase = spec.rowSql.replace('%AUDIENCE_COLS%', audienceCols);
  const rawSqlBase = spec.rawSql.replace('%AUDIENCE_COLS%', audienceCols);
  const overBudget = () => deadlineAt > 0 && Date.now() >= deadlineAt;
  if (plans.fts || plans.prefilterOnly) {
    // 第一级：FTS 层排序取键（prefilterOnly 时仅作超集预筛，下方 allTermsMatch 仍核对全部原词） —— 只碰倒排索引，**不物化正文**。
    const keyStmt = prepareFtsKeyStmt(db, spec);
    let offset = 0;
    for (;;) {
      if (overBudget()) {
        out.timedOut = true;
        out.exhausted = false;
        out.matchCountComplete = false;
        return out;
      }
      const keys = keyStmt.all.apply(keyStmt, [plans.expression, ECHO_SEARCH_BATCH, offset]);
      out.batches += 1;
      if (keys.length === 0) { out.exhausted = true; return out; }
      out.candidates += keys.length;
      out.scanned += keys.length;
      offset += keys.length;
      // 第二级：**只对这一批**取正文。来源状态与 filters 在这里判，
      //   所以在批次内部，语义与旧写法（过滤写在同一个 WHERE 里）完全一致。
      const rids = keys.map(function (k) { return Number(k.rid); });
      const bodyStmt = db.prepare(rowSqlBase.replace('%RIDS%', rids.map(function () { return '?'; }).join(',')) + tail);
      const bodyRows = bodyStmt.all.apply(bodyStmt, rids.concat(flt.params));
      const byRid = new Map();
      for (const b of bodyRows) byRid.set(Number(b.rid), b);
      for (const k of keys) {
        const row = byRid.get(Number(k.rid));
        if (!row) continue;                       // 被来源状态或 filters 筛掉
        // content_class 在这里判（不放进 SQL）：它一进 WHERE，优化器就不再走 rowid 主键，
        // 改走 content_class 索引 → 覆盖整表，实测 331 ms vs 38 ms。
        if (spec.surface === 'words' && !filters.includeNonDialogue && row.content_class !== 'dialogue') continue;
        if (!allowed(resolveRowPolicy(row, spec.surface, ctx), ctx.viewer)) continue;
        if (!allTermsMatch(row.raw_text, needles)) continue;
        out.results.push(mapHit(spec, row, ctx, k.score));
        if (out.results.length >= limit) return out;
      }
      if (keys.length < ECHO_SEARCH_BATCH) { out.exhausted = true; return out; }
      if (overBudget()) {
        out.timedOut = true;
        out.exhausted = false;
        out.matchCountComplete = false;
        return out;
      }
    }
  }
  const stmt = db.prepare(rawSqlBase + tail + ' order by ' + spec.rawOrder + ' limit ?');
  let cursor = -1;
  for (;;) {
    if (overBudget()) {
      out.timedOut = true;
      out.exhausted = false;
      out.matchCountComplete = false;
      return out;
    }
    const rows = stmt.all.apply(stmt, [cursor].concat(flt.params, [ECHO_SEARCH_BATCH]));
    out.batches += 1;
    if (rows.length === 0) { out.exhausted = true; return out; }
    out.candidates += rows.length;
    out.scanned += rows.length;
    for (const row of rows) {
      cursor = row.rid;
      if (spec.surface === 'words' && !filters.includeNonDialogue && row.content_class !== 'dialogue') continue;
      if (!allowed(resolveRowPolicy(row, spec.surface, ctx), ctx.viewer)) continue;
      if (!allTermsMatch(row.raw_text, needles)) continue;
      out.results.push(mapHit(spec, row, ctx, null));
      if (out.results.length >= limit) return out;
    }
    if (rows.length < ECHO_SEARCH_BATCH) { out.exhausted = true; return out; }
    if (overBudget()) {
      out.timedOut = true;
      out.exhausted = false;
      out.matchCountComplete = false;
      return out;
    }
  }
}

function scanSurfaceSoftOr(db, spec, softTerms, filters, limit, out, ctx, deadlineAt = 0) {
  const flt = filterSql(spec.alias, filters);
  const tail = flt.sql === '' ? '' : ' ' + flt.sql;
  const audienceCols = optionalAudienceSelectCols(db, spec.table, spec.alias);
  const rowSqlBase = spec.rowSql.replace('%AUDIENCE_COLS%', audienceCols);
  const rawSqlBase = spec.rawSql.replace('%AUDIENCE_COLS%', audienceCols);
  const overBudget = () => deadlineAt > 0 && Date.now() >= deadlineAt;

  const softPlans = softTerms.map((term) => {
    const p = buildQueryPlan(term);
    return { term, needle: p.needle, matchMode: p.matchMode, expression: p.expression };
  });
  const perTermMaxCandidates = Math.max(ECHO_SEARCH_BATCH * 2, limit * 4);
  const collectedByRid = new Map();
  let timedOut = false;
  let allTermsExhausted = true;

  const recordCandidate = (row, score) => {
    const rid = Number(row.rid);
    const prev = collectedByRid.get(rid);
    if (prev) {
      if (typeof score === 'number' && Number.isFinite(score)) {
        if (prev.score === null || score < prev.score) prev.score = score;
      }
      return;
    }
    const matchedTermList = [];
    for (const p of softPlans) {
      if (containsNeedle(row.raw_text, p.needle)) matchedTermList.push(p.term);
    }
    if (matchedTermList.length === 0) return;
    collectedByRid.set(rid, {
      row,
      score: typeof score === 'number' && Number.isFinite(score) ? score : null,
      matchedTerms: matchedTermList.length,
      matchedTermList,
    });
  };

  const keyStmt = softPlans.some((p) => p.matchMode === 'bigram' && p.expression)
    ? prepareFtsKeyStmt(db, spec)
    : null;
  let rawStmt = null;

  for (const plan of softPlans) {
    if (overBudget()) {
      timedOut = true;
      allTermsExhausted = false;
      break;
    }
    if (plan.matchMode === 'bigram' && plan.expression && keyStmt) {
      let offset = 0;
      let termScanned = 0;
      let termExhausted = false;
      for (;;) {
        if (overBudget()) {
          timedOut = true;
          allTermsExhausted = false;
          break;
        }
        const keys = keyStmt.all.apply(keyStmt, [plan.expression, ECHO_SEARCH_BATCH, offset]);
        out.batches += 1;
        if (keys.length === 0) { termExhausted = true; break; }
        out.candidates += keys.length;
        out.scanned += keys.length;
        offset += keys.length;
        termScanned += keys.length;

        const rids = keys.map((k) => Number(k.rid));
        const bodyStmt = db.prepare(rowSqlBase.replace('%RIDS%', rids.map(() => '?').join(',')) + tail);
        const bodyRows = bodyStmt.all.apply(bodyStmt, rids.concat(flt.params));
        const byRid = new Map();
        for (const b of bodyRows) byRid.set(Number(b.rid), b);
        for (const k of keys) {
          const row = byRid.get(Number(k.rid));
          if (!row) continue;
          if (spec.surface === 'words' && !filters.includeNonDialogue && row.content_class !== 'dialogue') continue;
          if (!allowed(resolveRowPolicy(row, spec.surface, ctx), ctx.viewer)) continue;
          if (!containsNeedle(row.raw_text, plan.needle)) continue;
          recordCandidate(row, k.score);
        }
        if (keys.length < ECHO_SEARCH_BATCH) { termExhausted = true; break; }
        if (termScanned >= perTermMaxCandidates) { break; }
      }
      if (!termExhausted) allTermsExhausted = false;
      if (timedOut) break;
    } else {
      if (!rawStmt) {
        rawStmt = db.prepare(rawSqlBase + tail + ' order by ' + spec.rawOrder + ' limit ?');
      }
      let cursor = -1;
      let termScanned = 0;
      let termExhausted = false;
      for (;;) {
        if (overBudget()) {
          timedOut = true;
          allTermsExhausted = false;
          break;
        }
        const rows = rawStmt.all.apply(rawStmt, [cursor].concat(flt.params, [ECHO_SEARCH_BATCH]));
        out.batches += 1;
        if (rows.length === 0) { termExhausted = true; break; }
        out.candidates += rows.length;
        out.scanned += rows.length;
        termScanned += rows.length;
        for (const row of rows) {
          cursor = row.rid;
          if (spec.surface === 'words' && !filters.includeNonDialogue && row.content_class !== 'dialogue') continue;
          if (!allowed(resolveRowPolicy(row, spec.surface, ctx), ctx.viewer)) continue;
          if (!containsNeedle(row.raw_text, plan.needle)) continue;
          recordCandidate(row, null);
        }
        if (rows.length < ECHO_SEARCH_BATCH) { termExhausted = true; break; }
        if (termScanned >= perTermMaxCandidates) { break; }
      }
      if (!termExhausted) allTermsExhausted = false;
      if (timedOut) break;
    }
  }

  const ranked = Array.from(collectedByRid.values()).sort((a, b) => {
    if (b.matchedTerms !== a.matchedTerms) return b.matchedTerms - a.matchedTerms;
    const sa = typeof a.score === 'number' && Number.isFinite(a.score) ? a.score : Infinity;
    const sb = typeof b.score === 'number' && Number.isFinite(b.score) ? b.score : Infinity;
    if (sa !== sb) return sa - sb;
    const ta = String(a.row.t || '');
    const tb = String(b.row.t || '');
    if (tb !== ta) return tb.localeCompare(ta);
    return Number(a.row.rid) - Number(b.row.rid);
  });

  const softCtx = Object.assign({}, ctx, { matchMode: 'soft_or' });
  const sliced = ranked.slice(0, limit).map((entry) => Object.assign(
    mapHit(spec, entry.row, softCtx, entry.score),
    {
      matchedTerms: entry.matchedTerms,
      matchedTermList: entry.matchedTermList,
    },
  ));

  out.results = sliced;
  out.timedOut = timedOut;
  out.exhausted = !timedOut && allTermsExhausted && ranked.length <= limit;
  out.matchCountComplete = !timedOut && allTermsExhausted;
  out.matchMode = 'soft_or';
  out.verifiedBy = spec.surface + '.text:substring(soft_or fallback)';
  out.fallback = buildFallbackMeta(true, 'strict_and', 'soft_or', 'zero_hits_multi_term', sliced.length, !timedOut);
  return out;
}

// 单面检索。返回的回执形状与 CLI 的 searchEchoWords / searchEchoSummaries 同族，
// 多了 terms / filters / limit / surface 与每条命中的 ptr。
export function searchEchoSurface(db, surface, terms, options) {
  const spec = SURFACE_SPECS[surface];
  if (!spec) fail(CODES.INVALID_INPUT, 'unknown search surface ' + JSON.stringify(surface) + ' (expected words | summaries)', { surface });
  const o = options || {};
  const limit = clampLimit(o.limit);
  const norm = normalizeEchoTerms(terms);
  const filters = parseFilters(o);
  const alignedRaw = o._alignedIndex || assertEchoAligned(db);
  const snapshotId = o.snapshotId || 'echo-query:' + Date.now().toString(36);
  const sources = o._sourceIndex || sourceIndex(db, snapshotId);
  const authorities = o.authorities || selectedAuthorities(db, filters.sources, snapshotId, sources);
  // 保留旧 index 字段，同时把同一 committed 快照的代次与状态补到旧来源条目（浅克隆避免污染共享预检对象）。
  const index = Object.assign({}, alignedRaw, {
    sources: (alignedRaw.sources || []).map((item) => {
      const source = sources.get(item.echoSourceId);
      return Object.assign({}, item, {
        generation: source ? source.generation : undefined,
        state: source ? source.state : undefined,
      });
    }),
  });
  const plans = planTerms(norm);
  const needles = plans.plans.map(function (p) { return p.needle; });
  const hasExplicitViewer = Object.prototype.hasOwnProperty.call(o, 'viewer') && o.viewer !== undefined;
  const viewer = resolveViewerOrDefault(o.viewer);
  const nonOwner = hasExplicitViewer && !isPrivilegedViewer(viewer);
  const ctx = {
    sources,
    authorities,
    matchMode: norm.length === 1 ? plans.plans[0].matchMode : 'and',
    viewer,
    hasExplicitViewer,
    nonOwner,
    recordAudienceResolver: typeof o.recordAudienceResolver === 'function' ? o.recordAudienceResolver : null,
  };
  const budgetMs = Number.isFinite(Number(o.budgetMs)) && Number(o.budgetMs) > 0
    ? Math.trunc(Number(o.budgetMs))
    : 0;
  const deadlineAt = Number.isFinite(Number(o._deadlineAt)) && Number(o._deadlineAt) > 0
    ? Number(o._deadlineAt)
    : (budgetMs > 0 ? Date.now() + budgetMs : 0);
  const out = {
    surface: spec.surface,
    authority: ctx.authorities.length === 1 ? ctx.authorities[0] : null,
    authorities: ctx.authorities,
    generation: ctx.authorities.length === 1 ? ctx.authorities[0].generation : null,
    state: ctx.authorities.length === 1 ? ctx.authorities[0].state : null,
    terms: norm,
    query: norm.join(' + '),
    limit,
    filters: { sources: filters.sources, since: filters.since, until: filters.until, includeNonDialogue: filters.includeNonDialogue },
    matchMode: ctx.matchMode,
    termPlans: plans.plans.map(function (p) { return { term: p.term, matchMode: p.matchMode }; }),
    scanPath: plans.fts ? 'bigram-fts' : (plans.prefilterOnly ? 'fts-prefilter' : 'raw-scan'),
    index,
    candidates: 0,
    scanned: 0,
    batches: 0,
    exhausted: false,
    timedOut: false,
    matchCountComplete: false,
    fallback: buildFallbackMeta(false, 'strict_and', null, null, 0, true),
    verifiedBy: spec.surface + '.text:substring(all terms, AND)',
    results: [],
  };
  if (norm.length === 0) {
    out.exhausted = true;
    out.matchCountComplete = true;
    return out;
  }
  scanSurface(db, spec, plans, needles, filters, limit, out, ctx, deadlineAt);
  if (!out.timedOut) {
    out.matchCountComplete = Boolean(out.exhausted);
    out.fallback = buildFallbackMeta(false, 'strict_and', null, null, out.results.length, true);
  } else {
    out.matchCountComplete = false;
    out.fallback = buildFallbackMeta(false, 'strict_and', null, 'timeout', out.results.length, false);
  }

  // ── v2.0.0 四域分层向后兼容：存在只读季度冷归档分片时透明冷回退 ─────────
  if (!out.timedOut && spec.surface === 'words' && o.includeCold !== false) {
    const libraryDir = o.libraryDir || resolveLibraryDirFromMetaDb(db);
    if (libraryDir) {
      const shards = listArchiveShards(libraryDir);
      if (shards.length > 0 && (out.results.length < limit || o.forceCold === true)) {
        const coldQuery = queryWithArchives({
          metaDb: db,
          libraryDir,
          terms: norm,
          limit,
          includeCold: true,
          forceCold: o.forceCold === true,
          includeNonDialogue: filters.includeNonDialogue,
          sources: filters.sources,
          since: filters.since,
          until: filters.until,
        });
        const seen = new Set(out.results.map(function (r) { return r.echoSourceId + '|' + r.wordOrd; }));
        for (const hit of coldQuery.results) {
          if (hit.tier !== 'cold') continue;
          if (!allowed(resolveRowPolicy(hit, 'words', ctx), viewer)) continue;
          const k = hit.echoSourceId + '|' + hit.wordOrd;
          if (seen.has(k)) continue;
          seen.add(k);
          if (nonOwner) {
            const redText = redactForViewer(hit.rawText != null ? hit.rawText : hit.snippet, viewer);
            out.results.push(Object.assign({}, hit, {
              rawText: redText,
              snippet: String(redText).slice(0, 200),
              ...(hit.sourcePath ? { sourcePath: redactForViewer(hit.sourcePath, viewer) } : {}),
            }));
          } else {
            out.results.push(hit);
          }
          if (out.results.length >= limit) break;
        }
        out.coldShardsScanned = coldQuery.shardsScanned;
        out.coldHits = coldQuery.coldHits;
        out.fallback = buildFallbackMeta(false, 'strict_and', null, null, out.results.length, !out.timedOut);
      }
    }
  }

  // ── 阶段二：多词严格 AND 完整扫描 0 命中且仍有剩余预算时，自动执行软 OR 降级 ──
  const softTerms = extractMultiTerms(norm);
  const hasRemainingBudget = deadlineAt <= 0 || Date.now() < deadlineAt;
  if (
    o.enableSoftOrFallback !== false
    && !out.timedOut
    && out.exhausted
    && out.results.length === 0
    && softTerms.length >= 2
    && hasRemainingBudget
  ) {
    scanSurfaceSoftOr(db, spec, softTerms, filters, limit, out, ctx, deadlineAt);
  }

  // ── 阶段三（P0-A 实验开关，默认关闭保 4.4 基线 0 回归）：中文长问句词法放宽防凑数 ──
  // 仅当显式开启 lexicalExpand 或 AGENT_SOUL_ECHO_LEXICAL_EXPAND=1，且精确命中不足 5 条并有剩余槽位时触发；
  // 追加限量候选严格排在原有精确命中之后，绝不挤出或重排原有精确命中。
  const wantLexicalExpand = lexicalExpandEnabled(o.lexicalExpand);
  if (wantLexicalExpand && !out.timedOut && norm.length > 0 && out.results.length < 5 && out.results.length < limit) {
    const fullQuery = norm.join(' ');
    const { grams, entities, hasChinese } = extractChineseExpansionGrams(fullQuery);
    const budgetOk = deadlineAt <= 0 || Date.now() < deadlineAt;
    if (hasChinese && [...fullQuery].length >= 3 && grams.length > 0 && budgetOk) {
      const exactBefore = out.results.length;
      const seenKeys = new Set(out.results.map((r) => (
        spec.surface === 'words'
          ? r.echoSourceId + '|w:' + r.wordOrd
          : r.echoSourceId + '|s:' + r.cmpId
      )));
      const candidateDocs = [];
      const seenRids = new Set();
      const flt = filterSql(spec.alias, filters);
      const tail = flt.sql === '' ? '' : ' ' + flt.sql;
      const audienceCols = optionalAudienceSelectCols(db, spec.table, spec.alias);
      const rowSqlBase = spec.rowSql.replace('%AUDIENCE_COLS%', audienceCols);
      const ftsClauses = [];
      const seenClause = new Set();
      for (const token of [...entities, ...grams].slice(0, 24)) {
        const built = buildSearchText(token);
        const toks = built.tokens.map((x) => '"' + String(x.t).replace(/"/g, '""') + '"');
        const clause = toks.length === 1 ? toks[0] : (toks.length >= 2 ? '(' + toks.join(' AND ') + ')' : '');
        if (clause && !seenClause.has(clause)) {
          seenClause.add(clause);
          ftsClauses.push(clause);
        }
      }
      if (ftsClauses.length > 0) {
        try {
          const keyStmt = prepareFtsKeyStmt(db, spec);
          const keys = keyStmt.all(ftsClauses.join(' OR '), ECHO_SEARCH_BATCH, 0);
          if (keys.length > 0) {
            const rids = keys.map((k) => Number(k.rid));
            const scoreByRid = new Map(keys.map((k) => [Number(k.rid), k.score]));
            const bodyStmt = db.prepare(rowSqlBase.replace('%RIDS%', rids.map(() => '?').join(',')) + tail);
            const bodyRows = bodyStmt.all.apply(bodyStmt, rids.concat(flt.params));
            for (const row of bodyRows) {
              const rid = Number(row.rid);
              if (seenRids.has(rid)) continue;
              seenRids.add(rid);
              if (spec.surface === 'words' && !filters.includeNonDialogue && row.content_class !== 'dialogue') continue;
              if (!allowed(resolveRowPolicy(row, spec.surface, ctx), ctx.viewer)) continue;
              const dedupKey = spec.surface === 'words'
                ? row.echo_source_id + '|w:' + Number(row.word_ord)
                : row.echo_source_id + '|s:' + String(row.cmp_id);
              if (seenKeys.has(dedupKey)) continue;
              candidateDocs.push({
                id: dedupKey,
                text: String(row.raw_text || ''),
                row,
                score: scoreByRid.get(rid) ?? null,
              });
            }
          }
        } catch { /* FTS prefetch error degrades cleanly without touching exact hits */ }
      }
      const maxAdd = Math.min(10, Math.max(0, limit - exactBefore));
      const expanded = expandChineseLexical(fullQuery, candidateDocs, {
        enabled: true,
        exactTermCount: exactBefore,
        minExactTerms: 5,
        maxAdd,
      });
      const expandCtx = Object.assign({}, ctx, { matchMode: 'lexical_expand' });
      for (const entry of expanded.added) {
        if (out.results.length >= limit) break;
        const doc = entry.document;
        if (!doc || !doc.row || seenKeys.has(doc.id)) continue;
        seenKeys.add(doc.id);
        out.results.push(Object.assign(
          mapHit(spec, doc.row, expandCtx, doc.score),
          {
            lexicalExpanded: true,
            lexicalExpansionCoverage: entry.coverage,
            lexicalExpansionScore: entry.score,
          },
        ));
      }
      out.lexicalExpansion = {
        enabled: true,
        triggered: true,
        exactBefore,
        added: out.results.length - exactBefore,
        coverage: expanded.coverage,
      };
    } else {
      out.lexicalExpansion = { enabled: true, triggered: false, exactBefore: out.results.length, added: 0, coverage: 0 };
    }
  }
  return out;
}

// 公共入口：surface = words | summaries | both。
// ★ both 不做"统一排序"——两个面的行长得不一样（word 有 seq，summary 有 cmpId），
//   硬拼一个排名就是发明一种排序。所以各面回各面的回执，各带自己的 exhausted。
export function searchEcho(db, options) {
  const o = options || {};
  const rawTerms = o.terms !== undefined ? o.terms : (o.query !== undefined ? o.query : o.q);
  const surface = o.surface === undefined || o.surface === null ? 'both' : String(o.surface);
  const budgetMs = Number.isFinite(Number(o.budgetMs)) && Number(o.budgetMs) > 0
    ? Math.trunc(Number(o.budgetMs))
    : 0;
  const opts = {
    limit: o.limit,
    sources: o.sources,
    since: o.since,
    until: o.until,
    includeNonDialogue: o.includeNonDialogue,
    includeCold: o.includeCold,
    forceCold: o.forceCold,
    libraryDir: o.libraryDir,
    viewer: o.viewer,
    recordAudienceResolver: o.recordAudienceResolver,
    budgetMs,
    enableSoftOrFallback: o.enableSoftOrFallback,
    lexicalExpand: o.lexicalExpand,
  };
  if (surface === 'both') {
    // 参数校验前置：保持与单面路径一致的 INVALID_INPUT 语义（例如空 sources 数组）。
    normalizeEchoTerms(rawTerms);
    const parsedFilters = parseFilters(opts);
    const snapshotId = 'echo-both:' + Date.now().toString(36) + ':' + Math.random().toString(36).slice(2);
    db.exec('SAVEPOINT echo_search_both');
    try {
      // ★ v4.3.2 性能修复：both 路径只做一次对齐预检并复用 index / sources / authorities 到双面，
      //   且在对齐预检完成后才开始计算 FTS 扫描预算 deadline，防止预检耗时挤占实际检索预算。
      // ★ v4.5.0 根治：generation 是 per-source 各自递增的 build 计数，多来源下必然不同；
      //   每个来源内部一致性已由 state='committed' + assertEchoAligned + SAVEPOINT 事务快照保障，
      //   不再错误要求所有选中源共享同一 generation。
      const alignedIndex = assertEchoAligned(db);
      const sources = sourceIndex(db, snapshotId);
      const authorities = selectedAuthorities(db, parsedFilters.sources, snapshotId, sources);
      const generations = Array.from(new Set(authorities.map((a) => a.generation)));
      const generationsBySource = Object.fromEntries(authorities.map((a) => [a.sourceId, a.generation]));
      const _deadlineAt = budgetMs > 0 ? Date.now() + budgetMs : 0;
      const faceOpts = Object.assign({}, opts, {
        snapshotId,
        authorities,
        _alignedIndex: alignedIndex,
        _sourceIndex: sources,
        _deadlineAt,
      });
      const words = searchEchoSurface(db, 'words', rawTerms, faceOpts);
      const summaries = searchEchoSurface(db, 'summaries', rawTerms, faceOpts);
      const timedOut = Boolean(words.timedOut || summaries.timedOut);
      const matchCountComplete = !timedOut && Boolean(words.matchCountComplete && summaries.matchCountComplete);
      const totalMatched = words.results.length + summaries.results.length;
      const fallbackUsed = Boolean(words.fallback?.used || summaries.fallback?.used);
      const fallback = fallbackUsed
        ? buildFallbackMeta(true, 'strict_and', 'soft_or', 'zero_hits_multi_term', totalMatched, !timedOut)
        : buildFallbackMeta(false, 'strict_and', null, timedOut ? 'timeout' : null, totalMatched, !timedOut);
      return {
        ok: true,
        surface: 'both',
        sharedGeneration: generations.length === 1 ? generations[0] : null,
        generationsBySource,
        timedOut,
        matchCountComplete,
        fallback,
        words,
        summaries,
      };
    } finally {
      try { db.exec('ROLLBACK TO echo_search_both'); } catch {}
      try { db.exec('RELEASE echo_search_both'); } catch {}
    }
  }
  if (surface !== 'words' && surface !== 'summaries') {
    fail(CODES.INVALID_INPUT, 'surface must be words | summaries | both', { surface });
  }
  const res = searchEchoSurface(db, surface, rawTerms, opts);
  return {
    ok: true,
    surface,
    timedOut: Boolean(res.timedOut),
    matchCountComplete: Boolean(res.matchCountComplete),
    fallback: res.fallback,
    [surface]: res,
  };
}

// ── v4log: 安全回退解析（Open Issue #38）────────────────────────────────────
// 仅限 v4log: 命名空间（log: 绝不拿本地 v4 SessionStore 冒充；idx: 绝不开帧）。
// 支持规范门牌 v4log:<sid>#seq=<n> 与简写 v4log:<sid>:<n>，严防路径穿越与前导零 seq。
const SAFE_V4_SID_RE = /^[A-Za-z0-9._~-]{1,128}$/;
const CANONICAL_V4_SEQ_RE = /^(0|[1-9][0-9]{0,14})$/;
const MAX_FALLBACK_FRAMES_BYTES = 32 * 1024 * 1024;
const FALLBACK_SNIPPET_CHARS = 280;

export function parseV4LogFallbackPtr(ptr) {
  if (typeof ptr !== 'string') return null;
  const raw = ptr.trim();
  if (!raw.startsWith('v4log:')) return null;
  const rest = raw.slice('v4log:'.length);
  let sessionId = '';
  let seqText = '';
  let shorthand = false;

  const hashIdx = rest.indexOf('#seq=');
  if (hashIdx > 0) {
    sessionId = rest.slice(0, hashIdx);
    seqText = rest.slice(hashIdx + 5);
  } else {
    const colonIdx = rest.lastIndexOf(':');
    if (colonIdx <= 0) return { ok: false, malformed: true, reason: 'missing seq separator' };
    sessionId = rest.slice(0, colonIdx);
    seqText = rest.slice(colonIdx + 1);
    shorthand = true;
  }

  if (
    !SAFE_V4_SID_RE.test(sessionId) ||
    sessionId === '.' ||
    sessionId === '..' ||
    sessionId.includes('..') ||
    sessionId.includes('/') ||
    sessionId.includes('\\') ||
    sessionId.includes('\0')
  ) {
    return { ok: false, malformed: true, reason: 'unsafe or invalid sessionId' };
  }
  if (!CANONICAL_V4_SEQ_RE.test(seqText)) {
    return { ok: false, malformed: true, reason: 'non-canonical seq' };
  }
  const seq = Number(seqText);
  if (!Number.isSafeInteger(seq) || seq < 0) {
    return { ok: false, malformed: true, reason: 'seq out of range' };
  }
  return {
    ok: true,
    namespace: 'v4log',
    sessionId,
    seq,
    shorthand,
    canonicalPtr: 'v4log:' + sessionId + '#seq=' + String(seq),
  };
}

function safeResolveV4FramesFile(sessionsDir, sid) {
  if (!sessionsDir || !sid) return null;
  if (!SAFE_V4_SID_RE.test(sid) || sid === '.' || sid === '..' || sid.includes('..')) return null;
  try {
    const rootAbs = path.resolve(String(sessionsDir));
    if (!fs.existsSync(rootAbs)) return null;
    const targetAbs = path.resolve(rootAbs, sid, 'frames.jsonl');
    const prefix = rootAbs.endsWith(path.sep) ? rootAbs : rootAbs + path.sep;
    if (!targetAbs.startsWith(prefix)) return null;
    if (!fs.existsSync(targetAbs)) return null;
    const realRoot = fs.realpathSync(rootAbs);
    const realTarget = fs.realpathSync(targetAbs);
    const realPrefix = realRoot.endsWith(path.sep) ? realRoot : realRoot + path.sep;
    if (!realTarget.startsWith(realPrefix)) return null;
    const st = fs.statSync(realTarget);
    if (!st.isFile() || st.size > MAX_FALLBACK_FRAMES_BYTES) return null;
    return realTarget;
  } catch {
    return null;
  }
}

function inferSessionsDirFromDb(db) {
  if (!db || typeof db.prepare !== 'function') return null;
  try {
    const rows = db.prepare('PRAGMA database_list').all();
    const main = rows.find((r) => r && r.name === 'main' && r.file);
    if (!main || !main.file || main.file === ':memory:') return null;
    const cand = path.join(path.dirname(path.resolve(main.file)), 'sessions');
    return fs.existsSync(cand) ? cand : null;
  } catch {
    return null;
  }
}

function extractFallbackFrameText(frame) {
  if (!frame || typeof frame !== 'object') return '';
  if (typeof frame.text === 'string') return frame.text;
  if (typeof frame.message === 'string') return frame.message;
  if (frame.type === 'tool_call') {
    return '[tool_call] ' + String(frame.name || '') + '\n' + JSON.stringify(frame.args || {}, null, 2);
  }
  if (frame.type === 'tool_result') {
    return String(frame.content == null ? '' : frame.content);
  }
  if (Array.isArray(frame.content)) {
    return frame.content.map((b) => (b && typeof b.text === 'string' ? b.text : '')).filter(Boolean).join('\n');
  }
  if (typeof frame.content === 'string') return frame.content;
  if (frame.data && typeof frame.data === 'object') {
    if (typeof frame.data.text === 'string') return frame.data.text;
    if (Array.isArray(frame.data.content)) {
      return frame.data.content.map((b) => (b && typeof b.text === 'string' ? b.text : '')).filter(Boolean).join('\n');
    }
    if (frame.data.message && Array.isArray(frame.data.message.content)) {
      return frame.data.message.content.map((b) => (b && typeof b.text === 'string' ? b.text : '')).filter(Boolean).join('\n');
    }
  }
  return '';
}

function roleFromFallbackFrame(frame) {
  if (!frame || typeof frame !== 'object') return null;
  if (typeof frame.role === 'string' && frame.role) return frame.role;
  const t = String(frame.type || '').toLowerCase();
  if (t === 'user' || t === 'user/message') return 'user';
  if (t === 'assistant' || t === 'assistant/message') return 'assistant';
  if (t === 'tool_call' || t === 'tool_result') return 'tool';
  return t || null;
}

function normalizeFrameTime(val) {
  if (val === undefined || val === null || val === '') return null;
  if (typeof val === 'number' && Number.isFinite(val)) {
    try { return new Date(val).toISOString(); } catch { return null; }
  }
  return String(val);
}

const FALLBACK_READ_CHUNK_BYTES = 256 * 1024;

function readSessionFramesFallback(filePath, sessionId, seq, contextRadius) {
  let st;
  try {
    st = fs.statSync(filePath);
  } catch {
    return null;
  }
  if (!st || !st.isFile() || st.size > MAX_FALLBACK_FRAMES_BYTES) {
    return null;
  }

  const radius = Math.max(0, Math.min(10, Number(contextRadius) || 0));
  let headerCwd = null;
  let lineNo = 0;
  let hit = null;
  const beforeRing = [];
  const afterList = [];
  let bytesReadTotal = 0;

  const processLine = (line) => {
    lineNo += 1;
    if (!line || !line.trim()) return false;
    let obj;
    try { obj = JSON.parse(line); } catch { return false; }
    if (!obj || typeof obj !== 'object') return false;
    if (obj.type === 'session' && typeof obj.cwd === 'string' && !headerCwd) {
      headerCwd = obj.cwd;
    }
    const fSeq = Number(obj.seq);
    if (!Number.isSafeInteger(fSeq)) return false;
    const entry = { obj, seq: fSeq, lineNo };
    if (!hit) {
      if (fSeq === seq) {
        hit = entry;
        return radius === 0;
      }
      if (radius > 0) {
        beforeRing.push(entry);
        if (beforeRing.length > radius) beforeRing.shift();
      }
      return false;
    }
    if (afterList.length < radius) {
      afterList.push(entry);
    }
    return afterList.length >= radius;
  };

  // 分段按块流式扫描：避免一次性 readFileSync 将大体积 frames.jsonl 整包读入内存，找到目标及上下文后立即停读
  let fd;
  try {
    fd = fs.openSync(filePath, 'r');
  } catch {
    return null;
  }
  try {
    const chunkBuf = Buffer.allocUnsafe(Math.min(FALLBACK_READ_CHUNK_BYTES, Math.max(4096, st.size || 4096)));
    const decoder = new StringDecoder('utf8');
    let leftover = '';
    let done = false;
    while (!done && bytesReadTotal < MAX_FALLBACK_FRAMES_BYTES) {
      const n = fs.readSync(fd, chunkBuf, 0, chunkBuf.length, null);
      if (n <= 0) break;
      bytesReadTotal += n;
      const chunkStr = leftover + decoder.write(chunkBuf.subarray(0, n));
      const parts = chunkStr.split(/\r?\n/);
      leftover = parts.pop() || '';
      for (const line of parts) {
        if (processLine(line)) {
          done = true;
          break;
        }
      }
    }
    const tail = leftover + decoder.end();
    if (!done && tail) {
      processLine(tail);
    }
  } catch {
    return null;
  } finally {
    try { fs.closeSync(fd); } catch {}
  }

  if (!hit) return null;

  const text = extractFallbackFrameText(hit.obj);
  const mapNeighbor = (entry) => {
    const txt = extractFallbackFrameText(entry.obj);
    return {
      ptr: 'v4log:' + sessionId + '#seq=' + entry.seq,
      wordOrd: null,
      seq: entry.seq,
      t: normalizeFrameTime(entry.obj.t ?? entry.obj.time),
      role: roleFromFallbackFrame(entry.obj),
      kind: entry.obj.type || 'frame',
      snippet: txt.length > FALLBACK_SNIPPET_CHARS ? txt.slice(0, FALLBACK_SNIPPET_CHARS) + '…' : txt,
    };
  };
  const before = radius > 0 ? beforeRing.map(mapNeighbor) : [];
  const after = radius > 0 ? afterList.map(mapNeighbor) : [];

  return {
    srcLine: hit.lineNo,
    t: normalizeFrameTime(hit.obj.t ?? hit.obj.time),
    ws: hit.obj.cwd || headerCwd || null,
    role: roleFromFallbackFrame(hit.obj),
    kind: hit.obj.type || 'frame',
    text,
    audience: hit.obj.audience,
    scene: hit.obj.scene,
    context: { before, after },
  };
}

/**
 * 在 echo_words 未命中 v4log: 门牌时，安全回退读取 frame_index 或本地 SessionStore 帧原文（纯只读）。
 * 绝不跨命名空间读取 log:；严防路径穿越。
 */
export function resolveV4LogFallback(db, ptr, options = {}) {
  const parsed = parseV4LogFallbackPtr(ptr);
  if (!parsed || !parsed.ok) return null;

  const o = options || {};
  const wantedSource = o.echoSourceId === undefined || o.echoSourceId === null ? '' : String(o.echoSourceId).trim();
  if (wantedSource && wantedSource !== 'v4-sessions-fallback' && wantedSource !== 'v4-frame-index') {
    return null;
  }
  const radius = Math.max(0, Math.min(10, Number(o.contextRadius) || 0));

  // 候选 sessions 目录列表（按优先级去重）
  const candDirs = [];
  const pushDir = (d) => {
    if (!d || typeof d !== 'string') return;
    const abs = path.resolve(d);
    if (!candDirs.includes(abs)) candDirs.push(abs);
  };
  if (o.sessionsDir) pushDir(o.sessionsDir);
  if (o.sessionStore && o.sessionStore.root) pushDir(o.sessionStore.root);
  if (o.dataDir) pushDir(path.join(String(o.dataDir), 'sessions'));
  if (db) {
    const inferred = inferSessionsDirFromDb(db);
    if (inferred) pushDir(inferred);
  }

  // 1) 查 meta.sqlite 的 frame_index（仅限 v4log 命名空间行）
  let fiRow = null;
  let fiContext = { before: [], after: [] };
  if (db && typeof db.prepare === 'function') {
    try {
      fiRow = db.prepare([
        'SELECT f.source_id, f.session_id, f.seq, f.raw_path, f.raw_rel_path, f.frame_ordinal,',
        '       f.authority, f.ptr, f.snippet, f.snippet_truncated, f.content_hash, f.type, f.event_at, f.indexed_at,',
        '       s.namespace AS source_namespace, s.raw_path AS source_raw_path',
        'FROM frame_index f LEFT JOIN sources s ON s.source_id = f.source_id',
        "WHERE (f.ptr = ? OR (f.session_id = ? AND f.seq = ?)) AND (f.ptr LIKE 'v4log:%' OR s.namespace = 'v4log')",
        'LIMIT 1',
      ].join(' ')).get(parsed.canonicalPtr, parsed.sessionId, parsed.seq);

      if (fiRow) {
        if (fiRow.source_raw_path) pushDir(fiRow.source_raw_path);
        if (radius > 0) {
          const mapFi = (r) => {
            const txt = String(r.snippet || '');
            return {
              ptr: 'v4log:' + parsed.sessionId + '#seq=' + Number(r.seq),
              wordOrd: null,
              seq: Number(r.seq),
              t: r.event_at || r.indexed_at || null,
              role: roleFromFallbackFrame({ type: r.type }),
              kind: r.type || 'frame',
              snippet: txt.length > FALLBACK_SNIPPET_CHARS ? txt.slice(0, FALLBACK_SNIPPET_CHARS) + '…' : txt,
            };
          };
          const beforeRows = db.prepare(
            'SELECT seq, snippet, type, event_at, indexed_at FROM frame_index WHERE source_id = ? AND session_id = ? AND seq < ? ORDER BY seq DESC LIMIT ?'
          ).all(fiRow.source_id, parsed.sessionId, parsed.seq, radius).reverse();
          const afterRows = db.prepare(
            'SELECT seq, snippet, type, event_at, indexed_at FROM frame_index WHERE source_id = ? AND session_id = ? AND seq > ? ORDER BY seq ASC LIMIT ?'
          ).all(fiRow.source_id, parsed.sessionId, parsed.seq, radius);
          fiContext = { before: beforeRows.map(mapFi), after: afterRows.map(mapFi) };
        }
      }
    } catch {
      fiRow = null;
    }
  }

  // 2) 安全尝试读取本地 SessionStore 帧原文（可拿到未截断全文与上下文）
  let diskHit = null;
  for (const dir of candDirs) {
    const safeFile = safeResolveV4FramesFile(dir, parsed.sessionId);
    if (!safeFile) continue;
    diskHit = readSessionFramesFallback(safeFile, parsed.sessionId, parsed.seq, radius);
    if (diskHit) break;
  }

  if (diskHit) {
    return {
      status: 'ok',
      kind: 'word',
      ptr: parsed.canonicalPtr,
      namespace: 'v4log',
      fallback: fiRow ? 'frame_index+session_store' : 'session_store',
      source: {
        echoSourceId: fiRow ? 'v4-frame-index' : 'v4-sessions-fallback',
        sourcePath: null,
        sourceVersion: 'v4-frame-fallback/1',
        namespace: 'v4log',
        generation: null,
        state: 'fallback',
      },
      word: {
        wordOrd: null,
        srcLine: diskHit.srcLine,
        t: diskHit.t || (fiRow && (fiRow.event_at || fiRow.indexed_at)) || null,
        session: parsed.sessionId,
        ws: diskHit.ws,
        seq: parsed.seq,
        turn: null,
        log: null,
        role: diskHit.role,
        kind: diskHit.kind,
        len: diskHit.text.length,
        truncated: false,
        text: diskHit.text,
        contentHash: (fiRow && fiRow.content_hash) || null,
        ...(diskHit.audience !== undefined ? { audience: diskHit.audience } : {}),
        ...(diskHit.scene !== undefined ? { scene: diskHit.scene } : {}),
      },
      context: diskHit.context,
    };
  }

  if (fiRow) {
    const text = String(fiRow.snippet || '');
    return {
      status: 'ok',
      kind: 'word',
      ptr: parsed.canonicalPtr,
      namespace: 'v4log',
      fallback: 'frame_index',
      source: {
        echoSourceId: 'v4-frame-index',
        sourcePath: null,
        sourceVersion: 'v4-frame-fallback/1',
        namespace: 'v4log',
        generation: null,
        state: 'fallback',
      },
      word: {
        wordOrd: null,
        srcLine: Number(fiRow.frame_ordinal),
        t: fiRow.event_at || fiRow.indexed_at || null,
        session: parsed.sessionId,
        ws: null,
        seq: parsed.seq,
        turn: null,
        log: null,
        role: roleFromFallbackFrame({ type: fiRow.type }),
        kind: fiRow.type || 'frame',
        len: text.length,
        truncated: fiRow.snippet_truncated === 1 || fiRow.snippet_truncated === true,
        text,
        contentHash: fiRow.content_hash || null,
      },
      context: fiContext,
    };
  }

  return null;
}

// ── 指针 ────────────────────────────────────────────────────────────────────
// 语义**全部**照 resolveEchoPtr：零行 = NOT_FOUND；一行 = 那一行；多行 = AMBIGUOUS
// （带显式候选路径），绝不按 mtime 挑一个；idx: 只开摘要，srcSeqs 按源顺序（不排序、不去重）。
// v2.0.0：热库未命中且目录存在季度冷分片时透明回取冷分片原文（100% 永不遗忘）。
export function openEchoPtr(db, ptr, options) {
  const o = options || {};
  const hasExplicitViewer = Object.prototype.hasOwnProperty.call(o, 'viewer') && o.viewer !== undefined;
  const viewer = resolveViewerOrDefault(o.viewer);
  const nonOwner = hasExplicitViewer && !isPrivilegedViewer(viewer);

  function enforceOpenViewerPolicy(resolvedPayload) {
    if (!hasExplicitViewer) return resolvedPayload;
    const rawRec = resolvedPayload.kind === 'summary'
      ? (resolvedPayload.summary || {})
      : (resolvedPayload.word || {});
    let policyRow = rawRec;
    if (resolvedPayload.kind === 'word' && rawRec && rawRec.audience === undefined && resolvedPayload.source && resolvedPayload.source.echoSourceId && rawRec.wordOrd !== undefined) {
      try {
        const extraCols = optionalAudienceSelectCols(db, 'echo_words', 'w');
        if (extraCols || rawRec.ws === undefined) {
          const dbRow = db.prepare('select w.ws as ws, w.session as session' + extraCols + ' from echo_words w where w.echo_source_id=? and w.word_ord=?').get(resolvedPayload.source.echoSourceId, Number(rawRec.wordOrd));
          if (dbRow) policyRow = Object.assign({}, rawRec, dbRow);
        }
      } catch {}
    } else if (resolvedPayload.kind === 'summary' && rawRec && rawRec.audience === undefined && resolvedPayload.source && resolvedPayload.source.echoSourceId && rawRec.cmpId) {
      try {
        const extraCols = optionalAudienceSelectCols(db, 'echo_summaries', 's');
        if (extraCols || rawRec.ws === undefined) {
          const dbRow = db.prepare('select s.ws as ws, s.session as session, s.full_json as full_json' + extraCols + ' from echo_summaries s where s.echo_source_id=? and s.cmp_id=?').get(resolvedPayload.source.echoSourceId, String(rawRec.cmpId));
          if (dbRow) policyRow = Object.assign({}, rawRec, dbRow);
        }
      } catch {}
    }
    const policyRec = typeof o.recordAudienceResolver === 'function'
      ? o.recordAudienceResolver(policyRow, resolvedPayload.kind)
      : inferAudienceFromStorageRow(policyRow);
    if (!allowed(policyRec, viewer)) {
      fail('ECHO_ACCESS_DENIED', 'viewer is not permitted to open this ECHO pointer', { ptr });
    }
    if (!nonOwner) return resolvedPayload;
    const cloned = Object.assign({}, resolvedPayload);
    if (cloned.source && typeof cloned.source === 'object' && cloned.source.sourcePath) {
      cloned.source = Object.assign({}, cloned.source, { sourcePath: redactForViewer(cloned.source.sourcePath, viewer) });
    }
    if (cloned.word && typeof cloned.word === 'object' && cloned.word.text != null) {
      cloned.word = Object.assign({}, cloned.word, { text: redactForViewer(cloned.word.text, viewer) });
    }
    if (cloned.context && typeof cloned.context === 'object') {
      const redactNeighbors = (arr) => Array.isArray(arr)
        ? arr.map((item) => (item && typeof item === 'object' && item.snippet != null
          ? Object.assign({}, item, { snippet: redactForViewer(item.snippet, viewer) })
          : item))
        : arr;
      cloned.context = Object.assign({}, cloned.context, {
        before: redactNeighbors(cloned.context.before),
        after: redactNeighbors(cloned.context.after),
      });
    }
    if (cloned.summary && typeof cloned.summary === 'object') {
      const redactJsonBlob = (raw) => {
        if (raw == null) return raw;
        const str = String(raw);
        try {
          const parsed = JSON.parse(str);
          const walk = (v, depth) => {
            if (depth > 20 || v == null) return v;
            if (typeof v === 'string') return redactForViewer(v, viewer);
            if (Array.isArray(v)) return v.map((x) => walk(x, depth + 1));
            if (typeof v === 'object') {
              const out = {};
              for (const [k, val] of Object.entries(v)) out[k] = walk(val, depth + 1);
              return out;
            }
            return v;
          };
          return JSON.stringify(walk(parsed, 0));
        } catch {
          return redactForViewer(str, viewer);
        }
      };
      const nextSum = Object.assign({}, cloned.summary);
      if (nextSum.summary != null) nextSum.summary = redactForViewer(nextSum.summary, viewer);
      if (nextSum.fullJson != null) nextSum.fullJson = redactJsonBlob(nextSum.fullJson);
      if (nextSum.full_json != null) nextSum.full_json = redactJsonBlob(nextSum.full_json);
      cloned.summary = nextSum;
    }
    return cloned;
  }

  const v4Parsed = parseV4LogFallbackPtr(ptr);
  if (v4Parsed && v4Parsed.malformed) {
    fail('ECHO_PTR_MALFORMED', 'malformed v4log pointer (' + v4Parsed.reason + '): ' + ptr, { ptr });
  }
  const lookupPtr = (v4Parsed && v4Parsed.ok && v4Parsed.shorthand) ? v4Parsed.canonicalPtr : ptr;

  let resolved;
  try {
    resolved = resolveEchoPtr(db, lookupPtr);
  } catch (err) {
    if (err && err.code === 'ECHO_PTR_NOT_FOUND') {
      if (o.includeCold !== false) {
        const libraryDir = o.libraryDir || resolveLibraryDirFromMetaDb(db);
        if (libraryDir) {
          const cold = resolveColdPtr({ libraryDir, ptr: lookupPtr, echoSourceId: o.echoSourceId || null });
          if (cold && cold.kind === 'word') {
            return enforceOpenViewerPolicy(Object.assign({ ok: true }, cold, {
              note: 'log: / v4log: 指向帧流的一条词行（来自只读季度冷归档分片）；两个命名空间永不互相解析',
            }));
          }
        }
      }
      if (v4Parsed && v4Parsed.ok && o.includeV4Fallback !== false) {
        const fb = resolveV4LogFallback(db, ptr, {
          sessionsDir: o.sessionsDir || null,
          dataDir: o.dataDir || null,
          sessionStore: o.sessionStore || null,
          echoSourceId: o.echoSourceId || null,
          contextRadius: o.contextRadius || 0,
        });
        if (fb) {
          return enforceOpenViewerPolicy(Object.assign({ ok: true }, fb, {
            note: 'v4log: 在 echo_words 未命中，已安全回退读取本地 v4 帧原文（只读）',
          }));
        }
      }
    }
    throw err;
  }
  return enforceOpenViewerPolicy(Object.assign({ ok: true }, resolved, {
    // ★ 这句话是给调用方看的边界：idx: 不是帧门牌，永远不会被当成 log: 打开。
    note: resolved.kind === 'summary'
      ? 'idx: 指向 L4 摘要本身；srcSeqs 是它覆盖的帧序号（按源顺序，可能有重复），要开原文请用 log:/v4log: 门牌'
      : 'log: / v4log: 指向帧流的一条词行；两个命名空间永不互相解析',
  }));
}

// ── 统计（诊断面：**不闸**，把问题报出来）──────────────────────────────────
export function echoStatsFor(db, options) {
  const o = options || {};
  // 只执行一次 verifyEchoIntegrity，复用其内含的 index，避免再额外全表扫一次 FTS5
  const integrity = verifyEchoIntegrity(db);
  const index = (integrity && integrity.index) ? integrity.index : echoIndexInfoFor(db);
  const sources = listEchoSources(db).map(function (s) {
    const info = index.sources.filter(function (x) { return x.echoSourceId === s.echoSourceId; })[0] || null;
    return {
      echoSourceId: s.echoSourceId,
      sourcePath: s.sourcePath,
      sourceVersion: s.sourceVersion,
      namespace: s.namespace,
      generation: s.generation,
      state: s.state,
      cursorSeq: s.cursorSeq,
      words: s.wordsCount,
      summaries: s.summariesCount,
      srcSeqCount: s.srcSeqCount,
      builtAt: s.builtAt,
      importedAt: s.importedAt,
      aligned: info ? info.aligned : false,
    };
  });
  const frames = Number(db.prepare('select count(*) as n from frame_index').get().n);
  const idxInFrames = Number(db.prepare("select count(*) as n from frame_index where ptr like 'idx:%'").get().n);
  const out = {
    ok: index.aligned === true && integrity.ok === true,
    index: { words: index.words, summaries: index.summaries, aligned: index.aligned, sources: index.sources },
    integrity: { ok: integrity.ok, problems: integrity.problems, orphanFts: integrity.orphanFts },
    sources,
    frames: {
      count: frames,
      idxInFrames,
      note: 'v4 帧是另一个命名空间（v4log:）；ECHO 索引绝不进 frame_index，idx: 也进不去（库层触发器）',
    },
    ptrNamespaces: ECHO_PTR_NAMESPACES.concat([ECHO_SUMMARY_PTR_PREFIX]),
  };
  const libraryDir = o.libraryDir || resolveLibraryDirFromMetaDb(db);
  if (libraryDir) {
    const shards = listArchiveShards(libraryDir);
    if (shards.length > 0) {
      out.archives = {
        shardCount: shards.length,
        totalWords: shards.reduce(function (a, s) { return a + (s.manifest ? s.manifest.wordsCount : 0); }, 0),
        totalFrames: shards.reduce(function (a, s) { return a + (s.manifest ? s.manifest.framesCount : 0); }, 0),
        shards: shards.map(function (s) {
          return {
            quarter: s.quarter,
            shardId: s.shardId,
            bytes: s.bytes,
            wordsCount: s.manifest ? s.manifest.wordsCount : 0,
            framesCount: s.manifest ? s.manifest.framesCount : 0,
            minT: s.manifest ? s.manifest.minT : null,
            maxT: s.manifest ? s.manifest.maxT : null,
          };
        }),
      };
    }
  }
  return out;
}

export { EchoImportRefusal, ECHO_PTR_NAMESPACES, ECHO_SUMMARY_PTR_PREFIX };
