#!/usr/bin/env node
// DEPRECATED (Issue #33): 请改用 tools/echo-vectorize-production.mjs。
// 本脚本保留为兼容入口并统一到 echo-vectorize-production.mjs 规格：
//   - 清除旧版写死占位路径，统一经 DEFAULT_MODEL_DIR / --model-dir / ECHO_BGE_MODEL_DIR 解析模型；
//   - 统一白名单护栏：默认仅允许写系统临时目录（os.tmpdir()）下的副本，写生产库须显式传 --yes-production；
//   - 统一 spec（含 skipInjected）与 vectors.sqlite 拆分库写入逻辑。
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { openMetaStore } from '../src/db/index.mjs';
import { registerEchoVectorModel, putEchoSourceVectors } from '../src/db/echo-vectors.mjs';
import { createBgeEmbedder, buildModelFingerprint, DEFAULT_MODEL_DIR } from './echo-embed.mjs';
import { isInjectedText } from '../src/db/echo-windows.mjs';
import { openVectorsStoreForMetaDb } from '../src/db/vectors-store.mjs';

export const DEPRECATED_NOTICE = 'DEPRECATED: tools/echo-vectorize.mjs is unified to tools/echo-vectorize-production.mjs; please invoke tools/echo-vectorize-production.mjs directly.';

export function resolveVectorizeCliOptions(argv = [], env = process.env) {
  const args = Array.isArray(argv) ? argv : [];
  const argOf = (flag) => {
    const hit = args.find((x) => String(x).startsWith(flag + '='));
    return hit ? String(hit).slice(flag.length + 1) : null;
  };
  const positional = args.find((x) => x && !String(x).startsWith('-')) || null;
  const dbPath = argOf('--db') || positional || '';
  const modelDir = argOf('--model-dir') || env.ECHO_BGE_MODEL_DIR || DEFAULT_MODEL_DIR;
  const confirmedProduction = args.includes('--yes-production');
  const skipInjected = !args.includes('--include-injected');
  const tmpRoot = path.resolve(os.tmpdir());
  const resolvedDb = dbPath ? path.resolve(dbPath) : '';
  const inTmp = Boolean(resolvedDb && (resolvedDb === tmpRoot || resolvedDb.startsWith(tmpRoot + path.sep)));
  return {
    dbPath: resolvedDb,
    modelDir,
    confirmedProduction,
    skipInjected,
    inTmp,
    allowedTarget: Boolean(resolvedDb && (confirmedProduction || inTmp)),
  };
}

export function buildUnifiedVectorSpec(fp, { skipInjected = true } = {}) {
  return {
    modelId: fp.modelId,
    revision: fp.modelRevision,
    modelSha256: fp.modelSha256,
    tokenizerSpec: JSON.stringify({ sha256: fp.tokenizerSha256, configSha256: fp.configSha256 }),
    preprocessSpec: JSON.stringify({
      queryPrefix: fp.queryPrefix,
      documentPrefix: fp.documentPrefix,
      maxInputChars: fp.maxInputChars,
      truncation: fp.truncation,
      skipInjected: Boolean(skipInjected),
    }),
    poolingSpec: JSON.stringify({ pooling: fp.pooling, dtype: fp.dtype }),
    normalize: fp.normalized,
    dimension: fp.dimension,
    maxSeqLength: fp.maxInputChars,
  };
}

async function runCli() {
  console.error(DEPRECATED_NOTICE);
  const opts = resolveVectorizeCliOptions(process.argv.slice(2), process.env);
  if (!opts.dbPath) {
    console.error('usage: node tools/echo-vectorize.mjs [--db=<path> | <db-copy-path>] [--model-dir=<dir>] [--yes-production] [--include-injected]');
    process.exit(2);
  }
  if (!opts.allowedTarget) {
    console.error('REFUSE: 只写 tempdir 下的副本；要写生产库必须显式传 --yes-production');
    process.exit(3);
  }

  const fp = buildModelFingerprint({
    modelDir: opts.modelDir,
    modelBytes: fs.readFileSync(path.join(opts.modelDir, 'onnx', 'model_quantized.onnx')),
    tokenizerBytes: fs.readFileSync(path.join(opts.modelDir, 'tokenizer.json')),
    configBytes: fs.readFileSync(path.join(opts.modelDir, 'config.json')),
    transformersVersion: '4.3.2',
  });
  const spec = buildUnifiedVectorSpec(fp, { skipInjected: opts.skipInjected });

  const store = openMetaStore({ path: opts.dbPath, mode: 'readwrite' });
  store.migrate();
  const db = store.db;
  const vecStore = openVectorsStoreForMetaDb(db, { readOnly: false });
  const vecDb = vecStore ? vecStore.db : db;
  const vecOpts = vecStore ? { vectorDb: vecDb } : {};
  try {
    const reg = registerEchoVectorModel(db, spec, vecOpts);
    const sources = db.prepare("SELECT echo_source_id, words_count FROM echo_index_sources WHERE state = 'committed'").all();
    const report = {
      deprecated: true,
      replacement: 'tools/echo-vectorize-production.mjs',
      db: opts.dbPath,
      store: vecStore ? 'vectors.sqlite' : 'meta.sqlite',
      sources: sources.length,
      modelKey: reg.modelKey,
      skipInjected: opts.skipInjected,
      perSource: [],
    };
    const emb = await createBgeEmbedder({ modelDir: opts.modelDir, expectedModelFingerprint: fp });
    const BATCH = 64;
    for (const src of sources) {
      const words = db.prepare('SELECT word_ord, content_hash, text FROM echo_words WHERE echo_source_id=? ORDER BY word_ord').all(src.echo_source_id);
      const keep = opts.skipInjected ? words.filter((w) => !isInjectedText(w.text)) : words;
      if (!keep.length) {
        report.perSource.push({ id: src.echo_source_id, words: words.length, kept: 0, vectors: 0 });
        continue;
      }
      let written = 0;
      const t0 = Date.now();
      for (let i = 0; i < keep.length; i += BATCH) {
        const chunk = keep.slice(i, i + BATCH);
        const vectors = await emb.embedDocuments(chunk.map((w) => w.text));
        const rows = chunk.map((w, k) => ({ wordOrd: w.word_ord, contentHash: w.content_hash, vector: vectors[k].vector }));
        putEchoSourceVectors(db, src.echo_source_id, spec, rows, { mode: 'upsert', ...vecOpts });
        written += rows.length;
      }
      report.perSource.push({ id: src.echo_source_id, words: words.length, kept: keep.length, vectors: written, ms: Date.now() - t0 });
    }
    report.totalVectors = Number(vecDb.prepare('SELECT COUNT(*) AS n FROM echo_word_vectors').get().n);
    report.models = vecDb.prepare('SELECT model_key, dimension FROM echo_vector_models').all();
    console.log(JSON.stringify(report, null, 1));
  } finally {
    if (vecStore) vecStore.close();
    store.close();
  }
}

const isDirectRun = process.argv[1]
  && path.resolve(process.argv[1]).toLowerCase() === path.resolve(fileURLToPath(import.meta.url)).toLowerCase();
if (isDirectRun) {
  await runCli();
}
