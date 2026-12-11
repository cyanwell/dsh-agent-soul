/**
 * ECHO 图记忆 v2 跨会话 / 跨平台拓扑桥边增量构建器（Stage 1）。
 *
 * 三类高信噪比异构桥边：
 *   1. mo_anchor       （《墨》恒星锚点，weight=0.90）：将 meta.sqlite 的 mo_ledger 有效条目
 *                      注册为 gn(sid='mo', node_id='mo:<row_id>', kind='mo')，沿 ref 门牌
 *                      及高重叠词项建立双向边，把跨时间/跨平台的同类事实与教训连成星群。
 *   2. semantic_bridge （跨会话/跨平台语义桥，weight=cosSim >= 0.78，Top-K=3）：读取已有
 *                      活跃 model_key 的 echo_word_vectors / echo_word_windows 向量，按跨源
 *                      均衡预算采样（绝不 OOM、可时间预算中断），优先打通不同 echo_source_id
 *                      （如 DSH ⇄ Antigravity）间的跨平台桥边。
 *   3. co_entity       （强工程实体共现桥，初始 weight=0.42）：抽取文件名/路径/CamelCase/
 *                      snake_case/专有技术词，按文档频率上限过滤高频停用词防枢纽爆炸，对共享
 *                      >= 2 个不同强实体的跨会话节点建立双向共现桥边。
 *
 * 铁律：
 *   - 绝不直接引入底层 SQLite 模块，文件句柄一律经 src/db/engine.mjs 获取；
 *   - 全程增量幂等（水线写入 gstate，保留 gn.calls 不清零，边权单调不降）；
 *   - readonly=true 或 dryRun=true 严格 0 写盘。
 */

import fs from 'node:fs';
import path from 'node:path';
import { openDatabase, configureConnection } from './engine.mjs';
import { parsePtr } from './ptr.mjs';
import {
  MO_GRAPH_SID,
  ensureGraphSchema,
  encodeEdgeTarget,
} from './echo-graph.mjs';
import { classifyEchoWordContent } from './echo-content-class.mjs';

const DEFAULT_MO_WEIGHT = 0.90;
const DEFAULT_SEMANTIC_THRESHOLD = 0.78;
const DEFAULT_SEMANTIC_TOP_K = 3;
const DEFAULT_MAX_SEMANTIC_NODES = 4000;
const DEFAULT_CO_ENTITY_WEIGHT = 0.42;
const DEFAULT_CO_ENTITY_MIN_SHARED = 2;
const DEFAULT_CO_ENTITY_TOP_K = 4;
const DEFAULT_MAX_CO_ENTITY_NODES = 8000;
const DEFAULT_MAX_NODE_DEGREE = 12;
const DEFAULT_MAX_WALL_MS = 25000;

const ENTITY_STOPWORDS = new Set([
  'http', 'https', 'json', 'utf8', 'utf-8', 'null', 'true', 'false', 'undefined',
  'error', 'errors', 'index', 'config', 'default', 'string', 'number', 'object',
  'array', 'boolean', 'return', 'import', 'export', 'const', 'function', 'class',
  'async', 'await', 'promise', 'result', 'results', 'status', 'value', 'values',
  'items', 'item', 'data', 'file', 'files', 'path', 'text', 'name', 'type', 'kind',
  'node', 'nodes', 'edge', 'edges', 'true_value', 'false_value', 'todo', 'note',
  'warn', 'info', 'debug', 'localhost', 'index.html', 'index.js', 'index.mjs',
  'package.json', 'system-reminder', 'current-runtime', 'runtime-context',
  'user-info', 'tool-call', 'tool-result', 'assistant-message', 'user-message',
  'utf16le', 'base64', 'sha256', 'readme.md', 'content-type', 'cache-control',
]);

// 已知高区分度专有项目/技术词（大小写不敏感匹配）
const KNOWN_DOMAIN_ENTITIES = new Set([
  'agentsoul', 'antigravity', 'aurabot', 'workbuddy', 'snowluma', 'onebot',
  'webgpu', 'wgpu', 'egui', 'sqlite', 'fts5', 'onnx', 'bge-m3', 'gsas-ii',
  'fullprof', 'rietveld', 'webview2', 'comfyui', 'ffmpeg', 'nvenc', 'webcodecs',
  'packspec', 'unitarylab', 'deepseek', 'anthropic', 'mcp', 'hmm', 'lru',
  'dsh', 'agy', 'wal', 'ipc', 'sse', 'dpapi', 'napi', 'cors', 'csrf',
]);

const FILE_OR_PATH_RE = /(?:[A-Za-z0-9_.-]+\/)+[A-Za-z0-9_.-]+\.[A-Za-z0-9]{1,8}|\b[A-Za-z0-9_-]{2,48}\.(?:mjs|cjs|js|ts|tsx|jsx|rs|py|sql|sqlite|db|json|toml|yaml|yml|md|sh|ps1|cmd|exe|dll|css|html|wgsl|proto)\b/g;
const CAMEL_CASE_RE = /\b[A-Z][a-z0-9]{1,20}(?:[A-Z][a-z0-9]{1,20})+\b|\b[a-z][a-z0-9]{1,20}(?:[A-Z][a-z0-9]{1,20})+\b/g;
const SNAKE_KEBAB_RE = /\b[A-Za-z][A-Za-z0-9]{1,24}(?:[_-][A-Za-z0-9]{2,24})+\b/g;
const DOMAIN_TOKEN_RE = /\b[A-Za-z][A-Za-z0-9-]{2,28}\b/g;
const CJK_RUN_RE = /[\u3400-\u4dbf\u4e00-\u9fff]+/g;
const ZH_SPLIT_RE = /[的了着过吗呢吧啊呀哦嘛啦么把被给让是在有也都就又很太这那我你他她它们和与及或跟]+/g;
const ZH_MO_STOPWORDS = new Set([
  '我们', '你们', '他们', '这个', '那个', '什么', '怎么', '可以', '不能', '应该',
  '已经', '正在', '一下', '一些', '一个', '因为', '所以', '但是', '不过', '如果',
  '然后', '现在', '目前', '今天', '昨天', '明天', '需要', '想要', '知道', '觉得',
  '认为', '看看', '问题', '时候', '地方', '事情', '就是', '还是', '或者', '不是',
  '没有', '非常', '比较', '继续', '开始', '进行', '关于', '通过', '使用', '还有',
]);

function round4(n) {
  return Math.round((Number(n) || 0) * 10000) / 10000;
}

function tableExists(db, tableName) {
  if (!db || typeof db.prepare !== 'function') return false;
  try {
    const r = db.prepare("SELECT name FROM sqlite_master WHERE type = 'table' AND name = ?").get(tableName);
    return Boolean(r && r.name === tableName);
  } catch {
    return false;
  }
}

function columnExists(db, tableName, colName) {
  if (!db || typeof db.prepare !== 'function') return false;
  try {
    const rows = db.prepare('PRAGMA table_info(' + tableName + ')').all();
    return rows.some((c) => String(c.name) === colName);
  } catch {
    return false;
  }
}

function readGstate(graphDb, key) {
  if (!graphDb || !tableExists(graphDb, 'gstate')) return 0;
  try {
    const r = graphDb.prepare('SELECT v FROM gstate WHERE k = ?').get(key);
    return r ? Number(r.v) || 0 : 0;
  } catch {
    return 0;
  }
}

function writeGstate(graphDb, key, val) {
  graphDb.prepare('INSERT OR REPLACE INTO gstate (k, v) VALUES (?, ?)').run(key, Math.trunc(Number(val) || 0));
}

