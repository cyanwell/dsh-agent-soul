// benchmarks/v4/cn-ecosystem/js_cn_adapters.mjs
// Unified zero-modification adapters for all 6 JS/TS/CLI CN memory plugins:
//   - memory_eternal    : EternalNight996/memory-eternal (v0.61.25)
//   - dsh_mneme         : slow-stack/mneme (v0.18.1)
//   - dsh_meow_memory   : Phant0Meow/dsh-meow-memory (v0.35.0)
//   - stratagate        : diqierjia/StrataGate-AgentMemory (v0.4.19)
//   - dsh_mnemon        : omdsh-dev/dsh-mnemon (v0.5.70 / mnemon.exe v0.2.9)
//   - memory_lancedb_pro: CortexReach/memory-lancedb-pro (v1.1.0-beta.11)
//
// All temp databases live strictly under <BENCH_ROOT>/.tmp/cn-js-runs and are cleaned after each run.

import fs from 'node:fs';
import path from 'node:path';
import crypto from 'node:crypto';
import { performance } from 'node:perf_hooks';
import { execFileSync, spawnSync } from 'node:child_process';
import { fileURLToPath, pathToFileURL } from 'node:url';

const HERE = path.dirname(fileURLToPath(import.meta.url));
const REPO_ROOT = path.resolve(HERE, '../../..');
const BENCH_ROOT = process.env.BENCH_ROOT || path.resolve(REPO_ROOT, '../bench');
const CN_PLUGINS_DIR = path.join(BENCH_ROOT, 'cn-plugins');
const WORK_TMP_ROOT = path.join(BENCH_ROOT, '.tmp', 'cn-js-runs');
const MNEMON_BIN = process.env.MNEMON_BIN || 'mnemon';

const importPlugin = (...segments) => import(pathToFileURL(path.join(CN_PLUGINS_DIR, ...segments)).href);

function ensureCleanDir(prefix) {
  fs.mkdirSync(WORK_TMP_ROOT, { recursive: true });
  const dir = path.join(WORK_TMP_ROOT, `${prefix}-${Date.now()}-${crypto.randomBytes(4).toString('hex')}`);
  fs.mkdirSync(dir, { recursive: true });
  return dir;
}

function safeRm(dir) {
  try {
    fs.rmSync(dir, { recursive: true, force: true });
  } catch { /* best-effort cleanup */ }
}

function round3(n) {
  return Number(Number(n || 0).toFixed(3));
}

function makeTitleFromText(text, fallback) {
  const line = String(text || '').trim().split(/\r?\n/)[0] || '';
  const clean = line.replace(/\s+/g, ' ').trim().slice(0, 72);
  return clean || fallback;
}

// Lazy-loaded plugin module caches (loaded once per process, zero source edits)
const _mods = {};

async function loadMemoryEternal() {
  if (!_mods.memoryEternal) {
    const vault = await importPlugin('memory-eternal', 'lib', 'vault.js');
    const dbMod = await importPlugin('memory-eternal', 'lib', 'db.js');
    const embMod = await importPlugin('memory-eternal', 'lib', 'embeddings.js');
    _mods.memoryEternal = { vault, dbMod, embMod };
  }
  return _mods.memoryEternal;
}

async function loadMneme() {
  if (!_mods.mneme) {
    const storeMod = await importPlugin('mneme', 'dsh-mneme', 'src', 'store.js');
    const svcMod = await importPlugin('mneme', 'dsh-mneme', 'src', 'service.js');
    const viMod = await importPlugin('mneme', 'dsh-mneme', 'src', 'vector-index.js');
    _mods.mneme = { storeMod, svcMod, viMod };
  }
  return _mods.mneme;
}

async function loadMeow() {
  if (!_mods.meow) {
    const dbMod = await importPlugin('dsh-meow-memory', 'src', 'db.ts');
    const bm25Mod = await importPlugin('dsh-meow-memory', 'src', 'bm25.ts');
    _mods.meow = { dbMod, bm25Mod };
  }
  return _mods.meow;
}

async function loadStrataGate() {
  if (!_mods.strataGate) {
    const storeMod = await importPlugin('StrataGate', 'packages', 'core', 'src', 'store.ts');
    _mods.strataGate = { storeMod };
  }
  return _mods.strataGate;
}

