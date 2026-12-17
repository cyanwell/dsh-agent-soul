// benchmarks/v4/cn-ecosystem/smoke-js-plugins.mjs
// Zero-modification smoke test for all 6 JS/TS & CLI memory plugins on Windows Node 22.

import fs from 'node:fs';
import path from 'node:path';
import module from 'node:module';
import { fileURLToPath, pathToFileURL } from 'node:url';
import { execFileSync } from 'node:child_process';

const HERE = path.dirname(fileURLToPath(import.meta.url));
const REPO_ROOT = path.resolve(HERE, '../../..');
const BENCH_ROOT = process.env.BENCH_ROOT || path.resolve(REPO_ROOT, '../bench');
const CN_PLUGINS_DIR = path.join(BENCH_ROOT, 'cn-plugins');
const importPlugin = (...segments) => import(pathToFileURL(path.join(CN_PLUGINS_DIR, ...segments)).href);

module.register(pathToFileURL(path.join(HERE, 'ts-resolve-hook.mjs')).href);

const tmpRoot = path.join(BENCH_ROOT, '.tmp', 'js-smoke');
fs.rmSync(tmpRoot, { recursive: true, force: true });
fs.mkdirSync(tmpRoot, { recursive: true });

// 1. memory-eternal
try {
  const vault = await importPlugin('memory-eternal', 'lib', 'vault.js');
  const dbMod = await importPlugin('memory-eternal', 'lib', 'db.js');
  const dir = path.join(tmpRoot, 'memory-eternal');
  fs.mkdirSync(dir, { recursive: true });
  await vault.ensureVault(dir);
  dbMod.setAuditConfig(dir, { auditMode: 'none' });
  await vault.writeCard(dir, { kind: 'knowledge', title: 'Test Card', body: '青色风筝验收口令 2026', status: 'approved' }, { dedup: false });
  const hits = await vault.search(dir, '青色风筝', { limit: 3 });
  dbMod.closeAllDb();
  console.log('1_MEMORY_ETERNAL_OK:', hits.length);
} catch (e) {
  console.log('1_MEMORY_ETERNAL_ERR:', e?.message || e);
}

// 2. mneme (dsh-mneme)
try {
  const storeMod = await importPlugin('mneme', 'dsh-mneme', 'src', 'store.js');
  const svcMod = await importPlugin('mneme', 'dsh-mneme', 'src', 'service.js');
  const dir = path.join(tmpRoot, 'mneme');
  fs.mkdirSync(dir, { recursive: true });
  const store = storeMod.createStore(path.join(dir, 'mneme.sqlite'));
  const svc = svcMod.createService({ store, config: { memoryQualityFilter: { enabled: false } } });
  const saved = svc.saveWithDedupe({ type: 'decision', title: 'Test', content: '青色风筝验收口令 2026', importance: 4 });
  const hits = svc.search('青色风筝', { limit: 3 });
  store.close?.();
  console.log('2_MNEME_OK:', saved?.action, Array.isArray(hits) ? hits.length : typeof hits);
} catch (e) {
  console.log('2_MNEME_ERR:', e?.stack || e);
}

// 3. dsh-meow-memory
try {
  const dbMod = await importPlugin('dsh-meow-memory', 'src', 'db.ts');
  const bm25Mod = await importPlugin('dsh-meow-memory', 'src', 'bm25.ts');
  const dir = path.join(tmpRoot, 'meow');
  fs.mkdirSync(dir, { recursive: true });
  const db = new dbMod.MemoryDb(path.join(dir, 'memory.db'));
  db.insert({ level: 'fact', content: '青色风筝验收口令 2026', importance: 3, project: 'global' });
  const docs = db.list('fact', { status: 'active' });
  const hits = bm25Mod.search('青色风筝', docs, { k: 3 });
  db.close?.();
  console.log('3_MEOW_OK:', hits.length);
} catch (e) {
  console.log('3_MEOW_ERR:', e?.stack || e);
}

// 4. StrataGate
try {
  const storeMod = await importPlugin('StrataGate', 'packages', 'core', 'src', 'store.ts');
  const dir = path.join(tmpRoot, 'stratagate');
  fs.mkdirSync(dir, { recursive: true });
  const sg = await storeMod.StrataGate.open({ database: path.join(dir, 'sg.db'), namespace: 'bench' });
  await sg.recordAgentEvent({
    title: 'Test Event',
    content: '青色风筝验收口令 2026',
    category: 'fact',
  });
  const hits = await sg.searchEvents('青色风筝', { limit: 3 });
  await sg.close?.();
  console.log('4_STRATAGATE_OK:', hits.length);
} catch (e) {
  console.log('4_STRATAGATE_ERR:', e?.stack || e);
}

// 5. memory-lancedb-pro
try {
  const storeMod = await importPlugin('memory-lancedb-pro', 'src', 'store.ts');
  const retMod = await importPlugin('memory-lancedb-pro', 'src', 'retriever.ts');
  const dir = path.join(tmpRoot, 'lancedb-pro');
  fs.mkdirSync(dir, { recursive: true });
  const store = new storeMod.MemoryStore({ dbPath: dir, vectorDim: 8 });
  await store.store({ text: '青色风筝验收口令 2026', vector: [0.5, 0.5, 0.5, 0.5, 0, 0, 0, 0], category: 'fact', scope: 'global', importance: 0.8 });
  const fakeEmbedder = {
    embedQuery: async () => [0.5, 0.5, 0.5, 0.5, 0, 0, 0, 0],
    embedPassage: async () => [0.5, 0.5, 0.5, 0.5, 0, 0, 0, 0],
    embed: async () => [0.5, 0.5, 0.5, 0.5, 0, 0, 0, 0],
    dimensions: 8,
    model: 'bge-smoke',
  };
  const ret = new retMod.MemoryRetriever(store, fakeEmbedder, { mode: 'hybrid', rerank: 'none', minScore: 0, hardMinScore: 0, filterNoise: false });
  const hits = await ret.retrieve({ query: '青色风筝', limit: 3, scopeFilter: ['global'] });
  console.log('5_LANCEDB_PRO_OK:', hits.length);
} catch (e) {
  console.log('5_LANCEDB_PRO_ERR:', e?.stack || e);
}

// 6. dsh-mnemon (mnemon.exe native binary)
try {
  const mnemonBin = process.env.MNEMON_BIN || 'mnemon';
  const dir = path.join(tmpRoot, 'mnemon-data');
  fs.mkdirSync(dir, { recursive: true });
  execFileSync(mnemonBin, ['--data-dir', dir, '--store', 'smoke', 'remember', '青色风筝验收口令 2026', '--cat', 'fact', '--no-diff'], { encoding: 'utf8' });
  const raw = execFileSync(mnemonBin, ['--data-dir', dir, '--store', 'smoke', 'recall', '青色风筝', '--limit', '3'], { encoding: 'utf8' });
  console.log('6_MNEMON_OK:', raw.trim().slice(0, 140).replace(/\s+/g, ' '));
} catch (e) {
  console.log('6_MNEMON_ERR:', e?.message || e);
}
