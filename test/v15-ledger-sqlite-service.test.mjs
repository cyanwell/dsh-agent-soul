import test from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import http from 'node:http';
import os from 'node:os';
import path from 'node:path';
import { createHash } from 'node:crypto';

import { openMetaStore } from '../src/db/index.mjs';
import { handleLedgerHttp } from '../src/web/ledger-http.mjs';
import {
  inspectLedgerMigration,
  migrateLedgerJsonlToSqlite,
  isJsonlRetired,
  readRetiredReceipt,
  retiredReceiptPathFor,
} from '../src/db/ledger-migration.mjs';
import {
  createLedgerService,
  validateLedgerRef,
  parseLedgerRef,
  SYSTEM_SEED_SESSION_ID,
} from '../src/organs/ledger-service.mjs';
import { pickLedger, ledgerOf, gather } from '../src/yantai/panel.mjs';
import { DEFAULTS } from '../src/config.mjs';
import { runMigrateCli } from '../tools/migrate-ledger-to-sqlite.mjs';

const LEAD_SESSION = 'session-11111111-2222-4333-8444-555555555555';
const OTHER_SESSION = 'session-99999999-aaaa-4bbb-8ccc-dddddddddddd';

function makeTmpDir(prefix) {
  return fs.mkdtempSync(path.join(os.tmpdir(), prefix));
}

function cleanupTmpDir(dir) {
  if (!dir || !fs.existsSync(dir)) return;
  const unlock = (p) => {
    let entries = [];
    try { entries = fs.readdirSync(p, { withFileTypes: true }); } catch { return; }
    for (const ent of entries) {
      const full = path.join(p, ent.name);
      if (ent.isDirectory()) unlock(full);
      else {
        try { fs.chmodSync(full, 0o666); } catch { /* ignore */ }
      }
    }
  };
  unlock(dir);
  fs.rmSync(dir, { recursive: true, force: true });
}

function sha256File(filePath) {
  return createHash('sha256').update(fs.readFileSync(filePath)).digest('hex');
}

function buildSyntheticLegacyJsonl() {
  // 覆盖 UTF-8 BOM、CRLF/LF 混排、空行、新旧正文字段（概要 / text）、历史 lead/promise/fact/shelved/gain/loss/persona/container、byUser/by_user
  const lines = [
    JSON.stringify({ t: '2026-10-01T09:00:00+08:00', type: 'lead', by: 'abcd0001', text: '第 1 代 · 历史主导交接', ref: 'session:legacy-001' }),
    '',
    JSON.stringify({ t: '2026-10-02T10:00:00+08:00', type: 'promise', by: 'abcd0001', 概要: '历史承诺使用概要字段', feel: '认真', byUser: true }),
    JSON.stringify({ t: '2026-10-03T11:00:00+08:00', type: 'fact', by: 'abcd0002', text: '历史事实使用 text 字段', ref: 'file:docs/spec.md:18', by_user: 1 }),
    '   ',
    JSON.stringify({ t: '2026-10-04T12:00:00+08:00', type: 'shelved', by: 'abcd0002', 概要: '暂时搁置的旧事项', feel: '待后续排期' }),
    JSON.stringify({ t: '2026-10-05T13:00:00+08:00', type: 'gain', by: 'abcd0003', text: '架构收口收益明显', byUser: false }),
  ];
  const body = lines[0] + '\r\n' + lines[1] + '\n' + lines[2] + '\r\n' + lines[3] + '\n' + lines[4] + '\n' + lines[5] + '\n' + lines[6] + '\n';
  return Buffer.concat([Buffer.from([0xef, 0xbb, 0xbf]), Buffer.from(body, 'utf8')]);
}

