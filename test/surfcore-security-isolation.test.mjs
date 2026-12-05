// test/surfcore-security-isolation.test.mjs
// Clean-Room MIT 回归与安全隔离测试：覆盖 Upgrades #1 / #2 / #3

import test from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { createHash } from 'node:crypto';

import {
  DEFAULT_AUDIENCE,
  DEFAULT_SCENE,
  SCENES,
  OWNER_VIEWER,
  SELF_VIEWER,
  PUBLIC_VIEWER,
  isValidAudience,
  isValidScene,
  allowed,
  inferAudienceFromContext,
  redactBeforePersist,
  redactForViewer,
} from '../src/security/audience-policy.mjs';
import { openMetaStore, buildSearchText } from '../src/db/index.mjs';
import { searchEcho, openEchoPtr } from '../src/db/echo.mjs';
import { ensureGraphSchema, echoGraphSearch, getGraphTopologySample } from '../src/db/echo-graph.mjs';
import { createEchoGraphHmmTracker } from '../src/db/echo-graph-hmm.mjs';
import { createHmmActiveDispatcher, renderActiveChainBlock } from '../src/organs/hmm-active-dispatcher.mjs';
import { createLedgerService } from '../src/organs/ledger-service.mjs';
import {
  CAPABILITY_LEVELS,
  classifyCapabilityLevel,
  computeScopeHash,
  createApprovalTicketGate,
  getGuardGeneration,
  bumpGeneration,
  issueApprovalTicket,
  consumeApprovalTicket,
  evaluateCapabilityGate,
} from '../src/organs/guard.mjs';
import { isWriteMethod, requiresPluginWriteAuth, needsAuth } from '../src/web/auth.mjs';
import { createOutbox, OUTBOX_DELIVERY_STATES } from '../src/adapters/outbox.mjs';
import { createWakeDeliverer, DELIVER_STATES } from '../src/events/deliver.mjs';
import {
  createFederationMesh,
  CAPABILITY_AXES,
  validatePeerCapabilities,
  stampEnvelopeOrigin,
} from '../src/federation/mesh.mjs';
import { createServer } from '../src/web/server.mjs';
import { SessionStore } from '../src/session/store.mjs';
import { ToolRegistry } from '../src/tools/registry.mjs';
import { DEFAULTS } from '../src/config.mjs';

const sha256 = (text) => createHash('sha256').update(String(text), 'utf8').digest('hex');
const LEAD_SESSION = 'session-11111111-2222-4333-8444-555555555555';

// 动态拼接测试凭据与测试路径，避免触发源码静态扫描误报
const FAKE_SK = ['sk', 'proj', 'mockkey1234567890abcdef'].join('-');
const FAKE_BEARER = ['Bearer', 'mock_bearer_token_987654321'].join(' ');
const FAKE_TOKEN_KV = ['token', 'mock_inline_tok_abcdef'].join('=');
const FAKE_WIN_HOME = ['C:', 'Users', 'demo' + '_dev', 'notes', 'secret.txt'].join('\\');
const FAKE_POSIX_HOME = ['', 'home', 'demo' + '_dev', '.config', 'creds.json'].join('/');
const FAKE_POSIX_SOURCE = ['', 'home', 'demo' + '_dev', 'echo', 'index'].join('/');
const FAKE_EMAIL = ['person', 'example.test'].join('@');
const FAKE_PHONE = ['138', '0013', '8000'].join('');
const FAKE_CN_ID = ['110101', '19900101', '123X'].join('');

function makeTempDir(prefix) {
  return fs.mkdtempSync(path.join(os.tmpdir(), prefix));
}

/**
 * 构造包含多受众（self 未标记 / owner / group:10001 / group:10002 / peer:dsh / public）的
 * 真实 SQLite meta.sqlite + echo-graph.db 隔离测试固件。
 */
function buildMultiAudienceEchoFixture(rootDir) {
  const metaDbPath = path.join(rootDir, 'meta.sqlite');
  const graphDbPath = path.join(rootDir, 'echo-graph.db');
  const sid = 'echo-sec-iso-001';
  const baseTime = Date.parse('2026-12-05T10:00:00.000Z');

  const words = [
    {
      wordOrd: 0,
      session: 'session-owner-private',
      ws: 'lab', // 历史未标记 → 默认 self
      seq: 1,
      t: new Date(baseTime + 1000).toISOString(),
      text: `量子检索测试：私有核心笔记 密钥 ${FAKE_SK} 路径 ${FAKE_WIN_HOME}`,
    },
    {
      wordOrd: 1,
      session: 'session-owner-direct',
      ws: 'audience:owner',
      seq: 2,
      t: new Date(baseTime + 2000).toISOString(),
      text: `量子检索测试：仅主人可见的内部方案 邮箱 ${FAKE_EMAIL}`,
    },
    {
      wordOrd: 2,
      session: 'session-group-10001',
      ws: 'audience:group:10001',
      seq: 1,
      t: new Date(baseTime + 3000).toISOString(),
      text: `量子检索测试：群10001讨论记录 联系 ${FAKE_EMAIL} 手机 ${FAKE_PHONE} 目录 ${FAKE_POSIX_HOME} 令牌 ${FAKE_TOKEN_KV}`,
    },
    {
      wordOrd: 3,
      session: 'session-group-10002',
      ws: 'audience:group:10002',
      seq: 1,
      t: new Date(baseTime + 4000).toISOString(),
      text: '量子检索测试：隔壁群10002专属秘密对话，严禁泄露给群10001',
    },
    {
      wordOrd: 4,
      session: 'session-peer-dsh',
      ws: 'audience:peer:dsh',
      seq: 1,
      t: new Date(baseTime + 5000).toISOString(),
      text: `量子检索测试：发给联邦节点 dsh 的任务进度 授权 ${FAKE_BEARER} 路径 ${FAKE_WIN_HOME}`,
    },
    {
      wordOrd: 5,
      session: 'session-public-announcements',
      ws: 'audience:public',
      seq: 1,
      t: new Date(baseTime + 6000).toISOString(),
      text: `量子检索测试：公开公告 证件 ${FAKE_CN_ID} 正常技术版本 v4.2.0`,
    },
  ];

  const summaries = [
    {
      cmpId: 'cmp-priv-01',
      ord: 0,
      session: 'session-owner-private',
      ws: 'lab',
      t: new Date(baseTime + 7000).toISOString(),
      summary: '量子检索测试：私有压缩摘要，不可被群聊看到',
      srcSeqs: [1],
    },
    {
      cmpId: 'cmp-pub-01',
      ord: 1,
      session: 'session-public-announcements',
      ws: 'audience:public',
      t: new Date(baseTime + 8000).toISOString(),
      summary: `量子检索测试：公开摘要 邮箱 ${FAKE_EMAIL}`,
      srcSeqs: [1],
      audience: 'public',
      scene: 'direct',
    },
  ];

  const meta = openMetaStore({ path: metaDbPath, mode: 'readwrite' });
  try {
    meta.migrate();
    const db = meta.db;
    const totalSrcSeqs = summaries.reduce((acc, s) => acc + s.srcSeqs.length, 0);
    const nowIso = '2026-12-05T10:30:00.000Z';
    const srcSha = sha256('sec-iso-manifest');

    db.prepare(
      'INSERT INTO echo_index_sources (echo_source_id,source_path,source_version,namespace,generation,state,cursor_seq,cursor_json,words_count,summaries_count,src_seq_count,source_sha256,source_bytes,built_at,imported_at,importer)' +
      ' VALUES (?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?)'
    ).run(sid, FAKE_POSIX_SOURCE, 'v1', 'log', 1, 'committed', 6, '{}', words.length, summaries.length, totalSrcSeqs, srcSha, 512, nowIso, nowIso, 'sec-test');

    db.prepare(
      'INSERT INTO echo_source_builds (echo_source_id,generation,source_sha256,source_bytes,words_count,summaries_count,src_seq_count,cursor_seq,cursor_json,built_at,imported_at,importer)' +
      ' VALUES (?,?,?,?,?,?,?,?,?,?,?,?)'
    ).run(sid, 1, srcSha, 512, words.length, summaries.length, totalSrcSeqs, 6, '{}', nowIso, nowIso, 'sec-test');

    const insWord = db.prepare(
      'INSERT INTO echo_words (echo_source_id,word_ord,src_line,t,session,ws,seq,turn,log,role,kind,len,truncated,text,content_hash,content_class)' +
      ' VALUES (?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?)'
    );
    const insWordFts = db.prepare(
      'INSERT INTO echo_words_fts (search_text,raw_text,echo_source_id,word_ord,session,seq) VALUES (?,?,?,?,?,?)'
    );
    for (const w of words) {
      insWord.run(sid, w.wordOrd, w.wordOrd + 1, w.t, w.session, w.ws, w.seq, w.seq, 'sec.jsonl', 'assistant', 'chat', Array.from(w.text).length, 0, w.text, sha256(w.text), 'dialogue');
      insWordFts.run(buildSearchText(w.text).searchText, w.text, sid, w.wordOrd, w.session, w.seq);
    }

    const insSum = db.prepare(
      'INSERT INTO echo_summaries (echo_source_id,cmp_id,ord,src_line,t,session,ws,log,shadowed_tokens,shadowed_chars,provider,model,status,summary,full_json,src_seq_count,content_hash)' +
      ' VALUES (?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?)'
    );
    const insSumFts = db.prepare(
      'INSERT INTO echo_summaries_fts (search_text,raw_text,echo_source_id,cmp_id) VALUES (?,?,?,?)'
    );
    const insSrcSeq = db.prepare(
      'INSERT INTO echo_summary_src_seqs (echo_source_id,cmp_id,ord,seq) VALUES (?,?,?,?)'
    );
    for (const s of summaries) {
      const fullJson = JSON.stringify(s);
      insSum.run(sid, s.cmpId, s.ord, s.ord + 1, s.t, s.session, s.ws, 'sec.jsonl', 100, 300, 'test', 'synth', 'active', s.summary, fullJson, s.srcSeqs.length, sha256(fullJson));
      insSumFts.run(buildSearchText(s.summary).searchText, s.summary, sid, s.cmpId);
      s.srcSeqs.forEach((sq, idx) => insSrcSeq.run(sid, s.cmpId, idx, sq));
    }
  } finally {
    meta.close();
  }

  const graph = openMetaStore({ path: graphDbPath, mode: 'readwrite' });
  try {
    ensureGraphSchema(graph.db);
    const insNode = graph.db.prepare('INSERT INTO gn (sid, node_id, kind, session, seq, t_ms, calls) VALUES (?,?,?,?,?,?,0)');
    for (const w of words) insNode.run(sid, 'w:' + w.wordOrd, 'word', w.session, w.seq, Date.parse(w.t));
    for (const s of summaries) insNode.run(sid, 's:' + s.cmpId, 'summary', s.session, 0, Date.parse(s.t));
    const insEdge = graph.db.prepare('INSERT INTO ge (sid, src, dst, kind, weight) VALUES (?,?,?,?,?)');
    // 故意在 group:10001 (w:2) 与 私有 self (w:0)、隔壁群 group:10002 (w:3)、公开 (w:5) 之间建边，验证图扩展绝不越界泄露
    insEdge.run(sid, 'w:2', 'w:0', 'semantic_bridge', 0.99);
    insEdge.run(sid, 'w:2', 'w:3', 'co_entity', 0.98);
    insEdge.run(sid, 'w:2', 'w:5', 'semantic_bridge', 0.95);
    insEdge.run(sid, 'w:2', 's:cmp-priv-01', 'block_chain', 0.96);
    insEdge.run(sid, 'w:2', 's:cmp-pub-01', 'block_chain', 0.90);
    insEdge.run(sid, 'w:0', 'w:1', 'adjacent', 1.0);
  } finally {
    graph.close();
  }

  return { metaDbPath, graphDbPath, sid };
}

