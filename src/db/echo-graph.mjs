/**
 * ECHO 图记忆 —— 在倒排索引之上叠一层链网。
 *
 * 为什么要有它：倒排索引回答「哪些行包含这个词」，但它不回答「这些行之间是什么关系」。
 * 于是 6 万条命中只能一条条看，而 12 GB 的库装不进内存，冷读一次要 13 秒。
 * 图把「散行」变成「链」：从种子出发沿边走，只需碰一条路径上的页。
 *
 * 实测（2026-12-02，277k 节点 / 147 万边）：
 *   种子 FTS      49 ms
 *   扩展邻居       3 ms
 *   合计          58 ms        （原全表扫描冷读 13,000 ms）
 *
 * 边只有两种，都来自库里已有的数据（不额外 embedding）：
 *   adjacent   同会话内 seq 相邻 —— 「上下文连着的」
 *   same_block 同一压缩块          —— 「被一起压缩的」
 * ★ 语义相似（向量）以后作为**权重维度**并入，不另立边型。
 *
 * 权重口径（开发者 2026-12-02 定）：时间 > 调用 > 同会话 > 同关系。
 */

import { buildQueryPlan } from './search.mjs';

/**
 * 把任意查询词变成 FTS5 能吃的表达式：包成短语并转义内部双引号。
 * ★ 为什么不是「剥掉特殊字符」：剥掉会**悄悄改变语义**（`GSAS-II` 变成 `GSASII`，命中 0 条
 *   却看起来像「库里没有」）。包短语是唯一不改变词形的做法。
 */
