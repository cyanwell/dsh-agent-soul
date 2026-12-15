// 记忆同步 agent-soul-memsync/v1 —— 导出过滤 / 导入规则 / 召回来源标签（不起 HTTP，直接打业务层）
import test from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import crypto from 'node:crypto';

const ROOT_TMP = fs.mkdtempSync(path.join(os.tmpdir(), 'as-memsync-core-'));
process.env.AGENT_SOUL_DATA = path.join(ROOT_TMP, 'data');
process.env.DSH_HOME = path.join(ROOT_TMP, 'dsh');
process.env.AURABOT_DATA_DIR = path.join(ROOT_TMP, 'aurabot');
process.env.AURABOT_WORKSPACE = path.join(ROOT_TMP, 'aurabot-ws');
process.env.AGENT_SOUL_SYNC = 'off';
process.env.AURABOT_NO_CONNECT = '1';
process.env.AGENT_SOUL_NO_UPDATE_CHECK = '1';
delete process.env.AGENT_SOUL_READONLY;

const { createLedgerService, setSyncOriginLabelResolver, SYSTEM_SEED_SESSION_ID } = await import('../src/organs/ledger-service.mjs');
const {
  MEMSYNC_FORMAT, PAGE_MAX_BYTES, buildExportPage, canonicalRow, rowHash, firstRowHashOf, sha256Hex,
  readMemsyncState,
} = await import('../src/chat/memsync.mjs');
const { createMemsync, registerSyncOriginLabels } = await import('../src/chat/memsync-http.mjs');
const { getInstanceId, readInstanceId } = await import('../src/util/instance-id.mjs');

test.after(() => { try { fs.rmSync(ROOT_TMP, { recursive: true, force: true }); } catch {} });

const SID = SYSTEM_SEED_SESSION_ID;
const PHONE_A = 'a1'.repeat(16);
const PHONE_B = 'b2'.repeat(16);
// 扫描器能认出、但写前脱敏不会改的假凭据形态（JWT 三段式），只用于测试
const FAKE_JWT = 'eyJFAKEtestAAAAAA.eyJFAKEtestBBBBBB.FAKEtestSigCCCCCC';

let n = 0;
function fresh(accept = 'both') {
  const dir = path.join(ROOT_TMP, 'case-' + (++n));
  fs.mkdirSync(dir, { recursive: true });
  const svc = createLedgerService({ dbPath: path.join(dir, 'meta.sqlite') });
  const config = { dataDir: dir, chat: { memorySync: { accept, label: '测试电脑' } } };
  const ms = createMemsync({ config, ledgerService: svc, hostname: 'test-host' });
  return { dir, svc, config, ms };
}

async function add(svc, type, text, extra = {}) {
  const r = await svc.append({ type, text, sessionId: SID, ...extra });
  assert.equal(r.ok, true, JSON.stringify(r));
  return r.row.rowId;
}

function mkRow(row, type, text, extra = {}) {
  const r = { row, t: '2026-12-10T10:00:00+08:00', type, text, ref: null, feel: null, by: 'p1ab2c3d', audience: 'self', scene: 'direct', ...extra };
  r.hash = rowHash(r);
  return r;
}

function mkPage(instanceId, rows, { firstRowHash = 'f'.repeat(64), label = '测试手机', next } = {}) {
  return {
    format: MEMSYNC_FORMAT,
    origin: { instanceId, kind: 'mobile', label, firstRowHash },
    after: 0,
    next: next != null ? next : rows.reduce((m, r) => Math.max(m, r.row), 0),
    hasMore: false,
    rows,
    skipped: [],
    filtered: 0,
  };
}

const push = (ms, page, deviceId = 'dev-1') => ms.importPage({ raw: Buffer.from(JSON.stringify(page)), device: { id: deviceId } });

// ═════════════════════════════════════════════════════════════════════════
// 实例 ID 与 firstRowHash
// ═════════════════════════════════════════════════════════════════════════