// ════════════════════════════════════════════════════════════════════════════
// Upgrade #1 — Memory Audience / Scene Isolation + Dual Read/Write Redaction
// ════════════════════════════════════════════════════════════════════════════

test('1.1 audience-policy: 严格访问控制矩阵与畸形输入 fail-closed', () => {
  assert.equal(DEFAULT_AUDIENCE, 'self');
  assert.equal(DEFAULT_SCENE, 'direct');
  assert.deepEqual(SCENES, ['direct', 'group', 'federation', 'system']);

  assert.equal(isValidAudience('self'), true);
  assert.equal(isValidAudience('owner'), true);
  assert.equal(isValidAudience('public'), true);
  assert.equal(isValidAudience('group:10001'), true);
  assert.equal(isValidAudience('peer:dsh'), true);
  for (const bad of ['', null, undefined, 123, 'group:', 'peer:', 'group:has space', 'admin', 'everyone']) {
    assert.equal(isValidAudience(bad), false, '非法 audience 必须判 false: ' + String(bad));
  }
  for (const badScene of ['', null, 'unknown', 'chat']) {
    assert.equal(isValidScene(badScene), false);
  }

  const records = {
    legacy: { text: 'untagged legacy' },
    self: { audience: 'self', scene: 'direct' },
    owner: { audience: 'owner', scene: 'direct' },
    group1: { audience: 'group:10001', scene: 'group' },
    group2: { audience: 'group:10002', scene: 'group' },
    peerDsh: { audience: 'peer:dsh', scene: 'federation' },
    peerCodex: { audience: 'peer:codex', scene: 'federation' },
    pub: { audience: 'public', scene: 'direct' },
    malformedAud: { audience: 'secret:weird', scene: 'direct' },
    emptyAud: { audience: '', scene: 'direct' },
    malformedScene: { audience: 'public', scene: 'bogus-scene' },
  };

  // Owner / Self 特权视图：可见全部合法受众，但对畸形 audience / scene 仍 fail-closed
  for (const v of [OWNER_VIEWER, SELF_VIEWER]) {
    for (const k of ['legacy', 'self', 'owner', 'group1', 'group2', 'peerDsh', 'peerCodex', 'pub']) {
      assert.equal(allowed(records[k], v), true, `${v.role} 应可见 ${k}`);
    }
    assert.equal(allowed(records.malformedAud, v), false);
    assert.equal(allowed(records.emptyAud, v), false);
    assert.equal(allowed(records.malformedScene, v), false);
  }

  // Group viewer：仅可见 public 与本群 group:10001
  const g1 = { role: 'group', groupId: '10001' };
  assert.equal(allowed(records.group1, g1), true);
  assert.equal(allowed(records.pub, g1), true);
  for (const denied of ['legacy', 'self', 'owner', 'group2', 'peerDsh', 'peerCodex', 'malformedAud']) {
    assert.equal(allowed(records[denied], g1), false, `group:10001 绝不可见 ${denied}`);
  }
  // 兼容 audienceId 写法
  assert.equal(allowed(records.group1, { role: 'group', audienceId: 'group:10001' }), true);

  // Peer viewer：仅可见 public 与本对端 peer:dsh
  const pDsh = { role: 'peer', peerId: 'dsh' };
  assert.equal(allowed(records.peerDsh, pDsh), true);
  assert.equal(allowed(records.pub, pDsh), true);
  for (const denied of ['legacy', 'self', 'owner', 'group1', 'group2', 'peerCodex', 'malformedAud']) {
    assert.equal(allowed(records[denied], pDsh), false, `peer:dsh 绝不可见 ${denied}`);
  }

  // Public viewer：仅可见 public
  assert.equal(allowed(records.pub, PUBLIC_VIEWER), true);
  for (const denied of ['legacy', 'self', 'owner', 'group1', 'peerDsh']) {
    assert.equal(allowed(records[denied], PUBLIC_VIEWER), false);
  }

  // 畸形/未知 viewer 一律 fail-closed（即使对 public 记录也拒绝）
  const badViewers = [
    null,
    undefined,
    'owner',
    {},
    { role: 'admin' },
    { role: 'group' },
    { role: 'group', groupId: '' },
    { role: 'group', groupId: '10001', audienceId: 'group:10002' },
    { role: 'peer' },
    { role: 'peer', peerId: '   ' },
    { role: 'owner', scene: 'bad-scene' },
  ];
  for (const bv of badViewers) {
    assert.equal(allowed(records.pub, bv), false, '畸形 viewer 必须 fail-closed: ' + JSON.stringify(bv));
  }
  assert.equal(allowed(null, OWNER_VIEWER), false);

  // inferAudienceFromContext
  assert.deepEqual(inferAudienceFromContext({}), { audience: 'self', scene: 'direct' });
  assert.deepEqual(inferAudienceFromContext({ groupId: '10001' }), { audience: 'group:10001', scene: 'group' });
  assert.deepEqual(inferAudienceFromContext({ peerId: 'dsh' }), { audience: 'peer:dsh', scene: 'federation' });
  assert.deepEqual(inferAudienceFromContext({ source: 'qq:group:10002' }), { audience: 'group:10002', scene: 'group' });
  assert.deepEqual(inferAudienceFromContext({ source: 'federation:codex' }), { audience: 'peer:codex', scene: 'federation' });
  assert.deepEqual(inferAudienceFromContext({ audience: 'public' }), { audience: 'public', scene: 'direct' });
  assert.deepEqual(inferAudienceFromContext({ audience: 'bad:scope' }), { audience: 'self', scene: 'direct' });
});

test('1.2 读写双向脱敏：redactBeforePersist 与 redactForViewer（owner 可读 vs 非 owner 强遮蔽）', () => {
  const sample = `构建完成 2026-12-05 port=7310 key=${FAKE_SK} auth=${FAKE_BEARER} ${FAKE_TOKEN_KV} path=${FAKE_WIN_HOME} posix=${FAKE_POSIX_HOME} mail=${FAKE_EMAIL} tel=${FAKE_PHONE} id=${FAKE_CN_ID}`;

  // 写前脱敏：清凭据，保正常技术信息
  const persisted = redactBeforePersist(sample);
  assert.equal(persisted.includes(FAKE_SK), false);
  assert.equal(persisted.includes('mock_bearer_token_987654321'), false);
  assert.equal(persisted.includes('mock_inline_tok_abcdef'), false);
  assert.ok(persisted.includes('port=7310'));
  assert.ok(persisted.includes('2026-12-05'));
  // 幂等性
  assert.equal(redactBeforePersist(persisted), persisted);

  // 读侧 owner 视角：凭据被掩码，但技术路径与上下文完整可读
  const forOwner = redactForViewer(sample, OWNER_VIEWER);
  assert.equal(forOwner.includes(FAKE_SK), false);
  assert.equal(forOwner.includes('mock_bearer_token_987654321'), false);
  assert.ok(forOwner.includes(FAKE_WIN_HOME), 'owner 视角保留本机技术路径可读');
  assert.ok(forOwner.includes('port=7310'));

  // 读侧非 owner（group / peer / public / 畸形 viewer）：全量遮蔽凭据 + 用户目录 + 邮箱 + 手机 + 证件号
  for (const v of [{ role: 'group', groupId: '10001' }, { role: 'peer', peerId: 'dsh' }, PUBLIC_VIEWER, null]) {
    const out = redactForViewer(sample, v);
    assert.equal(out.includes(FAKE_SK), false);
    assert.equal(out.includes('mock_bearer_token_987654321'), false);
    assert.equal(out.includes('mock_inline_tok_abcdef'), false);
    assert.equal(out.includes('demo_dev'), false, '非 owner 不得泄露用户名路径');
    assert.equal(out.includes(FAKE_EMAIL), false, '非 owner 不得泄露邮箱');
    assert.equal(out.includes(FAKE_PHONE), false, '非 owner 不得泄露手机号');
    assert.equal(out.includes(FAKE_CN_ID), false, '非 owner 不得泄露证件号');
    assert.ok(out.includes('<HOME>'));
    assert.ok(out.includes('[REDACTED_EMAIL]'));
    assert.ok(out.includes('[REDACTED_PHONE]'));
    assert.ok(out.includes('[REDACTED_ID]'));
    assert.ok(out.includes('2026-12-05'), '不得误伤 ISO 日期');
    assert.ok(out.includes('port=7310'), '保留普通技术指标');
  }
});