test('1. 无损迁移合成 JSONL（BOM/CRLF/新旧字段/历史 lead+promise）→ SQLite、幂等去重与退役凭据', async () => {
  const dir = makeTmpDir('as-v15-migrate-');
  try {
    const jsonlPath = path.join(dir, '02-墨.jsonl');
    const dbPath = path.join(dir, 'meta.sqlite');
    const rawBuf = buildSyntheticLegacyJsonl();
    fs.writeFileSync(jsonlPath, rawBuf);
    const expectedSha = sha256File(jsonlPath);

    // ① 迁移前只读探测
    const beforeInspect = inspectLedgerMigration({ dbPath, jsonlPaths: [jsonlPath] });
    assert.equal(beforeInspect.ok, true);
    assert.equal(beforeInspect.sqlite.exists, false);
    assert.equal(beforeInspect.summary.sqliteRows, 0);
    assert.equal(beforeInspect.jsonl.length, 1);
    assert.equal(beforeInspect.jsonl[0].hasBom, true);
    assert.equal(beforeInspect.jsonl[0].nonEmptyLines, 5);
    assert.equal(beforeInspect.jsonl[0].blankLines, 2);
    assert.equal(beforeInspect.jsonl[0].retired, false);
    assert.equal(beforeInspect.jsonl[0].needsMigration, true);

    // ② dry-run：不建库、不写退役凭据
    const dryRes = await migrateLedgerJsonlToSqlite({ dbPath, sourceFile: jsonlPath, dryRun: true, retire: true });
    assert.equal(dryRes.ok, true);
    assert.equal(dryRes.dryRun, true);
    assert.equal(dryRes.code, 'DRY_RUN');
    assert.equal(dryRes.rowsPlanned, 5);
    assert.equal(dryRes.rowsMigrated, 0);
    assert.equal(fs.existsSync(dbPath), false, 'dry-run 不得建库');
    assert.equal(isJsonlRetired(jsonlPath), false, 'dry-run 不得写退役凭据');

    // ③ 正式迁移 + 退役
    const migRes = await migrateLedgerJsonlToSqlite({ dbPath, sourceFile: jsonlPath, retire: true, dryRun: false });
    assert.equal(migRes.ok, true);
    assert.equal(migRes.code, 'MIGRATED');
    assert.equal(migRes.alreadyMigrated, false);
    assert.equal(migRes.rowsMigrated, 5);
    assert.equal(migRes.totalRowsInSqlite, 5);
    assert.equal(migRes.sourceSha256, expectedSha);
    assert.equal(migRes.hasBom, true);
    assert.equal(migRes.retired, true);
    assert.equal(isJsonlRetired(jsonlPath), true);
    assert.equal(fs.existsSync(jsonlPath), true, '退役绝不物理删除原始 JSONL 档案');

    // 核验退役凭据内容
    const receipt = readRetiredReceipt(jsonlPath);
    assert.ok(receipt);
    assert.equal(receipt.status, 'retired-readonly');
    assert.equal(receipt.sourceSha256, expectedSha);
    assert.equal(receipt.batchId, migRes.batchId);
    assert.equal(receipt.rowsMigrated, 5);
    assert.equal(receipt.totalRowsInSqlite, 5);
    assert.equal(path.resolve(receipt.targetDb), path.resolve(dbPath));
    assert.equal(fs.existsSync(retiredReceiptPathFor(jsonlPath)), true);

    // 核验只读权限位（0o444）
    const st = fs.statSync(jsonlPath);
    assert.equal(st.mode & 0o222, 0, '原 JSONL 应已设为只读权限');

    // 逐行核验 SQLite mo_ledger + mo_import_batches
    const store = openMetaStore({ path: dbPath, mode: 'readonly' });
    try {
      const batches = store.db.prepare('SELECT * FROM mo_import_batches').all();
      assert.equal(batches.length, 1);
      assert.equal(batches[0].source_sha256, expectedSha);
      assert.equal(Number(batches[0].rows_imported), 5);
      assert.equal(Number(batches[0].blank_lines), 2);
      assert.equal(Number(batches[0].physical_lines), 7);

      const rows = store.db.prepare('SELECT * FROM mo_ledger ORDER BY row_id ASC').all();
      assert.equal(rows.length, 5);
      assert.deepEqual(rows.map((r) => Number(r.legacy_line)), [1, 3, 4, 6, 7]);
      assert.deepEqual(rows.map((r) => r.type), ['lead', 'promise', 'fact', 'shelved', 'gain']);
      assert.equal(rows[0].text, '第 1 代 · 历史主导交接');
      assert.equal(rows[1].text, '历史承诺使用概要字段');
      assert.equal(rows[1].feel, '认真');
      assert.equal(Number(rows[1].by_user), 1);
      assert.equal(rows[2].text, '历史事实使用 text 字段');
      assert.equal(rows[2].ref, 'file:docs/spec.md:18');
      assert.equal(Number(rows[2].by_user), 1);
      assert.equal(rows[3].text, '暂时搁置的旧事项');
      assert.equal(rows[4].text, '架构收口收益明显');
      assert.equal(Number(rows[4].by_user), 0);
      assert.ok(rows.every((r) => r.actor_session === null), '所有导入行 actor_session 恒为 NULL');
      assert.ok(rows.every((r) => Number(r.import_batch_id) === migRes.batchId), '所有导入行都挂在同一 batch_id');
      assert.ok(rows.every((r) => typeof r.legacy_raw === 'string' && r.legacy_raw.length > 0), '每行保留 legacy_raw');
      // 历史 lead 不参与当前 live 主导权威
      assert.equal(store.latestLead(), null);
    } finally {
      store.close();
    }

    // ④ 幂等二次迁移：返回 alreadyMigrated: true，0 重复行
    const secondRes = await migrateLedgerJsonlToSqlite({ dbPath, sourceFile: jsonlPath, retire: true });
    assert.equal(secondRes.ok, true);
    assert.equal(secondRes.alreadyMigrated, true);
    assert.equal(secondRes.code, 'ALREADY_MIGRATED');
    assert.equal(secondRes.rowsMigrated, 0);
    assert.equal(secondRes.totalRowsInSqlite, 5);
    assert.equal(secondRes.batchId, migRes.batchId);

    // ⑤ 迁移后只读探测
    const afterInspect = inspectLedgerMigration({ dbPath, jsonlPaths: [jsonlPath] });
    assert.equal(afterInspect.summary.sqliteRows, 5);
    assert.equal(afterInspect.summary.importedRows, 5);
    assert.equal(afterInspect.summary.liveRows, 0);
    assert.equal(afterInspect.summary.jsonlRetired, 1);
    assert.equal(afterInspect.summary.jsonlPendingMigration, 0);
    assert.equal(afterInspect.jsonl[0].alreadyMigrated, true);
    assert.equal(afterInspect.jsonl[0].readonlyFile, true);
  } finally {
    cleanupTmpDir(dir);
  }
});

