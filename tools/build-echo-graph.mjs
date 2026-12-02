#!/usr/bin/env node
/**
 * 建 ECHO 图记忆库（独立小库，不碰主库的锁）。
 *
 * 为什么单独开库（2026-12-02 实测教训）：
 *   主库 meta.sqlite 是 12 GB 的**活库** —— v3 的 echo-mcp / echo-svc 两个常驻服务
 *   一直在往里写。在图主库上做任何批量写，都直接撞 `database is locked`：
 *   实测删 120 万条边、建 120 万条边，全部失败。
 *   图是**索引层**，索引层不该跟数据层抢锁。开一个几十 MB 的小库，
 *   主库只读打开，两边互不相干。
 *
 * 用法：
 *   node tools/build-echo-graph.mjs --db <meta.sqlite> --graph <echo-graph.db> [--rebuild]
 */
import fs from 'node:fs';
import path from 'node:path';
import { openMetaStore } from '../src/db/index.mjs';
import { loadConfig } from '../src/config.mjs';
import { resolveMetaDbPath } from '../src/db/meta-path.mjs';

function arg(name, dflt) {
  const i = process.argv.indexOf('--' + name);
  return i >= 0 && process.argv[i + 1] ? process.argv[i + 1] : dflt;
}
function flag(name) { return process.argv.includes('--' + name); }

// ★ 2026-12-02 复核修：默认值以前是隐私清理留下的占位符 '<SoulWorkspace>/00-记忆库/…'（非法路径）。
//   现在与 core 同一个口径：主库 = resolveMetaDbPath(config)，图库 = 主库旁边的 echo-graph.db
//   （mcp-tools.mjs 的 soul_graph 与 core-entry 的 echoLive 都这样找它）。
const defaultMeta = (() => { try { return resolveMetaDbPath(loadConfig()); } catch { return ''; } })();
const metaPath = arg('db', defaultMeta);
const graphPath = arg('graph', process.env.SOUL_ECHO_GRAPH || (metaPath ? path.join(path.dirname(metaPath), 'echo-graph.db') : ''));
if (!metaPath || !graphPath) { console.error('用法：node tools/build-echo-graph.mjs [--db <meta.sqlite>] [--graph <echo-graph.db>] [--rebuild]'); process.exit(2); }
const rebuild = flag('rebuild');

if (!fs.existsSync(metaPath)) { console.error('meta db missing: ' + metaPath); process.exit(2); }
if (rebuild && fs.existsSync(graphPath)) { fs.rmSync(graphPath, { force: true }); }

fs.mkdirSync(path.dirname(graphPath), { recursive: true });

// 主库：**只读**打开，绝不写
const meta = await openMetaStore({ path: metaPath, mode: 'readonly' });
const src = meta.db;

// 图库：独立读写
const graph = await openMetaStore({ path: graphPath, mode: 'readwrite' });
const g = graph.db;
g.exec('PRAGMA journal_mode = WAL');
g.exec('PRAGMA synchronous = NORMAL');

g.exec([
  'CREATE TABLE IF NOT EXISTS gn (',
  '  sid TEXT NOT NULL, node_id TEXT NOT NULL, kind TEXT NOT NULL,',
  '  session TEXT NOT NULL, seq INTEGER NOT NULL DEFAULT 0,',
  '  t_ms INTEGER NOT NULL DEFAULT 0, calls INTEGER NOT NULL DEFAULT 0,',
  '  PRIMARY KEY (sid, node_id)) WITHOUT ROWID'
].join(' '));
g.exec('CREATE INDEX IF NOT EXISTS gn_sess ON gn (sid, session, seq)');
g.exec('CREATE INDEX IF NOT EXISTS gn_time ON gn (sid, t_ms DESC)');

g.exec([
  'CREATE TABLE IF NOT EXISTS ge (',
  '  sid TEXT NOT NULL, src TEXT NOT NULL, dst TEXT NOT NULL,',
  '  kind TEXT NOT NULL, weight REAL NOT NULL DEFAULT 1.0,',
  '  PRIMARY KEY (sid, src, dst, kind)) WITHOUT ROWID'
].join(' '));
g.exec('CREATE INDEX IF NOT EXISTS ge_src ON ge (sid, src)');

g.exec('CREATE TABLE IF NOT EXISTS gstate (k TEXT PRIMARY KEY, v INTEGER NOT NULL) WITHOUT ROWID');

const marks = {};
const t0 = Date.now();

// ① 词节点
let t = Date.now();
const wMax = Number(src.prepare('select max(rowid) m from echo_words').get().m) || 0;
const insNode = g.prepare('insert or replace into gn (sid, node_id, kind, session, seq, t_ms, calls) values (?,?,?,?,?,?,0)');
g.exec('BEGIN');
for (const w of src.prepare("select echo_source_id sid, word_ord, session, seq, t, text from echo_words").iterate()) {
  insNode.run(w.sid, 'w:' + w.word_ord, 'word', w.session, w.seq, Date.parse(w.t) || 0);
}
g.exec('COMMIT');
marks.wordNodes = { n: Number(g.prepare("select count(*) n from gn where kind='word'").get().n), ms: Date.now() - t };

// ② 摘要节点
t = Date.now();
g.exec('BEGIN');
for (const s of src.prepare('select echo_source_id sid, cmp_id, session, t from echo_summaries').iterate()) {
  insNode.run(s.sid, 's:' + s.cmp_id, 'summary', s.session, 0, Date.parse(s.t) || 0);
}
g.exec('COMMIT');
marks.summaryNodes = { n: Number(g.prepare("select count(*) n from gn where kind='summary'").get().n), ms: Date.now() - t };

// ③ 相邻边（同会话 seq 相邻）
t = Date.now();
const insEdge = g.prepare('insert or replace into ge (sid, src, dst, kind, weight) values (?,?,?,?,?)');
g.exec('BEGIN');
let prevSid = null, prevSess = null, prevNode = null, nAdj = 0;
for (const w of src.prepare('select echo_source_id sid, session, word_ord, seq from echo_words order by echo_source_id, session, seq, word_ord').iterate()) {
  if (w.sid === prevSid && w.session === prevSess && prevNode) {
    insEdge.run(w.sid, prevNode, 'w:' + w.word_ord, 'adjacent', 1.0);
    nAdj++;
  }
  prevSid = w.sid; prevSess = w.session; prevNode = 'w:' + w.word_ord;
}
g.exec('COMMIT');
marks.adjacent = { n: nAdj, ms: Date.now() - t };

// ④ 块链边（同会话相邻摘要块）
t = Date.now();
g.exec('BEGIN');
let prevSid2 = null, prevSess2 = null, prevCmp = null, nBlk = 0;
for (const s of src.prepare('select echo_source_id sid, session, cmp_id, t, ord from echo_summaries order by echo_source_id, session, t, ord').iterate()) {
  if (s.sid === prevSid2 && s.session === prevSess2 && prevCmp) {
    insEdge.run(s.sid, 's:' + prevCmp, 's:' + s.cmp_id, 'block_chain', 1.0);
    nBlk++;
  }
  prevSid2 = s.sid; prevSess2 = s.session; prevCmp = s.cmp_id;
}
g.exec('COMMIT');
marks.blockChain = { n: nBlk, ms: Date.now() - t };

g.prepare('insert or replace into gstate (k, v) values (?, ?)').run('word_rowid', wMax);

const size = fs.existsSync(graphPath) ? fs.statSync(graphPath).size : 0;
console.log(JSON.stringify({ ok: true, graph: graphPath, sizeMB: Number((size / 1048576).toFixed(1)), marks, totalMs: Date.now() - t0 }, null, 2));