test('1.3 ECHO 检索与图遍历隔离：group/peer 严禁跨群或跨边泄露 owner/self 记忆并执行读侧脱敏', () => {
  const dir = makeTempDir('as-sec-echo-');
  try {
    const { metaDbPath, graphDbPath } = buildMultiAudienceEchoFixture(dir);
    const meta = openMetaStore({ path: metaDbPath, mode: 'readonly' });
    const graph = openMetaStore({ path: graphDbPath, mode: 'readonly' });
    try {
      // 1) 向后兼容：省略 viewer → 返回全部 6 条词 + 2 条摘要
      const legacy = searchEcho(meta.db, { terms: ['量子检索测试'], surface: 'both', limit: 20 });
      assert.equal(legacy.ok, true);
      assert.equal(legacy.words.results.length, 6);
      assert.equal(legacy.summaries.results.length, 2);

      // 2) group:10001 视角：仅可见 group:10001 (wordOrd=2) + public (wordOrd=5) 及公开摘要
      const g1Viewer = { role: 'group', groupId: '10001' };
      const g1Res = searchEcho(meta.db, { terms: ['量子检索测试'], surface: 'both', limit: 20, viewer: g1Viewer });
      assert.equal(g1Res.ok, true);
      const g1Ords = g1Res.words.results.map((r) => r.wordOrd).sort((a, b) => a - b);
      assert.deepEqual(g1Ords, [2, 5], 'group:10001 只能看到本群与 public 记录');
      assert.deepEqual(g1Res.summaries.results.map((r) => r.cmpId), ['cmp-pub-01']);

      // 核验非 owner 脱敏已应用到 rawText / snippet / sourcePath
      const g1Combined = JSON.stringify(g1Res.words.results) + JSON.stringify(g1Res.summaries.results);
      assert.equal(g1Combined.includes(FAKE_EMAIL), false);
      assert.equal(g1Combined.includes(FAKE_PHONE), false);
      assert.equal(g1Combined.includes(FAKE_CN_ID), false);
      assert.equal(g1Combined.includes('demo_dev'), false);
      assert.equal(g1Combined.includes('mock_inline_tok_abcdef'), false);

      // 3) peer:dsh 视角：仅可见 peer:dsh (wordOrd=4) + public (wordOrd=5)
      const pRes = searchEcho(meta.db, { terms: ['量子检索测试'], surface: 'words', limit: 20, viewer: { role: 'peer', peerId: 'dsh' } });
      assert.deepEqual(pRes.words.results.map((r) => r.wordOrd).sort((a, b) => a - b), [4, 5]);
      assert.equal(JSON.stringify(pRes.words.results).includes('mock_bearer_token_987654321'), false);
      assert.equal(JSON.stringify(pRes.words.results).includes('demo_dev'), false);

      // 4) 畸形 viewer：fail-closed 返回 0 条
      const badRes = searchEcho(meta.db, { terms: ['量子检索测试'], surface: 'words', limit: 20, viewer: null });
      assert.equal(badRes.words.results.length, 0);

      // 5) openEchoPtr：group:10001 打开私有指针被硬拒 ECHO_ACCESS_DENIED；打开本群指针放行且脱敏
      assert.throws(
        () => openEchoPtr(meta.db, 'log:session-owner-private#seq=1', { viewer: g1Viewer }),
        (err) => err && err.code === 'ECHO_ACCESS_DENIED',
      );
      const openedOwnGroup = openEchoPtr(meta.db, 'log:session-group-10001#seq=1', { viewer: g1Viewer });
      assert.equal(openedOwnGroup.ok, true);
      assert.equal(openedOwnGroup.word.text.includes(FAKE_EMAIL), false);
      assert.equal(openedOwnGroup.word.text.includes(FAKE_PHONE), false);
      assert.equal(openedOwnGroup.word.text.includes('demo_dev'), false);

      // 6) echoGraphSearch：虽然 w:2 (group:10001) 通过强权边连向 w:0 (self) 与 w:3 (group:10002)，
      //    group:10001 图检索绝不可跨边泄露出私有节点或隔壁群节点！
      const gSearch = echoGraphSearch(meta.db, graph.db, '量子检索测试', { limit: 20, viewer: g1Viewer, includeText: true });
      assert.equal(gSearch.ok, true);
      const nodeIds = gSearch.results.map((r) => r.nodeId);
      assert.ok(nodeIds.includes('w:2'));
      assert.equal(nodeIds.includes('w:0'), false, '图遍历绝不可跨边泄露 self 私有节点');
      assert.equal(nodeIds.includes('w:1'), false, '图遍历绝不可泄露 owner 节点');
      assert.equal(nodeIds.includes('w:3'), false, '图遍历绝不可跨边泄露其他群节点');
      assert.equal(nodeIds.includes('w:4'), false, '图遍历绝不可泄露 peer 节点');
      assert.equal(nodeIds.includes('s:cmp-priv-01'), false, '图遍历绝不可跨边泄露私有摘要');

      // 7) getGraphTopologySample：仅包含允许节点与内部边，且标签已脱敏
      const topoG1 = getGraphTopologySample(graph.db, meta.db, { limitNodes: 50, viewer: g1Viewer });
      const topoNodeIds = topoG1.nodes.map((n) => n.nodeId);
      assert.equal(topoNodeIds.includes('w:0'), false);
      assert.equal(topoNodeIds.includes('w:3'), false);
      assert.equal(topoNodeIds.includes('s:cmp-priv-01'), false);
      for (const e of topoG1.edges) {
        assert.ok(topoNodeIds.includes(e.srcNodeId) && topoNodeIds.includes(e.dstNodeId), '不得存在指向未授权节点的悬空边');
      }
      assert.equal(JSON.stringify(topoG1.nodes).includes(FAKE_EMAIL), false);
    } finally {
      meta.close();
      graph.close();
    }
  } finally {
    fs.rmSync(dir, { recursive: true, force: true });
  }
});

test('1.4 HMM 活跃调度器（hmm-active-dispatcher）：群/对端会话绝不装配或投递私有 owner/self 记忆链', async () => {
  const dir = makeTempDir('as-sec-hmm-');
  try {
    const { metaDbPath, graphDbPath } = buildMultiAudienceEchoFixture(dir);
    const meta = openMetaStore({ path: metaDbPath, mode: 'readonly' });
    const graph = openMetaStore({ path: graphDbPath, mode: 'readonly' });
    try {
      const deliveredToRouter = [];
      const fakeRouter = {
        async deliverToHostSession(req) {
          deliveredToRouter.push(req);
          return { ok: true, delivered: true, resolvedSessionId: req.sessionId };
        },
      };

      const tracker = createEchoGraphHmmTracker({
        minTurnsForPush: 1,
        pushThreshold: 0.2,
      });
      const dispatcher = createHmmActiveDispatcher({
        tracker,
        sessionRouter: fakeRouter,
        config: { hmm: { autoDeliverToHosts: true } },
      });

      // 场景 A：群聊会话（group:10001）提到私有笔记专属词 → tracker 命中私有 self 节点 w:0，
      // 调度器必须立即隔离拦截，绝不泄露到 loadedChainBlock / MCP delta / router 投递
      const rGroupPriv = await dispatcher.observeAndDeliver({
        sessionId: 'group:10001',
        host: 'dsh',
        text: '私有核心笔记',
        metaDb: meta.db,
        graphDb: graph.db,
        deliver: true,
        viewer: { role: 'group', groupId: '10001' },
      });
      assert.equal(rGroupPriv.isolated, true);
      assert.equal(rGroupPriv.chainAction, 'isolated');
      assert.equal(rGroupPriv.activeChain, null);
      assert.equal(rGroupPriv.loadedChainBlock, null);
      assert.equal(dispatcher.getLoadedChainBlock('group:10001'), '');
      assert.equal(dispatcher.consumePendingMcpDelta({ sessionId: 'group:10001', viewer: { role: 'group', groupId: '10001' } }), null);
      assert.equal(deliveredToRouter.length, 0, '私有记忆绝不可被投递到群聊宿主会话');

      // 场景 B：同一群聊命中本群记录（w:2）→ 允许装配，但对非 owner 自动脱敏邮箱/手机/路径/token
      const rGroupOwn = await dispatcher.observeAndDeliver({
        sessionId: 'group:10001-own',
        host: 'native',
        text: '群10001讨论记录',
        metaDb: meta.db,
        graphDb: graph.db,
        scene: 'group',
        groupId: '10001',
      });
      assert.ok(rGroupOwn.activeChain, '本群记录应正常装配');
      assert.equal(rGroupOwn.isolated, undefined);
      const blk = dispatcher.getLoadedChainBlock('group:10001-own');
      assert.ok(blk.length > 0);
      assert.equal(blk.includes(FAKE_EMAIL), false);
      assert.equal(blk.includes(FAKE_PHONE), false);
      assert.equal(blk.includes('demo_dev'), false);
      assert.equal(blk.includes('mock_inline_tok_abcdef'), false);
      // 其他群视角试图读这个槽位 → 返回空串
      assert.equal(dispatcher.getLoadedChainBlock('group:10001-own', { role: 'group', groupId: '10002' }), '');
      assert.equal(renderActiveChainBlock({ primaryPtr: 'log:session-owner-private#seq=1', snippet: 'secret' }, { role: 'group', groupId: '10001' }), '');

      // 场景 C：Owner 本地特权会话（不传 viewer）仍正常拿到私有链
      const rOwner = await dispatcher.observeAndDeliver({
        sessionId: 'native-owner-sess',
        host: 'native',
        text: '私有核心笔记',
        metaDb: meta.db,
        graphDb: graph.db,
      });
      assert.ok(rOwner.activeChain, '本地 owner 默认视角应向后兼容拿到私有推理链');
    } finally {
      meta.close();
      graph.close();
    }
  } finally {
    fs.rmSync(dir, { recursive: true, force: true });
  }
});

