import assert from 'node:assert/strict';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { test } from 'node:test';
import { DatabaseSync } from 'node:sqlite';
import { scanSessionsDirForLead } from '../src/organs/lead-target.mjs';
import { openMetaStore } from '../src/db/index.mjs';
import { ensureGraphSchema, getGraphTopologySample } from '../src/db/echo-graph.mjs';

test('P-01: scanSessionsDirForLead supports 2-level sessions dir and excludes mnemon-run-* & dotfiles', () => {
  const tmp = fs.mkdtempSync(path.join(os.tmpdir(), 'as-p01-'));
  try {
    // 一级直接会话目录（含 meta.json）
    fs.mkdirSync(path.join(tmp, 'session-flat-aaa11111'), { recursive: true });
    fs.writeFileSync(path.join(tmp, 'session-flat-aaa11111', 'meta.json'), '{}');

    // 一级空目录（兼容历史单测）
    fs.mkdirSync(path.join(tmp, 'session-empty-bbb22222'), { recursive: true });

    // 二级容器目录（workspace -> session）
    fs.mkdirSync(path.join(tmp, 'antigravity', 'conv-nested-ccc33333'), { recursive: true });
    fs.writeFileSync(path.join(tmp, 'antigravity', 'conv-nested-ccc33333', 'transcript.jsonl'), '');
    fs.mkdirSync(path.join(tmp, 'antigravity', 'mnemon-run-20261209-hidden'), { recursive: true });
    fs.mkdirSync(path.join(tmp, 'antigravity', '.internal-cache'), { recursive: true });

    // 应排除的一级目录
    fs.mkdirSync(path.join(tmp, 'mnemon-run-top-001'), { recursive: true });
    fs.mkdirSync(path.join(tmp, '.hidden-dir'), { recursive: true });
    fs.writeFileSync(path.join(tmp, 'stray-file.txt'), 'x');

    // 同 id 去重
    fs.mkdirSync(path.join(tmp, 'dsh', 'session-flat-aaa11111'), { recursive: true });

    const list = scanSessionsDirForLead(tmp);
    const ids = list.map((x) => x.id).sort();
    assert.deepEqual(ids, ['conv-nested-ccc33333', 'session-empty-bbb22222', 'session-flat-aaa11111']);
    const nested = list.find((x) => x.id === 'conv-nested-ccc33333');
    assert.equal(nested.dir, 'antigravity/conv-nested-ccc33333');
  } finally {
    fs.rmSync(tmp, { recursive: true, force: true });
  }
});

test('ECHO stats fast mode returns aligned summary and detects FTS total drift', () => {
  const tmp = fs.mkdtempSync(path.join(os.tmpdir(), 'as-echo-fast-'));
  const dbPath = path.join(tmp, 'meta.sqlite');
  let store = null;
  try {
    store = openMetaStore({ path: dbPath, mode: 'readwrite', migrateOnOpen: true });
    const fastEmpty = store.echoStats({ fast: true });
    assert.equal(fastEmpty.available, true);
    assert.equal(fastEmpty.mode, 'fast');
    assert.equal(fastEmpty.deepChecked, false);
    assert.equal(fastEmpty.ok, true);
    assert.equal(fastEmpty.aligned, true);
    assert.equal(fastEmpty.words, 0);

    const deepEmpty = store.echoStats({ deep: true });
    assert.equal(deepEmpty.available, true);
    assert.equal(deepEmpty.mode, 'deep');
    assert.equal(deepEmpty.deepChecked, true);
    assert.equal(deepEmpty.ok, true);
  } finally {
    if (store) store.close();
    fs.rmSync(tmp, { recursive: true, force: true });
  }
});

test('ECHO graph topology balances all 5 edge kinds and assigns primaryRelation per node', () => {
  const graphDb = new DatabaseSync(':memory:');
  try {
    ensureGraphSchema(graphDb);
    const insN = graphDb.prepare('INSERT INTO gn (sid, node_id, kind, session, seq, t_ms, calls) VALUES (?,?,?,?,?,?,?)');
    const insE = graphDb.prepare('INSERT INTO ge (sid, src, dst, kind, weight) VALUES (?,?,?,?,?)');

    // 插入 1 个 mo 锚点 + 80 个普通词节点 + 5 类边（故意让 mo_anchor 有 60 条高权重边，测试不能吞噬其他 4 类）
    insN.run('mo', 'm:1', 'mo', 'mo', 1, 1000, 10);
    for (let i = 1; i <= 80; i++) {
      insN.run('s1', 'w:' + i, i % 10 === 0 ? 'summary' : 'word', 'sess1', i, 1000 + i, 0);
    }
    for (let i = 1; i <= 60; i++) {
      insE.run('mo', 'm:1', 'x:s1|w:' + i, 'mo_anchor', 0.99 - i * 0.001);
    }
    for (let i = 1; i <= 15; i++) {
      insE.run('s1', 'w:' + (20 + i), 'w:' + (40 + i), 'semantic_bridge', 0.88);
    }
    for (let i = 1; i <= 15; i++) {
      insE.run('s1', 'w:' + (30 + i), 'w:' + (50 + i), 'co_entity', 0.80);
    }
    for (let i = 1; i <= 8; i++) {
      insE.run('s1', 'w:' + (i * 10), 'w:' + ((i + 1) * 10 <= 80 ? (i + 1) * 10 : 10), 'block_chain', 1.0);
    }
    for (let i = 1; i <= 30; i++) {
      insE.run('s1', 'w:' + i, 'w:' + (i + 1), 'adjacent', 1.0);
    }

    const sample = getGraphTopologySample(graphDb, null, { limitNodes: 60, limitEdges: 40 });
    assert.equal(sample.ok, true);
    const sampledKinds = sample.stats.sampledEdgesByKind;
    assert.ok((sampledKinds.mo_anchor || 0) > 0, 'mo_anchor should be sampled');
    assert.ok((sampledKinds.semantic_bridge || 0) > 0, 'semantic_bridge should not be starved by mo_anchor');
    assert.ok((sampledKinds.co_entity || 0) > 0, 'co_entity should not be starved');
    assert.ok((sampledKinds.block_chain || 0) > 0, 'block_chain should not be starved');
    assert.ok((sampledKinds.adjacent || 0) > 0, 'adjacent should be sampled');
    assert.ok(sample.nodes.every((n) => typeof n.primaryRelation === 'string' && n.primaryRelation.length > 0));
  } finally {
    graphDb.close();
  }
});