test('1b. CLI migrate-ledger-to-sqlite --auto 默认 dry-run，显式 --apply 才落盘', async () => {
  const dir = makeTmpDir('as-v15-cli-');
  try {
    const soulRoot = path.join(dir, 'soul');
    const dataDir = path.join(dir, 'data');
    fs.mkdirSync(soulRoot, { recursive: true });
    fs.mkdirSync(dataDir, { recursive: true });
    const jsonlPath = path.join(soulRoot, '02-墨.jsonl');
    fs.writeFileSync(jsonlPath, JSON.stringify({ t: '2026-11-01T08:00:00+08:00', type: 'fact', by: 'abcd9999', 概要: 'CLI 自动发现迁移测试' }) + '\n', 'utf8');
    const cfgPath = path.join(dir, 'config.json');
    fs.writeFileSync(cfgPath, JSON.stringify({ dataDir, soul: { root: soulRoot } }, null, 2), 'utf8');
    const expectedDb = path.join(dataDir, 'meta.sqlite');

    // 不传 --apply：默认 dry-run
    const dryCli = await runMigrateCli(['--auto', '--config', cfgPath, '--json']);
    assert.equal(dryCli.exitCode, 0);
    assert.equal(dryCli.payload.ok, true);
    assert.equal(dryCli.payload.dryRun, true);
    assert.equal(dryCli.payload.rowsPlanned, 1);
    assert.equal(fs.existsSync(expectedDb), false);
    assert.equal(isJsonlRetired(jsonlPath), false);

    // 传 --apply：真正落盘 + 退役
    const applyCli = await runMigrateCli(['--auto', '--config', cfgPath, '--apply', '--json']);
    assert.equal(applyCli.exitCode, 0);
    assert.equal(applyCli.payload.ok, true);
    assert.equal(applyCli.payload.dryRun, false);
    assert.equal(applyCli.payload.rowsMigrated, 1);
    assert.equal(applyCli.payload.retired, true);
    assert.equal(fs.existsSync(expectedDb), true);
    assert.equal(isJsonlRetired(jsonlPath), true);
  } finally {
    cleanupTmpDir(dir);
  }
});

