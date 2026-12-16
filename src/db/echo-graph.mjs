/**
 * ECHO 图记忆 —— 在倒排索引之上叠一层跨会话 / 跨平台关系链网（v2）。
 *
 * 为什么要有它：倒排索引回答「哪些行包含这个词」，但它不回答「这些行之间是什么关系」。
 * 于是 6 万条命中只能一条条看，而 12 GB 的库装不进内存，冷读一次要 13 秒。
 * 图把「散行」变成「链」：从种子出发沿边走，只需碰一条路径上的页。
 *
 * 边类型（v2 异构关系链网）：
 *   mo_anchor       《墨》恒星锚点边   —— 把跨时间/跨平台的同类事实与教训连成星群
 *   semantic_bridge 跨会话/跨平台语义桥 —— 基于已有向量空间的余弦相似桥边（>= 0.78 Top-K）
 *   block_chain     同一压缩块时间链   —— 同会话摘要块时序链（兼容旧 same_block）
 *   co_entity       强工程实体共现桥   —— 共享 >= 2 个强工程实体的跨会话连接
 *   adjacent        同会话内 seq 相邻  —— 上下文连着的词节点
 *
 * 跨平台边编码（100% 兼容既有 WITHOUT ROWID ge 表，无需重建大表）：
 *   同源边：dst = '<node_id>'（如 'w:12' / 's:cmp-1'）
 *   跨源边：dst = 'x:<encodeURIComponent(dstSid)>|<dstNodeId>'
 *
 * 权重口径（开发者 2026-12-02 定）：时间 > 调用 > 同会话 > 同关系。
 */

import { buildQueryPlan } from './search.mjs';
import { isInjectedText } from './echo-injection-guard.mjs';
import { loadBatchTemplateSignatures, isBatchTemplateItem } from './echo-tool-compact.mjs';
import {
  allowed,
  isPrivilegedViewer,
  redactForViewer,
  resolveViewerOrDefault,
  inferAudienceFromStorageRow,
  DEFAULT_AUDIENCE,
  DEFAULT_SCENE,
} from '../security/audience-policy.mjs';

export const MO_GRAPH_SID = 'mo';

export const GRAPH_EDGE_KINDS = Object.freeze([
  'mo_anchor',
  'semantic_bridge',
  'co_entity',
  'block_chain',
  'adjacent',
]);

export const GRAPH_EDGE_WEIGHTS = Object.freeze({
  mo_anchor: 1.25,
  semantic_bridge: 1.10,
  block_chain: 0.95,
  same_block: 0.95,
  co_entity: 0.72,
  adjacent: 0.55,
});

/**
 * 编码 ge.dst：同源直接存 nodeId；跨源编码为 x:<encodedDstSid>|<dstNodeId>。
 * 保持与旧 echo-graph.db 100% 物理表结构兼容，走既有 ge_src(sid, src) 索引。
 */
export function encodeEdgeTarget(srcSid, dstSid, dstNodeId) {
  const sSid = String(srcSid == null ? '' : srcSid);
  const dSid = String(dstSid == null ? '' : dstSid);
  const nid = String(dstNodeId == null ? '' : dstNodeId);
  if (!dSid || dSid === sSid) return nid;
  return 'x:' + encodeURIComponent(dSid) + '|' + nid;
}

/**
 * 解码 ge.dst 为标准 { sid, nodeId, crossPlatform }。
 */
export function decodeEdgeTarget(edgeSid, rawDst) {
  const baseSid = String(edgeSid == null ? '' : edgeSid);
  const dst = String(rawDst == null ? '' : rawDst);
  if (dst.startsWith('x:')) {
    const sep = dst.indexOf('|');
    if (sep > 2) {
      let dstSid = dst.slice(2, sep);
      try { dstSid = decodeURIComponent(dstSid); } catch {}
      const nodeId = dst.slice(sep + 1);
      return {
        sid: dstSid || baseSid,
        nodeId,
        crossPlatform: Boolean(dstSid && dstSid !== baseSid),
      };
    }
  }
  if (dst.startsWith('mo:') && baseSid !== MO_GRAPH_SID) {
    return { sid: MO_GRAPH_SID, nodeId: dst, crossPlatform: true };
  }
  return { sid: baseSid, nodeId: dst, crossPlatform: false };
}

export function isCrossPlatformEdgeTarget(rawDst) {
  return typeof rawDst === 'string' && rawDst.startsWith('x:');
}

export function formatNodePtr(ns, nodeId, session, seq) {
  const nid = String(nodeId == null ? '' : nodeId);
  if (nid.startsWith('mo:')) return '墨:' + nid.slice(3);
  if (nid.startsWith('s:')) return 'idx:' + nid.slice(2);
  return (ns || 'log') + ':' + String(session || '') + '#seq=' + Number(seq || 0);
}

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
  edges: GRAPH_EDGE_WEIGHTS,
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

function optionalTableAudienceCols(db, table) {
  if (!db || typeof db.prepare !== 'function') return '';
  try {
    const cols = new Set(db.prepare('PRAGMA table_info(' + table + ')').all().map((c) => c.name));
    let extra = '';
    if (cols.has('audience')) extra += ', audience';
    if (cols.has('scene')) extra += ', scene';
    return extra;
  } catch {
    return '';
  }
}

function tableHasColumn(db, table, colName) {
  if (!db || typeof db.prepare !== 'function') return false;
  try {
    return db.prepare('PRAGMA table_info(' + table + ')').all().some((c) => c.name === colName);
  } catch {
    return false;
  }
}

function hasMoVisibilityTable(metaDb) {
  if (!metaDb || typeof metaDb.prepare !== 'function') return false;
  try {
    const row = metaDb.prepare("SELECT name FROM sqlite_master WHERE type = 'table' AND name = 'mo_ledger_visibility'").get();
    return Boolean(row && row.name === 'mo_ledger_visibility');
  } catch {
    return false;
  }
}

function loadNodeAudienceMap(metaDb, nodes, customResolver = null) {
  const out = new Map();
  if (!Array.isArray(nodes) || nodes.length === 0) return out;

  const wordsBySid = new Map();
  const sumsBySid = new Map();
  const moIds = new Set();

  for (const n of nodes) {
    if (!n) continue;
    const sid = String(n.sid || '');
    const nid = String(n.node_id || n.nodeId || '');
    if (!sid || !nid) continue;
    if (nid.startsWith('mo:')) {
      const rowId = Number(nid.slice(3));
      if (Number.isInteger(rowId) && rowId > 0) moIds.add(rowId);
    } else if (nid.startsWith('w:')) {
      const ord = Number(nid.slice(2));
      if (Number.isInteger(ord) && ord >= 0) {
        if (!wordsBySid.has(sid)) wordsBySid.set(sid, new Set());
        wordsBySid.get(sid).add(ord);
      }
    } else if (nid.startsWith('s:')) {
      const cmp = nid.slice(2);
      if (cmp) {
        if (!sumsBySid.has(sid)) sumsBySid.set(sid, new Set());
        sumsBySid.get(sid).add(cmp);
      }
    }
  }

  if (metaDb && typeof metaDb.prepare === 'function') {
    if (moIds.size > 0 && hasMoVisibilityTable(metaDb)) {
      const arr = Array.from(moIds);
      const ph = arr.map(() => '?').join(',');
      try {
        const stmt = metaDb.prepare('SELECT row_id, audience, scene FROM mo_ledger_visibility WHERE row_id IN (' + ph + ')');
        for (const r of stmt.all.apply(stmt, arr)) {
          out.set(MO_GRAPH_SID + '\u0000mo:' + Number(r.row_id), {
            audience: r.audience,
            scene: r.scene || DEFAULT_SCENE,
          });
        }
      } catch {}
    }

    const wExtra = optionalTableAudienceCols(metaDb, 'echo_words');
    for (const [sid, ordSet] of wordsBySid) {
      const ords = Array.from(ordSet);
      if (!ords.length) continue;
      const ph = ords.map(() => '?').join(',');
      try {
        const stmt = metaDb.prepare(
          'SELECT word_ord, ws, session' + wExtra + ' FROM echo_words WHERE echo_source_id = ? AND word_ord IN (' + ph + ')'
        );
        for (const r of stmt.all.apply(stmt, [sid].concat(ords))) {
          const rec = typeof customResolver === 'function' ? customResolver(r, 'word') : inferAudienceFromStorageRow(r);
          out.set(sid + '\u0000w:' + Number(r.word_ord), rec);
        }
      } catch {}
    }

    const sExtra = optionalTableAudienceCols(metaDb, 'echo_summaries');
    for (const [sid, cmpSet] of sumsBySid) {
      const cmps = Array.from(cmpSet);
      if (!cmps.length) continue;
      const ph = cmps.map(() => '?').join(',');
      try {
        const stmt = metaDb.prepare(
          'SELECT cmp_id, ws, session, full_json' + sExtra + ' FROM echo_summaries WHERE echo_source_id = ? AND cmp_id IN (' + ph + ')'
        );
        for (const r of stmt.all.apply(stmt, [sid].concat(cmps))) {
          const rec = typeof customResolver === 'function' ? customResolver(r, 'summary') : inferAudienceFromStorageRow(r);
          out.set(sid + '\u0000s:' + String(r.cmp_id), rec);
        }
      } catch {}
    }
  }

  for (const n of nodes) {
    if (!n) continue;
    const sid = String(n.sid || '');
    const nid = String(n.node_id || n.nodeId || '');
    const k = sid + '\u0000' + nid;
    if (!out.has(k)) {
      if (typeof customResolver === 'function') {
        const c = customResolver(n, n.kind || 'node');
        if (c && typeof c === 'object') { out.set(k, c); continue; }
      }
      out.set(k, nid.startsWith('mo:')
        ? { audience: DEFAULT_AUDIENCE, scene: DEFAULT_SCENE }
        : inferAudienceFromStorageRow(n));
    }
  }
  return out;
}

