// benchmarks/v4/cn-ecosystem/bge-embedding-server.mjs
// Shared BAAI/bge-small-zh-v1.5 (512d ONNX) embedder with deterministic in-memory
// cache + local loopback OpenAI-compatible `/v1/embeddings` server.
// Guarantees 100% identical vector space across all vector-capable plugins
// without modifying a single line of any competitor's source code.

import fs from 'node:fs';
import path from 'node:path';
import http from 'node:http';
import crypto from 'node:crypto';
import { fileURLToPath } from 'node:url';
import { createSharedBenchEmbedder } from '../competitors/track-runners.mjs';

const HERE = path.dirname(fileURLToPath(import.meta.url));
const REPO_ROOT = path.resolve(HERE, '../../..');
const BENCH_ROOT = process.env.BENCH_ROOT || path.resolve(REPO_ROOT, '../bench');
export function embeddingSpaceId(shared) {
  // A dimension is not an identity. Do not reuse old unlabelled vector rows.
  return crypto.createHash('sha256').update(JSON.stringify({
    schema: 2, spec: shared.modelSpec, fingerprint: shared.rawEmbedder?.fingerprint ?? null,
    synthetic: shared.meta.isSynthetic,
  })).digest('hex');
}

function hashKey(prefix, text) {
  return crypto.createHash('sha1').update(`${prefix}\0${String(text ?? '')}`).digest('hex');
}