test('2. LedgerService 纯 SQLite 读写：迁移后追加新记忆 0 字节写入 JSONL，并兼容 yantai SQLite 视图', async () => {
  const dir = makeTmpDir('as-v15-sqlite-only-');
  try {
    const jsonlPath = path.join(dir, '02-墨.jsonl');
    const dbPath = path.join(dir, 'meta.sqlite');
    fs.writeFileSync(jsonlPath, buildSyntheticLegacyJsonl());

    const mig = await migrateLedgerJsonlToSqlite({ dbPath, sourceFile: jsonlPath, retire: true });
    assert.equal(mig.ok, true);

    const jsonlBytesBefore = fs.readFileSync(jsonlPath);
    const jsonlShaBefore = sha256File(jsonlPath);

    const svc = createLedgerService({
      dbPath,
      retiredJsonlFiles: [jsonlPath],
      defaultSessionId: LEAD_SESSION,
    });
    try {
      const r1 = await svc.append({ type: 'fact', text: 'SQLite-Only 新增事实', ref: '墨:1' });
      assert.equal(r1.ok, true);
      assert.equal(r1.backend, 'sqlite');
      assert.equal(r1.row.type, 'fact');
      assert.equal(r1.row.ref, '墨:1');
      assert.equal(r1.row.imported, false);

      const r2 = await svc.append({ type: 'gain', text: '彻底消除双写分叉', feel: '踏实' });
      assert.equal(r2.ok, true);

      const r3 = await svc.append({ type: 'loss', text: '记录一次教训' });
      assert.equal(r3.ok, true);

      const r4 = await svc.append({ type: 'shelved', text: '新搁置项：待下阶段整理' });
      assert.equal(r4.ok, true);

      // 核验：原 JSONL 0 字节变化
      const jsonlBytesAfter = fs.readFileSync(jsonlPath);
      assert.equal(jsonlBytesAfter.length, jsonlBytesBefore.length);
      assert.equal(sha256File(jsonlPath), jsonlShaBefore);

      // 核验读查询全部走 SQLite
      const stats = svc.stats();
      assert.equal(stats.backend, 'sqlite');
      assert.equal(stats.total, 9);
      assert.equal(stats.importedCount, 5);
      assert.equal(stats.liveCount, 4);
      assert.equal(stats.batches, 1);

      const qHits = svc.list({ q: '双写分叉' });
      assert.equal(qHits.length, 1);
      assert.equal(qHits[0].rowId, r2.row.rowId);

      const byId = svc.getByRowId(r1.row.rowId);
      assert.ok(byId);
      assert.equal(byId.text, 'SQLite-Only 新增事实');

      const mStatus = svc.migrationStatus();
      assert.equal(mStatus.sqliteRows, 9);
      assert.equal(mStatus.retiredJsonl.length, 1);
      assert.equal(mStatus.retiredJsonl[0].retired, true);

      // 核验 yantai/panel.mjs SQLite 优先模式 + retiredJsonl 透出
      const cfg = { dataDir: dir, ledger: { file: jsonlPath } };
      const picked = pickLedger(cfg, { ledgerService: svc });
      assert.equal(picked.backend, 'sqlite');
      assert.equal(picked.retiredJsonl.retired, true);

      const led = ledgerOf({ ledgerService: svc, config: cfg }, picked);
      assert.equal(led.backend, 'sqlite');
      assert.equal(led.fromCtx, true);

      const panel = await gather({ config: cfg, ledgerService: svc, store: { list: () => [], recent: () => [] } });
      assert.equal(panel.ledger.backend, 'sqlite');
      assert.equal(panel.ledger.retiredJsonl.retired, true);
      assert.equal(panel.recent.ok, true);
      assert.equal(panel.recent.stats.total, 9);
      assert.equal(panel.open.ok, true);
      assert.ok(panel.open.total >= 2);
    } finally {
      svc.close();
    }
  } finally {
    cleanupTmpDir(dir);
  }
});

