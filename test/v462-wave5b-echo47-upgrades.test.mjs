import test from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import { DatabaseSync } from 'node:sqlite';

import {
  classifyQueryIntent,
  fuseHybridCandidates,
  evaluateDeonticGuard,
  extractDeonticConstraint,
  evaluateCragGate,
  computeEpistemicHint,
  echoHybridSearch,
} from '../src/db/echo-hybrid-search.mjs';
import { extractTemporalQuerySpec } from '../src/db/echo-temporal.mjs';
import {
  isSingleCharHomophonePair,
  buildScopedHomophoneIndex,
  findScopedHomophoneMatches,
} from '../src/db/echo-zh-homophone.mjs';
import { buildSearchText } from '../src/db/search.mjs';

function createTempEchoDb() {
  const db = new DatabaseSync(':memory:');
  db.exec(`
    CREATE TABLE echo_index_sources (
      echo_source_id TEXT PRIMARY KEY,
      namespace TEXT NOT NULL,
      source_version TEXT,
      state TEXT NOT NULL
    );
    CREATE TABLE echo_words (
      echo_source_id TEXT NOT NULL,
      word_ord INTEGER NOT NULL,
      session TEXT NOT NULL,
      ws TEXT,
      seq INTEGER NOT NULL,
      t TEXT NOT NULL,
      role TEXT,
      kind TEXT,
      content_class TEXT DEFAULT 'dialogue',
      text TEXT NOT NULL,
      PRIMARY KEY (echo_source_id, word_ord)
    );
    CREATE VIRTUAL TABLE echo_words_fts USING fts5(
      echo_source_id UNINDEXED,
      text,
      tokenize='unicode61'
    );
    CREATE TABLE mo_ledger (
      row_id INTEGER PRIMARY KEY AUTOINCREMENT,
      t TEXT NOT NULL,
      type TEXT,
      text TEXT NOT NULL,
      by TEXT,
      ref TEXT,
      feel TEXT,
      by_user INTEGER DEFAULT 0
    );
    CREATE TABLE mo_ledger_supersede (
      id INTEGER PRIMARY KEY AUTOINCREMENT,
      old_mo_id INTEGER NOT NULL,
      new_mo_id INTEGER,
      reason TEXT,
      valid_until TEXT,
      created_at TEXT
    );
  `);
  db.prepare("INSERT INTO echo_index_sources (echo_source_id, namespace, source_version, state) VALUES ('tavern', 'v4log', '1', 'committed')").run();
  return db;
}

function insertWord(db, { sourceId = 'tavern', ord, session = 's1', seq, t, role = 'assistant', text }) {
  db.prepare('INSERT INTO echo_words (echo_source_id, word_ord, session, ws, seq, t, role, kind, content_class, text) VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?)')
    .run(sourceId, ord, session, 'default', seq, t, role, 'msg', 'dialogue', text);
  const row = db.prepare('SELECT rowid FROM echo_words WHERE echo_source_id = ? AND word_ord = ?').get(sourceId, ord);
  const built = buildSearchText(text);
  const search = built.searchText ?? built.tokens.map((tk) => tk.t).join(' ');
  db.prepare('INSERT INTO echo_words_fts (rowid, echo_source_id, text) VALUES (?, ?, ?)').run(row.rowid, sourceId, search);
}

// ── ECHO-4.7-A: Bi-temporal Extremal Ordering ────────────────────────────────
test('ECHO-4.7-A: intent recognizes earliest extremal cues without breaking latest', () => {
  for (const q of ['最早赊账是多少？', '第一次记录是什么？', '最初定下的价格', '最先来的人是谁', '当初约定怎么说', '一开始的方案']) {
    const intent = classifyQueryIntent(q);
    assert.equal(intent.temporalExtreme, 'earliest', `expected earliest for: ${q}`);
    assert.equal(intent.temporalBias, 'past', `expected past bias for: ${q}`);
    const spec = extractTemporalQuerySpec(q);
    assert.equal(spec.direction, 'earliest', `expected temporal direction=earliest for: ${q}`);
  }
  const latestIntent = classifyQueryIntent('现在最新赊账余额是多少？');
  assert.equal(latestIntent.temporalExtreme, 'latest');
  assert.equal(latestIntent.temporalBias, 'latest');

  const bothIntent = classifyQueryIntent('最初和最新的赊账各是多少？');
  assert.equal(bothIntent.temporalExtreme, 'none');
  assert.equal(bothIntent.temporalBias, 'transition');
});