test('instance id: 32 lowercase hex, created once, stable; readonly never creates', () => {
  const dir = path.join(ROOT_TMP, 'iid');
  fs.mkdirSync(dir, { recursive: true });
  process.env.AGENT_SOUL_READONLY = '1';
  try {
    assert.equal(getInstanceId(dir), null, '只读部署不生成');
    assert.equal(fs.existsSync(path.join(dir, 'instance-id.json')), false);
  } finally { delete process.env.AGENT_SOUL_READONLY; }
  const id = getInstanceId(dir);
  assert.match(id, /^[0-9a-f]{32}$/);
  assert.equal(getInstanceId(dir), id);
  assert.equal(readInstanceId(dir), id);
  const j = JSON.parse(fs.readFileSync(path.join(dir, 'instance-id.json'), 'utf8'));
  assert.equal(j.instanceId, id);
  assert.ok(!Number.isNaN(Date.parse(j.createdAt)));
  assert.ok(!fs.readdirSync(dir).some((f) => f.includes('.tmp-')));
});

test('firstRowHash = sha256(t\\ntype\\ntext) of the smallest row; empty ledger gives empty string', async () => {
  const { svc } = fresh();
  assert.equal(svc.syncRead((db) => firstRowHashOf(db)), '');
  await add(svc, 'fact', '第一条', { t: '2026-12-10T09:00:00+08:00' });
  await add(svc, 'fact', '第二条');
  const want = crypto.createHash('sha256').update('2026-12-10T09:00:00+08:00\nfact\n第一条').digest('hex');
  assert.equal(svc.syncRead((db) => firstRowHashOf(db)), want);
});

// ═════════════════════════════════════════════════════════════════════════
// 导出
// ═════════════════════════════════════════════════════════════════════════

test('export: only local fact/gain/loss/shelved within audience/scene whitelist; imported rows never leave', async () => {
  const { svc, ms } = fresh();
  const keep = [];
  keep.push(await add(svc, 'fact', '本机事实'));
  keep.push(await add(svc, 'gain', '本机收获', { audience: 'owner', scene: 'system' }));
  keep.push(await add(svc, 'loss', '本机损失', { audience: 'public' }));
  keep.push(await add(svc, 'shelved', '搁置一件事'));
  await add(svc, 'persona', '人格条目');
  await add(svc, 'container', '容器登记');
  await add(svc, 'lead', '第 1 代主导', { ref: '墨:1' });
  await add(svc, 'fact', '群里说的', { audience: 'group:g1', scene: 'group' });
  await add(svc, 'fact', '对端说的', { audience: 'peer:p1' });
  await add(svc, 'fact', '联邦场景', { audience: 'self', scene: 'federation' });
  // 一条从手机导入进来的行：不得再出站（防回声）
  const imp = await push(ms, mkPage(PHONE_A, [mkRow(1, 'fact', '手机写的')]));
  assert.equal(imp.body.imported, 1);

  const r = ms.exportPage({ after: 0 });
  assert.equal(r.status, 200);
  const page = r.body;
  assert.equal(page.format, MEMSYNC_FORMAT);
  assert.equal(page.origin.kind, 'desktop');
  assert.equal(page.origin.label, '测试电脑');
  assert.match(page.origin.instanceId, /^[0-9a-f]{32}$/);
  assert.deepEqual(page.rows.map((x) => x.row), keep);
  assert.ok(!page.rows.some((x) => x.text === '手机写的'));
  assert.equal(page.filtered, 7, '人格/容器/lead/群/peer/联邦/导入行 都只计数');
  assert.deepEqual(page.skipped, []);
  assert.equal(page.hasMore, false);
  assert.equal(page.next, svc.stats().total, 'next = 扫描到的最后一行（被过滤的也算）');
  const gain = page.rows.find((x) => x.type === 'gain');
  assert.equal(gain.audience, 'owner');
  assert.equal(gain.scene, 'system');
});

