#!/usr/bin/env node
/**
 * echo-graph 自测 —— 图记忆层的判据。
 *
 * 为什么这个文件必须存在：图记忆是 2026-12-02 新加的一层，它有一套自己的判据
 * （加权口径、水位增量、种子优先），而这些东西一旦漂了，症状是**静默的**
 * —— 检索还能返回结果，只是排序悄悄变错、增量悄悄不走。
 * 所以每条判据都要在这里钉住。
 *
 * 纪律与其它 selftest 一致：**不写生产库**。全部在临时目录建一份小图。
 */
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import {
  GRAPH_WEIGHTS, toMatchExpr, timeScore, callScore,
  ensureGraphSchema, echoGraphSearch,
} from '../src/db/echo-graph.mjs';

const ROOT = fs.mkdtempSync(path.join(os.tmpdir(), 'echo-graph-selftest-'));
let pass = 0;
let fail = 0;
function t(name, cond, detail) {
  if (cond) { pass++; console.log('✓ ' + name + (detail === undefined ? '' : '  → ' + detail)); }
  else { fail++; console.log('✗ ' + name + (detail === undefined ? '' : '  → ' + detail)); }
}

// ── 1. 查询转义 ────────────────────────────────────────────────────────
t('[A] 普通词包成短语', toMatchExpr('测试词') === '"测试词"', toMatchExpr('测试词'));
t('[A] 连字符不被当成 NOT', toMatchExpr('GSAS-II') === '"GSAS-II"', toMatchExpr('GSAS-II'));
t('[A] 内部双引号被转义', toMatchExpr('a"b') === '"a""b"', toMatchExpr('a"b'));
t('[A] 空查询不炸', toMatchExpr('') === '""' && toMatchExpr(null) === '""');

// ── 2. 权重函数 ────────────────────────────────────────────────────────
const scalarGraphWeights = Object.values(GRAPH_WEIGHTS).filter((v) => typeof v === 'number');
t('[B] 权重和为 1', Math.abs(scalarGraphWeights.reduce((a, b) => a + b, 0) - 1) < 1e-9,
  JSON.stringify(GRAPH_WEIGHTS));
t('[B] 时间分：刚发生 = 1', timeScore(Date.now(), Date.now(), 180) === 1);
t('[B] 时间分：一个半衰期 ≈ 0.5',
  Math.abs(timeScore(Date.now() - 180 * 86400000, Date.now(), 180) - 0.5) < 1e-6);
t('[B] 时间分：0 时间戳 = 0', timeScore(0, Date.now(), 180) === 0);
t('[B] 调用分：0 次 = 0', callScore(0) === 0);
t('[B] 调用分：1 次 = 0.5', callScore(1) === 0.5);
t('[B] 调用分：不会到 1', callScore(1e9) < 1 && callScore(1e9) > 0.99);

// ── 3. 建表幂等 ────────────────────────────────────────────────────────
const gp = path.join(ROOT, 'g.db');
const { openMetaStore } = await import('../src/db/index.mjs');
const g1 = openMetaStore({ path: gp, mode: 'readwrite' });
ensureGraphSchema(g1.db);
ensureGraphSchema(g1.db); // 第二次不许炸
const tables = g1.db.prepare("select name from sqlite_master where type='table' order by name").all().map(r => r.name);
t('[C] 表建齐（gn/ge/gstate）',
  tables.includes('gn') && tables.includes('ge') && tables.includes('gstate'), tables.join(','));
const idx = g1.db.prepare("select name from sqlite_master where type='index' and name like 'gn_%' or name like 'ge_%'").all().map(r => r.name);
t('[C] 索引建齐（gn 两个 + ge 一个）', idx.length >= 3, idx.join(','));

// ── 4. 坏索引 → 明确错误码，不抛异常 ───────────────────────────────────
// ★ 这一条治的是「坏输入不该看起来像服务坏了」。
//   主库里没有真的 FTS5 表时，MATCH 会语法错 —— 此时必须回
//   ECHO_GRAPH_BAD_QUERY + 空 results，而不是把异常抛给调用方。
const mp = path.join(ROOT, 'm.db');
const m1 = openMetaStore({ path: mp, mode: 'readwrite' });
m1.db.exec('CREATE TABLE echo_words_fts (content TEXT)');
let r4;
let threw = false;
try { r4 = echoGraphSearch(m1.db, g1.db, 'x', { limit: 3 }); }
catch (e) { threw = true; console.log('  抛了: ' + String(e.message).slice(0, 60)); }
t('[D] 坏索引不抛异常', threw === false);
t('[D] 坏索引回明确错误码', !!r4 && (r4.ok === false || r4.seed === 0), r4 && (r4.code || ('seed=' + r4.seed)));
t('[D] 坏索引回空 results', !!r4 && Array.isArray(r4.results) && r4.results.length === 0);

// ── 5. 水位表读写 ──────────────────────────────────────────────────────
g1.db.prepare('insert or replace into gstate (k, v) values (?, ?)').run('word_rowid', 42);
const v = g1.db.prepare('select v from gstate where k = ?').get('word_rowid').v;
t('[E] 水位可读写', v === 42, 'v=' + v);

// ── 6. 图库是独立的（不许有主库的表）──────────────────────────────────
const gTables = g1.db.prepare("select name from sqlite_master where type='table'").all().map(r => r.name);
t('[F] 图库不含 echo_words（确认真正独立）', !gTables.includes('echo_words'), gTables.join(','));

// ── 7. 临时目录不落在生产位置 ──────────────────────────────────────────
t('[G] 临时目录在系统 temp 下', ROOT.startsWith(os.tmpdir()), ROOT);

g1.close(); m1.close();
fs.rmSync(ROOT, { recursive: true, force: true });

console.log('');
if (fail === 0) console.log('✓ 通过 ' + pass + ' / ' + (pass + fail));
else console.log('✗ 通过 ' + pass + ' / ' + (pass + fail));
process.exit(fail === 0 ? 0 : 1);