test('3. 受控写闸门：ref 格式强校验、promise 双闸门与 SQLite 触发器、readonly 硬拒', async () => {
  const dir = makeTmpDir('as-v15-gates-');
  try {
    // ① validateLedgerRef & parseLedgerRef 覆盖 6 种合法格式与非法输入
    const validCases = [
      ['墨:12', 'mo'],
      ['log:sess-abc_1#seq=0', 'log'],
      ['v4log:sess-xyz~2#seq=42', 'v4log'],
      ['file:src/organs/ledger-service.mjs:10', 'file'],
      ['file:src/a.mjs:10-20', 'file'],
      ['session:sess-11111111', 'session'],
      ['echo:cmp-2026-01', 'echo'],
    ];
    for (const [ref, kind] of validCases) {
      const v = validateLedgerRef(ref);
      assert.equal(v.ok, true, 'expected valid ref: ' + ref);
      assert.equal(v.valid, true);
      assert.equal(v.kind, kind);
      const p = parseLedgerRef(ref);
      assert.ok(p);
      assert.equal(p.kind, kind);
      assert.equal(p.ptr, ref);
    }
    assert.equal(parseLedgerRef('墨:12').rowId, 12);
    assert.equal(parseLedgerRef('log:s1#seq=9').session, 's1');
    assert.equal(parseLedgerRef('log:s1#seq=9').seq, 9);
    assert.equal(parseLedgerRef('file:docs/a.md:33').file, 'docs/a.md');
    assert.equal(parseLedgerRef('file:docs/a.md:33').line, 33);

    const invalidRefs = [
      '', '   ', null, 123, 'random-free-text', 'http://example.com',
      '墨:0', '墨:-5', '墨:abc', 'log:s1#seq=01', 'log:s1', 'v4log:#seq=1',
      'file:no-line-number', 'file::12', 'file:a.md:0', 'file:a.md:20-10',
      'session:', 'session:---', 'echo:', 'echo:   ', ' 墨:1', '墨:1\n',
    ];
    for (const bad of invalidRefs) {
      const v = validateLedgerRef(bad);
      assert.equal(v.ok, false, 'expected invalid ref: ' + String(bad));
      assert.equal(v.code, 'INVALID_REF');
      assert.equal(parseLedgerRef(bad), null);
    }

    const dbPath = path.join(dir, 'meta.sqlite');
    const svc = createLedgerService({ dbPath, defaultSessionId: LEAD_SESSION });
    try {
      // ② 非法 ref 硬拒 INVALID_REF
      const badRefRes = await svc.append({ type: 'fact', text: '带假门牌', ref: 'not-a-valid-ref' });
      assert.equal(badRefRes.ok, false);
      assert.equal(badRefRes.code, 'INVALID_REF');

      const emptyRefRes = await svc.append({ type: 'fact', text: '带空串门牌', ref: '' });
      assert.equal(emptyRefRes.ok, false);
      assert.equal(emptyRefRes.code, 'INVALID_REF');

      // ③ 标准类型放行
      for (const ty of ['fact', 'gain', 'loss', 'shelved', 'persona', 'container']) {
        const res = await svc.append({ type: ty, text: '标准类型写入 ' + ty });
        assert.equal(res.ok, true, 'expected ok for type ' + ty);
      }

      // ④ promise 无人签 / 未开许可硬拒 PROMISE_HUMAN_REQUIRED
      const pNoSign = await svc.append({ type: 'promise', text: '未签批承诺' });
      assert.equal(pNoSign.ok, false);
      assert.equal(pNoSign.code, 'PROMISE_HUMAN_REQUIRED');

      const pOnlyByUser = await svc.append({ type: 'promise', text: '缺 allowPromise', byUser: true, allowPromise: false });
      assert.equal(pOnlyByUser.ok, false);
      assert.equal(pOnlyByUser.code, 'PROMISE_HUMAN_REQUIRED');

      const pOnlyAllow = await svc.append({ type: 'promise', text: '缺 byUser', byUser: false, allowPromise: true });
      assert.equal(pOnlyAllow.ok, false);
      assert.equal(pOnlyAllow.code, 'PROMISE_HUMAN_REQUIRED');

      // ⑤ promise 双闸门通过，但尚无 live lead → 被 SQLite mo_ledger_promise_gate 拒 MO_NO_LEAD
      const pNoLead = await svc.append({ type: 'promise', text: '无主导时的承诺', byUser: true, allowPromise: true });
      assert.equal(pNoLead.ok, false);
      assert.equal(pNoLead.code, 'MO_NO_LEAD');

      // ⑥ lead 缺 ref / 缺代次分别被拒，合法 lead 通过
      const leadNoRef = await svc.append({ type: 'lead', text: '第 1 代 · 无门牌' });
      assert.equal(leadNoRef.ok, false);
      assert.equal(leadNoRef.code, 'MO_LEAD_REF_REQUIRED');

      const leadNoGen = await svc.append({ type: 'lead', text: '无代次描述', ref: 'session:init-1' });
      assert.equal(leadNoGen.ok, false);
      assert.equal(leadNoGen.code, 'MO_LEAD_GENERATION_REQUIRED');

      const leadOk = await svc.append({ type: 'lead', text: '第 1 代 · 主导上任', ref: 'session:init-1' });
      assert.equal(leadOk.ok, true);
      assert.equal(svc.currentLead().by, '11111111');

      // ⑦ 非主导会话写 promise（即使双闸门全开）→ 被 SQLite 触发器拒 MO_NOT_CURRENT_LEAD
      const pNotLead = await svc.append({
        type: 'promise',
        text: '旁人冒充立承诺',
        sessionId: OTHER_SESSION,
        byUser: true,
        allowPromise: true,
      });
      assert.equal(pNotLead.ok, false);
      assert.equal(pNotLead.code, 'MO_NOT_CURRENT_LEAD');

      // ⑧ 委托代写 promise → 被 SQLite 触发器拒 MO_PROMISE_DELEGATED
      const pDelegated = await svc.append({
        type: 'promise',
        text: '委托代写承诺',
        sessionId: LEAD_SESSION,
        byUser: true,
        allowPromise: true,
        delegated: true,
      });
      assert.equal(pDelegated.ok, false);
      assert.equal(pDelegated.code, 'MO_PROMISE_DELEGATED');

      // ⑨ 当前 live lead + 双闸门全开 → 成功落盘
      const pOk = await svc.append({
        type: 'promise',
        text: '当前主导经人工签批立下的承诺',
        sessionId: LEAD_SESSION,
        ref: '墨:' + leadOk.row.rowId,
        byUser: true,
        allowPromise: true,
      });
      assert.equal(pOk.ok, true);
      assert.equal(pOk.row.type, 'promise');
      assert.equal(pOk.row.humanApproved, true);
    } finally {
      svc.close();
    }

    // ⑩ readonly=true 硬拒写入与种子
    const roSvc = createLedgerService({ dbPath, readonly: true, defaultSessionId: LEAD_SESSION });
    try {
      const roWrite = await roSvc.append({ type: 'fact', text: '只读模式试图写入' });
      assert.equal(roWrite.ok, false);
      assert.equal(roWrite.code, 'READONLY');

      const roSeed = await roSvc.ensureFirstInstallSeed({ version: '1.5.0' });
      assert.equal(roSeed.ok, false);
      assert.equal(roSeed.code, 'READONLY');

      assert.equal(roSvc.stats().total, 8);
    } finally {
      roSvc.close();
    }
  } finally {
    cleanupTmpDir(dir);
  }
});