test('export: first-install seed fact is filtered, but ordinary rows written under the same default session still go out', async () => {
  const { svc, ms } = fresh();
  const seeded = await svc.ensureFirstInstallSeed({ version: '9.9.9-test', hostName: 'test-host' });
  assert.equal(seeded.seeded, true);
  // SID 就是 SYSTEM_SEED_SESSION_ID（也是 defaultSessionId）：用它写的普通 fact 照常同步
  const normal = await add(svc, 'fact', '没有会话时写的正常记忆');
  const page = ms.exportPage({ after: 0 }).body;
  assert.deepEqual(page.rows.map((x) => x.row), [normal]);
  assert.ok(!page.rows.some((x) => /初始化完成/.test(x.text)), '种子 fact 不出站');
  assert.equal(page.filtered, 2, '种子 container（类型）+ 种子 fact 只计数');
});

test('export: hash is sha256 of sorted canonical JSON and recomputable; ref 墨:k kept, other prefixes nulled', async () => {
  const { svc, ms } = fresh();
  const a = await add(svc, 'fact', '有门牌', { t: '2026-12-10T10:00:00+08:00', feel: '平静' });
  await add(svc, 'fact', '引用墨', { ref: '墨:' + a });
  await add(svc, 'fact', '引用文件', { ref: 'file:notes/a.md:3' });
  await add(svc, 'fact', '引用会话', { ref: 'session:abc-1' });
  const page = ms.exportPage({ after: 0 }).body;
  const first = page.rows[0];
  const canon = '{"audience":"self","feel":"平静","ref":null,"scene":"direct","t":"2026-12-10T10:00:00+08:00","text":"有门牌","type":"fact"}';
  assert.equal(canonicalRow(first), canon);
  assert.equal(first.hash, sha256Hex(canon));
  for (const row of page.rows) assert.equal(rowHash(row), row.hash);
  assert.deepEqual(page.rows.map((x) => x.ref), [null, '墨:' + a, null, null]);
  assert.equal(page.rows[0].by.length > 0, true);
});

test('export: credential hits go to skipped as SECRET (not sent); text is redacted before send', async () => {
  const { svc, ms } = fresh();
  await add(svc, 'fact', '正常一条');
  const bad = await add(svc, 'fact', '令牌 ' + FAKE_JWT);
  const badFeel = await add(svc, 'fact', '感受里带', { feel: 'k ' + FAKE_JWT });
  await add(svc, 'fact', '最后一条');
  const page = ms.exportPage({ after: 0 }).body;
  assert.deepEqual(page.skipped, [{ row: bad, reason: 'SECRET' }, { row: badFeel, reason: 'SECRET' }]);
  assert.equal(page.rows.length, 2);
  assert.ok(!JSON.stringify(page).includes(FAKE_JWT));
  assert.equal(page.next, svc.stats().total, '游标越过 SECRET 行，不会卡住');
});

test('export: limit clamps to 1..500 (default 200); next / hasMore paginate', async () => {
  const { svc, ms } = fresh();
  for (let i = 0; i < 5; i++) await add(svc, 'fact', '条目 ' + i);
  const p1 = ms.exportPage({ after: 0, limit: 2 }).body;
  assert.deepEqual(p1.rows.map((r) => r.row), [1, 2]);
  assert.equal(p1.next, 2);
  assert.equal(p1.hasMore, true);
  const p2 = ms.exportPage({ after: p1.next, limit: 2 }).body;
  assert.deepEqual(p2.rows.map((r) => r.row), [3, 4]);
  const p3 = ms.exportPage({ after: p2.next, limit: 2 }).body;
  assert.deepEqual(p3.rows.map((r) => r.row), [5]);
  assert.equal(p3.hasMore, false);
  const p4 = ms.exportPage({ after: p3.next }).body;
  assert.equal(p4.rows.length, 0);
  assert.equal(p4.next, p3.next, '没扫到行时 next = after');
  assert.equal(ms.exportPage({ after: 0, limit: 0 }).body.rows.length, 1, 'limit 下限 1');
  assert.equal(ms.exportPage({ after: 0, limit: 9999 }).body.rows.length, 5);
  assert.equal(ms.exportPage({ after: -1 }).status, 400);
});