export async function createSharedBgeHub({ mode = 'real' } = {}) {
  const shared = await createSharedBenchEmbedder({ mode });
  const dim = shared.meta.dimension;
  const spaceId = embeddingSpaceId(shared);
  const DISK_CACHE_PATH = path.join(BENCH_ROOT, '.tmp', 'bench-' + spaceId + '.jsonl');
  const docCache = new Map();
  const queryCache = new Map();

  // Hydrate persistent D: disk cache so repeated/resumed runs skip redundant CPU ONNX inference
  if (fs.existsSync(DISK_CACHE_PATH)) {
    try {
      const lines = fs.readFileSync(DISK_CACHE_PATH, 'utf8').split(/\r?\n/);
      for (const ln of lines) {
        if (!ln) continue;
        const row = JSON.parse(ln);
        if (row.t === 'd' && row.k && Array.isArray(row.v) && row.v.length === dim) docCache.set(row.k, row.v);
        else if (row.t === 'q' && row.k && Array.isArray(row.v) && row.v.length === dim) queryCache.set(row.k, row.v);
      }
    } catch { /* ignore partial cache line */ }
  }

  function appendDiskCache(rows) {
    if (!rows.length) return;
    try {
      fs.mkdirSync(path.dirname(DISK_CACHE_PATH), { recursive: true });
      const payload = rows.map((r) => JSON.stringify(r)).join('\n') + '\n';
      fs.appendFileSync(DISK_CACHE_PATH, payload, 'utf8');
    } catch { /* best effort */ }
  }

  async function embedDocuments(texts) {
    const out = new Array(texts.length);
    const missingIdx = [];
    const missingTexts = [];
    for (let i = 0; i < texts.length; i += 1) {
      const s = String(texts[i] ?? '');
      const k = hashKey('doc', s);
      const hit = docCache.get(k);
      if (hit) out[i] = hit;
      else {
        missingIdx.push(i);
        missingTexts.push(s);
      }
    }
    if (missingTexts.length > 0) {
      const vecs = await shared.embedDocumentsBatch(missingTexts);
      const toPersist = [];
      for (let j = 0; j < missingIdx.length; j += 1) {
        const idx = missingIdx[j];
        const vec = Array.from(vecs[j]).map((v) => Math.round(v * 1e6) / 1e6);
        const k = hashKey('doc', missingTexts[j]);
        docCache.set(k, vec);
        toPersist.push({ t: 'd', k, v: vec });
        out[idx] = vec;
      }
      appendDiskCache(toPersist);
    }
    return out;
  }

  async function embedQueries(texts) {
    const out = new Array(texts.length);
    const missingIdx = [];
    const missingTexts = [];
    for (let i = 0; i < texts.length; i += 1) {
      const s = String(texts[i] ?? '');
      const k = hashKey('q', s);
      const hit = queryCache.get(k);
      if (hit) out[i] = hit;
      else {
        missingIdx.push(i);
        missingTexts.push(s);
      }
    }
    if (missingTexts.length > 0) {
      const vecs = await shared.embedQueriesBatch(missingTexts);
      const toPersist = [];
      for (let j = 0; j < missingIdx.length; j += 1) {
        const idx = missingIdx[j];
        const vec = Array.from(vecs[j]).map((v) => Math.round(v * 1e6) / 1e6);
        const k = hashKey('q', missingTexts[j]);
        queryCache.set(k, vec);
        toPersist.push({ t: 'q', k, v: vec });
        out[idx] = vec;
      }
      appendDiskCache(toPersist);
    }
    return out;
  }

  async function embedOne(text, isQuery = false) {
    const s = String(text ?? '');
    if (isQuery) {
      const k = hashKey('q', s);
      if (queryCache.has(k)) return queryCache.get(k);
      const [v] = await embedQueries([s]);
      return v;
    }
    const k = hashKey('doc', s);
    if (docCache.has(k)) return docCache.get(k);
    const [v] = await embedDocuments([s]);
    return v;
  }

  // OpenAI-compatible loopback server for plugins that call POST /v1/embeddings
  let requestCount = 0;
  const server = http.createServer(async (req, res) => {
    try {
      const urlPath = (req.url || '').split('?')[0];
      if (req.method === 'GET' && (urlPath === '/v1/models' || urlPath === '/models')) {
        res.writeHead(200, { 'Content-Type': 'application/json' });
        res.end(JSON.stringify({ object: 'list', data: [{ id: shared.meta.modelId, object: 'model' }] }));
        return;
      }
      if (req.method === 'POST' && (urlPath === '/v1/embeddings' || urlPath === '/embeddings')) {
        const chunks = [];
        for await (const ch of req) chunks.push(ch);
        const body = JSON.parse(Buffer.concat(chunks).toString('utf8') || '{}');
        const rawInput = body.input;
        const inputs = Array.isArray(rawInput) ? rawInput.map((x) => String(x ?? '')) : [String(rawInput ?? '')];
        requestCount += inputs.length;
        // This documents endpoint must not consume a query-prefixed vector.
        const vecs = new Array(inputs.length);
        const missIdx = [];
        const missTxt = [];
        for (let i = 0; i < inputs.length; i += 1) {
          const s = inputs[i];
          const hit = docCache.get(hashKey('doc', s));
          if (hit) vecs[i] = hit;
          else { missIdx.push(i); missTxt.push(s); }
        }
        if (missTxt.length > 0) {
          const computed = await embedDocuments(missTxt);
          for (let j = 0; j < missIdx.length; j += 1) vecs[missIdx[j]] = computed[j];
        }
        res.writeHead(200, { 'Content-Type': 'application/json' });
        res.end(JSON.stringify({
          object: 'list',
          model: shared.meta.modelId,
          data: vecs.map((embedding, index) => ({ object: 'embedding', index, embedding })),
          usage: { prompt_tokens: 0, total_tokens: 0 },
        }));
        return;
      }
      res.writeHead(404, { 'Content-Type': 'application/json' });
      res.end(JSON.stringify({ error: 'not_found' }));
    } catch (err) {
      res.writeHead(500, { 'Content-Type': 'application/json' });
      res.end(JSON.stringify({ error: String(err?.message || err) }));
    }
  });

  await new Promise((resolve, reject) => {
    server.once('error', reject);
    server.listen(0, '127.0.0.1', () => resolve());
  });
  const addr = server.address();
  const baseUrl = `http://127.0.0.1:${addr.port}/v1`;

  return {
    shared,
    spaceId,
    meta: shared.meta,
    dim,
    baseUrl,
    embedDocuments,
    embedQueries,
    embedOne,
    getStats: () => ({ docCached: docCache.size, queryCached: queryCache.size, httpRequests: requestCount }),
    close: () => new Promise((resolve) => server.close(() => resolve())),
  };
}