async function loadLanceDbPro() {
  if (!_mods.lanceDbPro) {
    const storeMod = await importPlugin('memory-lancedb-pro', 'src', 'store.ts');
    const retMod = await importPlugin('memory-lancedb-pro', 'src', 'retriever.ts');
    _mods.lanceDbPro = { storeMod, retMod };
  }
  return _mods.lanceDbPro;
}

// ---------------------------------------------------------------------------
// 1. memory-eternal (v0.61.25) — SQLite Vault + FTS5 Bigram + Shared BGE-512d
// ---------------------------------------------------------------------------

export async function runMemoryEternal({ documents, queries, scopeMode = 'global_corpus', defaultTopK = 6, bgeHub }) {
  const { vault, dbMod, embMod } = await loadMemoryEternal();
  const runDir = ensureCleanDir('memory-eternal');
  const scoped = scopeMode === 'scoped_to_target_doc';

  const prevBase = process.env.MEMORY_EMBED_BASE_URL;
  const prevModel = process.env.MEMORY_EMBED_MODEL;
  const prevKey = process.env.MEMORY_EMBED_KEY;

  const t0 = performance.now();
  try {
    // Keep embedding env unset during bulk writeCard so async queueVectorSync never causes
    // concurrent SQLite write-lock storms; we call syncCardVectors cleanly once per vault after writes!
    delete process.env.MEMORY_EMBED_BASE_URL;
    delete process.env.MEMORY_EMBED_MODEL;
    delete process.env.MEMORY_EMBED_KEY;

    const byScope = new Map();
    for (const d of documents) {
      const sc = scoped ? String(d.scope || 'global') : 'global';
      if (!byScope.has(sc)) byScope.set(sc, []);
      byScope.get(sc).push(d);
    }

    const scopeVaults = new Map();
    let idxCounter = 0;
    for (const [sc, docs] of byScope.entries()) {
      const vdir = path.join(runDir, `v_${idxCounter++}`);
      fs.mkdirSync(vdir, { recursive: true });
      await vault.ensureVault(vdir);
      dbMod.setAuditConfig(vdir, { auditMode: 'none' });

      const pathToDocId = new Map();
      const docVecById = new Map();
      const writtenPaths = [];
      for (let i = 0; i < docs.length; i += 1) {
        const d = docs[i];
        if (d.vector) docVecById.set(d.id, d.vector);
        const body = String(d.text || '').trim() || '(empty)';
        const res = await vault.writeCard(
          vdir,
          {
            kind: 'knowledge',
            title: `M${i} ${makeTitleFromText(body, d.id)}`,
            body,
            tags: [sc],
            status: 'approved',
          },
          { dedup: false },
        );
        if (process.env.AGENTSOUL_BENCH_STRICT === '1' && (!res?.ok || !res.path)) throw new Error('vault write rejected at '+d.id);
      if (res?.ok && res.path) {
          pathToDocId.set(res.path, d.id);
          writtenPaths.push(res.path);
        }
      }
      scopeVaults.set(sc, { vdir, pathToDocId, docVecById, writtenPaths });
    }

    // Populate card_vec directly with the precomputed shared BGE-512d vectors (zero redundant ONNX compute,
    // 100% identical vector space), then enable loopback endpoint so vault.search -> denseSearch embeds queries from cache!
    if (bgeHub) {
      process.env.MEMORY_EMBED_BASE_URL = bgeHub.baseUrl;
      process.env.MEMORY_EMBED_MODEL = bgeHub.meta.modelId;
      process.env.MEMORY_EMBED_KEY = 'local-bge';
      for (const entry of scopeVaults.values()) {
        const db = dbMod.getDb(entry.vdir);
        if (typeof embMod.ensureVecTable === 'function') embMod.ensureVecTable(db);
        const rows = db.prepare('SELECT id, path FROM cards').all();
        const insVec = db.prepare(
          "INSERT OR REPLACE INTO card_vec(id, path, model, dim, vec, updated_at) VALUES (?, ?, ?, ?, ?, datetime('now'))",
        );
        db.exec('BEGIN');
        for (const r of rows) {
          const origId = entry.pathToDocId.get(r.path);
          const vec = entry.docVecById.get(origId);
          if (!vec) continue;
          const f32 = Float32Array.from(vec);
          let norm = 0;
          for (let k = 0; k < f32.length; k += 1) norm += f32[k] * f32[k];
          norm = Math.sqrt(norm) || 1;
          for (let k = 0; k < f32.length; k += 1) f32[k] /= norm;
          const buf = Buffer.from(f32.buffer, f32.byteOffset, f32.byteLength);
          insVec.run(r.id, r.path, bgeHub.meta.modelId, f32.length, buf);
        }
        db.exec('COMMIT');
      }
    }

    const indexMs = round3(performance.now() - t0);

    const results = [];
    for (const q of queries) {
      const qt0 = performance.now();
      const topK = Math.max(1, Number(q.topK || defaultTopK));
      const sc = scoped ? String(q.scope || 'global') : 'global';
      const entry = scopeVaults.get(sc);
      const hits = [];
      if (entry) {
        try {
          const raw = await vault.search(entry.vdir, String(q.query || ''), { limit: topK });
          for (const h of raw || []) {
            const origId = entry.pathToDocId.get(h.path);
            if (origId) {
              hits.push({ id: origId, score: Number(Number(h.score || 0).toFixed(6)) });
            }
          }
        } catch (err) { if (process.env.AGENTSOUL_BENCH_STRICT === '1') throw err; }
      }
      results.push({
        queryId: q.id,
        abstained: hits.length === 0,
        hits: hits.slice(0, topK),
        latencyMs: round3(performance.now() - qt0),
      });
    }

    return {
      elapsedMs: round3(performance.now() - t0),
      indexMs,
      scopeMode,
      results,
    };
  } finally {
    try { dbMod.closeAllDb(); } catch {}
    if (prevBase === undefined) delete process.env.MEMORY_EMBED_BASE_URL; else process.env.MEMORY_EMBED_BASE_URL = prevBase;
    if (prevModel === undefined) delete process.env.MEMORY_EMBED_MODEL; else process.env.MEMORY_EMBED_MODEL = prevModel;
    if (prevKey === undefined) delete process.env.MEMORY_EMBED_KEY; else process.env.MEMORY_EMBED_KEY = prevKey;
    safeRm(runDir);
  }
}