test('4. traceRef 墨 ⇄ ECHO 双向门牌回取（一手原文 + 上下句 + 墨:<n> + 诚实未命中）', async () => {
  const dir = makeTmpDir('as-v15-trace-');
  try {
    const dbPath = path.join(dir, 'meta.sqlite');
    const store = openMetaStore({ path: dbPath, mode: 'readwrite', migrateOnOpen: true });
    try {
      // 造 1 个 ECHO 来源 + 3 条连续 echo_words（seq=0, 1, 2）+ 对应 echo_words_fts
      store.db.prepare([
        'INSERT INTO echo_index_sources',
        '(echo_source_id,source_path,source_version,namespace,generation,state,cursor_seq,cursor_json,words_count,summaries_count,src_seq_count,source_sha256,source_bytes,built_at,imported_at,importer)',
        'VALUES (?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?)',
      ].join(' ')).run(
        'src-trace-1', '/virtual/echo-trace.jsonl', 'v1', 'log', 1, 'committed', 2, '{}',
        3, 0, 0, 'a'.repeat(64), 256, '2026-12-01T00:00:00Z', '2026-12-01T00:00:00Z', 'test-fixture',
      );

      const words = [
        { ord: 0, seq: 0, role: 'user', text: '上一句：我们要不要把账本切到 SQLite？' },
        { ord: 1, seq: 1, role: 'assistant', text: '核心原文：确认全面启用 SQLite mo_ledger 并退役旧 JSONL。' },
        { ord: 2, seq: 2, role: 'user', text: '下一句：记得保留门牌双向追溯能力。' },
      ];
      const insW = store.db.prepare([
        'INSERT INTO echo_words',
        '(echo_source_id,word_ord,src_line,t,session,ws,seq,turn,log,role,kind,len,truncated,text,content_hash,content_class)',
        'VALUES (?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?)',
      ].join(' '));
      const insFts = store.db.prepare(
        'INSERT INTO echo_words_fts (search_text,raw_text,echo_source_id,word_ord,session,seq) VALUES (?,?,?,?,?,?)',
      );
      for (const w of words) {
        const h = createHash('sha256').update(w.text).digest('hex');
        insW.run('src-trace-1', w.ord, w.ord + 1, '2026-12-01T00:00:0' + w.seq + 'Z', 'sess-trace-1', null, w.seq, 1, null, w.role, 'chat', w.text.length, 0, w.text, h, 'dialogue');
        insFts.run(w.text, w.text, 'src-trace-1', w.ord, 'sess-trace-1', w.seq);
      }

      const svc = createLedgerService({ store, defaultSessionId: LEAD_SESSION });

      // 写 1 条指向 log:sess-trace-1#seq=1 的《墨》记录
      const factRes = await svc.append({
        type: 'fact',
        text: '拍板：全面启用 SQLite 账本',
        ref: 'log:sess-trace-1#seq=1',
      });
      assert.equal(factRes.ok, true);

      // 正向追溯：墨 → ECHO 原文 + 上下句
      const traced = await svc.traceRef(factRes.row.rowId, { echoStore: store, contextRadius: 1 });
      assert.equal(traced.ok, true);
      assert.equal(traced.traced, true);
      assert.equal(traced.targetKind, 'echo-word');
      assert.equal(traced.ptr, 'log:sess-trace-1#seq=1');
      assert.equal(traced.text, '核心原文：确认全面启用 SQLite mo_ledger 并退役旧 JSONL。');
      assert.equal(traced.word.seq, 1);
      assert.equal(traced.contextBefore.length, 1);
      assert.equal(traced.contextBefore[0].seq, 0);
      assert.match(traced.contextBefore[0].text, /上一句/);
      assert.equal(traced.contextAfter.length, 1);
      assert.equal(traced.contextAfter[0].seq, 2);
      assert.match(traced.contextAfter[0].text, /下一句/);

      // 反向追溯：ECHO 门牌 → 关联的《墨》条目
      const backLinks = svc.findByRef('log:sess-trace-1#seq=1');
      assert.equal(backLinks.length, 1);
      assert.equal(backLinks[0].rowId, factRes.row.rowId);

      // 墨:<n> 回溯到另一条《墨》记录
      const refMoRes = await svc.append({
        type: 'gain',
        text: '后续跟进收益',
        ref: '墨:' + factRes.row.rowId,
      });
      assert.equal(refMoRes.ok, true);
      const tracedMo = await svc.traceRef(refMoRes.row.rowId, { echoStore: store });
      assert.equal(tracedMo.ok, true);
      assert.equal(tracedMo.traced, true);
      assert.equal(tracedMo.targetKind, 'mo-ledger');
      assert.equal(tracedMo.matchBy, 'row_id');
      assert.equal(tracedMo.targetRow.rowId, factRes.row.rowId);

      // 无 ref / 未命中 ECHO 门牌 / 不存在 rowId：诚实返回，不编造
      const noRefRow = await svc.append({ type: 'fact', text: '无门牌记录' });
      const tNoRef = await svc.traceRef(noRefRow.row.rowId, { echoStore: store });
      assert.equal(tNoRef.ok, true);
      assert.equal(tNoRef.traced, false);
      assert.ok(tNoRef.reason);

      const missEchoRow = await svc.append({ type: 'fact', text: '指向不存在的门牌', ref: 'log:sess-missing#seq=99' });
      const tMiss = await svc.traceRef(missEchoRow.row.rowId, { echoStore: store });
      assert.equal(tMiss.ok, true);
      assert.equal(tMiss.traced, false);
      assert.equal(tMiss.errorCode, 'ECHO_PTR_NOT_FOUND');

      const tMissingRow = await svc.traceRef(999999, { echoStore: store });
      assert.equal(tMissingRow.ok, false);
      assert.equal(tMissingRow.code, 'ROW_NOT_FOUND');
    } finally {
      store.close();
    }
  } finally {
    cleanupTmpDir(dir);
  }
});