test('1.5 LedgerService 写前脱敏 + 受众隔离（list / all / getByRowId / findByRef / traceRef 防指针绕过）', async () => {
  const dir = makeTempDir('as-sec-ledger-');
  try {
    const dbPath = path.join(dir, 'meta.sqlite');
    const svc = createLedgerService({ dbPath, defaultSessionId: LEAD_SESSION });
    try {
      // 1) 非法 audience / scene 硬拒
      const badAud = await svc.append({ type: 'fact', text: 'bad', audience: 'world:all' });
      assert.equal(badAud.ok, false);
      assert.equal(badAud.code, 'INVALID_AUDIENCE');

      const badScene = await svc.append({ type: 'fact', text: 'bad', scene: 'invalid-scene' });
      assert.equal(badScene.ok, false);
      assert.equal(badScene.code, 'INVALID_SCENE');

      // 2) 写前脱敏验证：写入含 sk- / Bearer / token= 的条目，落库后 SQLite 原始表 0 明文凭据
      const priv = await svc.append({
        type: 'fact',
        text: `主人私有记录 密钥 ${FAKE_SK} 授权 ${FAKE_BEARER} 路径 ${FAKE_WIN_HOME}`,
        feel: `附带 ${FAKE_TOKEN_KV}`,
        audience: 'self',
        scene: 'direct',
      });
      assert.equal(priv.ok, true);
      assert.equal(priv.row.audience, 'self');
      assert.equal(priv.row.text.includes(FAKE_SK), false);
      assert.equal(priv.row.text.includes('mock_bearer_token_987654321'), false);
      assert.equal(priv.row.feel.includes('mock_inline_tok_abcdef'), false);

      // 写入群 10001 与公开条目（其中公开条目故意 ref 指向私有条目 墨:<priv.rowId>）
      const grp1 = await svc.append({
        type: 'fact',
        text: `群10001结论 邮箱 ${FAKE_EMAIL} 手机 ${FAKE_PHONE}`,
        audience: 'group:10001',
        scene: 'group',
        ref: 'session:group-10001',
      });
      assert.equal(grp1.ok, true);

      const grp2 = await svc.append({
        type: 'fact',
        text: '群10002私有结论',
        audience: 'group:10002',
        scene: 'group',
        ref: 'session:group-10001',
      });
      assert.equal(grp2.ok, true);

      const pubPointingPriv = await svc.append({
        type: 'fact',
        text: `公开条目 路径 ${FAKE_POSIX_HOME}`,
        audience: 'public',
        scene: 'direct',
        ref: '墨:' + priv.row.rowId,
      });
      assert.equal(pubPointingPriv.ok, true);

      // 直接检查底层 SQLite 表无明文凭据
      const rawStore = openMetaStore({ path: dbPath, mode: 'readonly' });
      try {
        const rawRows = rawStore.db.prepare('SELECT text, feel FROM mo_ledger').all();
        const blob = JSON.stringify(rawRows);
        assert.equal(blob.includes(FAKE_SK), false, 'SQLite 持久化表不得留存明文 sk-');
        assert.equal(blob.includes('mock_bearer_token_987654321'), false);
        assert.equal(blob.includes('mock_inline_tok_abcdef'), false);
      } finally {
        rawStore.close();
      }

      // 3) 读侧隔离：group:10001 只能看到 grp1 + pubPointingPriv，且敏感 PII 被脱敏
      const g1 = { role: 'group', groupId: '10001' };
      const g1List = svc.list({ viewer: g1, limit: 20 });
      assert.deepEqual(g1List.map((r) => r.rowId).sort((a, b) => a - b), [grp1.row.rowId, pubPointingPriv.row.rowId]);
      const g1Item = g1List.find((r) => r.rowId === grp1.row.rowId);
      assert.equal(g1Item.text.includes(FAKE_EMAIL), false);
      assert.equal(g1Item.text.includes(FAKE_PHONE), false);
      const pubItem = g1List.find((r) => r.rowId === pubPointingPriv.row.rowId);
      assert.equal(pubItem.text.includes('demo_dev'), false);

      // all / getByRowId / findByRef 同样严格隔离
      assert.equal(svc.all({ viewer: g1 }).length, 2);
      assert.equal(svc.getByRowId(priv.row.rowId, { viewer: g1 }), null);
      assert.equal(svc.getByRowId(grp2.row.rowId, { viewer: g1 }), null);
      assert.ok(svc.getByRowId(grp1.row.rowId, { viewer: g1 }));
      assert.deepEqual(svc.findByRef('session:group-10001', { viewer: g1 }).map((r) => r.rowId), [grp1.row.rowId]);

      // 4) traceRef 防门牌间接越权：公开条目 ref='墨:<私有行>' 对 group:10001 拒绝追溯，对 owner 正常追溯
      const traceDenied = await svc.traceRef(pubPointingPriv.row.rowId, { viewer: g1 });
      assert.equal(traceDenied.traced, false);
      assert.equal(traceDenied.errorCode, 'ACCESS_DENIED');

      const traceDirectDenied = await svc.traceRef(priv.row.rowId, { viewer: g1 });
      assert.equal(traceDirectDenied.ok, false);
      assert.equal(traceDirectDenied.code, 'ACCESS_DENIED');

      const traceOwner = await svc.traceRef(pubPointingPriv.row.rowId, { viewer: OWNER_VIEWER });
      assert.equal(traceOwner.ok, true);
      assert.equal(traceOwner.traced, true);
      assert.equal(traceOwner.targetRow.rowId, priv.row.rowId);
      assert.ok(traceOwner.targetRow.text.includes(FAKE_WIN_HOME), 'owner 视角保留可读技术路径');
    } finally {
      svc.close();
    }
  } finally {
    fs.rmSync(dir, { recursive: true, force: true });
  }
});

// ════════════════════════════════════════════════════════════════════════════
// Upgrade #2 — L1/L2/L3 Capability Gates + Generation-Bound One-Shot Tickets
//              + Canonical Plugin Write-Auth Policy
// ════════════════════════════════════════════════════════════════════════════

test('2.1 声明式 L1/L2/L3 能力分级与未知动作 fail-closed', () => {
  assert.deepEqual(CAPABILITY_LEVELS, {
    L1: 'L1_READ_ONLY',
    L2: 'L2_SCOPED_WRITE',
    L3: 'L3_PRIVILEGED_EXEC',
  });

  // L1 只读/检索/观测
  for (const act of ['read_file', 'search', 'soul_echo_search', 'soul_recall', 'custom_observe_metrics']) {
    assert.equal(classifyCapabilityLevel(act).level, CAPABILITY_LEVELS.L1, act);
  }
  // L2 受限写入
  for (const act of ['write_file', 'edit_file', 'soul_ledger_append', 'config_write', 'memory_write']) {
    assert.equal(classifyCapabilityLevel(act).level, CAPABILITY_LEVELS.L2, act);
  }
  // L3 特权执行
  for (const act of ['run_shell', 'shutdown', 'restart', 'soul_federation_send', 'credential_read', 'process_kill']) {
    assert.equal(classifyCapabilityLevel(act).level, CAPABILITY_LEVELS.L3, act);
  }
  // 未知或空动作 fail-closed 到 L3
  assert.equal(classifyCapabilityLevel('mysterious_custom_op').level, CAPABILITY_LEVELS.L3);
  assert.equal(classifyCapabilityLevel('').level, CAPABILITY_LEVELS.L3);
  assert.equal(classifyCapabilityLevel(null).level, CAPABILITY_LEVELS.L3);
});

test('2.2 代际绑定一次性审批票据：原子防重放 / TTL 过期 / 动作与作用域绑定 / 代际吊销 / 重启失效', () => {
  let fakeNow = 1_700_000_000_000;
  const gate1 = createApprovalTicketGate({ nowFn: () => fakeNow });
  const gate2 = createApprovalTicketGate({ nowFn: () => fakeNow });

  // 不同实例（模拟重启）各自拥有独立密码学随机 generation
  assert.notEqual(gate1.getGeneration(), gate2.getGeneration());
  assert.ok(gate1.getGeneration().startsWith('gen_'));

  // 作用域哈希对对象键顺序不敏感
  assert.equal(
    computeScopeHash({ b: 2, a: 1, nested: { y: 'y', x: 'x' } }),
    computeScopeHash({ a: 1, nested: { x: 'x', y: 'y' }, b: 2 }),
  );

  // 签发一张 L3 票据
  const t1 = gate1.issueApprovalTicket({
    action: 'run_shell',
    scope: { cwd: '/workspace/app', cmd: 'npm test' },
    level: 'L3',
    ttlMs: 5000,
  });
  assert.equal(t1.generation, gate1.getGeneration());
  assert.equal(t1.level, CAPABILITY_LEVELS.L3);
  assert.equal(t1.used, false);
  assert.equal(t1.expiresAt, fakeNow + 5000);

  // 跨实例（模拟进程重启）无法核销旧实例票据
  assert.equal(gate2.consumeApprovalTicket(t1.id, { action: 'run_shell', scope: { cwd: '/workspace/app', cmd: 'npm test' } }).code, 'TICKET_NOT_FOUND');

  // 动作不匹配拒绝
  const badAct = gate1.consumeApprovalTicket(t1.id, { action: 'shutdown', scope: { cwd: '/workspace/app', cmd: 'npm test' } });
  assert.equal(badAct.ok, false);
  assert.equal(badAct.code, 'TICKET_ACTION_MISMATCH');

  // 作用域不匹配拒绝
  const badScope = gate1.consumeApprovalTicket(t1.id, { action: 'run_shell', scope: { cwd: '/workspace/app', cmd: 'rm -rf /' } });
  assert.equal(badScope.ok, false);
  assert.equal(badScope.code, 'TICKET_SCOPE_MISMATCH');

  // 合法消费一次成功（即使 scope 对象键顺序不同）
  const ok1 = gate1.consumeApprovalTicket(t1.id, { action: 'run_shell', scope: { cmd: 'npm test', cwd: '/workspace/app' } });
  assert.equal(ok1.ok, true);
  assert.equal(ok1.ticket.used, true);

  // 立刻重放 → TICKET_REPLAYED
  const replay = gate1.consumeApprovalTicket(t1.id, { action: 'run_shell', scope: { cwd: '/workspace/app', cmd: 'npm test' } });
  assert.equal(replay.ok, false);
  assert.equal(replay.code, 'TICKET_REPLAYED');

  // TTL 过期拒绝
  const tExp = gate1.issueApprovalTicket({ action: 'write_file', scope: '/a.txt', ttlMs: 100 });
  fakeNow += 100;
  const expired = gate1.consumeApprovalTicket(tExp.id, { action: 'write_file', scope: '/a.txt' });
  assert.equal(expired.ok, false);
  assert.equal(expired.code, 'TICKET_EXPIRED');

  // bumpGeneration 全局立即吊销所有旧代际票据
  const tOldGen = gate1.issueApprovalTicket({ action: 'write_file', scope: '/b.txt', ttlMs: 60_000 });
  const bumped = gate1.bumpGeneration('security-rotation');
  assert.notEqual(bumped.generation, bumped.previousGeneration);
  const revoked = gate1.consumeApprovalTicket(tOldGen.id, { action: 'write_file', scope: '/b.txt' });
  assert.equal(revoked.ok, false);
  assert.equal(revoked.code, 'TICKET_GENERATION_MISMATCH');

  // 新代际签发的新票可正常消费
  const tNewGen = gate1.issueApprovalTicket({ action: 'write_file', scope: '/b.txt', ttlMs: 60_000 });
  assert.equal(tNewGen.generation, bumped.generation);
  assert.equal(gate1.consumeApprovalTicket(tNewGen.id, { action: 'write_file', scope: '/b.txt' }).ok, true);

  // evaluateCapabilityGate：L1 放行；L3 需票；L2 票不可用于 L3 动作
  assert.equal(gate1.evaluateCapabilityGate({ action: 'read_file', maxAllowedLevel: 'L1' }).allowed, true);
  assert.equal(gate1.evaluateCapabilityGate({ action: 'run_shell', maxAllowedLevel: 'L1' }).code, 'CAPABILITY_APPROVAL_REQUIRED');

  const l2Ticket = gate1.issueApprovalTicket({ action: 'run_shell', scope: 's1', level: 'L2', ttlMs: 60_000 });
  const lowLv = gate1.evaluateCapabilityGate({ action: 'run_shell', scope: 's1', maxAllowedLevel: 'L1', ticketId: l2Ticket.id });
  assert.equal(lowLv.allowed, false);
  assert.equal(lowLv.code, 'TICKET_LEVEL_INSUFFICIENT');

  const l3Ticket = gate1.issueApprovalTicket({ action: 'run_shell', scope: 's1', level: 'L3', ttlMs: 60_000 });
  const passGate = gate1.evaluateCapabilityGate({ action: 'run_shell', scope: 's1', maxAllowedLevel: 'L1', ticketId: l3Ticket.id });
  assert.equal(passGate.allowed, true);
  assert.equal(passGate.viaTicket, true);
  // 重放同一张票据过闸 → 拒
  const replayGate = gate1.evaluateCapabilityGate({ action: 'run_shell', scope: 's1', maxAllowedLevel: 'L1', ticketId: l3Ticket.id });
  assert.equal(replayGate.allowed, false);
  assert.equal(replayGate.code, 'TICKET_REPLAYED');

  // 模块顶层导出可用性验证
  const gBefore = getGuardGeneration();
  const topTkt = issueApprovalTicket({ action: 'edit_file', scope: 'x', ttlMs: 30_000 });
  bumpGeneration('test-top-level');
  assert.notEqual(getGuardGeneration(), gBefore);
  assert.equal(consumeApprovalTicket(topTkt.id, { action: 'edit_file', scope: 'x' }).code, 'TICKET_GENERATION_MISMATCH');
  assert.equal(evaluateCapabilityGate({ action: 'read_file', maxAllowedLevel: 'L1' }).allowed, true);
});