// ---------------------------------------------------------------------------
// 2. slow-stack/mneme (dsh-mneme v0.18.1) — SQLite + 4-way Parallel Recall + BGE-512d
// ---------------------------------------------------------------------------

export async function runDshMneme({ documents, queries, scopeMode = 'global_corpus', defaultTopK = 6, bgeHub }) {
  const { storeMod, svcMod, viMod } = await loadMneme();
  const runDir = ensureCleanDir('dsh-mneme');
  const scoped = scopeMode === 'scoped_to_target_doc';
  const modelHash = bgeHub ? `${bgeHub.meta.modelId}#${bgeHub.dim===512?"bge512":"dim"+bgeHub.dim}` : 'none';

  const t0 = performance.now();
  const openedStores = [];
  try {
    const byScope = new Map();
    for (const d of documents) {
      const sc = scoped ? String(d.scope || 'global') : 'global';
      if (!byScope.has(sc)) byScope.set(sc, []);
      byScope.get(sc).push(d);
    }

    // Build shared query vector map for synchronous-fast duck-typed embedder
    const qVecByText = new Map();
    for (const q of queries) {
      if (q.vector) qVecByText.set(String(q.query || '').trim(), q.vector);
    }

    const embedderAdapter = bgeHub
      ? {
          ready: true,
          modelHash,
          async embedSingle(text) {
            const key = String(text || '').trim();
            if (qVecByText.has(key)) return qVecByText.get(key);
            return await bgeHub.embedOne(key, true);
          },
          async embed(text) {
            return this.embedSingle(text);
          },
        }
      : null;

    const scopeSvcs = new Map();
    let idxCounter = 0;
    for (const [sc, docs] of byScope.entries()) {
      const dbPath = path.join(runDir, `mneme_${idxCounter++}.sqlite`);
      const store = storeMod.createStore(dbPath);
      openedStores.push(store);
      const vi = viMod.createVectorIndex({ store });
      if (bgeHub) vi.markModel(modelHash, bgeHub.dim);
      const svc = svcMod.createService({
        store,
        config: {
          memoryQualityFilter: { enabled: false },
          recallRecordDefault: false,
          semanticSearch: Boolean(bgeHub),
          vectorSearch: Boolean(bgeHub),
          bm25Enabled: true,
          entityRecallEnabled: true,
        },
      });
      svc.setVectorIndex(vi);
      if (embedderAdapter) svc.setEmbedder(embedderAdapter);

      const memIdToDocId = new Map();
      for (let i = 0; i < docs.length; i += 1) {
        const d = docs[i];
        const body = String(d.text || '').trim() || '(empty)';
        const saved = store.save({
          type: 'decision',
          title: makeTitleFromText(body, d.id),
          content: body,
          tags: [sc],
          importance: 4,
          source: 'manual',
        });
        if (saved?.id) {
          memIdToDocId.set(saved.id, d.id);
          if (d.vector) {
            vi.saveEmbedding(saved.id, d.vector, modelHash);
          }
        }
      }
      scopeSvcs.set(sc, { svc, memIdToDocId });
    }

    const indexMs = round3(performance.now() - t0);

    const results = [];
    for (const q of queries) {
      const qt0 = performance.now();
      const topK = Math.max(1, Number(q.topK || defaultTopK));
      const sc = scoped ? String(q.scope || 'global') : 'global';
      const entry = scopeSvcs.get(sc);
      const hits = [];
      if (entry) {
        try {
          const raw = await entry.svc.searchMemories(String(q.query || ''), {
            mode: bgeHub ? 'hybrid' : 'auto',
            topK,
            useRerank: false,
            recordRecall: false,
          });
          for (const h of raw || []) {
            const origId = entry.memIdToDocId.get(h.id);
            if (origId) {
              hits.push({ id: origId, score: Number(Number(h.score ?? h.similarity ?? 0).toFixed(6)) });
            }
          }
        } catch (err) { if (process.env.AGENTSOUL_BENCH_STRICT === '1') throw err; }
      }
      results.push({
        queryId: q.id,
        abstained: hits.length === 0,
        hits: hits.slice(0, topK),
        latencyMs: round3(performance.now() - qt0),
      });
    }

    return {
      elapsedMs: round3(performance.now() - t0),
      indexMs,
      scopeMode,
      results,
    };
  } finally {
    for (const st of openedStores) {
      try { st.close?.(); } catch {}
    }
    safeRm(runDir);
  }
}

