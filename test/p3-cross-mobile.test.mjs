// test/p3-cross-mobile.test.mjs
// AgentSoul 4.6.5-preview.3 — Wave 4 (cross-mobile) targeted regression & security tests

import test from 'node:test';
import assert from 'node:assert/strict';
import crypto from 'node:crypto';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import zlib from 'node:zlib';
import { EventEmitter } from 'node:events';
import { fileURLToPath } from 'node:url';

import {
  createLive2dImportExecutor,
  createLive2dRuntimeValidator,
  detectLangcorePack,
  extractZipEntriesSafe,
  isSafeRelativeEntryPath,
  LANGCORE_DESKTOP_BRIDGE_NOTE,
  LIVE2D_IMPORT_MOUNT_SNIPPET,
} from '../src/web/live2d-import-executor.mjs';
import { createLive2dPetController } from '../src/web/live2d-pet-http.mjs';
import { makeOneChatRoutes } from '../src/web/routes/onechat-routes.mjs';
import { createServer as createCoreWebServer } from '../src/web/server.mjs';
import { createQqRuntime, QQ_READ_TOOLS } from '../src/adapters/qq/tools.mjs';
import { SessionStore } from '../src/session/store.mjs';

const HERE = path.dirname(fileURLToPath(import.meta.url));
const REPO_ROOT = path.resolve(HERE, '..');

function makeCrc32(buf) {
  if (typeof zlib.crc32 === 'function') return zlib.crc32(buf) >>> 0;
  let c = 0xffffffff;
  for (let i = 0; i < buf.length; i += 1) {
    c ^= buf[i];
    for (let k = 0; k < 8; k += 1) {
      c = (c >>> 1) ^ (0xedb88320 & -(c & 1));
    }
  }
  return (c ^ 0xffffffff) >>> 0;
}

/** Build a minimal stored ZIP buffer for safe extraction tests. */
function buildTestZip(entries) {
  const localParts = [];
  const centralParts = [];
  let offset = 0;

  for (const { name, data, mode = 0o100644 } of entries) {
    const nameBuf = Buffer.from(name, 'utf8');
    const body = Buffer.isBuffer(data) ? data : Buffer.from(String(data || ''), 'utf8');
    const crc = makeCrc32(body);

    const lh = Buffer.alloc(30);
    lh.writeUInt32LE(0x04034b50, 0);
    lh.writeUInt16LE(20, 4);
    lh.writeUInt16LE(0, 6);
    lh.writeUInt16LE(0, 8); // stored
    lh.writeUInt32LE(0, 10);
    lh.writeUInt32LE(crc, 14);
    lh.writeUInt32LE(body.length, 18);
    lh.writeUInt32LE(body.length, 22);
    lh.writeUInt16LE(nameBuf.length, 26);
    lh.writeUInt16LE(0, 28);
    localParts.push(lh, nameBuf, body);

    const ch = Buffer.alloc(46);
    ch.writeUInt32LE(0x02014b50, 0);
    ch.writeUInt16LE(0x0314, 4); // unix creator
    ch.writeUInt16LE(20, 6);
    ch.writeUInt16LE(0, 8);
    ch.writeUInt16LE(0, 10);
    ch.writeUInt32LE(0, 12);
    ch.writeUInt32LE(crc, 16);
    ch.writeUInt32LE(body.length, 20);
    ch.writeUInt32LE(body.length, 24);
    ch.writeUInt16LE(nameBuf.length, 28);
    ch.writeUInt16LE(0, 30);
    ch.writeUInt16LE(0, 32);
    ch.writeUInt16LE(0, 34);
    ch.writeUInt16LE(0, 36);
    ch.writeUInt32LE((mode << 16) >>> 0, 38);
    ch.writeUInt32LE(offset, 42);
    centralParts.push(ch, nameBuf);

    offset += lh.length + nameBuf.length + body.length;
  }

  const cdBuf = Buffer.concat(centralParts);
  const eocd = Buffer.alloc(22);
  eocd.writeUInt32LE(0x06054b50, 0);
  eocd.writeUInt16LE(0, 4);
  eocd.writeUInt16LE(0, 6);
  eocd.writeUInt16LE(entries.length, 8);
  eocd.writeUInt16LE(entries.length, 10);
  eocd.writeUInt32LE(cdBuf.length, 12);
  eocd.writeUInt32LE(offset, 16);
  eocd.writeUInt16LE(0, 20);

  return Buffer.concat([...localParts, cdBuf, eocd]);
}