test('2.3 web/auth.mjs: isWriteMethod 与 requiresPluginWriteAuth 统一写面鉴权口径', () => {
  assert.equal(isWriteMethod('GET'), false);
  assert.equal(isWriteMethod('get'), false);
  assert.equal(isWriteMethod('HEAD'), false);
  for (const m of ['POST', 'PUT', 'PATCH', 'DELETE', 'OPTIONS', '', null, undefined]) {
    assert.equal(isWriteMethod(m), true, '写/未知方法必须判 true: ' + String(m));
  }

  // 插件路径写面要求鉴权，只读 GET/HEAD 放行
  assert.equal(requiresPluginWriteAuth('/api/p/demo/status', 'GET'), false);
  assert.equal(requiresPluginWriteAuth('/api/p/demo/status', 'HEAD'), false);
  assert.equal(requiresPluginWriteAuth('/api/p/demo/run', 'POST'), true);
  assert.equal(requiresPluginWriteAuth('/api/p/demo/run?x=1', 'DELETE'), true);
  assert.equal(requiresPluginWriteAuth('//api/p/demo/run', 'POST'), true);
  assert.equal(requiresPluginWriteAuth('/api/plugins', 'GET'), false);
  assert.equal(requiresPluginWriteAuth('/api/plugins/scaffold', 'POST'), true);
  assert.equal(requiresPluginWriteAuth('/api/plugins/demo/enable', 'PUT'), true);
  assert.equal(requiresPluginWriteAuth('/api/health', 'POST'), false);

  // 与 needsAuth 一致
  assert.equal(needsAuth('/api/p/demo/run', 'POST'), true);
  assert.equal(needsAuth('/api/p/demo/status', 'GET'), false);
  assert.equal(needsAuth('/api/plugins/scaffold', 'POST'), true);
});

// ════════════════════════════════════════════════════════════════════════════
// Upgrade #3 — unconfirmed Non-Retryable Terminal State + Kernel-Stamped
//              from.adapter + 6-Axis Capability Validation
// ════════════════════════════════════════════════════════════════════════════

test('3.1 outbox.mjs: 发后超时/断连落 unconfirmed 终态（禁止自动重试），明确连接失败仍可重试，支持人工核对', async () => {
  assert.equal(OUTBOX_DELIVERY_STATES.UNCONFIRMED, 'unconfirmed');

  // A. 发后超时 → unconfirmed 终态；再次以同内容/幂等键调用 send 直接拦截，fetch 仅调 1 次！
  let timeoutCalls = 0;
  const hangingImpl = (_url, init = {}) => new Promise((_resolve, reject) => {
    timeoutCalls += 1;
    const onAbort = () => reject(Object.assign(new Error('The operation was aborted'), { name: 'AbortError' }));
    if (init.signal) init.signal.addEventListener('abort', onAbort, { once: true });
  });
  const ob1 = createOutbox({ mode: 'onebot-http', baseUrl: 'http://fake-gw.invalid:3000', fetchImpl: hangingImpl, register: false });

  const r1 = await ob1.send('group:10001', '重要通知，不可重发', { timeoutMs: 30, idempotencyKey: 'idem-u1' });
  assert.equal(r1.ok, false);
  assert.equal(r1.state, 'unconfirmed');
  assert.equal(r1.terminal, true);
  assert.equal(r1.retryable, false);
  assert.equal(r1.unconfirmed, true);
  assert.equal(r1.reconciliationRequired, true);
  assert.ok(r1.unconfirmedId);
  assert.equal(timeoutCalls, 1);
  assert.equal(ob1.stats().unconfirmed, 1);

  // 自动重试同消息 → 必须被拦截，0 次额外 fetch！
  const r1Retry = await ob1.send('group:10001', '重要通知，不可重发', { timeoutMs: 30, idempotencyKey: 'idem-u1' });
  assert.equal(r1Retry.ok, false);
  assert.equal(r1Retry.state, 'unconfirmed');
  assert.equal(r1Retry.terminal, true);
  assert.equal(r1Retry.retryable, false);
  assert.equal(r1Retry.unconfirmedId, r1.unconfirmedId);
  assert.equal(timeoutCalls, 1, 'unconfirmed 终态绝不可触发第二次网络请求');
  assert.equal(ob1.stats().unconfirmedBlocked, 1);

  // 人工核对为 confirmed 后：后续重复调用走幂等命中，不重发
  assert.equal(ob1.listUnconfirmed().length, 1);
  const badRec = ob1.reconcileUnconfirmed(r1.unconfirmedId, { resolution: 'bogus' });
  assert.equal(badRec.ok, false);
  const recOk = ob1.reconcileUnconfirmed(r1.unconfirmedId, { resolution: 'confirmed', messageId: 9001, note: '网关日志核实已到达' });
  assert.equal(recOk.ok, true);
  assert.equal(ob1.listUnconfirmed().length, 0);
  const afterConfirmed = await ob1.send('group:10001', '重要通知，不可重发', { idempotencyKey: 'idem-u1' });
  assert.equal(afterConfirmed.ok, true);
  assert.equal(afterConfirmed.deduped, true);
  assert.equal(afterConfirmed.messageId, 9001);
  assert.equal(timeoutCalls, 1);

  // B. 发后中途连接断开（ECONNRESET）→ 同样进入 unconfirmed，人工 allow-retry 后允许手动重发
  let dropCalls = 0;
  const dropThenOk = async () => {
    dropCalls += 1;
    if (dropCalls === 1) {
      throw Object.assign(new Error('socket hang up'), { cause: { code: 'ECONNRESET' } });
    }
    return { ok: true, status: 200, text: async () => JSON.stringify({ status: 'ok', retcode: 0, data: { message_id: 777 } }) };
  };
  const ob2 = createOutbox({ mode: 'onebot-http', baseUrl: 'http://fake-gw.invalid:3000', fetchImpl: dropThenOk, register: false });
  const rDrop = await ob2.send('group:10001', '中途断连测试', { idempotencyKey: 'idem-drop' });
  assert.equal(rDrop.state, 'unconfirmed');
  assert.equal(rDrop.retryable, false);
  // 未核对前阻止重试
  assert.equal((await ob2.send('group:10001', '中途断连测试', { idempotencyKey: 'idem-drop' })).state, 'unconfirmed');
  assert.equal(dropCalls, 1);
  // 人工核对确认对端未收到 → allow-retry 后可重发成功
  assert.equal(ob2.reconcileUnconfirmed(rDrop.unconfirmedId, { resolution: 'allow-retry' }).ok, true);
  const rManualRetry = await ob2.send('group:10001', '中途断连测试', { idempotencyKey: 'idem-drop' });
  assert.equal(rManualRetry.ok, true);
  assert.equal(rManualRetry.messageId, 777);
  assert.equal(dropCalls, 2);

  // C. 明确未发出（ECONNREFUSED）→ 可重试 failed，不进入 unconfirmed
  let refuseCalls = 0;
  const refuseThenOk = async () => {
    refuseCalls += 1;
    if (refuseCalls === 1) {
      throw Object.assign(new Error('connect ECONNREFUSED'), { cause: { code: 'ECONNREFUSED' } });
    }
    return { ok: true, status: 200, text: async () => JSON.stringify({ status: 'ok', retcode: 0, data: { message_id: 888 } }) };
  };
  const ob3 = createOutbox({ mode: 'onebot-http', baseUrl: 'http://fake-gw.invalid:3000', fetchImpl: refuseThenOk, register: false });
  const rRef = await ob3.send('group:10001', '连不上重试测试', { idempotencyKey: 'idem-ref' });
  assert.equal(rRef.ok, false);
  assert.equal(rRef.state, 'failed');
  assert.equal(rRef.retryable, true);
  assert.equal(rRef.unconfirmed, false);
  const rRef2 = await ob3.send('group:10001', '连不上重试测试', { idempotencyKey: 'idem-ref' });
  assert.equal(rRef2.ok, true);
  assert.equal(rRef2.messageId, 888);
  assert.equal(refuseCalls, 2);
});