// ---------------------------------------------------------------------------
// 3. Phant0Meow/dsh-meow-memory (v0.35.0) — 7-Layer SQLite + BM25 + Ebbinghaus
// ---------------------------------------------------------------------------

export async function runDshMeowMemory({ documents, queries, scopeMode = 'global_corpus', defaultTopK = 6 }) {
  const { dbMod, bm25Mod } = await loadMeow();
  const runDir = ensureCleanDir('dsh-meow');
  const scoped = scopeMode === 'scoped_to_target_doc';

  const t0 = performance.now();
  const dbPath = path.join(runDir, 'memory.db');
  const db = new dbMod.MemoryDb(dbPath);
  try {
    const rowIdToDocId = new Map();
    const docsByScope = new Map();

    for (let i = 0; i < documents.length; i += 1) {
      const d = documents[i];
      const sc = scoped ? String(d.scope || 'global') : 'global';
      const body = String(d.text || '').trim() || '(empty)';
      const row = db.insert({
        level: 'fact',
        title: makeTitleFromText(body, d.id),
        content: body,
        importance: 3,
        project: sc,
      });
      rowIdToDocId.set(row.id, d.id);
      if (!docsByScope.has(sc)) docsByScope.set(sc, []);
      docsByScope.get(sc).push(row);
    }

    const indexMs = round3(performance.now() - t0);

    const results = [];
    for (const q of queries) {
      const qt0 = performance.now();
      const topK = Math.max(1, Number(q.topK || defaultTopK));
      const sc = scoped ? String(q.scope || 'global') : 'global';
      const pool = docsByScope.get(sc) || [];
      let hits = [];
      if (pool.length > 0) {
        const ranked = bm25Mod.search(String(q.query || ''), pool, { k: topK });
        hits = (ranked || [])
          .map((r) => {
            const origId = rowIdToDocId.get(r.doc?.id ?? r.id);
            return origId ? { id: origId, score: Number(Number(r.score || 0).toFixed(6)) } : null;
          })
          .filter(Boolean);
      }
      results.push({
        queryId: q.id,
        abstained: hits.length === 0,
        hits: hits.slice(0, topK),
        latencyMs: round3(performance.now() - qt0),
      });
    }

    return {
      elapsedMs: round3(performance.now() - t0),
      indexMs,
      scopeMode,
      results,
    };
  } finally {
    try { db.close?.(); } catch {}
    safeRm(runDir);
  }
}