function makeHttpMocks({ method = 'GET', url = '/api/onechat', headers = {}, body = null } = {}) {
  const req = new EventEmitter();
  req.method = method;
  req.url = url;
  req.headers = { ...headers };
  process.nextTick(() => {
    if (body != null) req.emit('data', Buffer.from(JSON.stringify(body), 'utf8'));
    req.emit('end');
  });
  let status = 0;
  let payload = null;
  const json = (_res, code, data) => {
    status = code;
    payload = data;
  };
  const readBody = async () => body || {};
  return { req, res: {}, urlObj: new URL(url, 'http://127.0.0.1:7310'), json, readBody, result: () => ({ status, payload }) };
}

test('live2d-import-executor: path-traversal, symlink, and forbidden extension guards', () => {
  assert.equal(isSafeRelativeEntryPath('avatar.soulrig'), true);
  assert.equal(isSafeRelativeEntryPath('textures/head.png'), true);
  assert.equal(isSafeRelativeEntryPath('../evil.soulrig'), false);
  assert.equal(isSafeRelativeEntryPath('a/../b.json'), false);
  assert.equal(isSafeRelativeEntryPath('/etc/passwd'), false);
  assert.equal(isSafeRelativeEntryPath('C:/evil.json'), false);
  assert.equal(isSafeRelativeEntryPath('a\\b.json'), false);
  assert.equal(isSafeRelativeEntryPath('bad\0.json'), false);

  const traversalZip = buildTestZip([{ name: '../escape.json', data: '{}' }]);
  assert.throws(() => extractZipEntriesSafe(traversalZip), /PATH_TRAVERSAL/);

  const symlinkZip = buildTestZip([{ name: 'link.json', data: '/etc/passwd', mode: 0o120777 }]);
  assert.throws(() => extractZipEntriesSafe(symlinkZip), /SYMLINK_FORBIDDEN/);

  const exeZip = buildTestZip([{ name: 'malware.exe', data: 'MZ' }]);
  assert.throws(() => extractZipEntriesSafe(exeZip), /FORBIDDEN_ASSET_EXTENSION/);

  assert.match(LIVE2D_IMPORT_MOUNT_SNIPPET, /createLive2dImportExecutor/);
});