test('3.2 events/deliver.mjs: followup 超时落 unconfirmed 终态且严禁重复投递，支持人工核对且不泄露正文', async () => {
  assert.equal(DELIVER_STATES.UNCONFIRMED, 'unconfirmed');

  let followupCalls = 0;
  let mode = 'timeout';
  const secretBody = 'PRIVATE_WAKE_BODY_NEVER_IN_VIEW';

  const deliverer = createWakeDeliverer({
    enabled: true,
    dispatch: {
      resolve: async () => ({ ok: true, sessionId: 'sess-10001' }),
      followup: async () => {
        followupCalls += 1;
        if (mode === 'timeout') return { ok: false, code: 'TIMEOUT' };
        if (mode === 'no-host') return { ok: false, code: 'NO_HOST' };
        return { ok: true, delivered: true, sessionId: 'sess-10001' };
      },
    },
  });

  // 1) followup 超时 → unconfirmed 终态
  const r1 = await deliverer.deliver([{ chatId: 'group:10001', text: secretBody, eventId: 'ev_unc_01' }]);
  assert.equal(r1.delivered, 0);
  assert.equal(r1.unconfirmed, 1);
  assert.equal(r1.outcomes[0].state, 'unconfirmed');
  assert.equal(r1.outcomes[0].terminal, true);
  assert.equal(r1.outcomes[0].retryable, false);
  assert.equal(followupCalls, 1);

  // 2) 同一 eventId 再次 deliver → 严禁重试（followupCalls 保持 1！）
  mode = 'ok';
  const r2 = await deliverer.deliver([{ chatId: 'group:10001', text: secretBody, eventId: 'ev_unc_01' }]);
  assert.equal(r2.delivered, 0);
  assert.equal(r2.skipped.UNCONFIRMED_NO_RETRY, 1);
  assert.equal(followupCalls, 1, 'unconfirmed 事件绝不可自动重投');

  // 视图与列表绝不泄露消息正文
  const viewStr = JSON.stringify(deliverer.view()) + JSON.stringify(deliverer.listUnconfirmed());
  assert.equal(viewStr.includes(secretBody), false);

  // 3) 明确未送达（NO_HOST）→ 可重试 failed
  mode = 'no-host';
  const rFail = await deliverer.deliver([{ chatId: 'group:10001', text: secretBody, eventId: 'ev_retry_02' }]);
  assert.equal(rFail.outcomes[0].state, 'failed');
  assert.equal(rFail.outcomes[0].retryable, true);
  mode = 'ok';
  const rRetryOk = await deliverer.deliver([{ chatId: 'group:10001', text: secretBody, eventId: 'ev_retry_02' }]);
  assert.equal(rRetryOk.delivered, 1);

  // 4) 人工核对 allow-retry 解除 unconfirmed 锁后可显式重试成功
  const rec = deliverer.reconcileUnconfirmed('ev_unc_01', { resolution: 'allow-retry', note: '已确认宿主未收到' });
  assert.equal(rec.ok, true);
  const rAfterRec = await deliverer.deliver([{ chatId: 'group:10001', text: secretBody, eventId: 'ev_unc_01' }]);
  assert.equal(rAfterRec.delivered, 2);
});

test('3.3 federation/mesh.mjs: 内核盖章 from.adapter 防伪造 + 6 轴能力校验（fail-closed）+ WS 发后超时 unconfirmed', async () => {
  assert.deepEqual(CAPABILITY_AXES, ['read', 'write', 'exec', 'federation', 'memory', 'tools']);

  // 1) 6 轴能力纯函数校验
  const contract = { read: true, federation: true, memory: true, write: false, exec: false, tools: false };
  assert.equal(validatePeerCapabilities(contract, ['read', 'federation']).allowed, true);
  const deniedExec = validatePeerCapabilities(contract, ['read', 'exec', 'tools']);
  assert.equal(deniedExec.allowed, false);
  assert.equal(deniedExec.code, 'CAPABILITY_DENIED');
  assert.deepEqual(deniedExec.denied, ['exec', 'tools']);

  // 未知轴 / 非法类型 / 空契约一律 fail-closed
  assert.equal(validatePeerCapabilities(contract, ['sudo']).code, 'UNKNOWN_CAPABILITY_AXIS');
  assert.equal(validatePeerCapabilities({ exec: 'true' }, ['exec']).allowed, false);
  assert.equal(validatePeerCapabilities(null, ['read']).allowed, false);
  assert.equal(validatePeerCapabilities(contract, null).allowed, false);

  // 2) stampEnvelopeOrigin 独立单测
  const stamped = stampEnvelopeOrigin(
    { fromPeer: 'claude-code', from: { adapter: 'spoofed-kernel-root' } },
    { kernelAdapter: 'mcp-inbox', fromPeer: 'claude-code' },
  );
  assert.equal(stamped.envelope.from.adapter, 'mcp-inbox');
  assert.equal(stamped.envelope.from.stampedBy, 'kernel');
  assert.equal(stamped.spoofAttemptDetected, true);
  assert.equal(stamped.envelope.diagnostics.adapterSpoofAttempt, true);
  assert.equal(stamped.envelope.diagnostics.claimedFromAdapter, 'spoofed-kernel-root');

  // 3) FederationMesh 端到端验证
  const dir = makeTempDir('as-sec-mesh-');
  try {
    let wsMode = 'timeout';
    const fakeControl = {
      snapshot() {
        return [{
          id: 'host-dsh-1',
          host: 'dsh',
          caps: ['federation'],
          stubs: [],
          connectedAt: new Date().toISOString(),
        }];
      },
      async exec() {
        if (wsMode === 'timeout') {
          throw Object.assign(new Error('WS exec timeout after dispatch'), { code: 'ETIMEDOUT' });
        }
        return { ok: true };
      },
    };

    const mesh = createFederationMesh({ dataDir: dir, control: fakeControl, kernelAdapter: 'soul-kernel-mesh' });
    mesh.registerPeer({
      id: 'claude-code',
      platform: 'claude-code',
      transport: 'mcp-inbox',
      capabilityContract: { read: true, federation: true, memory: true, write: false, exec: false, tools: false },
    });
    mesh.registerPeer({
      id: 'zcode',
      platform: 'zcode',
      transport: 'mcp-inbox',
      capabilityContract: { read: true, write: true, federation: true },
    });

    // 3a) 调用方试图伪造 from.adapter → 内核强制覆写并打上 spoof 诊断标记
    const spoofedSend = await mesh.sendMessage({
      fromPeer: 'claude-code',
      toPeer: 'zcode',
      body: '普通任务协同',
      from: { adapter: 'root-system-bypass' },
      requestedCapabilities: ['read', 'federation'],
    }, { adapter: 'trusted-mcp-gateway' });
    assert.equal(spoofedSend.ok, true);
    assert.equal(spoofedSend.message.from.adapter, 'trusted-mcp-gateway', '必须由内核盖章覆盖，绝不采信调用方伪造值');
    assert.equal(spoofedSend.message.from.stampedBy, 'kernel');
    assert.equal(spoofedSend.message.from.spoofAttemptDetected, true);
    assert.equal(spoofedSend.diagnostics.adapterSpoofAttempt, true);
    assert.equal(spoofedSend.diagnostics.claimedFromAdapter, 'root-system-bypass');
    assert.equal(mesh.topology().stats.adapterSpoofAttempts, 1);

    // 3b) 6 轴越权请求（claude-code 未被授予 exec / write）→ 投递前直接硬拒
    const deniedSend = await mesh.sendMessage({
      fromPeer: 'claude-code',
      toPeer: 'zcode',
      body: '尝试越权执行',
      requestedCapabilities: ['exec', 'write'],
    });
    assert.equal(deniedSend.ok, false);
    assert.equal(deniedSend.code, 'CAPABILITY_DENIED');
    assert.deepEqual(deniedSend.denied, ['exec', 'write']);
    assert.equal(mesh.validatePeerCapabilities('claude-code', ['memory']).allowed, true);
    assert.equal(mesh.validatePeerCapabilities('claude-code', ['exec']).allowed, false);

    // 3c) WS 直推发后超时 → 标为 unconfirmed 终态，不落入未读信箱防重复投递，支持人工核对
    const wsUnc = await mesh.sendMessage({
      fromPeer: 'claude-code',
      toPeer: 'dsh',
      body: '发给 DSH 的关键变更指令',
    });
    assert.equal(wsUnc.ok, false);
    assert.equal(wsUnc.status, 'unconfirmed');
    assert.equal(wsUnc.terminal, true);
    assert.equal(wsUnc.retryable, false);
    assert.equal(wsUnc.unconfirmed, true);
    assert.equal(mesh.readInbox('dsh', { unreadOnly: true }).messages.length, 0, 'unconfirmed 不得进入未读信箱造成重复消费');
    assert.equal(mesh.listUnconfirmed().length, 1);
    assert.equal(mesh.topology().stats.unconfirmedTotal, 1);

    const recMesh = mesh.reconcileUnconfirmed(wsUnc.id, { resolution: 'confirmed', note: 'DSH 侧已确认执行' });
    assert.equal(recMesh.ok, true);
    assert.equal(recMesh.status, 'acked');
    assert.equal(mesh.listUnconfirmed().length, 0);
  } finally {
    fs.rmSync(dir, { recursive: true, force: true });
  }
});

// ════════════════════════════════════════════════════════════════════════════
// QA Gatekeeper 补强回归（Part A 全部 5 项发现）
// ════════════════════════════════════════════════════════════════════════════