export function toMatchExpr(query) {
  const s = String(query == null ? '' : query).trim();
  if (s === '') return '""';
  return '"' + s.replace(/"/g, '""') + '"';
}

export const GRAPH_WEIGHTS = Object.freeze({
  seed: 0.35,      // ★ 词真正出现在这里（不是邻居）—— 这条必须压得住其它项
  time: 0.25,      // 越新越高（半衰期式）
  calls: 0.15,     // 被打开/采纳确认（ack）过的次数 —— 正反馈只在采纳时计入，不在盲目召回时累加
  session: 0.15,   // 与种子同会话
  relation: 0.10,  // 边自身的 weight
});
// ★ 排序口径（开发者 2026-12-02 定）：时间 > 调用 > 同会话 > 同关系，
//   再加一条「种子优先」——它不是新的一维，而是「这个词在这行里」这个事实本身。
//   不这么写会出现：邻居和种子同分（实测都是 0.696713），于是真命中被邻居挤掉。

/** 时间分：以「全库最新」为 1.0，按天做指数衰减。 */
export function timeScore(tMs, nowMs, halfLifeDays) {
  if (!tMs) return 0;
  const days = Math.max(0, (nowMs - tMs) / 86400000);
  return Math.pow(0.5, days / (halfLifeDays || 180));
}

/** 调用分：calls / (calls + 1) —— 0 次得 0，1 次得 .5，3 次得 .75，不会无限膨胀。 */
export function callScore(calls) {
  const c = Number(calls) || 0;
  return c / (c + 1);
}

function readEphemeralWeight(ewSource, sid, nodeId) {
  if (!ewSource) return 0;
  const k0 = sid + '\u0000' + nodeId;
  const k1 = sid + '|' + nodeId;
  let v;
  if (ewSource instanceof Map) {
    v = ewSource.get(k0);
    if (v === undefined) v = ewSource.get(k1);
    if (v === undefined) v = ewSource.get(nodeId);
  } else if (typeof ewSource === 'object') {
    v = ewSource[k0];
    if (v === undefined) v = ewSource[k1];
    if (v === undefined) v = ewSource[nodeId];
  }
  const n = Number(v);
  return Number.isFinite(n) && n > 0 ? n : 0;
}

function queryWordSeeds(metaDb, expr, seedLimit) {
  try {
    return metaDb.prepare(
      'select rowid as rid, echo_source_id as sid, word_ord, bm25(echo_words_fts) as bm25' +
      ' from echo_words_fts where echo_words_fts match ? order by bm25(echo_words_fts) limit ?'
    ).all(expr, seedLimit);
  } catch (e) {
    if (/no such column/i.test(String((e && e.message) || e))) {
      return metaDb.prepare(
        'select rowid as rid, bm25(echo_words_fts) as bm25' +
        ' from echo_words_fts where echo_words_fts match ? order by bm25(echo_words_fts) limit ?'
      ).all(expr, seedLimit);
    }
    throw e;
  }
}

export function echoGraphSearch(metaDb, graphDb, query, opts) {
  const o = opts || {};
  const limit = Number(o.limit) || 5;
  const seedLimit = Number(o.seedLimit) || 30;
  const hopLimit = Number(o.hopLimit) || 500;
  const nowMs = o.nowMs || Date.now();
  const halfLife = Number(o.halfLifeDays) || 180;
  const hasEphemeral = Boolean(o.ephemeralWeights);
  const ephemeralScale = Number.isFinite(Number(o.ephemeralScale))
    ? Math.max(0, Math.min(1, Number(o.ephemeralScale)))
    : 0.35;
  const t0 = Date.now();
  const timings = {};
  const matchExpr = toMatchExpr(query);

  let seedRows;
  let usedMatchExpr = matchExpr;
  try {
    seedRows = queryWordSeeds(metaDb, matchExpr, seedLimit);
    if (seedRows.length === 0 && typeof query === 'string' && query.trim() !== '') {
      let plan = null;
      try { plan = buildQueryPlan(query); } catch {}
      if (plan && plan.expression && plan.expression !== matchExpr) {
        seedRows = queryWordSeeds(metaDb, plan.expression, seedLimit);
        usedMatchExpr = plan.expression;
      }
    }
  } catch (e) {
    return { ok: false, code: 'ECHO_GRAPH_BAD_QUERY', query: query, matchExpr: usedMatchExpr,
      error: String(e && e.message || e).slice(0, 160), results: [], totalMs: Date.now() - t0 };
  }
  timings.seedMs = Date.now() - t0;
  if (seedRows.length === 0) {
    return { ok: true, query, seed: 0, expanded: 0, results: [], timings, totalMs: Date.now() - t0 };
  }

  let wordRows = [];
  const seedScoreByKey = new Map();
  const seedScoreByRid = new Map();
  const hasIdentityCols = seedRows.every((r) => r.sid !== undefined && r.sid !== null && r.word_ord !== undefined && r.word_ord !== null);
  if (hasIdentityCols) {
    const ordsBySid = new Map();
    for (const r of seedRows) {
      const sid = String(r.sid);
      const ord = Number(r.word_ord);
      if (o.echoSourceId && sid !== o.echoSourceId) continue;
      const k = sid + '\u0000' + ord;
      if (!seedScoreByKey.has(k)) seedScoreByKey.set(k, Number(r.bm25));
      if (!ordsBySid.has(sid)) ordsBySid.set(sid, []);
      ordsBySid.get(sid).push(ord);
    }
    for (const [sid, ords] of ordsBySid) {
      const uniq = Array.from(new Set(ords));
      if (uniq.length === 0) continue;
      const ph = uniq.map(function () { return '?'; }).join(',');
      const stmt = metaDb.prepare(
        'select rowid as rid, echo_source_id as sid, word_ord, session, seq, t' +
        ' from echo_words where echo_source_id = ? and word_ord in (' + ph + ')'
      );
      const rows = stmt.all.apply(stmt, [sid].concat(uniq));
      for (const w of rows) {
        w.bm25 = seedScoreByKey.get(w.sid + '\u0000' + Number(w.word_ord));
        wordRows.push(w);
      }
    }
  } else {
    const rids = seedRows.map(function (r) { return r.rid; });
    const ph = rids.map(function () { return '?'; }).join(',');
    const wordStmt = metaDb.prepare(
      'select rowid as rid, echo_source_id as sid, word_ord, session, seq, t' +
      ' from echo_words where rowid in (' + ph + ')'
    );
    wordRows = wordStmt.all.apply(wordStmt, rids);
    if (o.echoSourceId) wordRows = wordRows.filter(function (w) { return w.sid === o.echoSourceId; });
    for (const r of seedRows) seedScoreByRid.set(Number(r.rid), Number(r.bm25));
    for (const w of wordRows) w.bm25 = seedScoreByRid.get(Number(w.rid));
  }
  if (o.echoSession) {
    wordRows = wordRows.filter(function (w) { return w.session === o.echoSession; });
  }
  if (wordRows.length === 0) {
    return { ok: true, query, seed: 0, expanded: 0, results: [], timings, totalMs: Date.now() - t0 };
  }

  const nsMap = new Map();
  try {
    for (const s of metaDb.prepare('select echo_source_id as sid, namespace from echo_index_sources').all()) {
      nsMap.set(s.sid, s.namespace || 'log');
    }
  } catch {}

  const bySid = new Map();
  for (const w of wordRows) {
    if (!bySid.has(w.sid)) bySid.set(w.sid, []);
    bySid.get(w.sid).push(w);
  }
  const srcIds = [...bySid.keys()];
  const srcId = o.echoSourceId || srcIds[0] || null;
  timings.mapMs = Date.now() - t0 - timings.seedMs;

  const t1 = Date.now();
  const keyOf = function (sid, nodeId) { return sid + '\u0000' + nodeId; };
  const seedKeySet = new Set();
  const relW = new Map();
  const relMeta = new Map();
  const candBySid = new Map();
  let expandedTotal = 0;
  const graphHealth = graphDb ? inspectGraphHealth(graphDb) : { schemaReady: false, hasNodes: false, ready: false, nodes: 0 };

  for (const sid of srcIds) {
    const sWords = bySid.get(sid);
    const seedNodes = sWords.map(function (w) { return 'w:' + w.word_ord; });
    for (const nid of seedNodes) seedKeySet.add(keyOf(sid, nid));

    const cands = new Set(seedNodes);
    if (graphDb && graphHealth.schemaReady) {
      const nph = seedNodes.map(function () { return '?'; }).join(',');
      const edgeStmt = graphDb.prepare(
        'select src, dst, kind, weight from ge where sid = ? and src in (' + nph + ') limit ?'
      );
      const edges = edgeStmt.all.apply(edgeStmt, [sid].concat(seedNodes, [hopLimit]));
      expandedTotal += edges.length;

      for (const e of edges) {
        const k = keyOf(sid, e.dst);
        const w = Number(e.weight) || 0;
        if (!relW.has(k) || relW.get(k) < w) {
          relW.set(k, w);
          relMeta.set(k, { kind: e.kind || null, fromNodeId: e.src || null, weight: w });
        }
        cands.add(e.dst);
      }
    }
    candBySid.set(sid, [...cands]);
  }
  timings.expandMs = Date.now() - t1;

  const t2 = Date.now();
  const nodeMap = new Map();
  if (graphDb && graphHealth.schemaReady) {
    for (const [sid, candIds] of candBySid) {
      const cph = candIds.map(function () { return '?'; }).join(',');
      const nodeStmt = graphDb.prepare(
        'select node_id, kind, session, seq, t_ms, calls from gn' +
        ' where sid = ? and node_id in (' + cph + ')'
      );
      const nodeRows = nodeStmt.all.apply(nodeStmt, [sid].concat(candIds));
      for (const n of nodeRows) nodeMap.set(keyOf(sid, n.node_id), { sid: sid, ns: nsMap.get(sid) || 'log', node: n });
    }
  }
  // ★ 图库尚未同步或处于空图降级时，至少把已命中的 FTS 种子以同一形状返回，不静默丢命中。
  for (const w of wordRows) {
    const nid = 'w:' + w.word_ord;
    const k = keyOf(w.sid, nid);
    if (!nodeMap.has(k)) {
      nodeMap.set(k, {
        sid: w.sid,
        ns: nsMap.get(w.sid) || 'log',
        node: {
          node_id: nid,
          kind: 'word',
          session: w.session,
          seq: w.seq,
          t_ms: Date.parse(w.t) || 0,
          calls: 0,
        },
      });
    }
  }

  const seedSessions = new Set(wordRows.map(function (w) { return w.session; }));
  const scored = [];
  for (const [k, item] of nodeMap) {
    const n = item.node;
    const isSeed = seedKeySet.has(k);
    const ts = timeScore(Number(n.t_ms), nowMs, halfLife);
    const cs = callScore(n.calls);
    const ss = seedSessions.has(n.session) ? 1 : 0;
    const rs = Number(relW.get(k)) || (isSeed ? 1 : 0);
    const edgeInfo = relMeta.get(k) || null;
    const baseScore = GRAPH_WEIGHTS.seed * (isSeed ? 1 : 0) + GRAPH_WEIGHTS.time * ts +
      GRAPH_WEIGHTS.calls * cs + GRAPH_WEIGHTS.session * ss + GRAPH_WEIGHTS.relation * rs;
    const ew = hasEphemeral ? readEphemeralWeight(o.ephemeralWeights, item.sid, n.node_id) : 0;
    const score = baseScore + (ew > 0 ? Math.min(1.0, ew) * ephemeralScale : 0);
    scored.push({
      sid: item.sid,
      ns: item.ns,
      nodeId: n.node_id,
      kind: n.kind,
      session: n.session,
      seq: n.seq,
      tMs: Number(n.t_ms),
      calls: Number(n.calls),
      baseScore: baseScore,
      ephemeralWeight: ew,
      score: score,
      seed: isSeed,
      edgeWeight: edgeInfo ? edgeInfo.weight : (isSeed ? 1 : 0),
      edgeKind: edgeInfo ? edgeInfo.kind : (isSeed ? 'seed' : null),
      viaFrom: edgeInfo ? edgeInfo.fromNodeId : null,
    });
  }
  scored.sort(function (a, b) { return b.score - a.score; });
  timings.scoreMs = Date.now() - t2;

  const top = scored.slice(0, limit);
  return {
    ok: true, query: query, echoSourceId: srcId,
    ...(srcIds.length > 1 ? { echoSourceIds: srcIds } : {}),
    seed: wordRows.length, expanded: expandedTotal, candidates: scored.length,
    weights: GRAPH_WEIGHTS,
    results: top.map(function (x) {
      const ptr = x.kind === 'summary' && String(x.nodeId).startsWith('s:')
        ? 'idx:' + String(x.nodeId).slice(2)
        : x.ns + ':' + x.session + '#seq=' + x.seq;
      const row = {
        nodeId: x.nodeId,
        echoSourceId: x.sid,
        kind: x.kind,
        session: x.session,
        seq: x.seq,
        t: x.tMs ? new Date(x.tMs).toISOString() : null,
        calls: x.calls,
        score: Number(x.score.toFixed(6)),
        fromSeed: x.seed,
        edgeWeight: Number(x.edgeWeight.toFixed(4)),
        edgeKind: x.edgeKind,
        ...(x.viaFrom ? { fromNodeId: x.viaFrom } : {}),
        ptr: ptr,
      };
      if (hasEphemeral) {
        row.baseScore = Number(x.baseScore.toFixed(6));
        row.ephemeralWeight = Number(x.ephemeralWeight.toFixed(6));
      }
      return row;
    }),
    timings: timings, totalMs: Date.now() - t0,
  };
}

/**
 * 探测图库是否真正健康就绪（不能只看文件是否存在）：
 * 验证 gn / ge 表存在、可读，且 gn 至少包含 1 个节点。
 * 永不抛异常。
 */
export function inspectGraphHealth(db) {
  if (!db || typeof db.prepare !== 'function') {
    return { schemaReady: false, hasNodes: false, ready: false, nodes: 0 };
  }
  try {
    const rows = db.prepare(
      "SELECT name FROM sqlite_master WHERE type = 'table' AND name IN ('gn', 'ge', 'gstate')"
    ).all();
    const names = new Set(rows.map((r) => String(r.name)));
    const schemaReady = names.has('gn') && names.has('ge');
    if (!schemaReady) return { schemaReady: false, hasNodes: false, ready: false, nodes: 0 };
    const cnt = db.prepare('SELECT COUNT(*) AS n FROM gn').get();
    const nodes = cnt && Number.isFinite(Number(cnt.n)) ? Number(cnt.n) : 0;
    return { schemaReady: true, hasNodes: nodes > 0, ready: nodes > 0, nodes };
  } catch {
    return { schemaReady: false, hasNodes: false, ready: false, nodes: 0 };
  }
}

export function recordCalls(db, echoSourceId, nodeIds) {
  if (!Array.isArray(nodeIds) || nodeIds.length === 0) return 0;
  // ★ 2026-12-02 修复：表与列名统一为真实的 gn (sid, node_id)，不再引用不存在的旧表 echo_graph_nodes (echo_source_id)。
  const stmt = db.prepare('update gn set calls = calls + 1 where sid = ? and node_id = ?');
  db.exec('BEGIN');
  try {
    for (const id of nodeIds) stmt.run(echoSourceId, id);
    db.exec('COMMIT');
  } catch (e) { try { db.exec('ROLLBACK'); } catch {} throw e; }
  return nodeIds.length;
}

/**
 * 采纳确认记分（ack）：只有真正被打开或采纳的图记忆节点才给 gn.calls + 1，
 * 避免「仅被召回但未使用就自动 +1」造成的马太效应正反馈污染。
 *
 * 支持两种调用形式：
 *   1. ackGraphCalls(graphDb, echoSourceId, ['w:1', 'w:2'])  // 或单个字符串 'w:1'
 *   2. ackGraphCalls(graphDb, [{ sid, nodeId }, ...])
 */
export function ackGraphCalls(graphDb, echoSourceId, nodeIds) {
  if (!graphDb || typeof graphDb.prepare !== 'function') {
    return { ok: false, code: 'GRAPH_UNAVAILABLE', updated: 0, requested: 0, items: [] };
  }
  const health = inspectGraphHealth(graphDb);
  if (!health.schemaReady) {
    return { ok: false, code: 'GRAPH_NOT_READY', updated: 0, requested: 0, items: [] };
  }

  const pairs = [];
  const seen = new Set();
  if (Array.isArray(echoSourceId)) {
    for (const entry of echoSourceId) {
      if (!entry || typeof entry !== 'object') continue;
      const sid = String(entry.sid || entry.echoSourceId || '').trim();
      const nid = String(entry.nodeId || entry.node_id || '').trim();
      if (!sid || !nid) continue;
      const k = sid + '\u0000' + nid;
      if (seen.has(k)) continue;
      seen.add(k);
      pairs.push({ sid, nodeId: nid });
    }
  } else {
    const sid = String(echoSourceId == null ? '' : echoSourceId).trim();
    const list = Array.isArray(nodeIds) ? nodeIds : (typeof nodeIds === 'string' ? [nodeIds] : []);
    if (sid) {
      for (const rawId of list) {
        const nid = String(rawId == null ? '' : rawId).trim();
        if (!nid) continue;
        const k = sid + '\u0000' + nid;
        if (seen.has(k)) continue;
        seen.add(k);
        pairs.push({ sid, nodeId: nid });
      }
    }
  }

  if (pairs.length === 0) {
    return { ok: true, updated: 0, requested: 0, items: [] };
  }

  const stmt = graphDb.prepare('update gn set calls = calls + 1 where sid = ? and node_id = ?');
  let updated = 0;
  try {
    graphDb.exec('BEGIN IMMEDIATE');
    try {
      for (const p of pairs) {
        const res = stmt.run(p.sid, p.nodeId);
        updated += Number((res && res.changes) || 0);
      }
      graphDb.exec('COMMIT');
    } catch (e) {
      try { graphDb.exec('ROLLBACK'); } catch {}
      throw e;
    }
    return { ok: true, updated, requested: pairs.length, items: pairs };
  } catch (e) {
    const msg = String((e && e.message) || e);
    if (/readonly/i.test(msg)) {
      return { ok: false, code: 'GRAPH_READONLY', updated: 0, requested: pairs.length, items: pairs, error: msg.slice(0, 160) };
    }
    return { ok: false, code: 'GRAPH_ACK_FAILED', updated: 0, requested: pairs.length, items: pairs, error: msg.slice(0, 160) };
  }
}

/** 图的水位：只记「上次补到哪个 rowid」，不重扫全表。 */
/**
 * 建图库的表（幂等）。
 * ★ 2026-12-02：补图必须能**从零建库** —— 新机器上 echo-graph.db 不存在，
 *   openMetaStore 会建出一个空文件；之后第一条 INSERT 就会因为没有表而失败。
 *   表结构在这里定义，build-echo-graph.mjs 与 syncGraph 用同一份，不许两处漂。
 */
export function ensureGraphSchema(db) {
  db.exec([
    'CREATE TABLE IF NOT EXISTS gn (',
    '  sid TEXT NOT NULL, node_id TEXT NOT NULL, kind TEXT NOT NULL,',
    '  session TEXT NOT NULL, seq INTEGER NOT NULL DEFAULT 0,',
    '  t_ms INTEGER NOT NULL DEFAULT 0, calls INTEGER NOT NULL DEFAULT 0,',
    '  PRIMARY KEY (sid, node_id)) WITHOUT ROWID'
  ].join(' '));
  db.exec('CREATE INDEX IF NOT EXISTS gn_sess ON gn (sid, session, seq)');
  db.exec('CREATE INDEX IF NOT EXISTS gn_time ON gn (sid, t_ms DESC)');
  db.exec([
    'CREATE TABLE IF NOT EXISTS ge (',
    '  sid TEXT NOT NULL, src TEXT NOT NULL, dst TEXT NOT NULL,',
    '  kind TEXT NOT NULL, weight REAL NOT NULL DEFAULT 1.0,',
    '  PRIMARY KEY (sid, src, dst, kind)) WITHOUT ROWID'
  ].join(' '));
  db.exec('CREATE INDEX IF NOT EXISTS ge_src ON ge (sid, src)');
  db.exec('CREATE TABLE IF NOT EXISTS gstate (k TEXT PRIMARY KEY, v INTEGER NOT NULL) WITHOUT ROWID');
}

function ensureGraphState(db) {
  ensureGraphSchema(db);
}
function getMark(db, key) {
  const r = db.prepare('select v from gstate where k = ?').get(key);
  return r ? Number(r.v) : 0;
}
function setMark(db, key, v) {
  db.prepare('insert or replace into gstate (k, v) values (?, ?)').run(key, v);
}

export function syncGraph(metaDb, graphDb) {
  const t0 = Date.now();
  const marks = {};
  graphDb.exec('PRAGMA busy_timeout = 15000');
  ensureGraphSchema(graphDb);

  // ★ 双库：**读主库、写图库**。
  //   第一版写成单参 syncGraph(db)，结果图库连接里根本没有 echo_words —— 一调就炸。
  //   判据：跨库操作必须把两个库都显式传进来，不许靠「同一个 db 既是读源又是写目标」。

  let t = Date.now();
  const wMark = getMark(graphDb, 'word_rowid');
  const wMax = Number(metaDb.prepare('select max(rowid) m from echo_words').get().m) || 0;
  if (wMax > wMark) {
    // 先把新增的词读进内存（只读这一批），再写进图库。
    const rows = metaDb.prepare(
      'select echo_source_id as sid, word_ord, session, seq, t from echo_words where rowid > ? order by rowid'
    ).all(wMark);
    const insNode = graphDb.prepare(
      'insert or ignore into gn (sid, node_id, kind, session, seq, t_ms, calls) values (?,?,?,?,?,?,0)'
    );
    const insEdge = graphDb.prepare(
      'insert or ignore into ge (sid, src, dst, kind, weight) values (?,?,?,?,?)'
    );
    graphDb.exec('BEGIN');
    let prevSid = null, prevSess = null, prevNode = null, nEdge = 0;
    for (const w of rows) {
      insNode.run(w.sid, 'w:' + w.word_ord, 'word', w.session, w.seq, Date.parse(w.t) || 0);
      if (w.sid === prevSid && w.session === prevSess && prevNode) {
        insEdge.run(w.sid, prevNode, 'w:' + w.word_ord, 'adjacent', 1.0);
        nEdge++;
      }
      prevSid = w.sid; prevSess = w.session; prevNode = 'w:' + w.word_ord;
    }
    graphDb.exec('COMMIT');
    setMark(graphDb, 'word_rowid', wMax);
    marks.words = { from: wMark, to: wMax, nodes: rows.length, edges: nEdge, ms: Date.now() - t };
  } else {
    marks.words = { from: wMark, to: wMax, nodes: 0, edges: 0, ms: Date.now() - t };
  }

  t = Date.now();
  const sMark = getMark(graphDb, 'summary_rowid');
  const sMax = Number(metaDb.prepare('select max(rowid) m from echo_summaries').get().m) || 0;
  if (sMax > sMark) {
    const rows = metaDb.prepare(
      'select echo_source_id as sid, cmp_id, session, ord, t from echo_summaries where rowid > ? order by rowid'
    ).all(sMark);
    const insNode = graphDb.prepare(
      'insert or ignore into gn (sid, node_id, kind, session, seq, t_ms, calls) values (?,?,?,?,?,?,0)'
    );
    const insEdge = graphDb.prepare(
      'insert or ignore into ge (sid, src, dst, kind, weight) values (?,?,?,?,?)'
    );
    graphDb.exec('BEGIN');
    for (const s of rows) {
      insNode.run(s.sid, 's:' + s.cmp_id, 'summary', s.session, 0, Date.parse(s.t) || 0);
    }
    // 块链：同会话内按时间相邻的摘要串成一条时间线。
    // ★ 只处理**受影响的会话**（新增摘要所在的会话），不重扫全表。
    const sessions = Array.from(new Set(rows.map(function (r) { return r.session; })));
    let nEdge = 0;
    for (const sess of sessions) {
      const seqs = metaDb.prepare(
        'select echo_source_id as sid, cmp_id, t, ord from echo_summaries where session = ? order by t, ord'
      ).all(sess);
      let prevSid = null, prevCmp = null;
      for (const s of seqs) {
        if (s.sid === prevSid && prevCmp) {
          insEdge.run(s.sid, 's:' + prevCmp, 's:' + s.cmp_id, 'block_chain', 1.0);
          nEdge++;
        }
        prevSid = s.sid; prevCmp = s.cmp_id;
      }
    }
    graphDb.exec('COMMIT');
    setMark(graphDb, 'summary_rowid', sMax);
    marks.summaries = { from: sMark, to: sMax, nodes: rows.length, edges: nEdge, ms: Date.now() - t };
  } else {
    marks.summaries = { from: sMark, to: sMax, nodes: 0, edges: 0, ms: Date.now() - t };
  }

  return { ok: true, marks: marks, totalMs: Date.now() - t0 };
}