test('5. ensureFirstInstallSeed 首装自动种 container + fact，二次调用幂等 0 重复，且配置默认值齐全', async () => {
  const dir = makeTmpDir('as-v15-seed-');
  try {
    // 核查 config.mjs 默认键结构
    assert.equal(DEFAULTS.ledger.backend, 'sqlite');
    assert.equal(DEFAULTS.ledger.autoMigrateJsonl, true);
    assert.equal(DEFAULTS.ledger.readonly, false);
    assert.equal(DEFAULTS.echoLive.enabled, false);
    assert.equal(DEFAULTS.echoLive.intervalSec, 120);
    assert.ok('sourceRoot' in DEFAULTS.echoLive);

    const dbPath = path.join(dir, 'meta.sqlite');
    const svc = createLedgerService({ dbPath });
    try {
      // 首次调用：写入 1 条 container + 1 条 fact
      const s1 = await svc.ensureFirstInstallSeed({ version: '1.5.0-test', hostName: 'unit-host' });
      assert.equal(s1.ok, true);
      assert.equal(s1.seeded, true);
      assert.equal(s1.totalRows, 2);
      assert.equal(s1.rows.length, 2);
      assert.equal(s1.rows[0].type, 'container');
      assert.equal(s1.rows[0].actorSession, SYSTEM_SEED_SESSION_ID);
      assert.match(s1.rows[0].text, /unit-host/);
      assert.match(s1.rows[0].text, /1\.5\.0-test/);
      assert.equal(s1.rows[1].type, 'fact');
      assert.equal(s1.rows[1].actorSession, SYSTEM_SEED_SESSION_ID);
      assert.equal(s1.rows[1].ref, '墨:' + s1.rows[0].rowId);

      // 验证 fact 的 ref 能直接 traceRef 回 container
      const traced = await svc.traceRef(s1.rows[1].rowId);
      assert.equal(traced.ok, true);
      assert.equal(traced.traced, true);
      assert.equal(traced.targetRow.rowId, s1.rows[0].rowId);

      // 二次调用：幂等不重复
      const s2 = await svc.ensureFirstInstallSeed({ version: '1.5.0-test', hostName: 'unit-host' });
      assert.equal(s2.ok, true);
      assert.equal(s2.seeded, false);
      assert.equal(s2.reason, 'LEDGER_NOT_EMPTY');
      assert.equal(s2.totalRows, 2);
      assert.equal(s2.rows.length, 0);
      assert.equal(svc.stats().total, 2);
    } finally {
      svc.close();
    }
  } finally {
    cleanupTmpDir(dir);
  }
});