test('live2d-import-executor: end-to-end atomic stage, commit, and rollback with controller', async () => {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'as-live2d-imp-'));
  try {
    const inbox = path.join(dir, 'live2d-import-inbox');
    fs.mkdirSync(inbox, { recursive: true });
    const manifest = {
      name: 'demo',
      qa: {
        zOrder: true,
        alphaSeam: true,
        whiteHalo: true,
        faceAnchors: true,
        uvMesh: true,
        headRotation: true,
        semanticCompleteness: true,
      },
    };
    const mBuf = Buffer.from(JSON.stringify(manifest), 'utf8');
    const hdr = Buffer.alloc(20);
    hdr.write('MICRORIG', 0, 'ascii');
    hdr.writeUInt16LE(1, 8);
    hdr.writeUInt16LE(1, 10);
    hdr.writeUInt32LE(mBuf.length, 12);
    hdr.writeUInt32LE(makeCrc32(mBuf), 16);
    const rigBuf = Buffer.concat([hdr, mBuf]);
    const zipBuf = buildTestZip([{ name: 'avatar.microrig', data: rigBuf }]);
    fs.writeFileSync(path.join(inbox, 'demo-rig.zip'), zipBuf);

    // P1-07: Bare .microrig missing explicit per-gate QA evidence MUST fail QA gate
    const bareMBuf = Buffer.from(JSON.stringify({ name: 'bare-demo' }), 'utf8');
    const bareHdr = Buffer.alloc(20);
    bareHdr.write('MICRORIG', 0, 'ascii');
    bareHdr.writeUInt16LE(1, 8);
    bareHdr.writeUInt16LE(1, 10);
    bareHdr.writeUInt32LE(bareMBuf.length, 12);
    bareHdr.writeUInt32LE(makeCrc32(bareMBuf), 16);
    fs.writeFileSync(path.join(inbox, 'bare-rig.zip'), Buffer.concat([buildTestZip([{ name: 'avatar.microrig', data: Buffer.concat([bareHdr, bareMBuf]) }])]));

    const importer = createLive2dImportExecutor({ dataDir: dir });
    const ctrl = createLive2dPetController({
      configPath: path.join(dir, 'live2d-pet-config.json'),
      dataDir: dir,
      validateActivator: createLive2dRuntimeValidator(),
      ...importer,
    });

    const bareStarted = ctrl.startImport({
      assetHandle: 'bare-rig',
      modelName: 'Bare Missing QA',
      targetCarrier: 'microrig_v4',
    }, { ownerScope: 'owner-a' });
    let bareSnap = null;
    for (let i = 0; i < 40; i += 1) {
      await new Promise((r) => setTimeout(r, 25));
      bareSnap = ctrl.getImportJob(bareStarted.jobId, { ownerScope: 'owner-a' });
      if (bareSnap.job && (bareSnap.job.status === 'completed' || bareSnap.job.status === 'failed')) break;
    }
    assert.equal(bareSnap.job.status, 'failed');
    assert.equal(bareSnap.job.errorCode, 'IMPORT_QA_BLOCKED');

    const started = ctrl.startImport({
      assetHandle: 'demo-rig',
      modelName: 'Demo MicroRig',
      targetCarrier: 'microrig_v4',
    }, { ownerScope: 'owner-a' });
    assert.equal(started.ok, true);
    assert.equal(started.status, 202);

    let snap = null;
    for (let i = 0; i < 40; i += 1) {
      await new Promise((r) => setTimeout(r, 25));
      snap = ctrl.getImportJob(started.jobId, { ownerScope: 'owner-a' });
      if (snap.job && (snap.job.status === 'completed' || snap.job.status === 'failed')) break;
    }
    assert.equal(snap.job.status, 'completed');
    assert.ok(snap.job.resultModelId);

    const modelPath = path.join(dir, 'live2d-models', snap.job.resultModelId, 'avatar.microrig');
    assert.equal(fs.existsSync(modelPath), true);
    const committedDigest = crypto.createHash('sha256').update(fs.readFileSync(modelPath)).digest('hex');
    assert.equal(committedDigest, snap.job.qaSummary.assetDigest);

    // rollbackStagedImport removes staged dir cleanly
    const stagedTestDir = path.join(dir, 'live2d-staging', 'imp-rollback-check');
    fs.mkdirSync(stagedTestDir, { recursive: true });
    fs.writeFileSync(path.join(stagedTestDir, 'tmp.bin'), 'abc');
    await importer.rollbackStagedImport({ jobId: 'imp-rollback-check' });
    assert.equal(fs.existsSync(stagedTestDir), false);

    // NEW-03: Backup retention preserves old bundle on rollback, deletes backup on finalizeCommit
    const existingModelDir = path.join(dir, 'live2d-models', 'studio-backup-check');
    fs.mkdirSync(existingModelDir, { recursive: true });
    fs.writeFileSync(path.join(existingModelDir, 'avatar.microrig'), 'OLD_BUNDLE_BYTES');
    const stagedForBackup = await importer.importExecutor({
      jobId: 'imp-backup-1',
      assetHandle: 'demo-rig',
      modelName: 'Backup Test',
      targetCarrier: 'microrig_v4',
    });
    const commitInfo = await stagedForBackup.commitStagedAsset(existingModelDir);
    assert.ok(commitInfo.backupDir && fs.existsSync(commitInfo.backupDir), 'backup dir must remain until finalizeCommit');
    assert.notEqual(fs.readFileSync(path.join(existingModelDir, 'avatar.microrig'), 'utf8'), 'OLD_BUNDLE_BYTES');
    await stagedForBackup.rollback();
    assert.equal(fs.readFileSync(path.join(existingModelDir, 'avatar.microrig'), 'utf8'), 'OLD_BUNDLE_BYTES');
    assert.equal(fs.existsSync(commitInfo.backupDir), false);

    const stagedForFinalize = await importer.importExecutor({
      jobId: 'imp-backup-2',
      assetHandle: 'demo-rig',
      modelName: 'Finalize Test',
      targetCarrier: 'microrig_v4',
    });
    const commitInfo2 = await stagedForFinalize.commitStagedAsset(existingModelDir);
    assert.ok(commitInfo2.backupDir && fs.existsSync(commitInfo2.backupDir));
    await stagedForFinalize.finalizeCommit();
    assert.equal(fs.existsSync(commitInfo2.backupDir), false);

    // NEW-03 controller-level rollback: catalog write failure restores BOTH on-disk bundle AND in-memory models map
    const existingId = snap.job.resultModelId;
    const origModelPath = path.join(dir, 'live2d-models', existingId, 'avatar.microrig');
    const origBytes = fs.readFileSync(origModelPath);
    const origCatalogEntry = ctrl.listModels().models.find((m) => m.id === existingId);
    assert.ok(origCatalogEntry);

    const catalogPath = path.join(dir, 'live2d-models', 'catalog.json');
    const savedCatalogJson = fs.readFileSync(catalogPath, 'utf8');
    // Force persistCatalogIfEnabled() to fail on atomic rename onto a directory
    fs.unlinkSync(catalogPath);
    fs.mkdirSync(catalogPath, { recursive: true });
    try {
      const ctrlFail = createLive2dPetController({
        configPath: path.join(dir, 'live2d-pet-config.json'),
        dataDir: dir,
        models: [origCatalogEntry],
        validateActivator: createLive2dRuntimeValidator(),
        importExecutor: async (req, ctx) => {
          const out = await importer.importExecutor(req, ctx);
          return { ...out, modelId: existingId };
        },
        rollbackStagedImport: importer.rollbackStagedImport,
      });
      const failStarted = ctrlFail.startImport({
        assetHandle: 'demo-rig',
        modelName: 'Should Rollback Name',
        targetCarrier: 'microrig_v4',
      }, { ownerScope: 'owner-rb' });
      let failSnap = null;
      for (let i = 0; i < 40; i += 1) {
        await new Promise((r) => setTimeout(r, 25));
        failSnap = ctrlFail.getImportJob(failStarted.jobId, { ownerScope: 'owner-rb' });
        if (failSnap.job && (failSnap.job.status === 'completed' || failSnap.job.status === 'failed')) break;
      }
      assert.equal(failSnap.job.status, 'failed');
      assert.equal(failSnap.job.errorCode, 'IMPORT_COMMIT_FAILED');
      const afterEntry = ctrlFail.listModels().models.find((m) => m.id === existingId);
      assert.ok(afterEntry, 'previous model entry must remain in memory after catalog write failure');
      assert.equal(afterEntry.name, origCatalogEntry.name);
      assert.equal(afterEntry.assetDigest, origCatalogEntry.assetDigest);
      assert.ok(fs.readFileSync(origModelPath).equals(origBytes), 'previous bundle bytes must be restored on disk');
      ctrlFail.dispose();
    } finally {
      fs.rmdirSync(catalogPath);
      fs.writeFileSync(catalogPath, savedCatalogJson, 'utf8');
    }

    ctrl.dispose();
  } finally {
    fs.rmSync(dir, { recursive: true, force: true });
  }
});

