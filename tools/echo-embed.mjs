#!/usr/bin/env node
// Thin CLI wrapper around src/memory/echo-embed-core.mjs
import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { DEFAULT_MODEL_DIR, createBgeEmbedder } from '../src/memory/echo-embed-core.mjs';

export * from '../src/memory/echo-embed-core.mjs';

async function main() {
  const args = process.argv.slice(2);
  const get = (flag) => { const i = args.indexOf(flag); return i < 0 ? null : args[i + 1]; };
  const kind = get('--kind');
  const modelDir = get('--model-dir') || process.env.ECHO_BGE_MODEL_DIR || DEFAULT_MODEL_DIR;
  const expectedPath = get('--expected-fingerprint');
  if (!['query','document'].includes(kind) || !expectedPath) throw new Error('usage: echo JSON_ARRAY | node echo-embed.mjs --kind query|document --model-dir DIR --expected-fingerprint FILE');
  const expected = JSON.parse(fs.readFileSync(expectedPath, 'utf8'));
  let input = '';
  for await (const chunk of process.stdin) input += chunk;
  const texts = JSON.parse(input);
  const embedder = await createBgeEmbedder({ modelDir, expectedModelFingerprint: expected });
  try {
    const results = kind === 'query' ? await embedder.embedQueries(texts) : await embedder.embedDocuments(texts);
    process.stdout.write(JSON.stringify({ fingerprint: embedder.fingerprint, results: results.map((x) => ({ vector: Array.from(x.vector), kind: x.kind, inputSha256: x.inputSha256 })) }) + '\n');
  } finally {
    await embedder.dispose();
  }
}

if (process.argv[1] && path.resolve(process.argv[1]) === path.resolve(fileURLToPath(import.meta.url))) {
  main().catch((error) => { process.stderr.write(String(error && error.stack || error) + '\n'); process.exitCode = 1; });
}