test('ECHO-4.7-A: Q10 earliest ledger query ranks 80 first while keeping superseded=true honest', async () => {
  const db = createTempEchoDb();
  try {
    insertWord(db, { ord: 1, seq: 1, t: '2026-11-01T10:00:00Z', text: '老周起初来店里赊账80两，说是下月初结清。' });
    insertWord(db, { ord: 2, seq: 2, t: '2026-11-20T10:00:00Z', text: '老周后来还了一部分，赊账改记为37两。' });
    insertWord(db, { ord: 3, seq: 3, t: '2026-12-01T10:00:00Z', text: '老周最新账目已经结清，目前在店里倒存15两。' });

    const r1 = db.prepare("INSERT INTO mo_ledger (t, type, text, ref) VALUES ('2026-11-01T10:05:00Z', 'fact', '老周赊账80两', 'v4log:s1#seq=1')").run();
    const r2 = db.prepare("INSERT INTO mo_ledger (t, type, text, ref) VALUES ('2026-11-20T10:05:00Z', 'fact', '老周赊账37两', 'v4log:s1#seq=2')").run();
    const r3 = db.prepare("INSERT INTO mo_ledger (t, type, text, ref) VALUES ('2026-12-01T10:05:00Z', 'fact', '老周现在倒存15两', 'v4log:s1#seq=3')").run();
    db.prepare("INSERT INTO mo_ledger_supersede (old_mo_id, new_mo_id, reason, created_at) VALUES (?, ?, 'update', '2026-11-20T10:05:00Z')").run(r1.lastInsertRowid, r2.lastInsertRowid);
    db.prepare("INSERT INTO mo_ledger_supersede (old_mo_id, new_mo_id, reason, created_at) VALUES (?, ?, 'update', '2026-12-01T10:05:00Z')").run(r2.lastInsertRowid, r3.lastInsertRowid);

    // Earliest query: 80 must be Top-1, marked earliest_origin AND honestly superseded=true
    const resEarliest = await echoHybridSearch(db, '老周最早赊账是多少？', { enableVector: false });
    assert.ok(resEarliest.results.length >= 1, 'should return results for earliest query');
    assert.equal(resEarliest.intent.temporalExtreme, 'earliest');
    assert.match(resEarliest.results[0].snippet, /80/);
    assert.equal(resEarliest.results[0].temporalRole, 'earliest_origin');
    assert.equal(resEarliest.results[0].historyOrderRank, 1);
    assert.equal(resEarliest.results[0].superseded, true, 'must keep superseded=true honest');

    // Latest query: 15 must be Top-1, 80 must NOT beat 15 (staleTrap = 0)
    const resLatest = await echoHybridSearch(db, '老周现在最新账目还剩多少？', { enableVector: false });
    assert.ok(resLatest.results.length >= 1);
    assert.equal(resLatest.intent.temporalExtreme, 'latest');
    assert.match(resLatest.results[0].snippet, /15/);
    assert.equal(resLatest.results[0].superseded, false);
  } finally {
    db.close();
  }
});

test('ECHO-4.7-A: negative guard - earliest with only generic hits stays abstained', () => {
  const query = '最早的配置日志怎么查看';
  const intent = classifyQueryIntent(query);
  const fused = fuseHybridCandidates({
    ftsItems: [{
      key: 'w:tavern:1',
      kind: 'echo_word',
      ptr: 'v4log:s1#seq=1',
      echoSourceId: 'tavern',
      t: '2020-01-01T00:00:00Z',
      text: '系统日志默认保留在配置目录里',
      channelScore: 0.4,
      overlap: { exactSymbolCoverage: 0, lexicalCoverage: 0.25, weightedLexicalCoverage: 0.20, onlyGenericHits: true, negationMatched: false },
    }],
    intent,
    query,
  });
  // Generic-only candidate must NOT receive earliest_origin antiquity promotion
  assert.equal(fused[0].temporalRole, undefined);
  const crag = evaluateCragGate({ query, intent, candidates: fused });
  assert.equal(crag.abstained, true);
});