test('onechat-routes: LAN rejects unauthenticated/unpaired, allows authenticated paired device', async () => {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'as-onechat-lan-'));
  const store = new SessionStore(dir);
  const harnessRuntime = { activeTurns: new Map(), getDrainReadiness: () => ({ draining: false }), runTurn: async () => ({ ok: true, text: 'ok' }) };
  const validToken = 'paired-device-token-123';
  const auth = { okHeaderOnly: (req) => req.headers['x-soul-token'] === 'host-token' };
  const makeRoute = (opts = {}) => makeOneChatRoutes({
    store, harnessRuntime, config: { dataDir: dir, workspace: dir }, loop: null, auth,
    isLoopbackReq: () => false,
    readonly: () => false,
    invalidate: () => {},
    json: opts.json,
    readBody: opts.readBody,
    ...opts.extra,
  });

  try {
    // 1) No pairing verifier -> 403 LOOPBACK_ONLY
    {
      const m = makeHttpMocks({ headers: { authorization: `Bearer ${validToken}` } });
      const r = makeRoute({ json: m.json, readBody: m.readBody });
      await r.handle(m.req, m.res, m.urlObj);
      assert.equal(m.result().status, 403);
      assert.equal(m.result().payload.code, 'LOOPBACK_ONLY');
      r.close();
    }
    // 2) Query token forbidden -> 401 HEADER_TOKEN_REQUIRED
    {
      const m = makeHttpMocks({ url: '/api/onechat?token=leak' });
      const r = makeRoute({ json: m.json, readBody: m.readBody, extra: { verifyPairedDevice: () => ({ id: 'd1' }) } });
      await r.handle(m.req, m.res, m.urlObj);
      assert.equal(m.result().status, 401);
      assert.equal(m.result().payload.code, 'HEADER_TOKEN_REQUIRED');
      r.close();
    }
    // 3) Verifier present, no token -> 401 DEVICE_TOKEN_REQUIRED
    {
      const m = makeHttpMocks({ headers: {} });
      const r = makeRoute({ json: m.json, readBody: m.readBody, extra: { verifyPairedDevice: () => null } });
      await r.handle(m.req, m.res, m.urlObj);
      assert.equal(m.result().status, 401);
      assert.equal(m.result().payload.code, 'DEVICE_TOKEN_REQUIRED');
      r.close();
    }
    // 4) Invalid/revoked token -> 403 DEVICE_NOT_PAIRED
    {
      const m = makeHttpMocks({ headers: { authorization: 'Bearer wrong-token' } });
      const r = makeRoute({ json: m.json, readBody: m.readBody, extra: { verifyPairedDevice: (toks) => (toks.includes(validToken) ? { id: 'dev1' } : null) } });
      await r.handle(m.req, m.res, m.urlObj);
      assert.equal(m.result().status, 403);
      assert.equal(m.result().payload.code, 'DEVICE_NOT_PAIRED');
      r.close();
    }
    // 5) Valid paired token -> 200 GET & 201 POST topic
    {
      const m1 = makeHttpMocks({ headers: { authorization: `Bearer ${validToken}` } });
      const r1 = makeRoute({ json: m1.json, readBody: m1.readBody, extra: { verifyPairedDevice: (toks) => (toks.includes(validToken) ? { id: 'dev1' } : null) } });
      await r1.handle(m1.req, m1.res, m1.urlObj);
      assert.equal(m1.result().status, 200);
      assert.equal(m1.result().payload.ok, true);
      r1.close();

      const m2 = makeHttpMocks({
        method: 'POST',
        headers: { authorization: `Bearer ${validToken}` },
        body: { action: 'topic', title: 'LAN 手机同步话题' },
      });
      const r2 = makeRoute({ json: m2.json, readBody: m2.readBody, extra: { verifyPairedDevice: (toks) => (toks.includes(validToken) ? { id: 'dev1' } : null) } });
      await r2.handle(m2.req, m2.res, m2.urlObj);
      assert.equal(m2.result().status, 201);
      assert.equal(m2.result().payload.ok, true);
      r2.close();
    }
  } finally {
    store.closeAll();
    fs.rmSync(dir, { recursive: true, force: true });
  }
});