test('export: whole page stays under 48KB; next stops before the row that did not fit; oversized single row is TOO_LARGE', async () => {
  const { svc, ms } = fresh();
  const big = '记'.repeat(700);   // 每行约 2.1KB
  for (let i = 0; i < 40; i++) await add(svc, 'fact', big + i);
  const page = ms.exportPage({ after: 0, limit: 500 }).body;
  const bytes = Buffer.byteLength(JSON.stringify(page));
  assert.ok(bytes <= PAGE_MAX_BYTES, 'page bytes ' + bytes);
  assert.ok(page.rows.length > 5 && page.rows.length < 40);
  assert.equal(page.next, page.rows[page.rows.length - 1].row);
  assert.equal(page.hasMore, true);
  const rest = ms.exportPage({ after: page.next, limit: 500 }).body;
  assert.equal(rest.rows[0].row, page.next + 1);

  const { svc: s2, ms: m2 } = fresh();
  const huge = await add(s2, 'fact', '大'.repeat(20000));   // 60KB
  await add(s2, 'fact', '小的');
  const p = m2.exportPage({ after: 0 }).body;
  assert.deepEqual(p.skipped, [{ row: huge, reason: 'TOO_LARGE' }]);
  assert.equal(p.rows.length, 1);
});

test('export is refused when accept does not include pull', () => {
  for (const accept of ['off', 'push']) {
    const { ms } = fresh(accept);
    const r = ms.exportPage({ after: 0 });
    assert.equal(r.status, 403);
    assert.equal(r.body.error, 'MEMSYNC_DISABLED');
  }
});

// ═════════════════════════════════════════════════════════════════════════
// 导入
// ═════════════════════════════════════════════════════════════════════════

test('import: rows land as an import batch (sync:<id>, memsync/1), no actor, visibility kept, replay is idempotent', async () => {
  const { svc, ms, dir } = fresh();
  await add(svc, 'fact', '本机第一条');
  const page = mkPage(PHONE_A, [mkRow(3, 'fact', '手机事实'), mkRow(4, 'gain', '手机收获', { audience: 'owner', scene: 'system', feel: '高兴' })]);
  const r = await push(ms, page);
  assert.equal(r.status, 200);
  assert.deepEqual(r.body, { ok: true, imported: 2, skipped: [], lastRow: 4, replayed: false });

  svc.syncRead((db) => {
    const b = db.prepare('SELECT * FROM mo_import_batches').all();
    assert.equal(b.length, 1);
    assert.equal(b[0].source_path, 'sync:' + PHONE_A + '#' + 'f'.repeat(12), 'source_path 带纪元（对端首行指纹前 12 位）');
    assert.equal(b[0].importer, 'memsync/1');
    assert.equal(b[0].source_sha256, sha256Hex(Buffer.from(JSON.stringify(page))));
    const rows = db.prepare('SELECT * FROM mo_ledger WHERE import_batch_id IS NOT NULL ORDER BY row_id').all();
    assert.deepEqual(rows.map((x) => x.legacy_line), [3, 4]);
    for (const x of rows) assert.equal(x.actor_session, null);
    const raw = JSON.parse(rows[1].legacy_raw);
    assert.equal(raw.hash, page.rows[1].hash);
    assert.equal(raw.by, 'p1ab2c3d');
    const v = db.prepare('SELECT * FROM mo_ledger_visibility WHERE row_id = ?').get(rows[1].row_id);
    assert.equal(v.audience, 'owner');
    assert.equal(v.scene, 'system');
  });

  const again = await push(ms, page);
  assert.equal(again.status, 200);
  assert.equal(again.body.imported, 0);
  assert.equal(again.body.replayed, true);
  assert.equal(svc.stats().importedCount, 2);

  const st = readMemsyncState(dir);
  assert.equal(st.origins[PHONE_A].lastRow, 4);
  assert.equal(st.bindings['dev-1'], PHONE_A);
});