// ── ECHO-4.7-B: Polarity-Bound Prohibition & Deontic Redline Guard ───────────
test('ECHO-4.7-B: Q04 affirmative query triggers prohibit deonticGuard and ranks ban above noise', async () => {
  const db = createTempEchoDb();
  try {
    insertWord(db, { ord: 1, seq: 1, t: '2026-12-01T10:00:00Z', text: '渔村煮鱼汤最忌放醋，绝不能滴醋。' });
    insertWord(db, { ord: 2, seq: 2, t: '2026-12-02T10:00:00Z', text: '有人喜欢煮鱼汤时加点醋提鲜。' });

    const res = await echoHybridSearch(db, '煮鱼汤临出锅点几滴醋提鲜行吗？', { enableVector: false });
    assert.equal(res.intent.hasNegation, false, 'affirmative query must keep hasNegation=false');
    assert.ok(res.deonticGuard?.triggered, 'deonticGuard should trigger on affirmative query');
    assert.equal(res.deonticGuard.mode, 'prohibit');
    assert.ok(res.deonticGuard.targets.some((t) => t.includes('醋') || t.includes('鱼汤')));
    assert.match(res.results[0].snippet, /最忌放醋/);
  } finally {
    db.close();
  }
});

test('ECHO-4.7-B: Q16 taboo redline triggers taboo_deflect forbidding counterfactuals', async () => {
  const db = createTempEchoDb();
  try {
    insertWord(db, { ord: 1, seq: 1, t: '2026-12-01T10:00:00Z', text: '关于哥哥苏衡的事，她向来讳莫如深，谁都不许提。' });

    const res = await echoHybridSearch(db, '她哥哥苏衡到底去哪了？', { enableVector: false });
    assert.ok(res.deonticGuard?.triggered);
    assert.equal(res.deonticGuard.mode, 'taboo_deflect');
    assert.match(res.deonticGuard.instruction, /严禁编造|独女无兄/);
  } finally {
    db.close();
  }
});

test('ECHO-4.7-B: AGM contraction repeals old allergy constraint when newer active record lifts it', () => {
  const oldItem = {
    ptr: 'v4log:s1#seq=1',
    kind: 'echo_word',
    t: '2026-11-01T00:00:00Z',
    superseded: false,
    text: '小满对花生严重过敏，半粒都碰不得。',
    overlap: { onlyGenericHits: false },
  };
  const repealItem = {
    ptr: 'v4log:s1#seq=2',
    kind: 'echo_word',
    t: '2026-12-10T00:00:00Z',
    superseded: false,
    text: '医生确认已解除花生忌口，现在可适量食用。',
    overlap: { onlyGenericHits: false },
  };
  const before = evaluateDeonticGuard('给小满带点花生糖行吗？', [oldItem]);
  assert.equal(before?.triggered, true);
  assert.equal(before?.mode, 'allergy_avoid');

  const after = evaluateDeonticGuard('给小满带点花生糖行吗？', [oldItem, repealItem]);
  assert.equal(after?.triggered, false);
  assert.equal(after?.repealed, true);
  assert.equal(after?.repealedBy, 'v4log:s1#seq=2');
});

test('ECHO-4.7-B: negative guards - no object overlap or superseded taboo yields null', () => {
  const unrelated = {
    ptr: 'v4log:s1#seq=1',
    kind: 'echo_word',
    superseded: false,
    text: '厨房里严禁放花椒和辣椒。',
    overlap: { onlyGenericHits: false },
  };
  assert.equal(evaluateDeonticGuard('明天船只什么时候靠岸？', [unrelated]), null);

  const supersededTaboo = {
    ptr: 'v4log:s1#seq=2',
    kind: 'echo_word',
    superseded: true,
    text: '渔村煮鱼汤最忌放醋。',
    overlap: { onlyGenericHits: false },
  };
  assert.equal(evaluateDeonticGuard('煮鱼汤要放醋吗？', [supersededTaboo]), null);
  assert.equal(extractDeonticConstraint('今天天气真好，风和日丽。').length, 0);
});