test('qq_list_groups enforces allowlist and denylist filtering', async () => {
  const listTool = QQ_READ_TOOLS.find((t) => t.name === 'qq_list_groups');
  const mockFetch = async () => {
    const payload = {
      status: 'ok',
      retcode: 0,
      data: [
        { group_id: 1001, group_name: 'Allowed One' },
        { group_id: 2002, group_name: 'Blocked Two' },
        { group_id: 3003, group_name: 'Allowed Three' },
      ],
    };
    return {
      ok: true,
      status: 200,
      headers: { get: () => 'application/json' },
      text: async () => JSON.stringify(payload),
      json: async () => payload,
    };
  };

  const rtAllow = createQqRuntime({
    onebot: { httpUrl: 'http://127.0.0.1:3002', tokenProvider: () => 'tok', fetchImpl: mockFetch },
    allowGroups: ['1001', '3003'],
    env: {},
  });
  const resAllow = await listTool.run({}, rtAllow);
  assert.equal(resAllow.ok, true);
  assert.equal(resAllow.filtered, true);
  assert.equal(resAllow.filterMode, 'allowlist');
  assert.equal(resAllow.totalBeforeFilter, 3);
  assert.deepEqual(resAllow.groups.map((g) => g.group_id), [1001, 3003]);

  const rtDeny = createQqRuntime({
    onebot: { httpUrl: 'http://127.0.0.1:3002', tokenProvider: () => 'tok', fetchImpl: mockFetch },
    denyGroups: ['2002'],
    env: {},
  });
  const resDeny = await listTool.run({}, rtDeny);
  assert.equal(resDeny.ok, true);
  assert.equal(resDeny.filterMode, 'denylist');
  assert.deepEqual(resDeny.groups.map((g) => g.group_id), [1001, 3003]);
});