// ---------------------------------------------------------------------------
// 4. diqierjia/StrataGate-AgentMemory (v0.4.19) — Temporal Strata + BM25/RRF
// ---------------------------------------------------------------------------

export async function runStrataGate({ documents, queries, scopeMode = 'global_corpus', defaultTopK = 6 }) {
  const { storeMod } = await loadStrataGate();
  const runDir = ensureCleanDir('stratagate');
  const scoped = scopeMode === 'scoped_to_target_doc';

  const t0 = performance.now();
  const opened = [];
  try {
    const byScope = new Map();
    for (const d of documents) {
      const sc = scoped ? String(d.scope || 'global') : 'global';
      if (!byScope.has(sc)) byScope.set(sc, []);
      byScope.get(sc).push(d);
    }

    const scopeStores = new Map();
    let idxCounter = 0;
    for (const [sc, docs] of byScope.entries()) {
      const dbPath = path.join(runDir, `sg_${idxCounter++}.db`);
      const sg = await storeMod.StrataGate.open({ database: dbPath, namespace: `ns_${idxCounter}` });
      opened.push(sg);
      const evtIdToDocId = new Map();
      for (let i = 0; i < docs.length; i += 1) {
        const d = docs[i];
        const body = String(d.text || '').trim() || '(empty)';
        const title = `D${i} ${makeTitleFromText(body, d.id)}`.slice(0, 180);
        try {
          const rec = await sg.recordAgentEvent({
            title,
            content: body,
            category: 'fact',
            threadId: sc,
          });
          const eid = rec?.event?.id || rec?.eventId;
          if (eid && !evtIdToDocId.has(eid)) {
            evtIdToDocId.set(eid, d.id);
          }
        } catch (err) { if (process.env.AGENTSOUL_BENCH_STRICT === '1') throw err; }
      }
      scopeStores.set(sc, { sg, evtIdToDocId });
    }

    const indexMs = round3(performance.now() - t0);

    const results = [];
    for (const q of queries) {
      const qt0 = performance.now();
      const topK = Math.max(1, Number(q.topK || defaultTopK));
      const sc = scoped ? String(q.scope || 'global') : 'global';
      const entry = scopeStores.get(sc);
      const hits = [];
      if (entry) {
        try {
          const raw = await entry.sg.searchEvents(String(q.query || ''), { limit: topK, trackRetrieval: false });
          for (const h of raw || []) {
            const eid = h?.event?.id || h?.id;
            const origId = entry.evtIdToDocId.get(eid);
            if (origId) {
              hits.push({ id: origId, score: Number(Number(h.score || 0).toFixed(6)) });
            }
          }
        } catch (err) { if (process.env.AGENTSOUL_BENCH_STRICT === '1') throw err; }
      }
      results.push({
        queryId: q.id,
        abstained: hits.length === 0,
        hits: hits.slice(0, topK),
        latencyMs: round3(performance.now() - qt0),
      });
    }

    return {
      elapsedMs: round3(performance.now() - t0),
      indexMs,
      scopeMode,
      results,
    };
  } finally {
    for (const sg of opened) {
      try { await sg.close?.(); } catch {}
    }
    safeRm(runDir);
  }
}

// ---------------------------------------------------------------------------
// 5. omdsh-dev/dsh-mnemon (v0.5.70 / mnemon.exe v0.2.9) — Native Graph Recall
// ---------------------------------------------------------------------------