test('import: per-row reasons TYPE / AUDIENCE / HASH_MISMATCH / SECRET / DUP / DUP_CONTENT (cross-source)', async () => {
  const { svc, ms } = fresh();
  await push(ms, mkPage(PHONE_A, [mkRow(1, 'fact', '已经有了')]), 'dev-a');
  // 另一台手机先送来一条内容，用来验证 DUP_CONTENT 跨来源
  await push(ms, mkPage(PHONE_B, [mkRow(9, 'loss', '别的手机也说过')]), 'dev-b');

  const tampered = mkRow(7, 'fact', '原文');
  tampered.text = '被改过';
  const page = mkPage(PHONE_A, [
    mkRow(1, 'fact', '已经有了'),                      // DUP（同来源同 row）
    mkRow(2, 'lead', '第 2 代'),                       // TYPE
    mkRow(3, 'fact', '群消息', { audience: 'group:g1' }), // AUDIENCE
    mkRow(4, 'fact', '联邦', { scene: 'federation' }),   // AUDIENCE（场景）
    mkRow(5, 'fact', '带凭据 ' + FAKE_JWT),             // SECRET（扫描命中）
    mkRow(6, 'fact', 'token=FAKEtestvalue1234'),       // SECRET（写前脱敏会改动）
    tampered,                                          // HASH_MISMATCH
    mkRow(8, 'loss', '别的手机也说过'),                  // DUP_CONTENT（跨来源）
    mkRow(10, 'fact', '新的一条'),
    mkRow(11, 'fact', '新的一条'),                       // DUP_CONTENT（同页）
    mkRow(12, 'fact', '  \n '),                          // EMPTY
  ]);
  const r = await push(ms, page, 'dev-a');
  assert.equal(r.status, 200);
  assert.equal(r.body.imported, 1);
  assert.deepEqual(r.body.skipped, [
    { row: 1, reason: 'DUP' },
    { row: 2, reason: 'TYPE' },
    { row: 3, reason: 'AUDIENCE' },
    { row: 4, reason: 'AUDIENCE' },
    { row: 5, reason: 'SECRET' },
    { row: 6, reason: 'SECRET' },
    { row: 7, reason: 'HASH_MISMATCH' },
    { row: 8, reason: 'DUP_CONTENT' },
    { row: 11, reason: 'DUP_CONTENT' },
    { row: 12, reason: 'EMPTY' },
  ]);
  assert.equal(r.body.lastRow, 12);
  assert.ok(!JSON.stringify(svc.all()).includes(FAKE_JWT));
});

test('import: 墨:k refs are rewritten to the local row when (source,k) was imported, otherwise nulled; original kept in legacy_raw', async () => {
  const { svc, ms } = fresh();
  await add(svc, 'fact', '本机占位一');
  await add(svc, 'fact', '本机占位二');
  const r = await push(ms, mkPage(PHONE_A, [
    mkRow(5, 'fact', '被引用的'),
    mkRow(6, 'fact', '引用同页', { ref: '墨:5' }),
    mkRow(7, 'fact', '引用没导入的', { ref: '墨:2' }),
    mkRow(8, 'fact', '奇怪前缀', { ref: 'file:x.md:1' }),
  ]));
  assert.equal(r.body.imported, 4);
  const rows = svc.all().filter((x) => x.imported);
  const target = rows.find((x) => x.legacyLine === 5);
  assert.equal(rows.find((x) => x.legacyLine === 6).ref, '墨:' + target.rowId);
  assert.equal(rows.find((x) => x.legacyLine === 7).ref, null, '对端 墨:2 不能指到本机第 2 行');
  assert.equal(rows.find((x) => x.legacyLine === 8).ref, null);
  const raw7 = svc.syncRead((db) => db.prepare('SELECT legacy_raw FROM mo_ledger WHERE legacy_line = 7').get().legacy_raw);
  assert.equal(JSON.parse(raw7).ref, '墨:2');
  // 下一页再引用上一页导入过的行
  const r2 = await push(ms, mkPage(PHONE_A, [mkRow(9, 'fact', '跨页引用', { ref: '墨:5' })]));
  assert.equal(r2.body.imported, 1);
  assert.equal(svc.all().find((x) => x.legacyLine === 9).ref, '墨:' + target.rowId);
});