export function echoGraphSearch(metaDb, graphDb, query, opts) {
  const o = opts || {};
  const legacy = o.useLegacyImplicitFitness === true;
  const includeNonDialogue = o.includeNonDialogue === true;
  const hasExplicitViewer = Object.prototype.hasOwnProperty.call(o, 'viewer') && o.viewer !== undefined;
  const viewer = resolveViewerOrDefault(o.viewer);
  const nonOwner = hasExplicitViewer && !isPrivilegedViewer(viewer);
  const customResolver = typeof o.recordAudienceResolver === 'function' ? o.recordAudienceResolver : null;
  const limit = Number(o.limit) || 5;
  const seedLimit = Number(o.seedLimit) || 30;
  const seedFetchLimit = includeNonDialogue ? seedLimit : seedLimit * 3;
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
    seedRows = queryWordSeeds(metaDb, matchExpr, seedFetchLimit);
    if (seedRows.length === 0 && typeof query === 'string' && query.trim() !== '') {
      let plan = null;
      try { plan = buildQueryPlan(query); } catch {}
      if (plan && plan.expression && plan.expression !== matchExpr) {
        seedRows = queryWordSeeds(metaDb, plan.expression, seedFetchLimit);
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

  const hasContentClass = tableHasColumn(metaDb, 'echo_words', 'content_class');
  const wordContentClassCol = hasContentClass ? ', content_class' : '';
  const wordExtraCols = optionalTableAudienceCols(metaDb, 'echo_words');
  const wordTextCol = o.includeText ? ', text, substr(text, 1, 256) as text_head' : ', substr(text, 1, 256) as text_head';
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
        'select rowid as rid, echo_source_id as sid, word_ord, session, ws, seq, t' + wordContentClassCol + wordTextCol + wordExtraCols +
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
      'select rowid as rid, echo_source_id as sid, word_ord, session, ws, seq, t' + wordContentClassCol + wordTextCol + wordExtraCols +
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
  if (hasExplicitViewer) {
    wordRows = wordRows.filter(function (w) {
      const rec = customResolver ? customResolver(w, 'word') : inferAudienceFromStorageRow(w);
      return allowed(rec, viewer);
    });
  }

  const batchTemplateSigs = loadBatchTemplateSignatures(metaDb, { echoSourceId: o.echoSourceId || null });
  const isWordNonDialogue = (contentClass, textHead, seq) => {
    if (hasContentClass && contentClass && contentClass !== 'dialogue') return true;
    if (textHead && isInjectedText(textHead)) return true;
    if (batchTemplateSigs && batchTemplateSigs.size > 0 && isBatchTemplateItem({ seq, text: textHead }, batchTemplateSigs)) {
      return true;
    }
    return false;
  };
  const keyOf = function (sid, nodeId) { return sid + '\u0000' + nodeId; };
  const wordQualityMap = new Map();
  const filteredWords = [];
  wordRows.sort((a, b) => (Number(a.bm25) || 0) - (Number(b.bm25) || 0));
  for (const w of wordRows) {
    const nonDlg = isWordNonDialogue(w.content_class, w.text_head, w.seq);
    wordQualityMap.set(keyOf(w.sid, 'w:' + w.word_ord), {
      contentClass: w.content_class || null,
      nonDialogue: nonDlg,
    });
    if (!includeNonDialogue && nonDlg) continue;
    filteredWords.push(w);
    if (filteredWords.length >= seedLimit) break;
  }
  wordRows = filteredWords;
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
  const seedKeySet = new Set();
  const seedSids = new Set(srcIds);
  const relW = new Map();
  const relMeta = new Map();
  const candBySid = new Map();
  const addCand = (sid, nid) => {
    if (!candBySid.has(sid)) candBySid.set(sid, new Set());
    candBySid.get(sid).add(nid);
  };
  let expandedTotal = 0;
  const graphHealth = graphDb ? inspectGraphHealth(graphDb) : { schemaReady: false, hasNodes: false, ready: false, nodes: 0 };

  for (const sid of srcIds) {
    const sWords = bySid.get(sid);
    const seedNodes = sWords.map(function (w) { return 'w:' + w.word_ord; });
    for (const nid of seedNodes) {
      seedKeySet.add(keyOf(sid, nid));
      addCand(sid, nid);
    }

    if (graphDb && graphHealth.schemaReady) {
      const nph = seedNodes.map(function () { return '?'; }).join(',');
      const edgeStmt = graphDb.prepare(
        'select src, dst, kind, weight from ge where sid = ? and src in (' + nph + ') order by src, dst, kind limit ?'
      );
      const edges = edgeStmt.all.apply(edgeStmt, [sid].concat(seedNodes, [hopLimit]));
      expandedTotal += edges.length;

      for (const e of edges) {
        const target = decodeEdgeTarget(sid, e.dst);
        if (!target.nodeId) continue;
        const k = keyOf(target.sid, target.nodeId);
        const w = legacy ? Number(e.weight) || 0 : 1;
        const kindMul = GRAPH_EDGE_WEIGHTS[e.kind] ?? 0.55;
        const weightedRel = Math.min(1.5, w * kindMul);
        if (!relW.has(k) || relW.get(k) < weightedRel) {
          relW.set(k, weightedRel);
          relMeta.set(k, {
            kind: e.kind || null,
            fromNodeId: e.src || null,
            fromSid: sid,
            weight: w,
            crossPlatform: target.crossPlatform || target.sid !== sid,
          });
        }
        addCand(target.sid, target.nodeId);
      }
    }
  }
  timings.expandMs = Date.now() - t1;

  const t2 = Date.now();
  const nodeMap = new Map();
  const touchedPairs = [];
  if (graphDb && graphHealth.schemaReady) {
    for (const [sid, candSet] of candBySid) {
      const candIds = [...candSet];
      if (candIds.length === 0) continue;
      const cph = candIds.map(function () { return '?'; }).join(',');
      const nodeStmt = graphDb.prepare(
        'select node_id, kind, session, seq, t_ms, calls from gn' +
        ' where sid = ? and node_id in (' + cph + ')'
      );
      const nodeRows = nodeStmt.all.apply(nodeStmt, [sid].concat(candIds));
      for (const n of nodeRows) {
        nodeMap.set(keyOf(sid, n.node_id), { sid: sid, ns: nsMap.get(sid) || 'log', node: n });
        touchedPairs.push({ sid, nodeId: n.node_id });
      }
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

  // v4.2.9 沿边扩展净化：批量查候选词节点的 content_class / text_head，默认过滤非对话（includeNonDialogue:true 时保留并 0.4 降权）
  if (nodeMap.size > 0 && metaDb && typeof metaDb.prepare === 'function') {
    const missingOrdsBySid = new Map();
    for (const [k, item] of nodeMap) {
      const nid = String(item.node.node_id || '');
      if (!nid.startsWith('w:') || wordQualityMap.has(k)) continue;
      const ord = Number(nid.slice(2));
      if (!Number.isInteger(ord) || ord < 0) continue;
      if (!missingOrdsBySid.has(item.sid)) missingOrdsBySid.set(item.sid, []);
      missingOrdsBySid.get(item.sid).push(ord);
    }
    for (const [sid, ords] of missingOrdsBySid) {
      const uniq = Array.from(new Set(ords));
      for (let i = 0; i < uniq.length; i += 400) {
        const chunk = uniq.slice(i, i + 400);
        const ph = chunk.map(() => '?').join(',');
        try {
          const stmt = metaDb.prepare(
            'select word_ord, seq' + wordContentClassCol + ', substr(text, 1, 256) as text_head from echo_words where echo_source_id = ? and word_ord in (' + ph + ')'
          );
          for (const r of stmt.all.apply(stmt, [sid].concat(chunk))) {
            const nonDlg = isWordNonDialogue(r.content_class, r.text_head, r.seq);
            wordQualityMap.set(keyOf(sid, 'w:' + Number(r.word_ord)), {
              contentClass: r.content_class || null,
              nonDialogue: nonDlg,
            });
          }
        } catch {}
      }
    }
    if (!includeNonDialogue) {
      for (const k of Array.from(nodeMap.keys())) {
        const qInfo = wordQualityMap.get(k);
        if (qInfo && qInfo.nonDialogue) {
          nodeMap.delete(k);
        }
      }
    }
  }

  // 隔离防泄露：显式传 viewer 时，二次核查所有已扩展图节点，防止跨边跳入私有 owner/self 或其他群节点
  if (hasExplicitViewer && nodeMap.size > 0) {
    const checkList = [];
    for (const item of nodeMap.values()) {
      checkList.push({
        sid: item.sid,
        node_id: item.node.node_id,
        kind: item.node.kind,
        session: item.node.session,
      });
    }
    const audMap = loadNodeAudienceMap(metaDb, checkList, customResolver);
    for (const k of Array.from(nodeMap.keys())) {
      const policyRec = audMap.get(k);
      if (!allowed(policyRec, viewer)) {
        nodeMap.delete(k);
      }
    }
  }

  const wordTextMap = new Map();
  if (o.includeText) {
    for (const w of wordRows) {
      if (w.text !== undefined) wordTextMap.set(keyOf(w.sid, 'w:' + w.word_ord), String(w.text));
    }
  }

  const dampMap = legacy && graphDb && graphHealth.schemaReady ? readGraphDampingMap(graphDb, touchedPairs) : new Map();
  const seedSessions = new Set(wordRows.map(function (w) { return w.session; }));
  const scored = [];
  for (const [k, item] of nodeMap) {
    const n = item.node;
    const isSeed = seedKeySet.has(k);
    const ts = timeScore(Number(n.t_ms), nowMs, halfLife);
    const calls = legacy ? Number(n.calls) : 0;
    const cs = callScore(calls);
    const ss = seedSessions.has(n.session) ? 1 : 0;
    const rs = Number(relW.get(k)) || (isSeed ? 1 : 0);
    const edgeInfo = relMeta.get(k) || null;
    const dampRec = dampMap.get(k);
    const damping = dampRec ? dampRec.damping : 1.0;
    const baseScore = GRAPH_WEIGHTS.seed * (isSeed ? 1 : 0) + GRAPH_WEIGHTS.time * ts +
      GRAPH_WEIGHTS.calls * cs + GRAPH_WEIGHTS.session * ss + GRAPH_WEIGHTS.relation * rs;
    const ew = hasEphemeral ? readEphemeralWeight(o.ephemeralWeights, item.sid, n.node_id) : 0;
    const rawScore = baseScore + (ew > 0 ? Math.min(1.0, ew) * ephemeralScale : 0);
    const qInfo = wordQualityMap.get(k);
    const isNonDlg = Boolean(qInfo && qInfo.nonDialogue);
    let score = damping < 1.0 ? rawScore * (0.5 + 0.5 * damping) : rawScore;
    if (includeNonDialogue && isNonDlg) {
      score = score * 0.4;
    }
    const rawText = wordTextMap.has(k) ? wordTextMap.get(k) : undefined;
    scored.push({
      sid: item.sid,
      ns: item.ns,
      nodeId: n.node_id,
      kind: n.kind,
      session: n.session,
      seq: n.seq,
      tMs: Number(n.t_ms),
      calls,
      damping: damping,
      baseScore: baseScore,
      ephemeralWeight: ew,
      score: score,
      seed: isSeed,
      nonDialogue: isNonDlg,
      contentClass: qInfo ? qInfo.contentClass : null,
      edgeWeight: edgeInfo ? edgeInfo.weight : (isSeed ? 1 : 0),
      edgeKind: edgeInfo ? edgeInfo.kind : (isSeed ? 'seed' : null),
      viaFrom: edgeInfo ? edgeInfo.fromNodeId : null,
      crossPlatform: Boolean(edgeInfo && (edgeInfo.crossPlatform || !seedSids.has(item.sid))),
      ...(rawText !== undefined ? { text: nonOwner ? redactForViewer(rawText, viewer) : rawText } : {}),
    });
  }
  scored.sort(function (a, b) { return b.score - a.score; });
  timings.scoreMs = Date.now() - t2;

  // v4.2.9 同会话多样性软上限：同一 session 最多占 Math.max(2, Math.ceil(limit * 0.4)) 名额，仅候选不足 limit 时放开补齐
  const sessionSoftCap = Math.max(2, Math.ceil(limit * 0.4));
  const perSessionCount = new Map();
  const top = [];
  const overflow = [];
  for (const item of scored) {
    const sessKey = item.session ? String(item.session) : '';
    const cnt = sessKey ? (perSessionCount.get(sessKey) || 0) : 0;
    if (!sessKey || cnt < sessionSoftCap) {
      top.push(item);
      if (sessKey) perSessionCount.set(sessKey, cnt + 1);
      if (top.length >= limit) break;
    } else {
      overflow.push(item);
    }
  }
  if (top.length < limit && overflow.length > 0) {
    for (const item of overflow) {
      top.push(item);
      if (top.length >= limit) break;
    }
  }

  return {
    ok: true, query: query, echoSourceId: srcId,
    ...(srcIds.length > 1 ? { echoSourceIds: srcIds } : {}),
    seed: wordRows.length, expanded: expandedTotal, candidates: scored.length,
    weights: GRAPH_WEIGHTS,
    results: top.map(function (x) {
      const ptr = formatNodePtr(x.ns, x.nodeId, x.session, x.seq);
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
        crossPlatform: x.crossPlatform,
        ...(x.nonDialogue ? { nonDialogue: true } : {}),
        ...(x.damping < 1.0 ? { damping: Number(x.damping.toFixed(4)) } : {}),
        ...(x.viaFrom ? { fromNodeId: x.viaFrom } : {}),
        ...(x.text !== undefined ? { text: x.text } : {}),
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

export function recordCalls(db, echoSourceId, nodeIds, { verifiedHumanAction = false } = {}) {
  if (verifiedHumanAction !== true) return 0;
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
export function ackGraphCalls(graphDb, echoSourceId, nodeIds, options = {}) {
  const confirmation = Array.isArray(echoSourceId) ? nodeIds : options;
  if (confirmation?.verifiedHumanAction !== true) {
    return { ok: true, diagnosticOnly: true, updated: 0, requested: 0, items: [] };
  }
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
  db.exec('CREATE INDEX IF NOT EXISTS ge_kind ON ge (kind, weight DESC)');
  db.exec('CREATE TABLE IF NOT EXISTS gstate (k TEXT PRIMARY KEY, v INTEGER NOT NULL) WITHOUT ROWID');
  ensureDampingSchema(db);
  ensureHistoricalBridgeSchema(db);
}

export const HISTORICAL_BRIDGE_WEIGHTS = Object.freeze({
  historical_bridge: 0.70,
  same_group_adjacent_same_speaker: 0.95,
  same_group_adjacent_diff_speaker: 0.55,
  same_speaker_recent: 0.60,
});

/**
 * 专用在线增量历史回连表（historical_bridge，RFC §2.2）。
 * 物理隔离于 gn/ge 与 ge_conflict，绝不复制原文正文，仅存规范门牌、边型、权重与四时间/治理元数据。
 */
export function ensureHistoricalBridgeSchema(db) {
  if (!db || typeof db.exec !== 'function') return;
  const createTableSql = (tableName) => [
    `CREATE TABLE IF NOT EXISTS ${tableName} (`,
    '  echo_source_id TEXT NOT NULL,',
    '  from_ptr TEXT NOT NULL,',
    '  to_ptr TEXT NOT NULL,',
    '  edge_kind TEXT NOT NULL,',
    '  weight REAL NOT NULL CHECK (weight >= 0 AND weight <= 1),',
    '  source_epoch INTEGER NOT NULL DEFAULT 0,',
    '  valid_from_ms INTEGER,',
    '  valid_until_ms INTEGER,',
    '  recorded_at_ms INTEGER NOT NULL DEFAULT 0,',
    '  governance_version INTEGER NOT NULL DEFAULT 1,',
    '  PRIMARY KEY (echo_source_id, source_epoch, from_ptr, to_ptr, edge_kind)',
    ') WITHOUT ROWID',
  ].join(' ');

  if (hasHistoricalBridgeTable(db)) {
    // P1-08: Seamless schema upgrade when legacy historical_bridge lacks source_epoch in PRIMARY KEY
    let epochInPk = false;
    try {
      const cols = db.prepare('PRAGMA table_info(historical_bridge)').all();
      const epochCol = cols.find((c) => c && c.name === 'source_epoch');
      epochInPk = Boolean(epochCol && Number(epochCol.pk) > 0);
    } catch {
      epochInPk = true;
    }
    if (!epochInPk) {
      db.exec('BEGIN IMMEDIATE');
      try {
        db.exec('DROP TABLE IF EXISTS historical_bridge__v43_mig');
        db.exec(createTableSql('historical_bridge__v43_mig'));
        db.exec(
          'INSERT OR REPLACE INTO historical_bridge__v43_mig (' +
          '  echo_source_id, from_ptr, to_ptr, edge_kind, weight, source_epoch,' +
          '  valid_from_ms, valid_until_ms, recorded_at_ms, governance_version' +
          ') SELECT ' +
          '  echo_source_id, from_ptr, to_ptr, edge_kind, weight, COALESCE(source_epoch, 0),' +
          '  valid_from_ms, valid_until_ms, COALESCE(recorded_at_ms, 0), COALESCE(governance_version, 1)' +
          ' FROM historical_bridge'
        );
        db.exec('DROP TABLE historical_bridge');
        db.exec('ALTER TABLE historical_bridge__v43_mig RENAME TO historical_bridge');
        db.exec('COMMIT');
      } catch (err) {
        try { db.exec('ROLLBACK'); } catch {}
        throw err;
      }
    }
  } else {
    db.exec(createTableSql('historical_bridge'));
  }

  db.exec(
    'CREATE INDEX IF NOT EXISTS idx_historical_bridge_to ON historical_bridge (echo_source_id, source_epoch, to_ptr)'
  );
  db.exec(
    'CREATE INDEX IF NOT EXISTS idx_historical_bridge_epoch ON historical_bridge (echo_source_id, source_epoch, from_ptr)'
  );
  db.exec(
    'CREATE INDEX IF NOT EXISTS idx_historical_bridge_kind ON historical_bridge (echo_source_id, edge_kind, recorded_at_ms DESC)'
  );
}

function hasHistoricalBridgeTable(db) {
  if (!db || typeof db.prepare !== 'function') return false;
  try {
    const row = db.prepare("SELECT name FROM sqlite_master WHERE type = 'table' AND name = 'historical_bridge'").get();
    return Boolean(row && row.name === 'historical_bridge');
  } catch {
    return false;
  }
}

/**
 * 批量写入 historical_bridge 专用表（绝不写入原文正文，绝不触碰 gn/ge/ge_conflict）。
 */
export function upsertHistoricalBridgeEdges(graphDb, edges = []) {
  if (!graphDb || typeof graphDb.prepare !== 'function') {
    return { ok: false, code: 'GRAPH_UNAVAILABLE', upserted: 0 };
  }
  const list = Array.isArray(edges) ? edges : [];
  if (list.length === 0) return { ok: true, upserted: 0 };
  ensureHistoricalBridgeSchema(graphDb);
  const stmt = graphDb.prepare(
    'INSERT INTO historical_bridge (' +
    '  echo_source_id, from_ptr, to_ptr, edge_kind, weight, source_epoch,' +
    '  valid_from_ms, valid_until_ms, recorded_at_ms, governance_version' +
    ') VALUES (?,?,?,?,?,?,?,?,?,?) ' +
    'ON CONFLICT(echo_source_id, source_epoch, from_ptr, to_ptr, edge_kind) DO UPDATE SET ' +
    '  weight = MAX(historical_bridge.weight, excluded.weight), ' +
    '  valid_from_ms = COALESCE(excluded.valid_from_ms, historical_bridge.valid_from_ms), ' +
    '  valid_until_ms = COALESCE(excluded.valid_until_ms, historical_bridge.valid_until_ms), ' +
    '  recorded_at_ms = MAX(historical_bridge.recorded_at_ms, excluded.recorded_at_ms), ' +
    '  governance_version = MAX(historical_bridge.governance_version, excluded.governance_version)'
  );
  let upserted = 0;
  graphDb.exec('BEGIN IMMEDIATE');
  try {
    for (const e of list) {
      if (!e || typeof e !== 'object') continue;
      const sid = String(e.echoSourceId ?? e.echo_source_id ?? '').trim();
      const fromPtr = String(e.fromPtr ?? e.from_ptr ?? '').trim();
      const toPtr = String(e.toPtr ?? e.to_ptr ?? '').trim();
      const kind = String(e.edgeKind ?? e.edge_kind ?? 'historical_bridge').trim();
      const w = Number(e.weight);
      if (!sid || !fromPtr || !toPtr || fromPtr === toPtr || !kind) continue;
      if (!Number.isFinite(w) || w < 0 || w > 1) continue;
      const sourceEpoch = Number.isFinite(Number(e.sourceEpoch ?? e.source_epoch))
        ? Math.trunc(Number(e.sourceEpoch ?? e.source_epoch))
        : 0;
      const validFromMs = (e.validFromMs ?? e.valid_from_ms) != null && Number.isFinite(Number(e.validFromMs ?? e.valid_from_ms))
        ? Math.trunc(Number(e.validFromMs ?? e.valid_from_ms))
        : null;
      const validUntilMs = (e.validUntilMs ?? e.valid_until_ms) != null && Number.isFinite(Number(e.validUntilMs ?? e.valid_until_ms))
        ? Math.trunc(Number(e.validUntilMs ?? e.valid_until_ms))
        : null;
      const recordedAtMs = Number.isFinite(Number(e.recordedAtMs ?? e.recorded_at_ms))
        ? Math.trunc(Number(e.recordedAtMs ?? e.recorded_at_ms))
        : 0;
      const governanceVersion = Number.isFinite(Number(e.governanceVersion ?? e.governance_version))
        ? Math.trunc(Number(e.governanceVersion ?? e.governance_version))
        : 1;
      stmt.run(sid, fromPtr, toPtr, kind, Math.round(w * 10000) / 10000, sourceEpoch, validFromMs, validUntilMs, recordedAtMs, governanceVersion);
      upserted += 1;
    }
    graphDb.exec('COMMIT');
  } catch (err) {
    try { graphDb.exec('ROLLBACK'); } catch {}
    throw err;
  }
  return { ok: true, upserted };
}

/**
 * 只读加载 historical_bridge 边（兼容旧库无表零写入，支持门牌过滤与 (v, tau, g) 切片）。
 */
export function loadHistoricalBridgeEdges(graphDb, opts = {}) {
  if (!graphDb || typeof graphDb.prepare !== 'function') return [];
  if (!hasHistoricalBridgeTable(graphDb)) return [];
  const limit = Number.isInteger(opts.limit) && opts.limit > 0 ? opts.limit : 2000;
  const where = [];
  const params = [];

  if (opts.echoSourceId) {
    where.push('echo_source_id = ?');
    params.push(String(opts.echoSourceId));
  }
  if (opts.sourceEpoch != null && Number.isFinite(Number(opts.sourceEpoch))) {
    where.push('source_epoch = ?');
    params.push(Math.trunc(Number(opts.sourceEpoch)));
  }
  if (opts.maxSourceEpoch != null && Number.isFinite(Number(opts.maxSourceEpoch))) {
    where.push('source_epoch <= ?');
    params.push(Math.trunc(Number(opts.maxSourceEpoch)));
  }
  if (Array.isArray(opts.edgeKinds) && opts.edgeKinds.length > 0) {
    const cleanKinds = opts.edgeKinds.map(String).filter(Boolean);
    if (cleanKinds.length > 0) {
      where.push('edge_kind IN (' + cleanKinds.map(() => '?').join(',') + ')');
      params.push(...cleanKinds);
    }
  }
  if (Array.isArray(opts.ptrs) && opts.ptrs.length > 0) {
    const uniqPtrs = Array.from(new Set(opts.ptrs.map((p) => String(p || '').trim()).filter(Boolean)));
    if (uniqPtrs.length > 0) {
      const ph = uniqPtrs.map(() => '?').join(',');
      where.push('(from_ptr IN (' + ph + ') OR to_ptr IN (' + ph + '))');
      params.push(...uniqPtrs, ...uniqPtrs);
    }
  }
  if (opts.knownAtMs != null && Number.isFinite(Number(opts.knownAtMs))) {
    where.push('recorded_at_ms <= ?');
    params.push(Math.trunc(Number(opts.knownAtMs)));
  }
  if (opts.governanceVersion != null && Number.isFinite(Number(opts.governanceVersion))) {
    where.push('governance_version <= ?');
    params.push(Math.trunc(Number(opts.governanceVersion)));
  }
  if (opts.validAtMs != null && Number.isFinite(Number(opts.validAtMs))) {
    const vMs = Math.trunc(Number(opts.validAtMs));
    where.push('(valid_from_ms IS NULL OR valid_from_ms <= ?)');
    where.push('(valid_until_ms IS NULL OR ? < valid_until_ms)');
    params.push(vMs, vMs);
  }

  const sql =
    'SELECT echo_source_id, from_ptr, to_ptr, edge_kind, weight, source_epoch,' +
    ' valid_from_ms, valid_until_ms, recorded_at_ms, governance_version' +
    ' FROM historical_bridge' +
    (where.length > 0 ? ' WHERE ' + where.join(' AND ') : '') +
    ' ORDER BY recorded_at_ms DESC, from_ptr ASC, to_ptr ASC LIMIT ?';
  params.push(limit);

  try {
    return graphDb.prepare(sql).all(...params).map((r) => ({
      echoSourceId: String(r.echo_source_id),
      fromPtr: String(r.from_ptr),
      toPtr: String(r.to_ptr),
      edgeKind: String(r.edge_kind),
      weight: Number(r.weight),
      sourceEpoch: Number(r.source_epoch) || 0,
      validFromMs: r.valid_from_ms == null ? null : Number(r.valid_from_ms),
      validUntilMs: r.valid_until_ms == null ? null : Number(r.valid_until_ms),
      recordedAtMs: Number(r.recorded_at_ms) || 0,
      governanceVersion: Number(r.governance_version) || 1,
    }));
  } catch {
    return [];
  }
}

/**
 * 节点软阻尼元数据轻表（gdamp，向后兼容旧 echo-graph.db，无破坏自动建表）。
 * 铁律：永远不删除 gn 节点或任何原文，仅降低被反复无视节点的触发优先级。
 */
export function ensureDampingSchema(db) {
  db.exec([
    'CREATE TABLE IF NOT EXISTS gdamp (',
    '  sid TEXT NOT NULL, node_id TEXT NOT NULL,',
    '  ignore_streak INTEGER NOT NULL DEFAULT 0,',
    '  damping REAL NOT NULL DEFAULT 1.0,',
    '  updated_ms INTEGER NOT NULL DEFAULT 0,',
    '  PRIMARY KEY (sid, node_id)) WITHOUT ROWID',
  ].join(' '));
}

function hasGdampTable(db) {
  if (!db || typeof db.prepare !== 'function') return false;
  try {
    const row = db.prepare("SELECT name FROM sqlite_master WHERE type = 'table' AND name = 'gdamp'").get();
    return Boolean(row && row.name === 'gdamp');
  } catch {
    return false;
  }
}

/**
 * 只读批量读取节点阻尼因子。旧库尚无 gdamp 表时零写入直接返回空 Map（默认 damping=1.0）。
 */
export function readGraphDampingMap(graphDb, pairs) {
  const out = new Map();
  if (!graphDb || typeof graphDb.prepare !== 'function' || !Array.isArray(pairs) || pairs.length === 0) return out;
  if (!hasGdampTable(graphDb)) return out;
  const bySid = new Map();
  for (const p of pairs) {
    if (!p || !p.sid || !p.nodeId) continue;
    const sid = String(p.sid);
    if (!bySid.has(sid)) bySid.set(sid, new Set());
    bySid.get(sid).add(String(p.nodeId));
  }
  for (const [sid, nidSet] of bySid) {
    const nids = Array.from(nidSet);
    if (nids.length === 0) continue;
    const ph = nids.map(() => '?').join(',');
    try {
      const stmt = graphDb.prepare(
        'SELECT node_id, ignore_streak, damping, updated_ms FROM gdamp WHERE sid = ? AND node_id IN (' + ph + ')'
      );
      for (const r of stmt.all.apply(stmt, [sid].concat(nids))) {
        const d = Number(r.damping);
        out.set(sid + '\u0000' + String(r.node_id), {
          sid,
          nodeId: String(r.node_id),
          ignoreStreak: Number(r.ignore_streak) || 0,
          damping: Number.isFinite(d) ? Math.max(0.15, Math.min(1.0, d)) : 1.0,
          updatedMs: Number(r.updated_ms) || 0,
        });
      }
    } catch {}
  }
  return out;
}

/**
 * 记录或更新节点软阻尼（向后兼容旧库自动建 gdamp 表，永不删原文或节点）。
 * - 连续无视 >= 3 轮时降低 damping（默认 0.55，逐轮再乘 0.8，最低 0.25）
 * - 显式 reset:true（例如采纳正反馈）时恢复 damping=1.0、ignore_streak=0
 */
export function recordGraphNoiseDamping(graphDb, opts = {}) {
  if (!graphDb || typeof graphDb.prepare !== 'function') {
    return { ok: false, code: 'GRAPH_UNAVAILABLE', updated: 0 };
  }
  const sid = String(opts.sid || opts.echoSourceId || '').trim();
  const nodeId = String(opts.nodeId || opts.node_id || '').trim();
  if (!sid || !nodeId) {
    return { ok: false, code: 'INVALID_INPUT', updated: 0, error: 'sid 与 nodeId 均不能为空' };
  }
  const nowMs = Number.isFinite(Number(opts.nowMs)) ? Number(opts.nowMs) : Date.now();
  try {
    ensureDampingSchema(graphDb);
    const prev = graphDb.prepare('SELECT ignore_streak, damping FROM gdamp WHERE sid = ? AND node_id = ?').get(sid, nodeId);
    const prevStreak = prev ? (Number(prev.ignore_streak) || 0) : 0;
    const prevDamp = prev && Number.isFinite(Number(prev.damping)) ? Number(prev.damping) : 1.0;

    let nextStreak;
    let nextDamping;
    if (opts.reset === true) {
      nextStreak = 0;
      nextDamping = 1.0;
    } else {
      nextStreak = Number.isFinite(Number(opts.ignoreStreak))
        ? Math.max(0, Math.floor(Number(opts.ignoreStreak)))
        : (prevStreak + 1);
      if (Number.isFinite(Number(opts.damping))) {
        nextDamping = Math.max(0.15, Math.min(1.0, Number(opts.damping)));
      } else if (nextStreak >= 3) {
        nextDamping = prevDamp >= 0.99 ? 0.55 : Math.max(0.25, Math.round(prevDamp * 0.8 * 10000) / 10000);
      } else {
        nextDamping = prevDamp;
      }
    }

    graphDb.prepare(
      'INSERT OR REPLACE INTO gdamp (sid, node_id, ignore_streak, damping, updated_ms) VALUES (?, ?, ?, ?, ?)'
    ).run(sid, nodeId, nextStreak, nextDamping, nowMs);

    return {
      ok: true,
      updated: 1,
      sid,
      nodeId,
      ignoreStreak: nextStreak,
      damping: nextDamping,
      damped: nextDamping < 1.0,
      updatedMs: nowMs,
    };
  } catch (e) {
    const msg = String((e && e.message) || e);
    if (/readonly/i.test(msg)) {
      return { ok: false, code: 'GRAPH_READONLY', updated: 0, sid, nodeId, error: msg.slice(0, 160) };
    }
    return { ok: false, code: 'GRAPH_DAMPING_FAILED', updated: 0, sid, nodeId, error: msg.slice(0, 160) };
  }
}

/**
 * 采纳正反馈时强化推理链边权（上限 maxWeight=1.0，只读库优雅返回 GRAPH_READONLY）。
 */
export function reinforceGraphEdges(graphDb, edges, opts = {}) {
  if (!graphDb || typeof graphDb.prepare !== 'function') {
    return { ok: false, code: 'GRAPH_UNAVAILABLE', updated: 0 };
  }
  if (!Array.isArray(edges) || edges.length === 0) {
    return { ok: true, updated: 0 };
  }
  const health = inspectGraphHealth(graphDb);
  if (!health.schemaReady) {
    return { ok: false, code: 'GRAPH_NOT_READY', updated: 0 };
  }
  const delta = Number.isFinite(Number(opts.delta)) ? Math.max(0.01, Math.min(0.25, Number(opts.delta))) : 0.05;
  const maxWeight = Number.isFinite(Number(opts.maxWeight)) ? Math.max(0.5, Math.min(1.5, Number(opts.maxWeight))) : 1.0;

  let updated = 0;
  try {
    const updStmt = graphDb.prepare(
      'UPDATE ge SET weight = MIN(?, ROUND(weight + ?, 4)) WHERE sid = ? AND src = ? AND dst = ? AND kind = ?'
    );
    graphDb.exec('BEGIN IMMEDIATE');
    try {
      for (const e of edges) {
        if (!e || !e.srcSid || !e.srcNodeId || !e.dstNodeId || !e.kind) continue;
        const dstSid = e.dstSid || e.srcSid;
        const encodedDst = encodeEdgeTarget(e.srcSid, dstSid, e.dstNodeId);
        const r1 = updStmt.run(maxWeight, delta, e.srcSid, e.srcNodeId, encodedDst, e.kind);
        updated += Number((r1 && r1.changes) || 0);
        // 同步强化反向边（若存在）
        const encodedRev = encodeEdgeTarget(dstSid, e.srcSid, e.srcNodeId);
        const r2 = updStmt.run(maxWeight, delta, dstSid, e.dstNodeId, encodedRev, e.kind);
        updated += Number((r2 && r2.changes) || 0);
      }
      graphDb.exec('COMMIT');
    } catch (err) {
      try { graphDb.exec('ROLLBACK'); } catch {}
      throw err;
    }
    return { ok: true, updated };
  } catch (e) {
    const msg = String((e && e.message) || e);
    if (/readonly/i.test(msg)) {
      return { ok: false, code: 'GRAPH_READONLY', updated: 0, error: msg.slice(0, 160) };
    }
    return { ok: false, code: 'GRAPH_REINFORCE_FAILED', updated: 0, error: msg.slice(0, 160) };
  }
}

function inferPlatformLabel(sid, sourceInfo) {
  if (sid === MO_GRAPH_SID) return 'mo';
  const raw = (String(sid || '') + ' ' + String((sourceInfo && sourceInfo.sourcePath) || '') + ' ' + String((sourceInfo && sourceInfo.namespace) || '')).toLowerCase();
  if (raw.includes('antigravity') || /\bagy\b/.test(raw) || raw.includes('agy-')) return 'antigravity';
  if (raw.includes('dsh')) return 'dsh';
  if (raw.includes('v4log') || raw.includes('native') || raw.includes('v4-mirror')) return 'native';
  if (sourceInfo && sourceInfo.namespace) return String(sourceInfo.namespace);
  return String(sid || 'unknown');
}

function cleanLabelText(raw, maxChars = 48) {
  const s = String(raw == null ? '' : raw).replace(/\s+/g, ' ').trim();
  if (!s) return '';
  return s.length > maxChars ? s.slice(0, maxChars) + '…' : s;
}

function hydrateTopologyLabels(metaDb, nodes, maxChars = 48) {
  const labels = new Map();
  if (!metaDb || typeof metaDb.prepare !== 'function' || !Array.isArray(nodes) || nodes.length === 0) return labels;

  const moIds = new Set();
  const sumsBySid = new Map();
  const wordsBySid = new Map();

  for (const n of nodes) {
    const nid = String(n.node_id || n.nodeId || '');
    const sid = String(n.sid || '');
    if (nid.startsWith('mo:')) {
      const rowId = Number(nid.slice(3));
      if (Number.isInteger(rowId) && rowId > 0) moIds.add(rowId);
    } else if (nid.startsWith('s:')) {
      const cmp = nid.slice(2);
      if (cmp) {
        if (!sumsBySid.has(sid)) sumsBySid.set(sid, new Set());
        sumsBySid.get(sid).add(cmp);
      }
    } else if (nid.startsWith('w:')) {
      const ord = Number(nid.slice(2));
      if (Number.isInteger(ord) && ord >= 0) {
        if (!wordsBySid.has(sid)) wordsBySid.set(sid, new Set());
        wordsBySid.get(sid).add(ord);
      }
    }
  }

  if (moIds.size > 0) {
    const arr = Array.from(moIds);
    const ph = arr.map(() => '?').join(',');
    try {
      const stmt = metaDb.prepare('SELECT row_id, type, text FROM mo_ledger WHERE row_id IN (' + ph + ')');
      for (const r of stmt.all.apply(stmt, arr)) {
        const prefix = r.type ? '[' + String(r.type) + '] ' : '';
        labels.set(MO_GRAPH_SID + '\u0000mo:' + Number(r.row_id), cleanLabelText(prefix + String(r.text || ''), maxChars));
      }
    } catch {}
  }

  for (const [sid, cmpSet] of sumsBySid) {
    const cmps = Array.from(cmpSet);
    const ph = cmps.map(() => '?').join(',');
    try {
      const stmt = metaDb.prepare('SELECT cmp_id, summary FROM echo_summaries WHERE echo_source_id = ? AND cmp_id IN (' + ph + ')');
      for (const r of stmt.all.apply(stmt, [sid].concat(cmps))) {
        labels.set(sid + '\u0000s:' + String(r.cmp_id), cleanLabelText(r.summary, maxChars));
      }
    } catch {}
  }

  for (const [sid, ordSet] of wordsBySid) {
    const ords = Array.from(ordSet);
    const ph = ords.map(() => '?').join(',');
    try {
      const stmt = metaDb.prepare('SELECT word_ord, text FROM echo_words WHERE echo_source_id = ? AND word_ord IN (' + ph + ')');
      for (const r of stmt.all.apply(stmt, [sid].concat(ords))) {
        labels.set(sid + '\u0000w:' + Number(r.word_ord), cleanLabelText(r.text, maxChars));
      }
    } catch {}
  }

  return labels;
}

/**
 * 采样适合 Rust GPU 60FPS 交互式「记忆星河 3D 关系链网」渲染的结构化拓扑快照。
 * 纯只读，绝不写库、绝不输出悬空边。
 */
export function getGraphTopologySample(graphDb, metaDb = null, opts = {}) {
  const t0 = Date.now();
  const limitNodes = Number.isFinite(Number(opts.limitNodes)) && Number(opts.limitNodes) > 0
    ? Math.max(1, Math.min(1000, Math.floor(Number(opts.limitNodes))))
    : 240;
  const limitEdges = Number.isFinite(Number(opts.limitEdges)) && Number(opts.limitEdges) > 0
    ? Math.max(1, Math.min(3000, Math.floor(Number(opts.limitEdges))))
    : 480;
  const activeSessionId = opts.activeSessionId ? String(opts.activeSessionId).trim() : null;
  const hmmTracker = opts.hmmTracker || null;
  const hasExplicitViewer = Object.prototype.hasOwnProperty.call(opts, 'viewer') && opts.viewer !== undefined;
  const viewer = resolveViewerOrDefault(opts.viewer);
  const nonOwner = hasExplicitViewer && !isPrivilegedViewer(viewer);
  const customResolver = typeof opts.recordAudienceResolver === 'function' ? opts.recordAudienceResolver : null;

  const health = inspectGraphHealth(graphDb);
  if (!health.schemaReady) {
    return {
      ok: true,
      graphReady: false,
      degraded: true,
      nodes: [],
      edges: [],
      stats: {
        totalNodes: 0,
        totalEdges: 0,
        sampledNodes: 0,
        sampledEdges: 0,
        nodesByKind: {},
        nodesBySource: {},
        edgesByKind: {},
        crossPlatformEdges: 0,
        sampledCrossPlatformEdges: 0,
        activeSessionId,
        activePulseNodes: 0,
        dampedNodes: 0,
      },
      ms: Date.now() - t0,
    };
  }

  // 1. 来源映射（只读，允许无 metaDb 降级）
  const sourceInfoMap = new Map();
  if (metaDb && typeof metaDb.prepare === 'function') {
    try {
      for (const r of metaDb.prepare('SELECT echo_source_id AS sid, namespace, source_path FROM echo_index_sources').all()) {
        sourceInfoMap.set(String(r.sid), {
          namespace: String(r.namespace || 'log'),
          sourcePath: String(r.source_path || ''),
        });
      }
    } catch {}
  }

  // 2. 全库统计摘要（各边类型占比、跨平台桥边数、节点分布）
  const nodesByKind = {};
  let totalNodes = 0;
  try {
    for (const r of graphDb.prepare('SELECT kind, COUNT(*) AS n FROM gn GROUP BY kind').all()) {
      const cnt = Number(r.n) || 0;
      nodesByKind[String(r.kind)] = cnt;
      totalNodes += cnt;
    }
  } catch { totalNodes = health.nodes; }

  const nodesBySource = {};
  try {
    for (const r of graphDb.prepare('SELECT sid, COUNT(*) AS n FROM gn GROUP BY sid').all()) {
      nodesBySource[String(r.sid)] = Number(r.n) || 0;
    }
  } catch {}

  const edgesByKind = {};
  let totalEdges = 0;
  let crossPlatformEdges = 0;
  try {
    const eRows = graphDb.prepare(
      "SELECT kind, COUNT(*) AS n, SUM(CASE WHEN dst LIKE 'x:%' THEN 1 ELSE 0 END) AS xplat FROM ge GROUP BY kind"
    ).all();
    for (const r of eRows) {
      totalEdges += Number(r.n) || 0;
      crossPlatformEdges += Number(r.xplat) || 0;
    }
    for (const r of eRows) {
      const cnt = Number(r.n) || 0;
      edgesByKind[String(r.kind)] = {
        count: cnt,
        ratio: totalEdges > 0 ? Math.round((cnt / totalEdges) * 10000) / 10000 : 0,
        crossPlatform: Number(r.xplat) || 0,
      };
    }
  } catch {}

  let dampedNodesTotal = 0;
  if (hasGdampTable(graphDb)) {
    try {
      const dr = graphDb.prepare('SELECT COUNT(*) AS n FROM gdamp WHERE damping < 1.0').get();
      dampedNodesTotal = Number((dr && dr.n) || 0);
    } catch {}
  }

  // 3. 活跃会话 HMM 脉冲读取（可选）
  const pulseMap = new Map(); // sid\0nodeId -> ephemeralWeight
  let primaryKey = null;
  const chainTraceKeys = new Set();
  if (activeSessionId && hmmTracker) {
    try {
      if (typeof hmmTracker.getEphemeralWeightsMap === 'function') {
        const ew = hmmTracker.getEphemeralWeightsMap(activeSessionId);
        if (ew instanceof Map) {
          for (const [k, v] of ew) pulseMap.set(k, Number(v) || 0);
        }
      }
      if (typeof hmmTracker.getActiveChain === 'function') {
        const ac = hmmTracker.getActiveChain(activeSessionId);
        if (ac && ac.primarySid && ac.primaryNodeId) {
          primaryKey = ac.primarySid + '\u0000' + ac.primaryNodeId;
          chainTraceKeys.add(primaryKey);
          if (Array.isArray(ac.reasoningTrace)) {
            for (const step of ac.reasoningTrace) {
              const stepSid = step.sid || ac.primarySid;
              if (stepSid && step.nodeId) chainTraceKeys.add(stepSid + '\u0000' + step.nodeId);
            }
          }
        }
      }
    } catch {}
  }

  // 4. 分层优选采样节点（脉冲热点 → 《墨》恒星 → 跨平台/语义/实体桥端点 → 高 calls / summary → 跨源均衡 word）
  const selectedKeys = new Map(); // sid\0nodeId -> { sid, nodeId }
  const addTargetKey = (sid, nodeId) => {
    if (selectedKeys.size >= limitNodes) return false;
    if (!sid || !nodeId) return false;
    const k = sid + '\u0000' + nodeId;
    if (!selectedKeys.has(k)) selectedKeys.set(k, { sid, nodeId });
    return true;
  };

  // 4a. HMM 活跃脉冲节点 & 当前推理链节点
  for (const k of chainTraceKeys) {
    const idx = k.indexOf('\u0000');
    if (idx > 0) addTargetKey(k.slice(0, idx), k.slice(idx + 1));
  }
  const sortedPulses = Array.from(pulseMap.entries()).sort((a, b) => b[1] - a[1]);
  for (const [k] of sortedPulses) {
    if (selectedKeys.size >= Math.min(limitNodes, 48)) break;
    const idx = k.indexOf('\u0000');
    if (idx > 0) addTargetKey(k.slice(0, idx), k.slice(idx + 1));
  }

  // 4b. 《墨》恒星锚点（最多占 25% 配额）
  const moCap = Math.max(8, Math.floor(limitNodes * 0.25));
  try {
    const moRows = graphDb.prepare(
      "SELECT sid, node_id FROM gn WHERE kind = 'mo' ORDER BY calls DESC, t_ms DESC LIMIT ?"
    ).all(moCap);
    for (const r of moRows) addTargetKey(String(r.sid), String(r.node_id));
  } catch {}

  // 4c. 五类关系均衡种子边采样（mo_anchor / semantic_bridge / co_entity / block_chain / adjacent）
  //     彻底解决原先 ORDER BY CASE WHEN 'mo_anchor' THEN 0 LIMIT ? 导致 mo_anchor 独占 100% 配额的问题
  const TOPOLOGY_EDGE_QUOTA_WEIGHTS = [
    ['mo_anchor', 0.28],
    ['semantic_bridge', 0.26],
    ['co_entity', 0.22],
    ['block_chain', 0.14],
    ['adjacent', 0.10],
  ];
  const bridgeEdgeQuota = Math.max(limitEdges, limitNodes * 2);
  const seedEdgesByKind = new Map();
  let remainingSeedBudget = bridgeEdgeQuota;
  for (let i = 0; i < TOPOLOGY_EDGE_QUOTA_WEIGHTS.length; i++) {
    const [kind, ratio] = TOPOLOGY_EDGE_QUOTA_WEIGHTS[i];
    const target = Math.max(6, Math.round(bridgeEdgeQuota * ratio));
    let rows = [];
    try {
      rows = graphDb.prepare(
        'SELECT sid, src, dst, kind, weight FROM ge WHERE kind = ? ORDER BY weight DESC LIMIT ?'
      ).all(kind, target);
    } catch {}
    seedEdgesByKind.set(kind, rows);
    remainingSeedBudget -= rows.length;
  }
  // 某类不足时，把富余名额按优先顺序补给高语义桥边
  if (remainingSeedBudget > 0) {
    for (const kind of ['semantic_bridge', 'co_entity', 'mo_anchor', 'block_chain']) {
      if (remainingSeedBudget <= 0) break;
      const cur = seedEdgesByKind.get(kind) || [];
      const totalOfKind = (edgesByKind[kind] && edgesByKind[kind].count) || 0;
      if (totalOfKind <= cur.length) continue;
      const extraLimit = Math.min(remainingSeedBudget, totalOfKind - cur.length);
      try {
        const more = graphDb.prepare(
          'SELECT sid, src, dst, kind, weight FROM ge WHERE kind = ? ORDER BY weight DESC LIMIT ? OFFSET ?'
        ).all(kind, extraLimit, cur.length);
        if (more.length > 0) {
          seedEdgesByKind.set(kind, cur.concat(more));
          remainingSeedBudget -= more.length;
        }
      } catch {}
    }
  }
  // 轮询交错写入各关系类别的端点节点，保证 5 类星群都有代表节点入选 limitNodes
  const seedCursors = new Map(TOPOLOGY_EDGE_QUOTA_WEIGHTS.map(([k]) => [k, 0]));
  let progressed = true;
  while (selectedKeys.size < limitNodes && progressed) {
    progressed = false;
    for (const [kind] of TOPOLOGY_EDGE_QUOTA_WEIGHTS) {
      if (selectedKeys.size >= limitNodes) break;
      const list = seedEdgesByKind.get(kind) || [];
      const idx = seedCursors.get(kind) || 0;
      if (idx >= list.length) continue;
      seedCursors.set(kind, idx + 1);
      progressed = true;
      const e = list[idx];
      const srcSid = String(e.sid);
      const srcNid = String(e.src);
      const dst = decodeEdgeTarget(srcSid, e.dst);
      addTargetKey(srcSid, srcNid);
      addTargetKey(dst.sid, dst.nodeId);
    }
  }

  // 4d. 高采纳 calls > 0 与 summary 节点
  if (selectedKeys.size < limitNodes) {
    try {
      const hotRows = graphDb.prepare(
        "SELECT sid, node_id FROM gn WHERE calls > 0 OR kind = 'summary' ORDER BY calls DESC, t_ms DESC LIMIT ?"
      ).all(limitNodes - selectedKeys.size);
      for (const r of hotRows) addTargetKey(String(r.sid), String(r.node_id));
    } catch {}
  }

  // 4e. 跨源均衡补足 word 节点
  if (selectedKeys.size < limitNodes) {
    const sids = Object.keys(nodesBySource).filter((s) => s !== MO_GRAPH_SID);
    const perSid = sids.length > 0 ? Math.max(4, Math.ceil((limitNodes - selectedKeys.size) / sids.length)) : (limitNodes - selectedKeys.size);
    for (const s of sids) {
      if (selectedKeys.size >= limitNodes) break;
      try {
        const wRows = graphDb.prepare('SELECT sid, node_id FROM gn WHERE sid = ? ORDER BY t_ms DESC LIMIT ?').all(s, perSid);
        for (const r of wRows) addTargetKey(String(r.sid), String(r.node_id));
      } catch {}
    }
  }

  // 5. 批量加载入选节点详情（保证全部在 gn 中真实存在）
  const bySid = new Map();
  for (const { sid, nodeId } of selectedKeys.values()) {
    if (!bySid.has(sid)) bySid.set(sid, []);
    bySid.get(sid).push(nodeId);
  }
  const rawNodes = new Map(); // sid\0nodeId -> row
  for (const [sid, nids] of bySid) {
    if (nids.length === 0) continue;
    const ph = nids.map(() => '?').join(',');
    try {
      const stmt = graphDb.prepare(
        'SELECT sid, node_id, kind, session, seq, t_ms, calls FROM gn WHERE sid = ? AND node_id IN (' + ph + ')'
      );
      for (const r of stmt.all.apply(stmt, [sid].concat(nids))) {
        rawNodes.set(String(r.sid) + '\u0000' + String(r.node_id), r);
      }
    } catch {}
  }

  // 受众隔离：显式传 viewer 时先过滤 rawNodes，连带消除所有通往未授权节点的边
  if (hasExplicitViewer && rawNodes.size > 0) {
    const audMap = loadNodeAudienceMap(metaDb, Array.from(rawNodes.values()), customResolver);
    for (const k of Array.from(rawNodes.keys())) {
      if (!allowed(audMap.get(k), viewer)) rawNodes.delete(k);
    }
  }

  // 6. 拉取入选节点之间的全部内部边（优先高语义异构边，无悬空边，双向合并去重保方向信息）
  const sampledEdges = [];
  const edgeDedup = new Set();
  const degreeMap = new Map();
  const incDeg = (k) => degreeMap.set(k, (degreeMap.get(k) || 0) + 1);

  const bySidLoaded = new Map();
  for (const r of rawNodes.values()) {
    const s = String(r.sid);
    if (!bySidLoaded.has(s)) bySidLoaded.set(s, []);
    bySidLoaded.get(s).push(String(r.node_id));
  }

  const candidateEdges = [];
  for (const [sid, nids] of bySidLoaded) {
    if (nids.length === 0) continue;
    const ph = nids.map(() => '?').join(',');
    try {
      const stmt = graphDb.prepare(
        'SELECT sid, src, dst, kind, weight FROM ge WHERE sid = ? AND src IN (' + ph + ') LIMIT ?'
      );
      const rows = stmt.all.apply(stmt, [sid].concat(nids, [limitEdges * 4]));
      for (const e of rows) {
        const srcSid = String(e.sid);
        const srcNid = String(e.src);
        const dst = decodeEdgeTarget(srcSid, e.dst);
        const srcKey = srcSid + '\u0000' + srcNid;
        const dstKey = dst.sid + '\u0000' + dst.nodeId;
        if (!rawNodes.has(srcKey) || !rawNodes.has(dstKey)) continue;
        if (srcKey === dstKey) continue;
        const srcNode = rawNodes.get(srcKey);
        const dstNode = rawNodes.get(dstKey);
        const kind = String(e.kind || 'adjacent');
        const weight = Number(e.weight) || 0;
        const kindPri = GRAPH_EDGE_WEIGHTS[kind] ?? 0.55;
        candidateEdges.push({
          srcKey,
          dstKey,
          srcSid,
          srcNodeId: srcNid,
          dstSid: dst.sid,
          dstNodeId: dst.nodeId,
          kind,
          weight: Math.round(weight * 10000) / 10000,
          crossSession: String(srcNode.session || '') !== String(dstNode.session || '') || srcSid !== dst.sid,
          crossPlatform: dst.crossPlatform || srcSid !== dst.sid,
          _rank: kindPri * Math.max(0.1, weight) + (srcSid !== dst.sid ? 0.25 : 0),
        });
      }
    } catch {}
  }

  candidateEdges.sort((a, b) => b._rank - a._rank);
  const relationCountsMap = new Map(); // sid\0nodeId -> { [kind]: { count, weightSum } }
  const recRelation = (k, kind, weight) => {
    let rec = relationCountsMap.get(k);
    if (!rec) { rec = Object.create(null); relationCountsMap.set(k, rec); }
    if (!rec[kind]) rec[kind] = { count: 0, weightSum: 0 };
    rec[kind].count += 1;
    rec[kind].weightSum += Number(weight) || 0;
  };
  // 去重后的候选边按 5 类分组，先按配额均衡采样，再把空余名额按 _rank 回填
  const dedupedByKind = new Map();
  const dedupedRest = [];
  for (const e of candidateEdges) {
    const pairKey = e.srcKey < e.dstKey
      ? e.srcKey + '||' + e.dstKey + '||' + e.kind
      : e.dstKey + '||' + e.srcKey + '||' + e.kind;
    if (edgeDedup.has(pairKey)) continue;
    edgeDedup.add(pairKey);
    if (!dedupedByKind.has(e.kind)) dedupedByKind.set(e.kind, []);
    dedupedByKind.get(e.kind).push(e);
  }
  let sampledCrossPlatformEdges = 0;
  const sampledEdgesByKind = Object.create(null);
  const pickedSet = new Set();
  const pushEdge = (e) => {
    if (sampledEdges.length >= limitEdges) return false;
    if (pickedSet.has(e)) return false;
    pickedSet.add(e);
    incDeg(e.srcKey);
    incDeg(e.dstKey);
    recRelation(e.srcKey, e.kind, e.weight);
    recRelation(e.dstKey, e.kind, e.weight);
    sampledEdgesByKind[e.kind] = (sampledEdgesByKind[e.kind] || 0) + 1;
    if (e.crossPlatform) sampledCrossPlatformEdges += 1;
    sampledEdges.push({
      src: e.srcSid + '::' + e.srcNodeId,
      dst: e.dstSid + '::' + e.dstNodeId,
      srcSid: e.srcSid,
      srcNodeId: e.srcNodeId,
      dstSid: e.dstSid,
      dstNodeId: e.dstNodeId,
      kind: e.kind,
      weight: e.weight,
      crossSession: e.crossSession,
      crossPlatform: e.crossPlatform,
    });
    return true;
  };
  // 第一轮：五类关系各自保障基础配额
  for (const [kind, ratio] of TOPOLOGY_EDGE_QUOTA_WEIGHTS) {
    const quota = Math.max(4, Math.floor(limitEdges * ratio));
    const list = dedupedByKind.get(kind) || [];
    for (let i = 0; i < list.length && i < quota; i++) {
      pushEdge(list[i]);
    }
    for (let i = quota; i < list.length; i++) dedupedRest.push(list[i]);
  }
  // 其它未知边类型也纳入补足候选
  for (const [kind, list] of dedupedByKind) {
    if (TOPOLOGY_EDGE_QUOTA_WEIGHTS.some(([k]) => k === kind)) continue;
    for (const e of list) dedupedRest.push(e);
  }
  // 第二轮：若有空余配额，按 _rank 补满（优先非 adjacent，最后补 adjacent）
  dedupedRest.sort((a, b) => {
    const aAdj = a.kind === 'adjacent' ? 1 : 0;
    const bAdj = b.kind === 'adjacent' ? 1 : 0;
    if (aAdj !== bAdj) return aAdj - bAdj;
    return b._rank - a._rank;
  });
  for (const e of dedupedRest) {
    if (sampledEdges.length >= limitEdges) break;
    pushEdge(e);
  }

  // 7. 批量水合阻尼与可读标签
  const loadedList = Array.from(rawNodes.values());
  const dampMap = readGraphDampingMap(
    graphDb,
    loadedList.map((r) => ({ sid: String(r.sid), nodeId: String(r.node_id) }))
  );
  const labelMap = hydrateTopologyLabels(metaDb, loadedList, 48);

  let activePulseNodes = 0;
  const nodes = loadedList.map((r) => {
    const sid = String(r.sid);
    const nodeId = String(r.node_id);
    const k = sid + '\u0000' + nodeId;
    const srcInfo = sourceInfoMap.get(sid) || null;
    const ns = srcInfo ? srcInfo.namespace : 'log';
    const ptr = formatNodePtr(ns, nodeId, r.session, r.seq);
    const pulse = pulseMap.get(k) || 0;
    if (pulse > 0) activePulseNodes += 1;
    const dampRec = dampMap.get(k);
    const damping = dampRec ? dampRec.damping : 1.0;
    const calls = Number(r.calls) || 0;
    const deg = degreeMap.get(k) || 0;
    const kindBase = r.kind === 'mo' ? 1.0 : (r.kind === 'summary' ? 0.72 : 0.42);
    const visualWeight = Math.min(
      2.0,
      Math.round((kindBase + callScore(calls) * 0.45 + Math.min(0.45, deg * 0.08) + Math.min(0.6, pulse * 0.5)) * damping * 10000) / 10000
    );
    const rawLabel = labelMap.get(k) || ptr;
    const relRec = relationCountsMap.get(k) || null;
    const relationCounts = {};
    if (relRec) {
      for (const rk of Object.keys(relRec)) relationCounts[rk] = relRec[rk].count;
    }
    let primaryRelation = 'isolated';
    if (String(r.kind) === 'mo' || (relRec && relRec.mo_anchor && relRec.mo_anchor.count > 0)) {
      primaryRelation = 'mo_anchor';
    } else if (relRec) {
      let bestKind = null;
      let bestCount = -1;
      let bestWeight = -1;
      for (const rk of ['semantic_bridge', 'co_entity', 'block_chain']) {
        if (!relRec[rk] || relRec[rk].count <= 0) continue;
        if (relRec[rk].count > bestCount || (relRec[rk].count === bestCount && relRec[rk].weightSum > bestWeight)) {
          bestKind = rk;
          bestCount = relRec[rk].count;
          bestWeight = relRec[rk].weightSum;
        }
      }
      if (bestKind) primaryRelation = bestKind;
      else if (relRec.adjacent && relRec.adjacent.count > 0) primaryRelation = 'adjacent';
    }
    return {
      id: sid + '::' + nodeId,
      sid,
      nodeId,
      kind: String(r.kind),
      source: inferPlatformLabel(sid, srcInfo),
      primaryRelation,
      relationCounts,
      session: String(r.session || ''),
      seq: Number(r.seq || 0),
      tMs: Number(r.t_ms || 0),
      calls,
      damping: Math.round(damping * 10000) / 10000,
      degree: deg,
      weight: visualWeight,
      label: nonOwner ? redactForViewer(rawLabel, viewer) : rawLabel,
      ptr,
      activePulse: Math.round(pulse * 10000) / 10000,
      isPrimaryChain: k === primaryKey,
    };
  });

  nodes.sort((a, b) => (b.activePulse - a.activePulse) || (b.weight - a.weight) || (b.tMs - a.tMs));

  return {
    ok: true,
    graphReady: true,
    nodes,
    edges: sampledEdges,
    stats: {
      totalNodes,
      totalEdges,
      sampledNodes: nodes.length,
      sampledEdges: sampledEdges.length,
      nodesByKind,
      nodesBySource,
      edgesByKind,
      sampledEdgesByKind,
      crossPlatformEdges,
      sampledCrossPlatformEdges,
      activeSessionId,
      activePulseNodes,
      dampedNodes: dampedNodesTotal,
    },
    ms: Date.now() - t0,
  };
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
    // v4.2.9：仅对 dialogue 词节点建 gn 与 adjacent 边，原话在 echo_words 永不删除。
    const hasContentClass = tableHasColumn(metaDb, 'echo_words', 'content_class');
    const wordSql = hasContentClass
      ? "select echo_source_id as sid, word_ord, session, seq, t from echo_words where rowid > ? and (content_class is null or content_class = 'dialogue') order by rowid"
      : 'select echo_source_id as sid, word_ord, session, seq, t from echo_words where rowid > ? order by rowid';
    const rows = metaDb.prepare(wordSql).all(wMark);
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