export async function runDshMnemon({ documents, queries, scopeMode = 'global_corpus', defaultTopK = 6 }) {
  if (!fs.existsSync(MNEMON_BIN)) {
    throw new Error(`mnemon.exe binary not found at ${MNEMON_BIN}`);
  }
  const runDir = ensureCleanDir('dsh-mnemon');
  const scoped = scopeMode === 'scoped_to_target_doc';

  const t0 = performance.now();
  try {
    const byScope = new Map();
    for (const d of documents) {
      const sc = scoped ? String(d.scope || 'global') : 'global';
      if (!byScope.has(sc)) byScope.set(sc, []);
      byScope.get(sc).push(d);
    }

    const scopeStores = new Map();
    let idxCounter = 0;
    for (const [sc, docs] of byScope.entries()) {
      const storeName = `st${idxCounter++}`;
      // Tag each insight with an opaque doc-index marker tag (mnidx_<k>) AND keep content hash fallback
      const idxToDocId = new Map();
      const contentToDocId = new Map();
      const draftInsights = [];
      for (let i = 0; i < docs.length; i += 1) {
        const d = docs[i];
        const tag = `mnidx_${i}`;
        const content = String(d.text || '').trim().slice(0, 6000) || '(empty)';
        idxToDocId.set(tag, d.id);
        if (!contentToDocId.has(content)) contentToDocId.set(content, d.id);
        draftInsights.push({
          content,
          category: 'fact',
          importance: 3,
          tags: [tag],
          source: 'user',
        });
      }

      // Try batch import first (100x faster than spawning remember per doc)
      const draftFile = path.join(runDir, `${storeName}_draft.json`);
      fs.writeFileSync(
        draftFile,
        JSON.stringify({ schema_version: '1', insights: draftInsights }),
        'utf8',
      );
      const impRes = spawnSync(
        MNEMON_BIN,
        ['--data-dir', runDir, '--store', storeName, 'import', draftFile, '--no-diff'],
        { encoding: 'utf8', windowsHide: true, timeout: 120_000 },
      );

      if (impRes.status !== 0) {
        // Fallback to native remember command
        for (let i = 0; i < draftInsights.length; i += 1) {
          const ins = draftInsights[i];
          spawnSync(
            MNEMON_BIN,
            [
              '--data-dir', runDir, '--store', storeName,
              'remember', ins.content.slice(0, 2000),
              '--cat', 'fact', '--tags', ins.tags[0], '--no-diff',
            ],
            { encoding: 'utf8', windowsHide: true, timeout: 20_000 },
          );
        }
      }
      scopeStores.set(sc, { storeName, idxToDocId, contentToDocId });
    }

    const indexMs = round3(performance.now() - t0);

    const results = [];
    for (const q of queries) {
      const qt0 = performance.now();
      const topK = Math.max(1, Number(q.topK || defaultTopK));
      const sc = scoped ? String(q.scope || 'global') : 'global';
      const entry = scopeStores.get(sc);
      const hits = [];
      if (entry) {
        const qStr = String(q.query || '').replace(/[\r\n]+/g, ' ').trim().slice(0, 260);
        if (qStr) {
          const recRes = spawnSync(
            MNEMON_BIN,
            ['--data-dir', runDir, '--store', entry.storeName, 'recall', qStr, '--limit', String(topK), '--verbose'],
            { encoding: 'utf8', windowsHide: true, timeout: 20_000 },
          );
          if (process.env.AGENTSOUL_BENCH_STRICT === '1' && (recRes.status !== 0 || !recRes.stdout)) throw new Error('mnemon recall failed at '+q.id);
          if (recRes.status === 0 && recRes.stdout) {
            try {
              const parsed = JSON.parse(recRes.stdout);
              const list = Array.isArray(parsed) ? parsed : (parsed.results || parsed.insights || []);
              for (let rIdx = 0; rIdx < list.length; rIdx += 1) {
                const item = list[rIdx];
                const core = item.insight || item;
                const tags = Array.isArray(core.tags) ? core.tags : [];
                let origId = null;
                for (const tg of tags) {
                  if (entry.idxToDocId.has(tg)) {
                    origId = entry.idxToDocId.get(tg);
                    break;
                  }
                }
                if (!origId && core.content) {
                  origId = entry.contentToDocId.get(String(core.content).trim()) || null;
                }
                if (origId) {
                  hits.push({
                    id: origId,
                    score: Number(Number(item.score ?? (1 / (rIdx + 1))).toFixed(6)),
                  });
                }
              }
            } catch (err) { if (process.env.AGENTSOUL_BENCH_STRICT === '1') throw err; }
          }
        }
      }
      results.push({
        queryId: q.id,
        abstained: hits.length === 0,
        hits: hits.slice(0, topK),
        latencyMs: round3(performance.now() - qt0),
      });
    }

    return {
      elapsedMs: round3(performance.now() - t0),
      indexMs,
      scopeMode,
      results,
    };
  } finally {
    safeRm(runDir);
  }
}