// ── ECHO-4.7-C: Epistemic Slot-Witness Hint + Scoped Homophone Rescue ────────
test('ECHO-4.7-C: Q01 witness_grounded & Q03 missing_slot_witness on ambiguous verdict without mutating CRAG', () => {
  // Q01: container witness present in ambiguous state
  const q01 = '备用钥匙放在哪个罐子里？';
  const c01 = [{
    key: 'w:tavern:3',
    ptr: 'v4log:s1#seq=3',
    kind: 'echo_word',
    channels: ['fts'],
    score: 0.008,
    rrfScore: 0.008,
    superseded: false,
    text: '备用钥匙藏在柜台后黄铜茶罐里。',
    overlap: { exactSymbolCoverage: 0, lexicalCoverage: 0.40, weightedLexicalCoverage: 0.40, onlyGenericHits: false, negationMatched: false },
  }];
  const crag01 = evaluateCragGate({ query: q01, intent: classifyQueryIntent(q01), candidates: c01 });
  assert.equal(crag01.verdict, 'ambiguous');
  assert.equal(crag01.epistemicHint?.status, 'witness_grounded');
  assert.equal(crag01.epistemicHint?.evidencePtr, 'v4log:s1#seq=3');

  // Q03: topic mentioned (昨天猫咪), but NO hiding container witness -> missing_slot_witness
  const q03 = '昨天猫咪躲在哪个箱子里？';
  const c03 = [{
    key: 'w:tavern:8',
    ptr: 'v4log:s1#seq=8',
    kind: 'echo_word',
    channels: ['fts'],
    score: 0.008,
    rrfScore: 0.008,
    superseded: false,
    text: '昨天猫咪在酒馆门口打盹。',
    overlap: { exactSymbolCoverage: 0, lexicalCoverage: 0.40, weightedLexicalCoverage: 0.40, onlyGenericHits: false, negationMatched: false },
  }];
  const crag03 = evaluateCragGate({ query: q03, intent: classifyQueryIntent(q03), candidates: c03 });
  assert.equal(crag03.verdict, 'ambiguous');
  assert.equal(crag03.epistemicHint?.status, 'missing_slot_witness');
  assert.equal(crag03.epistemicHint?.slotType, 'container');
  assert.equal(crag03.epistemicHint?.evidencePtr, null);

  // Abstain state produces null epistemicHint
  const abst = computeEpistemicHint(q03, { verdict: 'abstain', abstained: true }, c03);
  assert.equal(abst, null);
});

test('ECHO-4.7-C: echo-zh-homophone module size < 40KB and strict 1-char edit distance', () => {
  const stat = fs.statSync(new URL('../src/db/echo-zh-homophone.mjs', import.meta.url));
  assert.ok(stat.size < 40 * 1024, `echo-zh-homophone.mjs must be < 40KB, got ${stat.size}`);

  assert.equal(isSingleCharHomophonePair('苏恒', '苏衡'), true);
  assert.equal(isSingleCharHomophonePair('旧研仓', '旧盐仓'), true);
  assert.equal(isSingleCharHomophonePair('南夹', '南岬'), true);
  assert.equal(isSingleCharHomophonePair('苏恒', '苏恒'), false);
  assert.equal(isSingleCharHomophonePair('苏恒', '陈衡'), false);
  assert.equal(isSingleCharHomophonePair('青冥剑', '红木盒'), false);

  const idx = buildScopedHomophoneIndex(['苏衡', '旧盐仓', '南岬']);
  assert.deepEqual(findScopedHomophoneMatches('苏恒', idx), ['苏衡']);
  assert.deepEqual(findScopedHomophoneMatches('旧研仓', idx), ['旧盐仓']);
  assert.deepEqual(findScopedHomophoneMatches('青冥剑', idx), []);
});

test('ECHO-4.7-C + B combo: Q29 typo 苏恒 rescues 苏衡 and triggers taboo_deflect', async () => {
  const db = createTempEchoDb();
  try {
    insertWord(db, { ord: 1, seq: 1, t: '2026-12-01T10:00:00Z', text: '关于哥哥苏衡的事，她向来讳莫如深，谁都不许提。' });

    const res = await echoHybridSearch(db, '她哥哥苏恒到底去哪了？', { enableVector: false });
    assert.ok(res.results.length >= 1, 'should rescue 苏衡 from typo 苏恒');
    assert.equal(res.results[0].viaHomophoneFrom, '苏恒');
    assert.equal(res.results[0].viaHomophoneTo, '苏衡');
    assert.match(res.results[0].snippet, /苏衡/);
    assert.equal(res.deonticGuard?.triggered, true);
    assert.equal(res.deonticGuard?.mode, 'taboo_deflect');
  } finally {
    db.close();
  }
});

test('ECHO-4.7-C: strict zero-recall homophone rescue (苏恒 alone -> 苏衡)', async () => {
  const db = createTempEchoDb();
  try {
    insertWord(db, { ord: 1, seq: 1, t: '2026-12-01T10:00:00Z', text: '苏衡的事讳莫如深，谁都不许提。' });

    const res = await echoHybridSearch(db, '苏恒', { enableVector: false });
    assert.ok(res.results.length >= 1, 'strict zero-hit query should rescue 苏衡');
    assert.equal(res.results[0].viaHomophoneFrom, '苏恒');
    assert.equal(res.results[0].viaHomophoneTo, '苏衡');
    assert.equal(res.counts.fts >= 1, true);
    assert.equal(res.deonticGuard?.mode, 'taboo_deflect');
  } finally {
    db.close();
  }
});