function parseRefSimple(ref) {
  if (typeof ref !== 'string') return null;
  const s = ref.trim();
  if (!s) return null;
  const mo = /^墨:([1-9]\d{0,11})$/.exec(s);
  if (mo) return { kind: 'mo', rowId: Number(mo[1]) };
  if (s.startsWith('log:') || s.startsWith('v4log:')) {
    try {
      const p = parsePtr(s);
      return { kind: p.namespace, namespace: p.namespace, session: p.sessionId, seq: p.seq };
    } catch {
      return null;
    }
  }
  const idx = /^(?:idx|echo):([A-Za-z0-9._~:#/-]{1,160})$/.exec(s);
  if (idx) return { kind: 'summary', cmpId: idx[1] };
  const sess = /^session:([A-Za-z0-9._~:-]{1,128})$/.exec(s);
  if (sess) return { kind: 'session', session: sess[1] };
  return null;
}

/**
 * 强工程实体抽取器：
 *   - 抽取文件名/模块路径（每个路径只归并为一个规范实体，防止单路径自凑 >= 2）
 *   - 抽取 CamelCase / PascalCase 标识符
 *   - 抽取 snake_case / kebab-case 工程标识符（排除纯日期/短数字串）
 *   - 抽取已知高区分度技术专名（如 WebGPU / SQLite / FTS5 / AgentSoul / Antigravity / DSH 等）
 */
export function extractStrongEntities(text, opts = {}) {
  const raw = String(text == null ? '' : text).slice(0, 4000);
  if (!raw.trim()) return [];
  const maxEntities = Number.isFinite(Number(opts.maxEntities)) && Number(opts.maxEntities) > 0
    ? Math.floor(Number(opts.maxEntities))
    : 24;

  const out = [];
  const seen = new Set();
  const claimedSpans = [];

  const overlapsClaimed = (start, end) => {
    for (const sp of claimedSpans) {
      if (start < sp[1] && end > sp[0]) return true;
    }
    return false;
  };

  const addEntity = (norm, start, end) => {
    if (!norm || norm.length < 3 || seen.has(norm) || ENTITY_STOPWORDS.has(norm)) return;
    seen.add(norm);
    out.push(norm);
    if (start >= 0 && end > start) claimedSpans.push([start, end]);
  };

  // 1. 文件名 / 相对模块路径（先占用文本区间，防止同一路径又被 snake/kebab 重复切出）
  FILE_OR_PATH_RE.lastIndex = 0;
  let m;
  while ((m = FILE_OR_PATH_RE.exec(raw)) !== null) {
    const start = m.index;
    const end = start + m[0].length;
    if (overlapsClaimed(start, end)) continue;
    const cleaned = m[0].replace(/^\.\/+/, '').toLowerCase();
    // 路径规范化：保留末两段（如 db/echo-graph.mjs）或单文件名（echo-graph.mjs）
    const parts = cleaned.split('/').filter(Boolean);
    const norm = parts.length >= 2 ? parts.slice(-2).join('/') : parts[0];
    if (!norm || ENTITY_STOPWORDS.has(norm) || ENTITY_STOPWORDS.has(parts[parts.length - 1])) continue;
    addEntity('file:' + norm, start, end);
    if (out.length >= maxEntities) return out;
  }

  // 2. CamelCase / PascalCase 标识符
  CAMEL_CASE_RE.lastIndex = 0;
  while ((m = CAMEL_CASE_RE.exec(raw)) !== null) {
    const start = m.index;
    const end = start + m[0].length;
    if (overlapsClaimed(start, end)) continue;
    if (m[0].length < 6) continue;
    const norm = m[0].toLowerCase();
    if (ENTITY_STOPWORDS.has(norm)) continue;
    addEntity('sym:' + norm, start, end);
    if (out.length >= maxEntities) return out;
  }

  // 3. snake_case / kebab-case 工程标识符（排除纯日期 2026-12-03 与纯版本号）
  SNAKE_KEBAB_RE.lastIndex = 0;
  while ((m = SNAKE_KEBAB_RE.exec(raw)) !== null) {
    const start = m.index;
    const end = start + m[0].length;
    if (overlapsClaimed(start, end)) continue;
    const tok = m[0].toLowerCase();
    if (tok.length < 5) continue;
    if (/^\d{4}-\d{2}-\d{2}$/.test(tok) || /^[a-z]-\d+$/.test(tok)) continue;
    if (ENTITY_STOPWORDS.has(tok)) continue;
    addEntity('id:' + tok, start, end);
    if (out.length >= maxEntities) return out;
  }

  // 4. 已知高区分度技术专名 / 项目词
  DOMAIN_TOKEN_RE.lastIndex = 0;
  while ((m = DOMAIN_TOKEN_RE.exec(raw)) !== null) {
    const start = m.index;
    const end = start + m[0].length;
    if (overlapsClaimed(start, end)) continue;
    const tok = m[0].toLowerCase();
    if (!KNOWN_DOMAIN_ENTITIES.has(tok)) continue;
    addEntity('dom:' + tok, start, end);
    if (out.length >= maxEntities) return out;
  }

  return out;
}

function extractMoKeywords(text, maxTerms = 8) {
  const raw = String(text == null ? '' : text).slice(0, 1200);
  const terms = [];
  const seen = new Set();
  const push = (t) => {
    const s = String(t || '').trim();
    if (!s || s.length < 2 || seen.has(s)) return;
    seen.add(s);
    terms.push(s);
  };

  // 先取强实体原始词干（去除前缀 file:/sym:/id:/dom:）
  for (const ent of extractStrongEntities(raw, { maxEntities: 8 })) {
    const bare = ent.replace(/^(?:file|sym|id|dom):/, '');
    const leaf = bare.includes('/') ? bare.split('/').pop() : bare;
    push(leaf);
    if (terms.length >= maxTerms) return terms;
  }

  // 再取中文实词主干 bigram
  CJK_RUN_RE.lastIndex = 0;
  let cm;
  while ((cm = CJK_RUN_RE.exec(raw)) !== null) {
    const clauses = cm[0].split(ZH_SPLIT_RE);
    for (const clause of clauses) {
      const chars = Array.from(clause);
      if (chars.length < 2) continue;
      for (let i = 0; i + 1 < chars.length; i += 2) {
        const bg = chars[i] + chars[i + 1];
        if (!ZH_MO_STOPWORDS.has(bg)) push(bg);
        if (terms.length >= maxTerms) return terms;
      }
      if (chars.length % 2 === 1 && chars.length >= 3) {
        const tail = chars[chars.length - 2] + chars[chars.length - 1];
        if (!ZH_MO_STOPWORDS.has(tail)) push(tail);
        if (terms.length >= maxTerms) return terms;
      }
    }
  }
  return terms;
}

function upsertNodePreservingCalls(stmt, sid, nodeId, kind, session, seq, tMs) {
  stmt.run(sid, nodeId, kind, session, seq, tMs);
}

function upsertBidirectionalEdge(stmt, srcSid, srcNodeId, dstSid, dstNodeId, kind, weight) {
  const w = round4(weight);
  const fwdDst = encodeEdgeTarget(srcSid, dstSid, dstNodeId);
  const revDst = encodeEdgeTarget(dstSid, srcSid, srcNodeId);
  stmt.run(srcSid, srcNodeId, fwdDst, kind, w);
  stmt.run(dstSid, dstNodeId, revDst, kind, w);
}

function makeGraphWriteStmts(graphDb) {
  const upsertNode = graphDb.prepare(
    'INSERT INTO gn (sid, node_id, kind, session, seq, t_ms, calls) VALUES (?,?,?,?,?,?,0)' +
    ' ON CONFLICT(sid, node_id) DO UPDATE SET kind=excluded.kind, session=excluded.session, seq=excluded.seq, t_ms=excluded.t_ms'
  );
  const ensureNodeIgnore = graphDb.prepare(
    'INSERT OR IGNORE INTO gn (sid, node_id, kind, session, seq, t_ms, calls) VALUES (?,?,?,?,?,?,0)'
  );
  const upsertEdge = graphDb.prepare(
    'INSERT INTO ge (sid, src, dst, kind, weight) VALUES (?,?,?,?,?)' +
    ' ON CONFLICT(sid, src, dst, kind) DO UPDATE SET weight = MAX(ge.weight, excluded.weight)'
  );
  return { upsertNode, ensureNodeIgnore, upsertEdge };
}

/**
 * ① mo_anchor 边（《墨》恒星锚点）增量构建器。
 */
export function buildMoAnchorEdges(metaDb, graphDb, opts = {}) {
  const t0 = Date.now();
  const dryRun = Boolean(opts.dryRun);
  const forceRebuild = Boolean(opts.forceRebuild);
  const weight = Number.isFinite(Number(opts.moWeight)) ? Number(opts.moWeight) : DEFAULT_MO_WEIGHT;
  const maxNeighborsPerMo = Number.isFinite(Number(opts.moMaxNeighbors)) && Number(opts.moMaxNeighbors) > 0
    ? Math.floor(Number(opts.moMaxNeighbors))
    : 8;
  const maxWallMs = Number.isFinite(Number(opts.moMaxWallMs)) && Number(opts.moMaxWallMs) > 0
    ? Number(opts.moMaxWallMs)
    : (Number.isFinite(Number(opts.maxWallMs)) && Number(opts.maxWallMs) > 0 ? Number(opts.maxWallMs) : DEFAULT_MAX_WALL_MS);
  const deadline = t0 + maxWallMs;

  if (!metaDb || !tableExists(metaDb, 'mo_ledger')) {
    return {
      skipped: true,
      reason: 'no-mo_ledger',
      processedRows: 0,
      nodesUpserted: 0,
      edgesUpserted: 0,
      crossPlatformEdges: 0,
      watermark: 0,
      ms: Date.now() - t0,
    };
  }

  const prevMark = forceRebuild ? 0 : readGstate(graphDb, 'mo_anchor_rowid');
  const moRows = metaDb.prepare(
    'SELECT row_id, t, type, text, ref, feel FROM mo_ledger WHERE row_id > ? ORDER BY row_id ASC'
  ).all(prevMark);

  if (moRows.length === 0) {
    return {
      skipped: true,
      reason: 'up-to-date',
      processedRows: 0,
      nodesUpserted: 0,
      edgesUpserted: 0,
      crossPlatformEdges: 0,
      watermark: prevMark,
      ms: Date.now() - t0,
    };
  }

  const hasWords = tableExists(metaDb, 'echo_words');
  const hasWordsFts = tableExists(metaDb, 'echo_words_fts');
  const hasSummaries = tableExists(metaDb, 'echo_summaries');
  const hasSources = tableExists(metaDb, 'echo_index_sources');

  const plannedNodes = [];
  const plannedEnsureNodes = [];
  const plannedEdges = [];
  const edgeDedup = new Set();

  const queueEdge = (aSid, aNid, bSid, bNid, w) => {
    if (!aSid || !aNid || !bSid || !bNid) return;
    if (aSid === bSid && aNid === bNid) return;
    const k = aSid + '\u0000' + aNid + '\u0001' + bSid + '\u0000' + bNid;
    const kRev = bSid + '\u0000' + bNid + '\u0001' + aSid + '\u0000' + aNid;
    if (edgeDedup.has(k) || edgeDedup.has(kRev)) return;
    edgeDedup.add(k);
    plannedEdges.push({ srcSid: aSid, srcNodeId: aNid, dstSid: bSid, dstNodeId: bNid, weight: w });
  };

  let maxRowId = prevMark;
  let processedRows = 0;
  let interrupted = false;

  // 预编译高频语句（避免在数百条《墨》循环中重复 prepare 几千次）
  const stmtRefLog = (hasWords && hasSources)
    ? metaDb.prepare(
        'SELECT w.echo_source_id AS sid, w.word_ord, w.session, w.seq, w.t' +
        ' FROM echo_words w JOIN echo_index_sources s ON s.echo_source_id = w.echo_source_id' +
        ' WHERE s.namespace = ? AND w.session = ? AND w.seq = ? LIMIT 4'
      )
    : null;
  const stmtRefSummary = hasSummaries
    ? metaDb.prepare('SELECT echo_source_id AS sid, cmp_id, session, t FROM echo_summaries WHERE cmp_id = ? LIMIT 4')
    : null;
  const stmtRefSession = hasWords
    ? metaDb.prepare('SELECT echo_source_id AS sid, word_ord, session, seq, t FROM echo_words WHERE session = ? ORDER BY seq DESC LIMIT 2')
    : null;
  const stmtFtsMatch = hasWordsFts
    ? metaDb.prepare(
        'SELECT echo_source_id AS sid, word_ord, session, seq, bm25(echo_words_fts) AS bm25' +
        ' FROM echo_words_fts WHERE echo_words_fts MATCH ? ORDER BY bm25(echo_words_fts) LIMIT 16'
      )
    : null;

  for (const row of moRows) {
    if (processedRows > 0 && Date.now() > deadline) {
      interrupted = true;
      break;
    }
    const rowId = Number(row.row_id);
    if (!Number.isInteger(rowId) || rowId <= 0) continue;
    if (rowId > maxRowId) maxRowId = rowId;
    const text = String(row.text || '').trim();
    if (!text) continue;
    processedRows += 1;

    const moNodeId = 'mo:' + rowId;
    const tMs = Date.parse(row.t) || 0;
    plannedNodes.push({ sid: MO_GRAPH_SID, nodeId: moNodeId, kind: 'mo', session: 'mo_ledger', seq: rowId, tMs });

    const linkedSessionKeys = new Set();

    // 路径 A：沿 ref 门牌直接建立锚点边
    const parsedRef = parseRefSimple(row.ref);
    if (parsedRef) {
      if ((parsedRef.kind === 'log' || parsedRef.kind === 'v4log') && stmtRefLog) {
        try {
          const hits = stmtRefLog.all(parsedRef.namespace, parsedRef.session, parsedRef.seq);
          for (const h of hits) {
            const nid = 'w:' + Number(h.word_ord);
            plannedEnsureNodes.push({
              sid: String(h.sid),
              nodeId: nid,
              kind: 'word',
              session: String(h.session || ''),
              seq: Number(h.seq || 0),
              tMs: Date.parse(h.t) || 0,
            });
            queueEdge(MO_GRAPH_SID, moNodeId, String(h.sid), nid, weight);
            linkedSessionKeys.add(String(h.sid) + '\u0000' + String(h.session || ''));
          }
        } catch {}
      } else if (parsedRef.kind === 'summary' && stmtRefSummary) {
        try {
          const hits = stmtRefSummary.all(parsedRef.cmpId);
          for (const h of hits) {
            const nid = 's:' + String(h.cmp_id);
            plannedEnsureNodes.push({
              sid: String(h.sid),
              nodeId: nid,
              kind: 'summary',
              session: String(h.session || ''),
              seq: 0,
              tMs: Date.parse(h.t) || 0,
            });
            queueEdge(MO_GRAPH_SID, moNodeId, String(h.sid), nid, weight);
            linkedSessionKeys.add(String(h.sid) + '\u0000' + String(h.session || ''));
          }
        } catch {}
      } else if (parsedRef.kind === 'session' && stmtRefSession) {
        try {
          const hits = stmtRefSession.all(parsedRef.session);
          for (const h of hits) {
            const nid = 'w:' + Number(h.word_ord);
            plannedEnsureNodes.push({
              sid: String(h.sid),
              nodeId: nid,
              kind: 'word',
              session: String(h.session || ''),
              seq: Number(h.seq || 0),
              tMs: Date.parse(h.t) || 0,
            });
            queueEdge(MO_GRAPH_SID, moNodeId, String(h.sid), nid, weight);
            linkedSessionKeys.add(String(h.sid) + '\u0000' + String(h.session || ''));
          }
        } catch {}
      } else if (parsedRef.kind === 'mo' && parsedRef.rowId !== rowId) {
        queueEdge(MO_GRAPH_SID, moNodeId, MO_GRAPH_SID, 'mo:' + parsedRef.rowId, weight);
      }
    }

    // 路径 B：高重叠词项跨平台/跨会话锚定（优先 FTS5 双词 AND 交集，倒排链求交提速 ~50x 且零高频噪声）
    if (stmtFtsMatch && hasWords) {
      const kwList = extractMoKeywords(text + ' ' + String(row.feel || ''), 6);
      if (kwList.length > 0) {
        const quote = (w) => '"' + w.replace(/"/g, '""') + '"';
        const queries = [];
        if (kwList.length === 1) {
          queries.push({ expr: quote(kwList[0]), overlapScore: 1 });
        } else {
          // 取最有区分度的前几组词对做 AND 交集（比逐词全表 bm25 排序快数十倍）
          queries.push({ expr: `${quote(kwList[0])} AND ${quote(kwList[1])}`, overlapScore: 2 });
          if (kwList.length >= 3) {
            queries.push({ expr: `${quote(kwList[0])} AND ${quote(kwList[2])}`, overlapScore: 2 });
            queries.push({ expr: `${quote(kwList[1])} AND ${quote(kwList[2])}`, overlapScore: 2 });
          }
          if (kwList.length >= 4) {
            queries.push({ expr: `${quote(kwList[0])} AND ${quote(kwList[3])}`, overlapScore: 2 });
          }
        }

        const hitMap = new Map(); // sid\0word_ord -> { sid, wordOrd, session, seq, overlap, bestBm25 }
        for (const q of queries) {
          if (hitMap.size >= maxNeighborsPerMo * 2) break;
          let ftsRows = [];
          try {
            ftsRows = stmtFtsMatch.all(q.expr);
          } catch {
            ftsRows = [];
          }
          for (const r of ftsRows) {
            if (r.sid == null || r.word_ord == null) continue;
            const sid = String(r.sid);
            const wordOrd = Number(r.word_ord);
            const key = sid + '\u0000' + wordOrd;
            let rec = hitMap.get(key);
            if (!rec) {
              rec = {
                sid,
                wordOrd,
                session: String(r.session || ''),
                seq: Number(r.seq || 0),
                overlap: 0,
                bestBm25: Number(r.bm25 || 0),
              };
              hitMap.set(key, rec);
            }
            rec.overlap += q.overlapScore;
            if (Number(r.bm25) < rec.bestBm25) rec.bestBm25 = Number(r.bm25);
          }
        }

        const cands = Array.from(hitMap.values())
          .sort((a, b) => (b.overlap - a.overlap) || (a.bestBm25 - b.bestBm25));

        // 优先覆盖不同平台（echo_source_id）与不同会话（每会话最多挂 1 个最强锚点）
        const bySource = new Map();
        for (const c of cands) {
          const sk = c.sid + '\u0000' + c.session;
          if (linkedSessionKeys.has(sk)) continue;
          if (!bySource.has(c.sid)) bySource.set(c.sid, []);
          const arr = bySource.get(c.sid);
          if (!arr.some((x) => x.session === c.session)) arr.push(c);
        }

        // 轮询不同 echo_source_id 分配名额，保证跨平台均衡连边
        const picked = [];
        const sourceQueues = Array.from(bySource.values());
        let round = 0;
        while (picked.length < maxNeighborsPerMo) {
          let progressed = false;
          for (const q of sourceQueues) {
            if (round < q.length && picked.length < maxNeighborsPerMo) {
              picked.push(q[round]);
              progressed = true;
            }
          }
          if (!progressed) break;
          round += 1;
        }

        for (const p of picked) {
          const nid = 'w:' + p.wordOrd;
          plannedEnsureNodes.push({
            sid: p.sid,
            nodeId: nid,
            kind: 'word',
            session: p.session,
            seq: p.seq,
            tMs,
          });
          queueEdge(MO_GRAPH_SID, moNodeId, p.sid, nid, weight);
        }
      }
    }
  }

  let crossPlatformEdges = 0;
  for (const e of plannedEdges) {
    if (e.srcSid !== e.dstSid) crossPlatformEdges += 2; // 双向各一条有向跨源边
  }

  if (!dryRun && graphDb) {
    ensureGraphSchema(graphDb);
    const { upsertNode, ensureNodeIgnore, upsertEdge } = makeGraphWriteStmts(graphDb);
    graphDb.exec('BEGIN IMMEDIATE');
    try {
      for (const n of plannedNodes) {
        upsertNodePreservingCalls(upsertNode, n.sid, n.nodeId, n.kind, n.session, n.seq, n.tMs);
      }
      for (const n of plannedEnsureNodes) {
        ensureNodeIgnore.run(n.sid, n.nodeId, n.kind, n.session, n.seq, n.tMs);
      }
      for (const e of plannedEdges) {
        upsertBidirectionalEdge(upsertEdge, e.srcSid, e.srcNodeId, e.dstSid, e.dstNodeId, 'mo_anchor', e.weight);
      }
      writeGstate(graphDb, 'mo_anchor_rowid', maxRowId);
      graphDb.exec('COMMIT');
    } catch (err) {
      try { graphDb.exec('ROLLBACK'); } catch {}
      throw err;
    }
  }

  return {
    skipped: false,
    interrupted,
    processedRows,
    nodesUpserted: plannedNodes.length,
    edgesUpserted: plannedEdges.length * 2,
    undirectedPairs: plannedEdges.length,
    crossPlatformEdges,
    watermark: maxRowId,
    ms: Date.now() - t0,
  };
}

function decodeNormalizedFloat32(raw, dim) {
  const stride = dim * 4;
  if (!raw || raw.byteLength !== stride) return null;
  let arr;
  if ((raw.byteOffset & 3) === 0) {
    arr = new Float32Array(raw.buffer, raw.byteOffset, dim);
  } else {
    const copy = new Uint8Array(stride);
    copy.set(raw.subarray(0, stride));
    arr = new Float32Array(copy.buffer);
  }
  let sq = 0;
  for (let i = 0; i < dim; i += 1) {
    const v = arr[i];
    if (!Number.isFinite(v)) return null;
    sq += v * v;
  }
  const norm = Math.sqrt(sq);
  if (norm <= 1e-12) return null;
  const out = new Float32Array(dim);
  const inv = 1 / norm;
  for (let i = 0; i < dim; i += 1) out[i] = arr[i] * inv;
  return out;
}

function selectActiveVectorModel(metaDb, preferredModelKey = null) {
  if (!tableExists(metaDb, 'echo_vector_models')) return null;
  const hasWordVec = tableExists(metaDb, 'echo_word_vectors');
  const hasWinVec = tableExists(metaDb, 'echo_word_windows');
  if (!hasWordVec && !hasWinVec) return null;

  const models = metaDb.prepare('SELECT model_key, dimension FROM echo_vector_models').all();
  if (models.length === 0) return null;

  const inspectModel = (mk, dim) => {
    const wordSources = new Map();
    const winSources = new Map();
    if (hasWordVec) {
      try {
        for (const r of metaDb.prepare(
          'SELECT echo_source_id AS sid, COUNT(*) AS n, MAX(word_ord) AS max_ord FROM echo_word_vectors WHERE model_key = ? GROUP BY echo_source_id'
        ).all(mk)) {
          wordSources.set(String(r.sid), { count: Number(r.n) || 0, maxOrd: Number(r.max_ord) || 0 });
        }
      } catch {}
    }
    if (hasWinVec) {
      try {
        for (const r of metaDb.prepare(
          'SELECT echo_source_id AS sid, COUNT(*) AS n, MAX(word_ord) AS max_ord FROM echo_word_windows WHERE model_key = ? GROUP BY echo_source_id'
        ).all(mk)) {
          winSources.set(String(r.sid), { count: Number(r.n) || 0, maxOrd: Number(r.max_ord) || 0 });
        }
      } catch {}
    }
    const allSources = new Set([...wordSources.keys(), ...winSources.keys()]);
    let totalRows = 0;
    for (const s of allSources) {
      totalRows += (wordSources.get(s)?.count || 0) + (winSources.get(s)?.count || 0);
    }
    return { modelKey: String(mk), dim: Number(dim), wordSources, winSources, allSources: Array.from(allSources), totalRows };
  };

  if (preferredModelKey) {
    const found = models.find((m) => String(m.model_key) === String(preferredModelKey));
    if (!found) return null;
    const info = inspectModel(found.model_key, found.dimension);
    return info.totalRows > 0 ? info : null;
  }

  let best = null;
  for (const m of models) {
    const info = inspectModel(m.model_key, m.dimension);
    if (info.totalRows <= 0) continue;
    if (
      !best
      || info.allSources.length > best.allSources.length
      || (info.allSources.length === best.allSources.length && info.totalRows > best.totalRows)
    ) {
      best = info;
    }
  }
  return best;
}

/**
 * ② semantic_bridge 边（跨会话/跨平台语义桥）增量构建器。
 */
export function buildSemanticBridgeEdges(metaDb, graphDb, opts = {}) {
  const t0 = Date.now();
  const dryRun = Boolean(opts.dryRun);
  const forceRebuild = Boolean(opts.forceRebuild);
  const maxSemanticNodes = Number.isFinite(Number(opts.maxSemanticNodes)) && Number(opts.maxSemanticNodes) > 0
    ? Math.max(2, Math.min(20000, Math.floor(Number(opts.maxSemanticNodes))))
    : DEFAULT_MAX_SEMANTIC_NODES;
  const threshold = Number.isFinite(Number(opts.semanticThreshold))
    ? Math.max(0.3, Math.min(0.999, Number(opts.semanticThreshold)))
    : DEFAULT_SEMANTIC_THRESHOLD;
  const topK = Number.isFinite(Number(opts.semanticTopK)) && Number(opts.semanticTopK) > 0
    ? Math.max(1, Math.min(20, Math.floor(Number(opts.semanticTopK))))
    : DEFAULT_SEMANTIC_TOP_K;
  const maxWallMs = Number.isFinite(Number(opts.maxWallMs)) && Number(opts.maxWallMs) > 0
    ? Number(opts.maxWallMs)
    : DEFAULT_MAX_WALL_MS;
  const deadline = t0 + maxWallMs;

  if (!metaDb || !tableExists(metaDb, 'echo_words')) {
    return {
      skipped: true,
      reason: 'no-echo_words',
      modelKey: null,
      table: null,
      sampledNodes: 0,
      sourcesCount: 0,
      edgesUpserted: 0,
      crossPlatformEdges: 0,
      threshold,
      topK,
      interrupted: false,
      ms: Date.now() - t0,
    };
  }

  const activeModel = selectActiveVectorModel(metaDb, opts.modelKey || null);
  if (!activeModel || activeModel.allSources.length === 0) {
    return {
      skipped: true,
      reason: 'no-active-vectors',
      modelKey: null,
      table: null,
      sampledNodes: 0,
      sourcesCount: 0,
      edgesUpserted: 0,
      crossPlatformEdges: 0,
      threshold,
      topK,
      interrupted: false,
      ms: Date.now() - t0,
    };
  }

  // 计算向量水位签名（总行数 * 1000003 + 源数 * 1009 + maxOrd 低位）
  let sigAcc = activeModel.totalRows * 1009 + activeModel.allSources.length * 37;
  for (const s of activeModel.allSources) {
    const wMax = activeModel.wordSources.get(s)?.maxOrd || 0;
    const winMax = activeModel.winSources.get(s)?.maxOrd || 0;
    sigAcc = (sigAcc + Math.max(wMax, winMax)) % 2147483000;
  }
  const prevSig = forceRebuild ? 0 : readGstate(graphDb, 'semantic_bridge_sig');
  if (!forceRebuild && prevSig === sigAcc && sigAcc > 0) {
    return {
      skipped: true,
      reason: 'up-to-date',
      modelKey: activeModel.modelKey,
      table: activeModel.wordSources.size > 0 ? (activeModel.winSources.size > 0 ? 'both' : 'echo_word_vectors') : 'echo_word_windows',
      sampledNodes: 0,
      sourcesCount: activeModel.allSources.length,
      edgesUpserted: 0,
      crossPlatformEdges: 0,
      threshold,
      topK,
      interrupted: false,
      watermark: sigAcc,
      ms: Date.now() - t0,
    };
  }

  const hasContentClass = columnExists(metaDb, 'echo_words', 'content_class');
  const dialogueFilter = hasContentClass ? " AND (w.content_class IS NULL OR w.content_class = 'dialogue')" : '';
  const dim = activeModel.dim;
  const preferWindows = opts.preferWindows === true;

  // 跨源均衡分配采样预算（防止大源淹没小源，保证 DSH ⇄ Antigravity 充分连通）
  const sources = activeModel.allSources;
  const baseQuota = Math.max(1, Math.floor(maxSemanticNodes / sources.length));
  const samples = []; // { sid, nodeId, wordOrd, session, seq, tMs, vec: Float32Array }
  const seenKeys = new Set();
  const tablesUsed = new Set();

  let remainingExtra = maxSemanticNodes - baseQuota * sources.length;

  for (const sid of sources) {
    const quota = baseQuota + (remainingExtra > 0 ? 1 : 0);
    if (remainingExtra > 0) remainingExtra -= 1;

    const hasWord = (activeModel.wordSources.get(sid)?.count || 0) > 0;
    const hasWin = (activeModel.winSources.get(sid)?.count || 0) > 0;
    const useWin = (preferWindows && hasWin) || (!hasWord && hasWin);
    const loadedBefore = samples.length;

    if (!useWin && hasWord) {
      tablesUsed.add('echo_word_vectors');
      // 按时间倒序采样最新核心词节点（限制到 quota * 2 再按会话均匀截断）
      const rows = metaDb.prepare(
        'SELECT v.word_ord, v.vector_dimension, v.vector_blob, w.session, w.seq, w.t' +
        ' FROM echo_word_vectors v' +
        ' JOIN echo_words w ON w.echo_source_id = v.echo_source_id AND w.word_ord = v.word_ord' +
        ' WHERE v.echo_source_id = ? AND v.model_key = ?' + dialogueFilter +
        ' ORDER BY w.t DESC, v.word_ord DESC LIMIT ?'
      ).all(sid, activeModel.modelKey, quota);

      for (const r of rows) {
        if (Number(r.vector_dimension) !== dim) continue;
        const vec = decodeNormalizedFloat32(r.vector_blob, dim);
        if (!vec) continue;
        const nid = 'w:' + Number(r.word_ord);
        const k = sid + '\u0000' + nid;
        if (seenKeys.has(k)) continue;
        seenKeys.add(k);
        samples.push({
          sid,
          nodeId: nid,
          wordOrd: Number(r.word_ord),
          session: String(r.session || ''),
          seq: Number(r.seq || 0),
          tMs: Date.parse(r.t) || 0,
          vec,
        });
      }
    } else if (hasWin) {
      tablesUsed.add('echo_word_windows');
      // 对每个 word_ord 取代表窗口（window_ord = 0 优先，避免单长词占满配额）
      const rows = metaDb.prepare(
        'SELECT vw.word_ord, vw.window_ord, vw.vector_dimension, vw.vector_blob, w.session, w.seq, w.t' +
        ' FROM echo_word_windows vw' +
        ' JOIN echo_words w ON w.echo_source_id = vw.echo_source_id AND w.word_ord = vw.word_ord' +
        ' WHERE vw.echo_source_id = ? AND vw.model_key = ? AND vw.window_ord = 0' + dialogueFilter +
        ' ORDER BY w.t DESC, vw.word_ord DESC LIMIT ?'
      ).all(sid, activeModel.modelKey, quota);

      const fallbackRows = rows.length > 0 ? rows : metaDb.prepare(
        'SELECT vw.word_ord, vw.window_ord, vw.vector_dimension, vw.vector_blob, w.session, w.seq, w.t' +
        ' FROM echo_word_windows vw' +
        ' JOIN echo_words w ON w.echo_source_id = vw.echo_source_id AND w.word_ord = vw.word_ord' +
        ' WHERE vw.echo_source_id = ? AND vw.model_key = ?' + dialogueFilter +
        ' ORDER BY w.t DESC, vw.word_ord DESC, vw.window_ord ASC LIMIT ?'
      ).all(sid, activeModel.modelKey, quota * 2);

      for (const r of fallbackRows) {
        if (samples.length - loadedBefore >= quota) break;
        if (Number(r.vector_dimension) !== dim) continue;
        const nid = 'w:' + Number(r.word_ord);
        const k = sid + '\u0000' + nid;
        if (seenKeys.has(k)) continue;
        const vec = decodeNormalizedFloat32(r.vector_blob, dim);
        if (!vec) continue;
        seenKeys.add(k);
        samples.push({
          sid,
          nodeId: nid,
          wordOrd: Number(r.word_ord),
          session: String(r.session || ''),
          seq: Number(r.seq || 0),
          tMs: Date.parse(r.t) || 0,
          vec,
        });
      }
    }
    const used = samples.length - loadedBefore;
    if (used < quota) remainingExtra += (quota - used);
  }

  const n = samples.length;
  if (n < 2) {
    return {
      skipped: true,
      reason: 'insufficient-vectors',
      modelKey: activeModel.modelKey,
      table: Array.from(tablesUsed).join('+') || null,
      sampledNodes: n,
      sourcesCount: sources.length,
      edgesUpserted: 0,
      crossPlatformEdges: 0,
      threshold,
      topK,
      interrupted: false,
      ms: Date.now() - t0,
    };
  }

  // 紧凑扁平矩阵，减少 GC 与缓存失配
  const flat = new Float32Array(n * dim);
  for (let i = 0; i < n; i += 1) {
    flat.set(samples[i].vec, i * dim);
    samples[i].vec = null;
  }

  // 每个节点保留 Top-K（优先跨平台配对，再补同平台跨会话配对；边权严格记录真实余弦相似度）
  const topByNode = Array.from({ length: n }, () => []);
  const pushTopK = (idx, otherIdx, sim, isCrossPlatform) => {
    const arr = topByNode[idx];
    const rankScore = sim + (isCrossPlatform ? 0.04 : 0);
    if (arr.length === topK && arr[arr.length - 1].rankScore >= rankScore) return;
    let pos = arr.length;
    while (pos > 0 && arr[pos - 1].rankScore < rankScore) pos -= 1;
    arr.splice(pos, 0, { otherIdx, sim, isCrossPlatform, rankScore });
    if (arr.length > topK) arr.pop();
  };

  let interrupted = false;

  // 第一阶段：优先扫描不同 echo_source_id 之间的跨平台配对（DSH ⇄ Antigravity 优先建成）
  const indicesBySid = new Map();
  for (let i = 0; i < n; i += 1) {
    const s = samples[i].sid;
    if (!indicesBySid.has(s)) indicesBySid.set(s, []);
    indicesBySid.get(s).push(i);
  }
  const sidKeys = Array.from(indicesBySid.keys());
  let ops = 0;

  outerCross:
  for (let a = 0; a < sidKeys.length; a += 1) {
    const listA = indicesBySid.get(sidKeys[a]);
    for (let b = a + 1; b < sidKeys.length; b += 1) {
      const listB = indicesBySid.get(sidKeys[b]);
      for (let ii = 0; ii < listA.length; ii += 1) {
        const i = listA[ii];
        const offI = i * dim;
        if ((++ops & 31) === 0 && Date.now() > deadline) { interrupted = true; break outerCross; }
        for (let jj = 0; jj < listB.length; jj += 1) {
          const j = listB[jj];
          const offJ = j * dim;
          let dot = 0;
          for (let d = 0; d < dim; d += 1) dot += flat[offI + d] * flat[offJ + d];
          if (dot >= threshold) {
            const sim = Math.min(1.0, dot);
            pushTopK(i, j, sim, true);
            pushTopK(j, i, sim, true);
          }
        }
      }
    }
  }

  // 第二阶段：同平台跨会话语义桥
  if (!interrupted) {
    outerSame:
    for (const s of sidKeys) {
      const list = indicesBySid.get(s);
      for (let ii = 0; ii < list.length; ii += 1) {
        const i = list[ii];
        const offI = i * dim;
        const sessI = samples[i].session;
        if ((++ops & 31) === 0 && Date.now() > deadline) { interrupted = true; break outerSame; }
        for (let jj = ii + 1; jj < list.length; jj += 1) {
          const j = list[jj];
          if (samples[j].session === sessI) continue;
          const offJ = j * dim;
          let dot = 0;
          for (let d = 0; d < dim; d += 1) dot += flat[offI + d] * flat[offJ + d];
          if (dot >= threshold) {
            const sim = Math.min(1.0, dot);
            pushTopK(i, j, sim, false);
            pushTopK(j, i, sim, false);
          }
        }
      }
    }
  }

  // 合并双向边（去重无向对 + 单节点最大度数硬顶防超级枢纽，双向写入 ge）
  const maxNodeDegree = Number.isFinite(Number(opts.maxNodeDegree)) && Number(opts.maxNodeDegree) > 0
    ? Math.max(1, Math.floor(Number(opts.maxNodeDegree)))
    : DEFAULT_MAX_NODE_DEGREE;
  const candidatePairs = [];
  const pairDedup = new Map();

  for (let i = 0; i < n; i += 1) {
    for (const hit of topByNode[i]) {
      const j = hit.otherIdx;
      const lo = i < j ? i : j;
      const hi = i < j ? j : i;
      const pk = lo + '|' + hi;
      const prev = pairDedup.get(pk);
      if (!prev || hit.sim > prev.sim) {
        const rec = { lo, hi, sim: hit.sim, rankScore: hit.rankScore };
        pairDedup.set(pk, rec);
        if (!prev) candidatePairs.push(rec);
        else { prev.sim = hit.sim; prev.rankScore = hit.rankScore; }
      }
    }
  }
  candidatePairs.sort((a, b) => (b.sim - a.sim) || (b.rankScore - a.rankScore));

  const plannedEdges = [];
  const touchedIndices = new Set();
  const degreeCount = new Map();
  let crossPlatformEdges = 0;

  for (const pair of candidatePairs) {
    const { lo, hi, sim } = pair;
    const degLo = degreeCount.get(lo) || 0;
    const degHi = degreeCount.get(hi) || 0;
    if (degLo >= maxNodeDegree || degHi >= maxNodeDegree) continue;
    degreeCount.set(lo, degLo + 1);
    degreeCount.set(hi, degHi + 1);
    const A = samples[lo];
    const B = samples[hi];
    touchedIndices.add(lo);
    touchedIndices.add(hi);
    if (A.sid !== B.sid) crossPlatformEdges += 2;
    plannedEdges.push({
      srcSid: A.sid,
      srcNodeId: A.nodeId,
      dstSid: B.sid,
      dstNodeId: B.nodeId,
      weight: round4(sim),
    });
  }

  if (!dryRun && graphDb) {
    ensureGraphSchema(graphDb);
    const { ensureNodeIgnore, upsertEdge } = makeGraphWriteStmts(graphDb);
    graphDb.exec('BEGIN IMMEDIATE');
    try {
      for (const idx of touchedIndices) {
        const s = samples[idx];
        ensureNodeIgnore.run(s.sid, s.nodeId, 'word', s.session, s.seq, s.tMs);
      }
      for (const e of plannedEdges) {
        upsertBidirectionalEdge(upsertEdge, e.srcSid, e.srcNodeId, e.dstSid, e.dstNodeId, 'semantic_bridge', e.weight);
      }
      if (!interrupted) writeGstate(graphDb, 'semantic_bridge_sig', sigAcc);
      graphDb.exec('COMMIT');
    } catch (err) {
      try { graphDb.exec('ROLLBACK'); } catch {}
      throw err;
    }
  }

  return {
    skipped: false,
    modelKey: activeModel.modelKey,
    table: Array.from(tablesUsed).join('+') || null,
    sampledNodes: n,
    sourcesCount: sources.length,
    edgesUpserted: plannedEdges.length * 2,
    undirectedPairs: plannedEdges.length,
    crossPlatformEdges,
    threshold,
    topK,
    interrupted,
    watermark: interrupted ? prevSig : sigAcc,
    ms: Date.now() - t0,
  };
}

/**
 * ③ co_entity 边（强实体共现桥）增量构建器。
 */
export function buildCoEntityEdges(metaDb, graphDb, opts = {}) {
  const t0 = Date.now();
  const dryRun = Boolean(opts.dryRun);
  const forceRebuild = Boolean(opts.forceRebuild);
  const maxNodes = Number.isFinite(Number(opts.maxCoEntityNodes)) && Number(opts.maxCoEntityNodes) > 0
    ? Math.max(2, Math.min(30000, Math.floor(Number(opts.maxCoEntityNodes))))
    : DEFAULT_MAX_CO_ENTITY_NODES;
  const minShared = Number.isFinite(Number(opts.coEntityMinShared)) && Number(opts.coEntityMinShared) > 0
    ? Math.max(2, Math.floor(Number(opts.coEntityMinShared)))
    : DEFAULT_CO_ENTITY_MIN_SHARED;
  const topK = Number.isFinite(Number(opts.coEntityTopK)) && Number(opts.coEntityTopK) > 0
    ? Math.max(1, Math.min(20, Math.floor(Number(opts.coEntityTopK))))
    : DEFAULT_CO_ENTITY_TOP_K;
  const weight = Number.isFinite(Number(opts.coEntityWeight)) ? Number(opts.coEntityWeight) : DEFAULT_CO_ENTITY_WEIGHT;

  const hasWords = tableExists(metaDb, 'echo_words');
  const hasSummaries = tableExists(metaDb, 'echo_summaries');
  if (!metaDb || (!hasWords && !hasSummaries)) {
    return {
      skipped: true,
      reason: 'no-echo-tables',
      scannedNodes: 0,
      uniqueEntities: 0,
      keptEntities: 0,
      droppedHubEntities: 0,
      edgesUpserted: 0,
      crossPlatformEdges: 0,
      minShared,
      weight,
      ms: Date.now() - t0,
    };
  }

  let wCount = 0;
  let sCount = 0;
  if (hasWords) {
    try { wCount = Number(metaDb.prepare('SELECT COUNT(*) AS n FROM echo_words').get().n) || 0; } catch {}
  }
  if (hasSummaries) {
    try { sCount = Number(metaDb.prepare('SELECT COUNT(*) AS n FROM echo_summaries').get().n) || 0; } catch {}
  }
  const sig = (wCount * 131 + sCount * 17) % 2147483000;
  const prevSig = forceRebuild ? 0 : readGstate(graphDb, 'co_entity_sig');
  if (!forceRebuild && prevSig === sig && sig > 0) {
    return {
      skipped: true,
      reason: 'up-to-date',
      scannedNodes: 0,
      uniqueEntities: 0,
      keptEntities: 0,
      droppedHubEntities: 0,
      edgesUpserted: 0,
      crossPlatformEdges: 0,
      minShared,
      weight,
      watermark: sig,
      ms: Date.now() - t0,
    };
  }

  const docs = [];
  const docByKey = new Map();
  const addDoc = (doc) => {
    const k = doc.sid + '\u0000' + doc.nodeId;
    if (docByKey.has(k)) return;
    doc.key = k;
    doc.idx = docs.length;
    docByKey.set(k, doc);
    docs.push(doc);
  };

  // 1. 优先全量采入压缩摘要（信息密度最高）
  if (hasSummaries) {
    try {
      const sRows = metaDb.prepare(
        "SELECT echo_source_id AS sid, cmp_id, session, t, summary FROM echo_summaries WHERE status = 'active' ORDER BY t DESC LIMIT ?"
      ).all(Math.floor(maxNodes * 0.4));
      for (const r of sRows) {
        addDoc({
          sid: String(r.sid),
          nodeId: 's:' + String(r.cmp_id),
          kind: 'summary',
          session: String(r.session || ''),
          seq: 0,
          tMs: Date.parse(r.t) || 0,
          text: String(r.summary || ''),
        });
      }
    } catch {}
  }

  // 2. 跨来源均衡采入词节点（跳过注入块）
  if (hasWords && docs.length < maxNodes) {
    const remaining = maxNodes - docs.length;
    const hasContentClass = columnExists(metaDb, 'echo_words', 'content_class');
    const dialogueWhere = hasContentClass ? " AND (content_class IS NULL OR content_class = 'dialogue')" : '';
    let sids = [];
    try {
      sids = metaDb.prepare('SELECT DISTINCT echo_source_id AS sid FROM echo_words').all().map((r) => String(r.sid));
    } catch {}
    if (sids.length > 0) {
      let extra = remaining % sids.length;
      const baseQ = Math.floor(remaining / sids.length);
      for (const sid of sids) {
        const quota = baseQ + (extra > 0 ? 1 : 0);
        if (extra > 0) extra -= 1;
        if (quota <= 0) continue;
        try {
          const wRows = metaDb.prepare(
            'SELECT word_ord, session, seq, t, text FROM echo_words WHERE echo_source_id = ?' +
            dialogueWhere + ' ORDER BY t DESC, word_ord DESC LIMIT ?'
          ).all(sid, quota);
          for (const r of wRows) {
            const txt = String(r.text || '');
            if (classifyEchoWordContent({ text: txt, role: 'user' }) === 'injection') continue;
            addDoc({
              sid,
              nodeId: 'w:' + Number(r.word_ord),
              kind: 'word',
              session: String(r.session || ''),
              seq: Number(r.seq || 0),
              tMs: Date.parse(r.t) || 0,
              text: txt,
            });
          }
        } catch {}
      }
    }
  }

  if (docs.length < 2) {
    return {
      skipped: true,
      reason: 'insufficient-nodes',
      scannedNodes: docs.length,
      uniqueEntities: 0,
      keptEntities: 0,
      droppedHubEntities: 0,
      edgesUpserted: 0,
      crossPlatformEdges: 0,
      minShared,
      weight,
      ms: Date.now() - t0,
    };
  }

  // 3. 强工程实体倒排表 + 高频枢纽过滤（防枢纽爆炸）
  const postings = new Map(); // entity -> number[] (doc idx)
  for (const d of docs) {
    const ents = extractStrongEntities(d.text, { maxEntities: 24 });
    d.text = ''; // 及时释放原文引用
    if (ents.length < minShared) continue;
    for (const ent of ents) {
      let list = postings.get(ent);
      if (!list) {
        list = [];
        postings.set(ent, list);
      }
      list.push(d.idx);
    }
  }

  // 自适应文档频率上限：大库收紧至 <= 40 且 <= 8% 文档数，防止高频通用词造成 O(N^2) 枢纽爆炸；
  // 小测试库（< 50 文档）使用可配上限 opts.coEntityMaxDf，避免误杀合法共现实体。
  const autoMaxDf = docs.length >= 60
    ? Math.min(40, Math.max(8, Math.floor(docs.length * 0.08)))
    : Math.max(4, Math.floor(docs.length * 0.75));
  const maxDf = Number.isFinite(Number(opts.coEntityMaxDf)) && Number(opts.coEntityMaxDf) >= 2
    ? Math.floor(Number(opts.coEntityMaxDf))
    : autoMaxDf;

  let keptEntities = 0;
  let droppedHubEntities = 0;
  const pairShared = new Map(); // "lo|hi" -> sharedCount

  for (const [, list] of postings) {
    if (list.length < 2) continue;
    if (list.length > maxDf) {
      droppedHubEntities += 1;
      continue;
    }
    keptEntities += 1;
    for (let i = 0; i < list.length; i += 1) {
      const idxA = list[i];
      const docA = docs[idxA];
      for (let j = i + 1; j < list.length; j += 1) {
        const idxB = list[j];
        const docB = docs[idxB];
        // 仅跨会话（或跨平台）建桥
        if (docA.sid === docB.sid && docA.session === docB.session) continue;
        const lo = idxA < idxB ? idxA : idxB;
        const hi = idxA < idxB ? idxB : idxA;
        const pk = lo + '|' + hi;
        pairShared.set(pk, (pairShared.get(pk) || 0) + 1);
      }
    }
  }

  // 每个节点仅保留 Top-K 个跨会话共现邻居（优先跨平台与共享实体数多者）
  const topByDoc = Array.from({ length: docs.length }, () => []);
  const pushCoTopK = (idx, otherIdx, shared, isCrossPlatform) => {
    const arr = topByDoc[idx];
    const rank = shared * 10 + (isCrossPlatform ? 3 : 0);
    if (arr.length === topK && arr[arr.length - 1].rank >= rank) return;
    let pos = arr.length;
    while (pos > 0 && arr[pos - 1].rank < rank) pos -= 1;
    arr.splice(pos, 0, { otherIdx, shared, isCrossPlatform, rank });
    if (arr.length > topK) arr.pop();
  };

  for (const [pk, shared] of pairShared) {
    if (shared < minShared) continue;
    const sep = pk.indexOf('|');
    const a = Number(pk.slice(0, sep));
    const b = Number(pk.slice(sep + 1));
    const xplat = docs[a].sid !== docs[b].sid;
    pushCoTopK(a, b, shared, xplat);
    pushCoTopK(b, a, shared, xplat);
  }

  const maxNodeDegree = Number.isFinite(Number(opts.maxNodeDegree)) && Number(opts.maxNodeDegree) > 0
    ? Math.max(1, Math.floor(Number(opts.maxNodeDegree)))
    : DEFAULT_MAX_NODE_DEGREE;
  const candidatePairs = [];
  const emittedPairs = new Map();

  for (let i = 0; i < docs.length; i += 1) {
    for (const h of topByDoc[i]) {
      const lo = i < h.otherIdx ? i : h.otherIdx;
      const hi = i < h.otherIdx ? h.otherIdx : i;
      const pk = lo + '|' + hi;
      const prev = emittedPairs.get(pk);
      if (!prev || h.rank > prev.rank) {
        const rec = { lo, hi, rank: h.rank, shared: h.shared };
        emittedPairs.set(pk, rec);
        if (!prev) candidatePairs.push(rec);
        else { prev.rank = h.rank; prev.shared = h.shared; }
      }
    }
  }
  candidatePairs.sort((a, b) => (b.rank - a.rank) || (b.shared - a.shared));

  const plannedEdges = [];
  const touchedDocs = new Set();
  const degreeCount = new Map();
  let crossPlatformEdges = 0;

  for (const pair of candidatePairs) {
    const { lo, hi } = pair;
    const degLo = degreeCount.get(lo) || 0;
    const degHi = degreeCount.get(hi) || 0;
    if (degLo >= maxNodeDegree || degHi >= maxNodeDegree) continue;
    degreeCount.set(lo, degLo + 1);
    degreeCount.set(hi, degHi + 1);
    const A = docs[lo];
    const B = docs[hi];
    touchedDocs.add(lo);
    touchedDocs.add(hi);
    if (A.sid !== B.sid) crossPlatformEdges += 2;
    plannedEdges.push({
      srcSid: A.sid,
      srcNodeId: A.nodeId,
      dstSid: B.sid,
      dstNodeId: B.nodeId,
      weight: round4(weight),
    });
  }

  if (!dryRun && graphDb) {
    ensureGraphSchema(graphDb);
    const { ensureNodeIgnore, upsertEdge } = makeGraphWriteStmts(graphDb);
    graphDb.exec('BEGIN IMMEDIATE');
    try {
      for (const idx of touchedDocs) {
        const d = docs[idx];
        ensureNodeIgnore.run(d.sid, d.nodeId, d.kind, d.session, d.seq, d.tMs);
      }
      for (const e of plannedEdges) {
        upsertBidirectionalEdge(upsertEdge, e.srcSid, e.srcNodeId, e.dstSid, e.dstNodeId, 'co_entity', e.weight);
      }
      writeGstate(graphDb, 'co_entity_sig', sig);
      graphDb.exec('COMMIT');
    } catch (err) {
      try { graphDb.exec('ROLLBACK'); } catch {}
      throw err;
    }
  }

  return {
    skipped: false,
    scannedNodes: docs.length,
    uniqueEntities: postings.size,
    keptEntities,
    droppedHubEntities,
    maxDf,
    edgesUpserted: plannedEdges.length * 2,
    undirectedPairs: plannedEdges.length,
    crossPlatformEdges,
    minShared,
    weight: round4(weight),
    watermark: sig,
    ms: Date.now() - t0,
  };
}

/**
 * 统一三类跨会话 / 跨平台拓扑桥边增量构建入口。
 *
 * @param {object} metaDb   只读 meta.sqlite 连接句柄
 * @param {object} graphDb  echo-graph.db 连接句柄（dryRun/readonly 仅只读）
 * @param {object} [opts]   { dryRun, readonly, maxSemanticNodes, semanticThreshold, semanticTopK,
 *                            maxCoEntityNodes, forceRebuild, enableMo, enableSemantic, enableCoEntity, maxWallMs }
 */
export function buildEchoGraphBridges(metaDb, graphDb, opts = {}) {
  const t0 = Date.now();
  const o = opts && typeof opts === 'object' ? opts : {};
  const dryRun = Boolean(o.dryRun);
  const readonly = Boolean(o.readonly);

  if (readonly && !dryRun) {
    return {
      ok: false,
      code: 'SOUL_READONLY',
      readonly: true,
      dryRun: false,
      written: false,
      error: '只读模式下禁止写入 echo-graph.db 拓扑桥边（0 写盘）',
      ms: Date.now() - t0,
    };
  }

  if (!metaDb || typeof metaDb.prepare !== 'function') {
    return {
      ok: false,
      code: 'META_DB_UNAVAILABLE',
      readonly,
      dryRun,
      written: false,
      error: 'metaDb 不可用，无法构建跨平台图记忆桥边',
      ms: Date.now() - t0,
    };
  }

  if (!dryRun && (!graphDb || typeof graphDb.prepare !== 'function')) {
    return {
      ok: false,
      code: 'GRAPH_DB_UNAVAILABLE',
      readonly,
      dryRun,
      written: false,
      error: 'graphDb 不可用，无法写入图记忆桥边',
      ms: Date.now() - t0,
    };
  }

  const effectiveDryRun = dryRun || readonly;
  const subOpts = Object.assign({}, o, { dryRun: effectiveDryRun });

  const moAnchor = o.enableMo === false
    ? { skipped: true, reason: 'disabled', processedRows: 0, nodesUpserted: 0, edgesUpserted: 0, crossPlatformEdges: 0, ms: 0 }
    : buildMoAnchorEdges(metaDb, graphDb, subOpts);

  const semanticBridge = o.enableSemantic === false
    ? { skipped: true, reason: 'disabled', sampledNodes: 0, sourcesCount: 0, edgesUpserted: 0, crossPlatformEdges: 0, interrupted: false, ms: 0 }
    : buildSemanticBridgeEdges(metaDb, graphDb, subOpts);

  const coEntity = o.enableCoEntity === false
    ? { skipped: true, reason: 'disabled', scannedNodes: 0, uniqueEntities: 0, keptEntities: 0, droppedHubEntities: 0, edgesUpserted: 0, crossPlatformEdges: 0, ms: 0 }
    : buildCoEntityEdges(metaDb, graphDb, subOpts);

  const nodesUpserted = (moAnchor.nodesUpserted || 0);
  const edgesUpserted = (moAnchor.edgesUpserted || 0) + (semanticBridge.edgesUpserted || 0) + (coEntity.edgesUpserted || 0);
  const crossPlatformEdges = (moAnchor.crossPlatformEdges || 0) + (semanticBridge.crossPlatformEdges || 0) + (coEntity.crossPlatformEdges || 0);

  return {
    ok: true,
    dryRun: effectiveDryRun,
    readonly,
    written: !effectiveDryRun,
    interrupted: Boolean(semanticBridge.interrupted),
    moAnchor,
    semanticBridge,
    coEntity,
    totals: {
      nodesUpserted,
      edgesUpserted,
      crossPlatformEdges,
    },
    ms: Date.now() - t0,
  };
}

/**
 * 文件路径快捷封装：全部 SQLite 打开严格经 src/db/engine.mjs 单入口执行。
 */
export function enrichEchoGraphFiles({ metaDbPath, graphDbPath, ...opts } = {}) {
  const dryRun = Boolean(opts.dryRun);
  const readonly = Boolean(opts.readonly);
  if (readonly && !dryRun) {
    return {
      ok: false,
      code: 'SOUL_READONLY',
      readonly: true,
      dryRun: false,
      written: false,
      error: '只读模式下禁止写入 echo-graph.db 拓扑桥边（0 写盘）',
    };
  }
  if (!metaDbPath || !fs.existsSync(metaDbPath)) {
    return { ok: false, code: 'ECHO_INDEX_MISSING', written: false, error: 'meta.sqlite 不存在' };
  }

  let metaDb = null;
  let graphDb = null;
  try {
    metaDb = openDatabase(metaDbPath, { readOnly: true });
    configureConnection(metaDb, { readOnly: true, timeoutMs: 5000 });

    const graphReadOnly = dryRun || readonly;
    if (graphReadOnly) {
      if (graphDbPath && fs.existsSync(graphDbPath)) {
        graphDb = openDatabase(graphDbPath, { readOnly: true });
        configureConnection(graphDb, { readOnly: true, timeoutMs: 5000 });
      }
    } else {
      if (!graphDbPath) {
        return { ok: false, code: 'GRAPH_PATH_MISSING', written: false, error: '缺少 graphDbPath' };
      }
      fs.mkdirSync(path.dirname(path.resolve(graphDbPath)), { recursive: true });
      graphDb = openDatabase(graphDbPath, { readOnly: false });
      configureConnection(graphDb, { readOnly: false, timeoutMs: 15000 });
    }

    return buildEchoGraphBridges(metaDb, graphDb, opts);
  } finally {
    try { if (graphDb) graphDb.close(); } catch {}
    try { if (metaDb) metaDb.close(); } catch {}
  }
}