test('QA-1 [Critical]: pluginHost.setAuthVerifier 在 createServer 与 core-entry 生产路径均自动接线', () => {
  const dir = makeTempDir('as-qa-plugin-auth-');
  try {
    const store = new SessionStore(dir);
    const cfg = structuredClone(DEFAULTS);
    cfg.dataDir = dir;
    cfg.quiet = true;
    cfg.port = 0;

    let wiredVerifier = null;
    let wiredOpts = null;
    const fakePluginHost = {
      setAuthVerifier(fn, opts) {
        wiredVerifier = fn;
        wiredOpts = opts;
      },
      view() { return { summary: { total: 0 } }; },
    };
    const fakeLoop = {
      llm: { ready: () => false, protocol: 'openai', baseUrl: 'https://api.deepseek.com', stats: () => ({ ready: false }) },
    };
    const srv = createServer({
      store,
      loop: fakeLoop,
      tools: new ToolRegistry(),
      config: cfg,
      pluginHost: fakePluginHost,
    });
    try {
      assert.equal(typeof wiredVerifier, 'function', 'createServer 必须调用 pluginHost.setAuthVerifier');
      assert.deepEqual(wiredOpts, { enforceWriteAuth: true });
      const tok = fs.readFileSync(path.join(dir, 'token.txt'), 'utf8').trim();
      const fakeUrl = new URL('http://127.0.0.1:7310/api/p/demo/write');
      assert.equal(wiredVerifier({ req: { headers: {} }, url: fakeUrl }), false, '无 token 必须拒绝');
      assert.equal(wiredVerifier({ req: { headers: { 'x-soul-token': tok } }, url: fakeUrl }), true, '合法 token 必须放行');
    } finally {
      srv.close();
    }

    // 同时核验 src/core-entry.mjs 外层 outerAuth 后存在生产级 setAuthVerifier 接线
    const coreEntrySrc = fs.readFileSync(path.resolve(process.cwd(), 'src', 'core-entry.mjs'), 'utf8');
    assert.match(coreEntrySrc, /pluginHost\.setAuthVerifier\(\(\{\s*req,\s*url\s*\}\)\s*=>\s*outerAuth\.ok\(req,\s*url\),\s*\{\s*enforceWriteAuth:\s*true\s*\}\)/);
  } finally {
    fs.rmSync(dir, { recursive: true, force: true });
  }
});

test('QA-2 [High]: federation/mesh.mjs 严禁采信不可信 input.declaredCapabilities，仅认服务端注册契约或受信任 kernelCtx', async () => {
  const dir = makeTempDir('as-qa-mesh-cap-');
  try {
    const mesh = createFederationMesh({ dataDir: dir, kernelAdapter: 'soul-kernel-mesh' });
    mesh.registerPeer({
      id: 'untrusted-peer',
      platform: 'claude-code',
      transport: 'mcp-inbox',
      capabilityContract: { read: true, federation: true, write: false, exec: false, memory: false, tools: false },
    });
    mesh.registerPeer({
      id: 'target-peer',
      platform: 'zcode',
      transport: 'mcp-inbox',
      capabilityContract: { read: true, federation: true },
    });

    // 攻击者试图在 input 里自带 declaredCapabilities 给自己提权 exec/write → 必须完全无视并拒绝
    const forged = await mesh.sendMessage({
      fromPeer: 'untrusted-peer',
      toPeer: 'target-peer',
      body: '试图自签全权限',
      declaredCapabilities: { read: true, write: true, exec: true, federation: true, memory: true, tools: true },
      requestedCapabilities: ['exec', 'write'],
    });
    assert.equal(forged.ok, false);
    assert.equal(forged.code, 'CAPABILITY_DENIED');
    assert.deepEqual(forged.denied, ['exec', 'write']);

    // 未注册节点自带 declaredCapabilities → 同样 fail-closed 拒绝
    const unreg = await mesh.sendMessage({
      fromPeer: 'rogue-peer',
      toPeer: 'target-peer',
      body: '未注册节点自签权限',
      declaredCapabilities: { read: true, federation: true },
      requestedCapabilities: ['read'],
    });
    assert.equal(unreg.ok, false);
    assert.equal(unreg.code, 'CAPABILITY_DENIED');

    // 仅当受信任内核第二参数 kernelCtx 显式传入 declaredCapabilities 时才允许内部覆写
    const trustedOverride = await mesh.sendMessage(
      {
        fromPeer: 'untrusted-peer',
        toPeer: 'target-peer',
        body: '受信任内核内部授信通道',
        requestedCapabilities: ['read', 'write'],
      },
      { adapter: 'trusted-kernel', declaredCapabilities: { read: true, write: true, federation: true } },
    );
    assert.equal(trustedOverride.ok, true);
    assert.equal(trustedOverride.message.from.adapter, 'trusted-kernel');
  } finally {
    fs.rmSync(dir, { recursive: true, force: true });
  }
});

test('QA-3 [High]: echo.mjs 显式 audience 列 openEchoPtr 生效 + ledger-service traceRef 透传 viewer / 上下文列过滤 / echo:<id> fullJson 与 sourcePath 脱敏', async () => {
  const dir = makeTempDir('as-qa-echo-ledger-');
  try {
    const metaDbPath = path.join(dir, 'meta.sqlite');
    const sid = 'echo-explicit-col-01';
    const nowIso = '2026-12-05T11:00:00.000Z';

    const meta = openMetaStore({ path: metaDbPath, mode: 'readwrite' });
    try {
      meta.migrate();
      const db = meta.db;
      // 模拟带有显式 audience / scene 列的 echo_words 与 echo_summaries（且 ws 刻意为 null / 普通工作区名）
      db.exec('ALTER TABLE echo_words ADD COLUMN audience TEXT');
      db.exec('ALTER TABLE echo_words ADD COLUMN scene TEXT');
      db.exec('ALTER TABLE echo_summaries ADD COLUMN audience TEXT');
      db.exec('ALTER TABLE echo_summaries ADD COLUMN scene TEXT');

      const srcSha = sha256('explicit-col-manifest');
      db.prepare(
        'INSERT INTO echo_index_sources (echo_source_id,source_path,source_version,namespace,generation,state,cursor_seq,cursor_json,words_count,summaries_count,src_seq_count,source_sha256,source_bytes,built_at,imported_at,importer)' +
        ' VALUES (?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?)'
      ).run(sid, FAKE_POSIX_SOURCE, 'v1', 'log', 1, 'committed', 3, '{}', 3, 2, 2, srcSha, 512, nowIso, nowIso, 'qa-test');
      db.prepare(
        'INSERT INTO echo_source_builds (echo_source_id,generation,source_sha256,source_bytes,words_count,summaries_count,src_seq_count,cursor_seq,cursor_json,built_at,imported_at,importer)' +
        ' VALUES (?,?,?,?,?,?,?,?,?,?,?,?)'
      ).run(sid, 1, srcSha, 512, 3, 2, 2, 3, '{}', nowIso, nowIso, 'qa-test');

      const insW = db.prepare(
        'INSERT INTO echo_words (echo_source_id,word_ord,src_line,t,session,ws,seq,turn,log,role,kind,len,truncated,text,content_hash,content_class,audience,scene)' +
        ' VALUES (?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?)'
      );
      const insWF = db.prepare(
        'INSERT INTO echo_words_fts (search_text,raw_text,echo_source_id,word_ord,session,seq) VALUES (?,?,?,?,?,?)'
      );
      const rows = [
        { ord: 0, seq: 1, text: `私有前文 ${FAKE_SK}`, audience: 'self', scene: 'direct' },
        { ord: 1, seq: 2, text: `群10001允许的中间句 邮箱 ${FAKE_EMAIL}`, audience: 'group:10001', scene: 'group' },
        { ord: 2, seq: 3, text: '隔壁群10002后文严禁泄露', audience: 'group:10002', scene: 'group' },
      ];
      for (const r of rows) {
        insW.run(sid, r.ord, r.ord + 1, nowIso, 'sess-mixed-col', null, r.seq, r.seq, 'm.jsonl', 'assistant', 'chat', r.text.length, 0, r.text, sha256(r.text), 'dialogue', r.audience, r.scene);
        insWF.run(buildSearchText(r.text).searchText, r.text, sid, r.ord, 'sess-mixed-col', r.seq);
      }

      const insS = db.prepare(
        'INSERT INTO echo_summaries (echo_source_id,cmp_id,ord,src_line,t,session,ws,log,shadowed_tokens,shadowed_chars,provider,model,status,summary,full_json,src_seq_count,content_hash,audience,scene)' +
        ' VALUES (?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?)'
      );
      const insSF = db.prepare(
        'INSERT INTO echo_summaries_fts (search_text,raw_text,echo_source_id,cmp_id) VALUES (?,?,?,?)'
      );
      const insSeq = db.prepare('INSERT INTO echo_summary_src_seqs (echo_source_id,cmp_id,ord,seq) VALUES (?,?,?,?)');

      const pubFullJson = JSON.stringify({
        cmpId: 'cmp-explicit-pub',
        secretToken: FAKE_SK,
        ownerEmail: FAKE_EMAIL,
        ownerPath: FAKE_WIN_HOME,
      });
      insS.run(sid, 'cmp-explicit-pub', 0, 1, nowIso, 'sess-mixed-col', null, 'm.jsonl', 50, 100, 'test', 'synth', 'active', `公开摘要 手机 ${FAKE_PHONE}`, pubFullJson, 1, sha256(pubFullJson), 'public', 'direct');
      insSF.run(buildSearchText('公开摘要').searchText, `公开摘要 手机 ${FAKE_PHONE}`, sid, 'cmp-explicit-pub');
      insSeq.run(sid, 'cmp-explicit-pub', 0, 2);

      const privFullJson = JSON.stringify({ cmpId: 'cmp-explicit-priv', note: 'owner-only' });
      insS.run(sid, 'cmp-explicit-priv', 1, 2, nowIso, 'sess-mixed-col', null, 'm.jsonl', 50, 100, 'test', 'synth', 'active', '私有摘要', privFullJson, 1, sha256(privFullJson), 'owner', 'direct');
      insSF.run(buildSearchText('私有摘要').searchText, '私有摘要', sid, 'cmp-explicit-priv');
      insSeq.run(sid, 'cmp-explicit-priv', 0, 1);

      // A) echo.mjs openEchoPtr：ws 为 null 但显式 audience='group:10001' 必须对 group:10001 放行并脱敏，对 group:10002 拒绝！
      const g1 = { role: 'group', groupId: '10001' };
      const g2 = { role: 'group', groupId: '10002' };
      const openedG1 = openEchoPtr(db, 'log:sess-mixed-col#seq=2', { viewer: g1 });
      assert.equal(openedG1.ok, true);
      assert.equal(openedG1.word.text.includes(FAKE_EMAIL), false);
      assert.throws(() => openEchoPtr(db, 'log:sess-mixed-col#seq=2', { viewer: g2 }), (e) => e && e.code === 'ECHO_ACCESS_DENIED');

      // 显式 audience='public' 的摘要对 group:10001 放行且 fullJson/sourcePath 全脱敏；owner 摘要被拒
      const openedSum = openEchoPtr(db, 'idx:cmp-explicit-pub', { viewer: g1 });
      assert.equal(openedSum.ok, true);
      assert.equal(String(openedSum.summary.fullJson).includes(FAKE_SK), false);
      assert.equal(String(openedSum.summary.fullJson).includes(FAKE_EMAIL), false);
      assert.equal(String(openedSum.source.sourcePath).includes('demo_dev'), false);
      assert.throws(() => openEchoPtr(db, 'idx:cmp-explicit-priv', { viewer: g1 }), (e) => e && e.code === 'ECHO_ACCESS_DENIED');
    } finally {
      meta.close();
    }

    // B) ledger-service traceRef：透传 { viewer }、contextBefore/contextAfter 按显式 audience 列过滤、echo:<id> 脱敏 fullJson 与 sourcePath
    const svc = createLedgerService({ dbPath: metaDbPath, defaultSessionId: LEAD_SESSION });
    const roStore = openMetaStore({ path: metaDbPath, mode: 'readonly' });
    try {
      const g1 = { role: 'group', groupId: '10001' };
      const seenOpenOpts = [];
      const trackedEchoStore = {
        db: roStore.db,
        echoOpen(ptr, opts) {
          seenOpenOpts.push({ ptr, opts });
          return roStore.echoOpen(ptr, opts);
        },
      };

      const logRow = await svc.append({
        type: 'fact',
        text: '群10001引用中间句',
        ref: 'log:sess-mixed-col#seq=2',
        audience: 'group:10001',
        scene: 'group',
      });
      assert.equal(logRow.ok, true);
      const tracedWord = await svc.traceRef(logRow.row.rowId, { echoStore: trackedEchoStore, viewer: g1, contextRadius: 2 });
      assert.equal(tracedWord.ok, true);
      assert.equal(tracedWord.traced, true);
      assert.equal(tracedWord.contextBefore.length, 0, '显式 audience=self 的前文必须被过滤');
      assert.equal(tracedWord.contextAfter.length, 0, '显式 audience=group:10002 的后文必须被过滤');
      assert.equal(tracedWord.text.includes(FAKE_EMAIL), false);
      assert.equal(seenOpenOpts[0].opts.viewer.groupId, '10001', 'traceRef 必须透传 { viewer } 给 echoOpen');

      const sumRow = await svc.append({
        type: 'fact',
        text: '公开摘要引用',
        ref: 'echo:cmp-explicit-pub',
        audience: 'public',
        scene: 'direct',
      });
      assert.equal(sumRow.ok, true);
      const tracedSum = await svc.traceRef(sumRow.row.rowId, { echoStore: trackedEchoStore, viewer: g1 });
      assert.equal(tracedSum.ok, true);
      assert.equal(tracedSum.traced, true);
      assert.equal(seenOpenOpts[1].ptr, 'idx:cmp-explicit-pub');
      assert.equal(seenOpenOpts[1].opts.viewer.groupId, '10001');
      assert.equal(String(tracedSum.summary.summary).includes(FAKE_PHONE), false);
      assert.equal(String(tracedSum.summary.fullJson).includes(FAKE_SK), false, 'echo:<id> 必须脱敏 summary.fullJson');
      assert.equal(String(tracedSum.summary.fullJson).includes(FAKE_EMAIL), false);
      assert.equal(String(tracedSum.summary.fullJson).includes('demo_dev'), false);
      assert.equal(String(tracedSum.source.sourcePath).includes('demo_dev'), false, 'echo:<id> 必须脱敏 source.sourcePath');

      // 指向私有摘要的公开条目对 group:10001 必须拒绝追溯
      const privSumRow = await svc.append({
        type: 'fact',
        text: '越权引用私有摘要',
        ref: 'echo:cmp-explicit-priv',
        audience: 'public',
        scene: 'direct',
      });
      const tracedPrivDenied = await svc.traceRef(privSumRow.row.rowId, { echoStore: trackedEchoStore, viewer: g1 });
      assert.equal(tracedPrivDenied.traced, false);
      assert.equal(tracedPrivDenied.errorCode, 'ACCESS_DENIED');
    } finally {
      roStore.close();
      svc.close();
    }
  } finally {
    fs.rmSync(dir, { recursive: true, force: true });
  }
});