test('6. handleLedgerHttp /api/ledger/list 缺省 limit 回退默认返回全部命中，绝不截断成 1 条', async () => {
  const dir = makeTmpDir('as-v15-ledger-http-');
  const dbPath = path.join(dir, 'meta.sqlite');
  const svc = createLedgerService({ dbPath, defaultSessionId: LEAD_SESSION });
  const server = http.createServer(async (req, res) => {
    const handled = await handleLedgerHttp(req, res, { ledgerService: svc, readonly: false });
    if (!handled) {
      res.writeHead(404, { 'Content-Type': 'application/json; charset=utf-8' });
      res.end(JSON.stringify({ ok: false }));
    }
  });
  const getJson = (port, reqPath) => new Promise((resolve, reject) => {
    http.get({ hostname: '127.0.0.1', port, path: reqPath }, (res) => {
      const chunks = [];
      res.on('data', (c) => chunks.push(c));
      res.on('end', () => resolve({ status: res.statusCode, json: JSON.parse(Buffer.concat(chunks).toString('utf8')) }));
    }).on('error', reject);
  });

  try {
    for (let i = 1; i <= 5; i += 1) {
      const r = await svc.append({ type: 'fact', text: '分页默认验证事实 #' + i });
      assert.equal(r.ok, true);
    }
    await new Promise((resolve) => server.listen(0, '127.0.0.1', resolve));
    const { port } = server.address();

    // 不传 limit：必须返回全部 5 条（> 1）
    const rDefault = await getJson(port, '/api/ledger/list');
    assert.equal(rDefault.status, 200);
    assert.equal(rDefault.json.ok, true);
    assert.equal(rDefault.json.total, 5);
    assert.equal(rDefault.json.count, 5);
    assert.equal(rDefault.json.rows.length, 5);

    // 缺失/空串/0/负数/非数字 limit：一律回退默认值 60 并返回全部 5 条
    for (const bad of ['', '0', '-2', 'abc']) {
      const rBad = await getJson(port, '/api/ledger/list?limit=' + encodeURIComponent(bad));
      assert.equal(rBad.status, 200);
      assert.equal(rBad.json.count, 5, `limit=${JSON.stringify(bad)} 应返回全部 5 条`);
      assert.equal(rBad.json.rows.length, 5);
    }

    // 显式合法正数与正小数边界
    const rTwo = await getJson(port, '/api/ledger/list?limit=2');
    assert.equal(rTwo.status, 200);
    assert.equal(rTwo.json.count, 2);
    assert.equal(rTwo.json.rows.length, 2);

    const rFrac = await getJson(port, '/api/ledger/list?limit=0.5');
    assert.equal(rFrac.status, 200);
    assert.equal(rFrac.json.count, 1, '正小数 0.5 应安全夹到 min=1 而非 0');
  } finally {
    await new Promise((resolve) => server.close(resolve));
    svc.close();
    cleanupTmpDir(dir);
  }
});