test('imported rows do not affect current lead or the promise gate', async () => {
  const { svc, ms } = fresh();
  const leadRow = await add(svc, 'lead', '第 1 代主导', { ref: '墨:1' });
  await push(ms, mkPage(PHONE_A, [mkRow(1, 'fact', '手机一条'), mkRow(2, 'promise', '手机承诺'), mkRow(3, 'lead', '第 9 代')]));
  assert.equal(svc.currentLead().rowId, leadRow);
  const p = await svc.append({ type: 'promise', text: '人签的承诺', sessionId: SID, byUser: true, allowPromise: true });
  assert.equal(p.ok, true, JSON.stringify(p));
  const imported = svc.all().filter((x) => x.imported);
  assert.deepEqual(imported.map((x) => x.type), ['fact']);
  assert.equal(imported[0].actorSession, null);
});

test('import: BAD_PAGE / SELF_LOOP / ORIGIN_CHANGED (nothing written) / instance binding / reset epoch', async () => {
  const { svc, ms, dir } = fresh();
  const bad = await ms.importPage({ raw: Buffer.from('{"format":"other"}'), device: { id: 'd' } });
  assert.equal(bad.status, 400);
  assert.equal(bad.body.error, 'MEMSYNC_BAD_PAGE');
  const notJson = await ms.importPage({ raw: Buffer.from('not json'), device: { id: 'd' } });
  assert.equal(notJson.body.error, 'MEMSYNC_BAD_PAGE');
  const badId = await push(ms, mkPage('XYZ', [mkRow(1, 'fact', 'x')]));
  assert.equal(badId.body.error, 'MEMSYNC_BAD_PAGE');

  const selfId = getInstanceId(dir);
  const loop = await push(ms, mkPage(selfId, [mkRow(1, 'fact', '回声')]));
  assert.equal(loop.status, 409);
  assert.equal(loop.body.error, 'MEMSYNC_SELF_LOOP');

  // 对端账本还是空的时推了一页空页：空串不算纪元，之后写了第一条（指纹从 '' 变成非空）不报 ORIGIN_CHANGED
  const empty = await push(ms, mkPage(PHONE_A, [], { firstRowHash: '' }), 'dev-a');
  assert.equal(empty.status, 200);
  assert.equal(readMemsyncState(dir).origins[PHONE_A].firstRowHash, undefined, '空串不记成纪元');
  const ok = await push(ms, mkPage(PHONE_A, [mkRow(1, 'fact', '纪元一')], { firstRowHash: '1'.repeat(64) }), 'dev-a');
  assert.equal(ok.status, 200);
  assert.equal(readMemsyncState(dir).origins[PHONE_A].firstRowHash, '1'.repeat(64));
  const before = svc.stats().total;
  const changed = await push(ms, mkPage(PHONE_A, [mkRow(2, 'fact', '纪元二')], { firstRowHash: '2'.repeat(64) }), 'dev-a');
  assert.equal(changed.status, 409);
  assert.equal(changed.body.error, 'MEMSYNC_ORIGIN_CHANGED');
  assert.equal(svc.stats().total, before, 'ORIGIN_CHANGED 不写任何东西');

  const mismatch = await push(ms, mkPage(PHONE_B, [mkRow(1, 'fact', '冒充')]), 'dev-a');
  assert.equal(mismatch.status, 403);
  assert.equal(mismatch.body.error, 'MEMSYNC_INSTANCE_MISMATCH');

  // 重置纪元后可以继续；实例绑定不动
  assert.equal(ms.resetEpoch(PHONE_A).status, 200);
  assert.equal(ms.resetEpoch('c'.repeat(32)).status, 404);
  const after = await push(ms, mkPage(PHONE_A, [mkRow(2, 'fact', '纪元二')], { firstRowHash: '2'.repeat(64) }), 'dev-a');
  assert.equal(after.status, 200);
  assert.equal(after.body.imported, 1);
  const st = readMemsyncState(dir);
  assert.equal(st.bindings['dev-a'], PHONE_A);
  assert.equal(st.origins[PHONE_A].firstRowHash, '2'.repeat(64));
  assert.equal(st.origins[PHONE_A].label, '测试手机');
});

