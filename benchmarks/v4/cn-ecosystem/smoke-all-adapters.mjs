// benchmarks/v4/cn-ecosystem/smoke-all-adapters.mjs
// End-to-end smoke check verifying ALL 16 external adapters (6 JS/TS/CLI + 10 Python)
// ingest real docs, share BGE-512d vectors, and return mapped doc IDs cleanly.

import path from 'node:path';
import module from 'node:module';
import { spawn } from 'node:child_process';
import { fileURLToPath, pathToFileURL } from 'node:url';

const HERE = path.dirname(fileURLToPath(import.meta.url));
const REPO_ROOT = path.resolve(HERE, '../../..');
const BENCH_ROOT = process.env.BENCH_ROOT || path.resolve(REPO_ROOT, '../bench');
const BENCH_TMP_DIR = path.join(BENCH_ROOT, '.tmp');

module.register(pathToFileURL(path.join(HERE, 'ts-resolve-hook.mjs')).href);

const { createSharedBgeHub } = await import('./bge-embedding-server.mjs');
const { JS_CN_RUNNERS } = await import('./js_cn_adapters.mjs');

const PY_BIN = process.env.BENCH_PYTHON || path.join(BENCH_ROOT, '.venv-bench', 'Scripts', 'python.exe');
const PY_BRIDGE = path.join(HERE, 'python_cn_bridge.py');

function runPyBridge(payload) {
  return new Promise((resolve, reject) => {
    const env = {
      PYTHONUTF8: '1',
      PYTHONIOENCODING: 'utf-8',
      MEM0_TELEMETRY: 'False',
      POSTHOG_DISABLED: 'true',
      DO_NOT_TRACK: '1',
      BENCH_ROOT,
      TEMP: BENCH_TMP_DIR,
      TMP: BENCH_TMP_DIR,
      TMPDIR: BENCH_TMP_DIR,
      PATH: process.env.PATH || process.env.Path || '',
      ...(process.env.SYSTEMROOT || process.env.SystemRoot ? { SYSTEMROOT: process.env.SYSTEMROOT || process.env.SystemRoot } : {}),
    };
    const child = spawn(PY_BIN, [PY_BRIDGE], { stdio: ['pipe', 'pipe', 'pipe'], env, windowsHide: true });
    const out = [], err = [];
    child.stdout.on('data', (d) => out.push(d));
    child.stderr.on('data', (d) => err.push(d));
    child.on('close', (code) => {
      if (code !== 0) return reject(new Error(`Py exit ${code}: ${Buffer.concat(err).toString('utf8').slice(0, 800)}`));
      resolve(JSON.parse(Buffer.concat(out).toString('utf8')));
    });
    child.stdin.write(JSON.stringify(payload));
    child.stdin.end();
  });
}

const bgeHub = await createSharedBgeHub({ mode: 'real' });
try {
  const rawDocs = [
    { id: 'doc-1', scope: 's1', order: 0, text: '版本 v2.6.1 发布说明中重点修复了 SQLite WAL 锁竞争与向量索引延迟刷新问题。' },
    { id: 'doc-2', scope: 's1', order: 1, text: '触发 ECHO_VECTOR_STALE 错误码的精确条件是当前向量模型指纹与数据库注册指纹不一致。' },
    { id: 'doc-3', scope: 's1', order: 2, text: 'LongMemEval evaluates five core abilities: information extraction, multi-session reasoning, temporal reasoning, knowledge updates, and abstention.' },
    { id: 'doc-4', scope: 's1', order: 3, text: '离线备份每周三检查一次，验收用语是青色风筝。' },
  ];
  const rawQueries = [
    { id: 'q1', scope: 's1', topK: 3, query: '触发 ECHO_VECTOR_STALE 错误码的条件是什么？' },
    { id: 'q2', scope: 's1', topK: 3, query: '青色风筝 离线备份' },
    { id: 'q3', scope: 's1', topK: 3, query: 'LongMemEval five core abilities' },
  ];

  const docVecs = await bgeHub.embedDocuments(rawDocs.map((d) => d.text));
  const qVecs = await bgeHub.embedQueries(rawQueries.map((q) => q.query));
  const docs = rawDocs.map((d, i) => ({ ...d, vector: docVecs[i] }));
  const queries = rawQueries.map((q, i) => ({ ...q, vector: qVecs[i] }));

  console.log('=== JS/TS/CLI 6 Plugins ===');
  for (const [id, fn] of Object.entries(JS_CN_RUNNERS)) {
    try {
      const res = await fn({ documents: docs, queries, scopeMode: 'global_corpus', defaultTopK: 3, bgeHub });
      const top1s = res.results.map((r) => r.hits[0]?.id || 'NONE');
      console.log(`OK  ${id.padEnd(20)} | elapsed=${res.elapsedMs}ms | top1=${JSON.stringify(top1s)}`);
    } catch (e) {
      console.log(`ERR ${id.padEnd(20)} | ${e?.message || e}`);
    }
  }

  console.log('=== Python 10 Plugins/Baselines ===');
  const pyArms = [
    'dsh_local_memory', 'dsh_memory_lingshu', 'reme', 'memsearch', 'simplemem',
    'mem0_local', 'hybrid_rrf', 'dense', 'bm25', 'sliding_window',
  ];
  const pyRes = await runPyBridge({
    command: 'evaluate_retrieval',
    track: 'smoke',
    scopeMode: 'global_corpus',
    arms: pyArms,
    dimension: bgeHub.dim,
    defaultTopK: 3,
    documents: docs,
    queries,
  });
  for (const id of pyArms) {
    const a = pyRes.arms[id];
    if (!a || a.error) {
      console.log(`ERR ${id.padEnd(20)} | ${a?.error || 'missing'}`);
    } else {
      const top1s = a.results.map((r) => r.hits[0]?.id || 'NONE');
      console.log(`OK  ${id.padEnd(20)} | elapsed=${a.elapsedMs}ms | top1=${JSON.stringify(top1s)}`);
    }
  }
} finally {
  await bgeHub.close();
}