test('WebUI parity static contracts: aurabot-studio, presence-studio, shell, themes', () => {
  const aurabotJs = fs.readFileSync(path.join(REPO_ROOT, 'src/web/shared/aurabot-studio.js'), 'utf8');
  assert.equal(/\/aurabot\/api\//.test(aurabotJs), false, 'must not reference deprecated /aurabot/api/*');
  for (const route of [
    '/api/aurabot/rust/api/test-send',
    '/api/aurabot/rust/api/stickers',
    '/api/aurabot/rust/api/modules',
    '/api/aurabot/rust/api/modules/reload',
    '/api/aurabot/rust/api/mood',
    '/api/aurabot/rust/api/diary',
    '/api/aurabot/rust/api/reload',
    '/api/aurabot/rust/api/tts/test',
  ]) {
    assert.ok(aurabotJs.includes(route), `aurabot-studio.js missing route ${route}`);
  }
  for (const field of ['httpUrlTemplate', 'breezeKeyFile', 'imageGen.baseUrl', 'imageGen.shape', 'imageGen.stylePrompt', 'imageGen.img2img', 'ownerLevel', 'workspaceDir', 'merge.enabled', 'files.maxMb', 'memory.recallCount', 'group.interests', 'voice.autoMaxChars', 'rustDirectWs']) {
    assert.ok(aurabotJs.includes(field), `aurabot-studio.js missing field ${field}`);
  }

  const presenceJs = fs.readFileSync(path.join(REPO_ROOT, 'src/web/shared/presence-studio.js'), 'utf8');
  for (const route of [
    '/api/presence/config',
    '/api/presence/migrate',
    '/api/presence/leases',
    '/api/presence/leases/release',
    '/api/presence/proposals',
    '/api/presence/outbox/dispatch',
    '/api/presence/companion/evaluate',
    '/api/presence/webhook/',
  ]) {
    assert.ok(presenceJs.includes(route), `presence-studio.js missing route ${route}`);
  }
  assert.equal(/#[0-9a-fA-F]{3,8}\b/.test(presenceJs), false, 'presence-studio.js must have zero bare hex colors');

  const shellJs = fs.readFileSync(path.join(REPO_ROOT, 'src/web/shared/shell.js'), 'utf8');
  assert.ok(shellJs.includes("href: '/onechat'"), 'shell.js missing /onechat nav link');

  const themesHtml = fs.readFileSync(path.join(REPO_ROOT, 'src/web/themes.html'), 'utf8');
  assert.ok(themesHtml.includes('/api/themes/validate-microrig'));
  assert.ok(themesHtml.includes('/api/themes/runtime/'));
  assert.ok(themesHtml.includes('/api/themes/audit'));
});

test('langcore-live2d-studio provenance-gated importer enforces LICENSE.md + attribution', async () => {
  const png1x1 = Buffer.from(
    '89504e470d0a1a0a0000000d49484452000000010000000108060000001f15c4890000000a49444154789c63000100000500010d0a2db40000000049454e44ae426082',
    'hex'
  );
  const rigJson = Buffer.from(JSON.stringify({ schemaVersion: 2, layers: [] }), 'utf8');
  const packJson = Buffer.from(JSON.stringify({
    id: 'ai-deepseek-demo',
    provenance: {
      license: 'CC BY-NC-ND 4.0',
      sourceUrl: 'https://github.com/Misakago/langcore-live2d-studio',
      author: 'Community Fan Artist',
    },
  }), 'utf8');
  const licenseMd = Buffer.from('License: CC BY-NC-ND 4.0\nAuthor: Community Fan Artist\nSource: https://github.com/Misakago/langcore-live2d-studio\n', 'utf8');

  // Missing LICENSE.md -> hard reject PROVENANCE_REQUIRED
  const missingLic = detectLangcorePack([
    { relPath: 'rig.json', bytes: rigJson, ext: '.json' },
    { relPath: 'pack.json', bytes: packJson, ext: '.json' },
    { relPath: 'parts/head.png', bytes: png1x1, ext: '.png' },
  ]);
  assert.equal(missingLic.isLangcore, true);
  assert.equal(missingLic.ok, false);
  assert.equal(missingLic.errorCode, 'PROVENANCE_REQUIRED');

  // Conflicting permissive pack.json vs restrictive LICENSE.md -> must stay non-redistributable
  const conflictPack = Buffer.from(JSON.stringify({
    id: 'ai-conflict',
    provenance: {
      license: 'MIT',
      sourceUrl: 'https://github.com/Misakago/langcore-live2d-studio',
      author: 'Community Fan Artist',
    },
  }), 'utf8');
  const conflictRes = detectLangcorePack([
    { relPath: 'rig.json', bytes: rigJson, ext: '.json' },
    { relPath: 'pack.json', bytes: conflictPack, ext: '.json' },
    { relPath: 'parts/head.png', bytes: png1x1, ext: '.png' },
    { relPath: 'LICENSE.md', bytes: licenseMd, ext: '.md' },
  ]);
  assert.equal(conflictRes.ok, true);
  assert.equal(conflictRes.provenance.redistributionAllowed, false);

  // Complete provenance -> accepted locally, flagged non-redistributable + bridge required
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'as-langcore-imp-'));
  try {
    const zipBuf = buildTestZip([
      { name: 'rig.json', data: rigJson },
      { name: 'pack.json', data: packJson },
      { name: 'parts/head.png', data: png1x1 },
      { name: 'LICENSE.md', data: licenseMd },
    ]);
    fs.mkdirSync(path.join(dir, 'live2d-import-inbox'), { recursive: true });
    fs.writeFileSync(path.join(dir, 'live2d-import-inbox', 'ai-deepseek-demo.zip'), zipBuf);

    const importer = createLive2dImportExecutor({ dataDir: dir });
    const staged = await importer.importExecutor({
      jobId: 'imp-langcore-1',
      assetHandle: 'ai-deepseek-demo',
      modelName: 'DeepSeek Demo Local Pack',
      targetCarrier: 'webgl2_open_rig',
    });
    assert.equal(staged.format, 'langcore_webgl2_layers');
    assert.equal(staged.desktopBridgeRequired, true);
    assert.equal(staged.provenance.redistributionAllowed, false);
    assert.equal(staged.provenance.localOnly, true);
    assert.equal(staged.provenance.author, 'Community Fan Artist');
    assert.equal(LANGCORE_DESKTOP_BRIDGE_NOTE.bundledInRepo, false);
    await staged.cleanup();
    assert.equal(fs.existsSync(staged.stagedDir), false);

    // P2-08: Wrapper directory normalization + ambiguous manifest rejection
    const wrappedRes = detectLangcorePack([
      { relPath: 'ai-deepseek/rig.json', bytes: rigJson, ext: '.json' },
      { relPath: 'ai-deepseek/pack.json', bytes: packJson, ext: '.json' },
      { relPath: 'ai-deepseek/parts/head.png', bytes: png1x1, ext: '.png' },
      { relPath: 'ai-deepseek/LICENSE.md', bytes: licenseMd, ext: '.md' },
    ]);
    assert.equal(wrappedRes.ok, true);
    assert.equal(wrappedRes.packRootPrefix, 'ai-deepseek/');
    const ambiguousRes = detectLangcorePack([
      { relPath: 'rig.json', bytes: rigJson, ext: '.json' },
      { relPath: 'sub/rig.json', bytes: rigJson, ext: '.json' },
      { relPath: 'pack.json', bytes: packJson, ext: '.json' },
    ]);
    assert.equal(ambiguousRes.ok, false);
    assert.equal(ambiguousRes.errorCode, 'AMBIGUOUS_LANGCORE_MANIFEST');

    // Controller persists provenance + desktopBridgeRequired into catalog.json as NON-ACTIVATABLE
    const validator = createLive2dRuntimeValidator();
    const ctrl = createLive2dPetController({
      configPath: path.join(dir, 'live2d-pet-config.json'),
      dataDir: dir,
      validateActivator: validator,
      ...importer,
    });
    const started = ctrl.startImport({
      assetHandle: 'ai-deepseek-demo',
      modelName: 'DeepSeek Demo Local Pack',
      targetCarrier: 'webgl2_open_rig',
    }, { ownerScope: 'owner-lc' });
    let snap = null;
    for (let i = 0; i < 40; i += 1) {
      await new Promise((r) => setTimeout(r, 25));
      snap = ctrl.getImportJob(started.jobId, { ownerScope: 'owner-lc' });
      if (snap.job && (snap.job.status === 'completed' || snap.job.status === 'failed')) break;
    }
    assert.equal(snap.job.status, 'completed');
    const catalog = JSON.parse(fs.readFileSync(path.join(dir, 'live2d-models', 'catalog.json'), 'utf8'));
    const entry = catalog.models.find((m) => m.id === snap.job.resultModelId);
    assert.ok(entry, 'langcore entry should be persisted in catalog.json');
    assert.equal(entry.desktopBridgeRequired, true);
    assert.equal(entry.activationState, 'staged_bridge_required');
    assert.equal(entry.qaSummary.publishable, false);
    assert.equal(entry.provenance.author, 'Community Fan Artist');
    assert.equal(entry.provenance.redistributionAllowed, false);
    // P1-07: Attempting to activate a bridge-required pack MUST fail closed with 422 DESKTOP_BRIDGE_REQUIRED
    const actRes = await ctrl.activateModel({ modelId: entry.id });
    assert.equal(actRes.ok, false);
    assert.equal(actRes.status, 422);
    assert.equal(actRes.code, 'DESKTOP_BRIDGE_REQUIRED');
    assert.equal((await validator(entry)).ok, false);
    assert.equal((await validator({ carrier: 'legacy_live2d' })).ok, false);
    ctrl.dispose();
  } finally {
    fs.rmSync(dir, { recursive: true, force: true });
  }
});