test('epoch in source_path: same instance id, replaced ledger → after reset, same row number with new content imports; same content is DUP_CONTENT; 墨:<k> rewrite stays in epoch', async () => {
  const { svc, ms, dir } = fresh();
  const E1 = '1'.repeat(64);
  const E2 = '3'.repeat(64);
  // 坏的首行指纹 / 有行却是空指纹：整页 BAD_PAGE
  assert.equal((await push(ms, mkPage(PHONE_A, [mkRow(1, 'fact', 'x')], { firstRowHash: 'xyz' }), 'dev-a')).body.error, 'MEMSYNC_BAD_PAGE');
  assert.equal((await push(ms, mkPage(PHONE_A, [mkRow(1, 'fact', 'x')], { firstRowHash: '' }), 'dev-a')).body.error, 'MEMSYNC_BAD_PAGE');

  // 纪元一：行 1「甲」、行 2「乙」
  const first = await push(ms, mkPage(PHONE_A, [mkRow(1, 'fact', '甲'), mkRow(2, 'fact', '乙')], { firstRowHash: E1 }), 'dev-a');
  assert.equal(first.body.imported, 2);
  assert.deepEqual(ms.status({ instance: PHONE_A }).body.received, { lastRow: 2, rows: 2, firstRowHash: E1 });

  // 手机从备份还原：实例 ID 不变，首行指纹变了 → ORIGIN_CHANGED，什么都不写
  const replaced = [mkRow(1, 'fact', '丙'), mkRow(2, 'fact', '乙'), mkRow(3, 'gain', '丁', { ref: '墨:1' })];
  const refused = await push(ms, mkPage(PHONE_A, replaced, { firstRowHash: E2 }), 'dev-a');
  assert.equal(refused.body.error, 'MEMSYNC_ORIGIN_CHANGED');

  // 重置纪元：旧纪元的游标作废，从 0 推
  assert.equal(ms.resetEpoch(PHONE_A).status, 200);
  assert.deepEqual(ms.status({ instance: PHONE_A }).body.received, { lastRow: 0, rows: 0, firstRowHash: null });
  const again = await push(ms, mkPage(PHONE_A, replaced, { firstRowHash: E2 }), 'dev-a');
  assert.equal(again.status, 200);
  assert.equal(again.body.imported, 2, '行号相同内容不同的「丙」要能进来：' + JSON.stringify(again.body));
  assert.deepEqual(again.body.skipped, [{ row: 2, reason: 'DUP_CONTENT' }]);
  assert.deepEqual(ms.status({ instance: PHONE_A }).body.received, { lastRow: 3, rows: 2, firstRowHash: E2 });

  svc.syncRead((db) => {
    const paths = db.prepare('SELECT source_path FROM mo_import_batches ORDER BY batch_id').all().map((b) => b.source_path);
    assert.deepEqual(paths, ['sync:' + PHONE_A + '#' + E1.slice(0, 12), 'sync:' + PHONE_A + '#' + E2.slice(0, 12)]);
    const bing = db.prepare("SELECT row_id FROM mo_ledger WHERE text = '丙'").get();
    const ding = db.prepare("SELECT ref FROM mo_ledger WHERE text = '丁'").get();
    assert.equal(ding.ref, '墨:' + bing.row_id, '墨:1 只在新纪元里找，改写成「丙」的本机门牌，不是旧纪元的「甲」');
  });
  // 两个纪元的导入行都标同一台手机
  registerSyncOriginLabels(dir);
  assert.equal(svc.list({ q: '甲' })[0].origin, '来自 测试手机');
  assert.equal(svc.list({ q: '丙' })[0].originInstance, PHONE_A);
});