// ---------------------------------------------------------------------------
// 6. CortexReach/memory-lancedb-pro (v1.1.0-beta.11) — LanceDB Hybrid + BGE-512d
// ---------------------------------------------------------------------------

export async function runMemoryLanceDbPro({ documents, queries, scopeMode = 'global_corpus', defaultTopK = 6, bgeHub }) {
  const { storeMod, retMod } = await loadLanceDbPro();
  const runDir = ensureCleanDir('lancedb-pro');
  const scoped = scopeMode === 'scoped_to_target_doc';

  const t0 = performance.now();
  try {
    const store = new storeMod.MemoryStore({ dbPath: runDir, vectorDim: bgeHub.dim });
    const rowIdToDocId = new Map();

    // Bulk store documents with shared BGE-512d vectors
    const entries = documents.map((d) => ({
      text: String(d.text || '').trim() || '(empty)',
      vector: d.vector,
      category: 'fact',
      scope: scoped ? String(d.scope || 'global') : 'global',
      importance: 0.8,
    }));

    if (typeof store.bulkStore === 'function') {
      const stored = await store.bulkStore(entries);
      for (let i = 0; i < stored.length; i += 1) {
        if (stored[i]?.id) rowIdToDocId.set(stored[i].id, documents[i].id);
      }
    } else {
      for (let i = 0; i < entries.length; i += 1) {
        const saved = await store.store(entries[i]);
        if (saved?.id) rowIdToDocId.set(saved.id, documents[i].id);
      }
    }

    const indexMs = round3(performance.now() - t0);

    const qVecByText = new Map();
    for (const q of queries) {
      if (q.vector) qVecByText.set(String(q.query || ''), q.vector);
    }

    const embedderAdapter = {
      dimensions: bgeHub.dim,
      model: bgeHub.meta.modelId,
      async embedQuery(text) {
        if (qVecByText.has(text)) return qVecByText.get(text);
        return await bgeHub.embedOne(text, true);
      },
      async embedPassage(text) {
        return await bgeHub.embedOne(text, false);
      },
      async embed(text) {
        return this.embedQuery(text);
      },
    };

    const retriever = new retMod.MemoryRetriever(store, embedderAdapter, {
      mode: 'hybrid',
      rerank: 'none',
      minScore: 0,
      hardMinScore: 0,
      filterNoise: false,
    });

    const results = [];
    for (const q of queries) {
      const qt0 = performance.now();
      const topK = Math.max(1, Number(q.topK || defaultTopK));
      const sc = scoped ? String(q.scope || 'global') : 'global';
      const hits = [];
      try {
        const raw = await retriever.retrieve({
          query: String(q.query || ''),
          limit: topK,
          scopeFilter: [sc],
        });
        for (const h of raw || []) {
          const origId = rowIdToDocId.get(h.entry?.id);
          if (origId) {
            hits.push({ id: origId, score: Number(Number(h.score || 0).toFixed(6)) });
          }
        }
      } catch (err) { if (process.env.AGENTSOUL_BENCH_STRICT === '1') throw err; }
      results.push({
        queryId: q.id,
        abstained: hits.length === 0,
        hits: hits.slice(0, topK),
        latencyMs: round3(performance.now() - qt0),
      });
    }

    return {
      elapsedMs: round3(performance.now() - t0),
      indexMs,
      scopeMode,
      results,
    };
  } finally {
    safeRm(runDir);
  }
}

export const JS_CN_RUNNERS = {
  memory_eternal: runMemoryEternal,
  dsh_mneme: runDshMneme,
  dsh_meow_memory: runDshMeowMemory,
  stratagate: runStrataGate,
  dsh_mnemon: runDshMnemon,
  memory_lancedb_pro: runMemoryLanceDbPro,
};