test('QA-4 [Medium]: outbox.poke 响应体流中断落 unconfirmed + outbox/deliver discarded 终态墓碑禁止重发', async () => {
  // 1) outbox.poke() 响应体读取断连 → unconfirmed（不再被吞成 body2=null / 可重试失败）
  const pokeDropImpl = async () => ({
    ok: true,
    status: 200,
    text: async () => { throw Object.assign(new Error('stream aborted prematurely'), { cause: { code: 'ECONNRESET' } }); },
  });
  const obPoke = createOutbox({ mode: 'onebot-http', baseUrl: 'http://fake-gw.invalid:3000', fetchImpl: pokeDropImpl, register: false });
  const rPoke = await obPoke.poke('group:10001', '90000001');
  assert.equal(rPoke.ok, false);
  assert.equal(rPoke.state, 'unconfirmed');
  assert.equal(rPoke.terminal, true);
  assert.equal(rPoke.retryable, false);
  assert.equal(rPoke.unconfirmed, true);
  assert.equal(obPoke.stats().unconfirmed, 1);

  // 2) outbox.reconcileUnconfirmed(key, 'discarded') 保留终态墓碑，后续同 key send 必须拦截且 0 次额外 fetch
  let outboxCalls = 0;
  const obDisc = createOutbox({
    mode: 'onebot-http',
    baseUrl: 'http://fake-gw.invalid:3000',
    fetchImpl: async () => {
      outboxCalls += 1;
      if (outboxCalls === 1) throw Object.assign(new Error('socket hang up'), { cause: { code: 'ECONNRESET' } });
      return { ok: true, status: 200, text: async () => JSON.stringify({ status: 'ok', retcode: 0, data: { message_id: 55 } }) };
    },
    register: false,
  });
  const firstSend = await obDisc.send('group:10001', '废弃测试消息', { idempotencyKey: 'idem-discard-1' });
  assert.equal(firstSend.state, 'unconfirmed');
  assert.equal(outboxCalls, 1);
  // 支持字符串简写 'discarded'
  const recDisc = obDisc.reconcileUnconfirmed(firstSend.unconfirmedId, 'discarded');
  assert.equal(recDisc.ok, true);
  const resendAfterDiscard = await obDisc.send('group:10001', '废弃测试消息', { idempotencyKey: 'idem-discard-1' });
  assert.equal(resendAfterDiscard.ok, false);
  assert.equal(resendAfterDiscard.code, 'UNCONFIRMED_DISCARDED');
  assert.equal(resendAfterDiscard.terminal, true);
  assert.equal(resendAfterDiscard.retryable, false);
  assert.equal(resendAfterDiscard.discarded, true);
  assert.equal(outboxCalls, 1, 'discarded 终态墓碑严禁再次发网请求');

  // 3) events/deliver.mjs reconcileUnconfirmed(eventId, 'discarded') 保留终态墓碑，后续同 eventId deliver 严禁重投
  let followupCalls = 0;
  const deliverer = createWakeDeliverer({
    enabled: true,
    dispatch: {
      resolve: async () => ({ ok: true, sessionId: 'sess-disc-1' }),
      followup: async () => {
        followupCalls += 1;
        if (followupCalls === 1) return { ok: false, code: 'TIMEOUT' };
        return { ok: true, delivered: true, sessionId: 'sess-disc-1' };
      },
    },
  });
  const d1 = await deliverer.deliver([{ chatId: 'group:10001', text: '测试废弃墓碑', eventId: 'ev_disc_01' }]);
  assert.equal(d1.unconfirmed, 1);
  assert.equal(followupCalls, 1);
  const dRec = deliverer.reconcileUnconfirmed('ev_disc_01', 'discarded');
  assert.equal(dRec.ok, true);
  const d2 = await deliverer.deliver([{ chatId: 'group:10001', text: '测试废弃墓碑', eventId: 'ev_disc_01' }]);
  assert.equal(d2.delivered, 0);
  assert.equal(d2.skipped.UNCONFIRMED_DISCARDED, 1);
  assert.equal(d2.outcomes[0].code, 'UNCONFIRMED_DISCARDED');
  assert.equal(d2.outcomes[0].discarded, true);
  assert.equal(followupCalls, 1, 'deliver discarded 终态墓碑严禁重投');
});

test('QA-5 [Low]: guard.mjs classifyCapabilityLevel 对含高危令牌的未知复合动作一律 fail-closed 到 L3', () => {
  const dangerousComposites = [
    'get_backdoor',
    'open_shell_drop',
    'read_and_delete',
    'list_and_modify',
    'get_write_secret',
    'open_eval_script',
    'search_spawn_proc',
    'view_kill_worker',
    'getBackdoorToken',
    'openDropTable',
  ];
  for (const act of dangerousComposites) {
    const res = classifyCapabilityLevel(act);
    assert.equal(res.level, CAPABILITY_LEVELS.L3, `${act} 必须 fail-closed 归入 L3`);
  }
  // 既有声明式注册表与良性只读动作不受误伤
  assert.equal(classifyCapabilityLevel('read_file').level, CAPABILITY_LEVELS.L1);
  assert.equal(classifyCapabilityLevel('write_file').level, CAPABILITY_LEVELS.L2);
  assert.equal(classifyCapabilityLevel('custom_observe_metrics').level, CAPABILITY_LEVELS.L1);
  assert.equal(classifyCapabilityLevel('refresh_status').level, CAPABILITY_LEVELS.L1);
});