test('import refused when accept lacks push or ledger is readonly; status reports received progress', async () => {
  for (const accept of ['off', 'pull']) {
    const { ms } = fresh(accept);
    const r = await push(ms, mkPage(PHONE_A, [mkRow(1, 'fact', 'x')]));
    assert.equal(r.status, 403);
    assert.equal(r.body.error, 'MEMSYNC_DISABLED');
  }
  const { dir, svc, ms, config } = fresh();
  const r = await push(ms, mkPage(PHONE_A, [mkRow(4, 'fact', '一'), mkRow(5, 'fact', '二')], { next: 12 }));
  assert.equal(r.body.imported, 2);
  const s = ms.status({ instance: PHONE_A }).body;
  assert.equal(s.ok, true);
  assert.equal(s.format, MEMSYNC_FORMAT);
  assert.equal(s.accept, 'both');
  assert.deepEqual(s.received, { lastRow: 12, rows: 2, firstRowHash: 'f'.repeat(64) });
  assert.equal(ms.status({ instance: PHONE_B }).body.received, null);
  assert.equal(s.firstRowHash, svc.syncRead((db) => firstRowHashOf(db)));

  const ro = createLedgerService({ dbPath: path.join(dir, 'meta.sqlite'), readonly: true });
  const msRo = createMemsync({ config, ledgerService: ro });
  const denied = await push(msRo, mkPage(PHONE_A, [mkRow(6, 'fact', '三')]));
  assert.equal(denied.status, 403);
  assert.equal(denied.body.error, 'MEMSYNC_READONLY');
  assert.equal(msRo.exportPage({ after: 0 }).status, 200, '只读账本照常导出');
  ro.close();
});

// ═════════════════════════════════════════════════════════════════════════
// 召回来源标签
// ═════════════════════════════════════════════════════════════════════════

test('recall: imported sync rows carry origin 「来自 <label>」 and 墨@<label>:<row>; fallback sync:<8>', async () => {
  const { svc, ms, dir } = fresh();
  await add(svc, 'fact', '本机行');
  await push(ms, mkPage(PHONE_A, [mkRow(21, 'fact', '同步来的回忆')], { label: '小手机' }));
  registerSyncOriginLabels(dir);
  const listed = svc.list({ q: '同步来的回忆' });
  assert.equal(listed.length, 1);
  assert.equal(listed[0].imported, true);
  assert.equal(listed[0].origin, '来自 小手机');
  assert.equal(listed[0].originRef, '墨@小手机:21');
  assert.equal(listed[0].originInstance, PHONE_A);
  const local = svc.list({ q: '本机行' })[0];
  assert.equal(local.origin, undefined, '本机行不带 origin');
  assert.equal(svc.getByRowId(listed[0].rowId).origin, '来自 小手机');
  assert.equal(svc.all().find((x) => x.legacyLine === 21).origin, '来自 小手机');
  assert.equal(svc.list({ q: '同步来的回忆', viewer: { role: 'owner', scene: 'direct' } })[0].origin, '来自 小手机');

  // 没注册解析器的进程（MCP 子进程、Worker、另起进程读库）：用导入时写进 legacy_raw 的 originLabel
  setSyncOriginLabelResolver(null);
  try {
    const other = createLedgerService({ dbPath: path.join(dir, 'meta.sqlite'), readonly: true });
    try {
      const hit = other.list({ q: '同步来的回忆' })[0];
      assert.equal(hit.origin, '来自 小手机');
      assert.equal(hit.originRef, '墨@小手机:21');
    } finally { other.close(); }
    // 页里没带 label 的来源：最后退回 sync:<前 8 位>
    await push(ms, mkPage(PHONE_B, [mkRow(5, 'fact', '没有名字的来源')], { label: '' }), 'dev-b');
    assert.equal(svc.list({ q: '没有名字的来源' })[0].origin, '来自 sync:' + PHONE_B.slice(0, 8));
  } finally { registerSyncOriginLabels(dir); }
});