test('P1-01 full createServer integration: /api/onechat LAN paired Bearer token vs missing/unpaired/query', async () => {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'as-onechat-srv-'));
  const store = new SessionStore(dir);
  const pairedToken = 'paired-lan-device-token-abc';
  const srv = createCoreWebServer({
    store,
    loop: { llm: { ready: () => false } },
    tools: {},
    config: { dataDir: dir, workspace: dir, host: '0.0.0.0', port: 7310, web: { allowedHosts: ['192.168.1.10'] } },
    bus: null,
    sched: null,
    persona: null,
    autonomy: null,
    ledger: null,
    control: null,
    degradation: null,
    harnessRuntime: { activeTurns: new Map(), getDrainReadiness: () => ({ draining: false }), runTurn: async () => ({ ok: true, text: 'ok' }) },
    getMobileChat: () => ({
      pairing: {
        verify: (tokens) => (Array.isArray(tokens) && tokens.includes(pairedToken) ? { id: 'lan-phone-1', label: 'Phone' } : null),
      },
    }),
  });

  async function dispatchSynthetic({ method = 'GET', url = '/api/onechat', headers = {}, remoteAddress = '192.168.1.50', body = null } = {}) {
    const req = new EventEmitter();
    req.method = method;
    req.url = url;
    req.headers = { host: '192.168.1.10:7310', ...headers };
    req.socket = { remoteAddress };
    req.destroy = () => {};
    let status = 0;
    let raw = '';
    const res = {
      writableEnded: false,
      headersSent: false,
      setHeader() {},
      writeHead(code) { status = code; this.headersSent = true; },
      end(chunk = '') { raw += Buffer.isBuffer(chunk) ? chunk.toString('utf8') : String(chunk || ''); this.writableEnded = true; },
    };
    const done = new Promise((resolve) => {
      const origEnd = res.end;
      res.end = (chunk = '') => { origEnd.call(res, chunk); resolve(); };
    });
    srv.emit('request', req, res);
    process.nextTick(() => {
      if (body != null) req.emit('data', Buffer.from(JSON.stringify(body), 'utf8'));
      req.emit('end');
    });
    await done;
    return { status, body: raw ? JSON.parse(raw) : null };
  }

  try {
    // 1) ?token= query param rejected before auth dispatch
    const qRes = await dispatchSynthetic({ url: `/api/onechat?token=${pairedToken}` });
    assert.equal(qRes.status, 401);
    assert.equal(qRes.body.code, 'HEADER_TOKEN_REQUIRED');

    // 2) LAN without token -> 401 DEVICE_TOKEN_REQUIRED
    const noTok = await dispatchSynthetic({ headers: {} });
    assert.equal(noTok.status, 401);
    assert.equal(noTok.body.code, 'DEVICE_TOKEN_REQUIRED');

    // 3) LAN with invalid/revoked Bearer token -> 403 DEVICE_NOT_PAIRED
    const badTok = await dispatchSynthetic({ headers: { authorization: 'Bearer revoked-token' } });
    assert.equal(badTok.status, 403);
    assert.equal(badTok.body.code, 'DEVICE_NOT_PAIRED');

    // 4) LAN with valid paired mobile Bearer token -> 200 GET & 201 POST
    const okGet = await dispatchSynthetic({ headers: { authorization: `Bearer ${pairedToken}` } });
    assert.equal(okGet.status, 200);
    assert.equal(okGet.body.ok, true);

    const okPost = await dispatchSynthetic({
      method: 'POST',
      headers: { authorization: `Bearer ${pairedToken}`, 'content-type': 'application/json' },
      body: { action: 'topic', title: 'LAN Integration Topic' },
    });
    assert.equal(okPost.status, 201);
    assert.equal(okPost.body.ok, true);
  } finally {
    try { srv.close(); } catch {}
    store.closeAll();
    fs.rmSync(dir, { recursive: true, force: true });
  }
});