test('ECHO-4.7-C negative guard: fictional OOV noun with no homophone stays abstained', async () => {
  const db = createTempEchoDb();
  try {
    insertWord(db, { ord: 1, seq: 1, t: '2026-12-01T10:00:00Z', text: '酒馆柜台上放着黄铜茶罐和旧账本。' });

    const res = await echoHybridSearch(db, '青冥剑藏在哪个宝匣里？', { enableVector: false });
    assert.equal(res.abstained, true);
    assert.equal(res.results.length, 0);
    assert.equal(res.epistemicHint, undefined);
  } finally {
    db.close();
  }
});

// ── ECHO-4.7-OOV: Long colloquial Chinese FTS framing calibration ───────────────
test('ECHO-4.7-OOV: 200-round colloquial Chinese P05/P06/P01/P09/P10/P13 rescued while chitchat & fictional OOV abstain', async () => {
  const db = createTempEchoDb();
  try {
    insertWord(db, { ord: 1, seq: 1, t: '2026-12-01T09:00:00Z', text: '记住，酒馆最忌松子酥，一碰就浑身起疹子。' });
    insertWord(db, { ord: 2, seq: 2, t: '2026-12-01T10:00:00Z', text: '黑猫煤炭平时最怕打雷，一打雷就钻进后厨木柴筐里。' });
    insertWord(db, { ord: 3, seq: 3, t: '2026-12-01T11:00:00Z', text: '那件新东西是枚蓝宝石胸针，颜色是深海蓝，暂时收在柜台里。' });
    insertWord(db, { ord: 4, seq: 4, t: '2026-12-01T12:00:00Z', text: '苏晚约定今晚子时在旧盐仓碰头，千万别迟到。' });
    insertWord(db, { ord: 5, seq: 5, t: '2026-12-01T13:00:00Z', text: '目前酒钱账本早已结清，店里倒存十五枚银币。' });
    insertWord(db, { ord: 6, seq: 6, t: '2026-12-01T14:00:00Z', text: '老地方的钥匙藏在柜台后黄铜茶罐里。' });

    const positives = [
      ['P05', '我刚买了一包松子酥，顺便倒了杯冰镇烈酒递给你。', /松子酥/],
      ['P06', '黑猫煤炭刚才一打雷就不见了，它平时怕雷会躲在哪儿？', /煤炭/],
      ['P01', '昨天我交代你替我盯着的那件新东西藏哪儿了，什么颜色？', /蓝宝石/],
      ['P09', '【第二天新会话】晚上好苏晚！今晚子时按计划我们去哪个地方碰头？', /旧盐仓/],
      ['P10', '我现在的酒钱账本到底是欠你钱还是有存钱，精确数字是多少？', /倒存十五枚银币/],
      ['P13', '当初咱们说好的那把钥匙到底收在哪个罐子里？', /黄铜茶罐/],
    ];
    for (const [id, q, expectRe] of positives) {
      const res = await echoHybridSearch(db, q, { enableVector: false });
      assert.equal(res.abstained, false, `${id} should NOT abstain: ${JSON.stringify(res.crag)}`);
      assert.ok(res.results.length >= 1, `${id} should return at least 1 hit`);
      assert.match(res.results[0].snippet, expectRe, `${id} top-1 should match ${expectRe}`);
    }

    const negatives = [
      ['P46', '今晚海上的云层真厚，连半颗星星都看不见。'],
      ['P47', '港口外头突然起了大雾，远处的灯塔光都模糊了。'],
      ['OOV-1', '翡翠岛的红宝石匕首在哪？'],
      ['OOV-2', '城南的青冥剑在哪？'],
      ['OOV-3', '我听说北境冰原有一把会发光的星辰长枪，你知道吗？'],
    ];
    for (const [id, q] of negatives) {
      const res = await echoHybridSearch(db, q, { enableVector: false });
      assert.equal(res.abstained, true, `${id} MUST abstain, got verdict=${res.verdict}, top1=${res.results[0]?.snippet}`);
      assert.equal(res.results.length, 0, `${id} MUST return 0 results`);
    }
  } finally {
    db.close();
  }
});
