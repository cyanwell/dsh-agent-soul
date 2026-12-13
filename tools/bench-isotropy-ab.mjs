// Local, fixed-corpus A/B. Labels are consulted only after ranking.
import { pathToFileURL } from 'node:url';
import { buildBenchmarkEnv, loadBenchmarkFixture, resolveBenchmarkEmbedder, SYNTHETIC_WARNING } from './echo-golden-benchmark.mjs';
import { buildIsotropyFrame, computeZScore, projectVector } from '../src/db/echo-isotropy.mjs';
import { createReflexArcEngine } from '../src/db/echo-reflex.mjs';

function dot(a, b) {
  let value = 0;
  for (let j = 0; j < a.length; j++) value += a[j] * b[j];
  return value;
}

function stats(values) {
  const mean = values.reduce((a, b) => a + b, 0) / values.length;
  const ss = values.reduce((a, b) => a + (b - mean) ** 2, 0);
  return { mean, ss, std: Math.sqrt(ss / values.length) };
}

export function separation(pos, neg) {
  const a = stats(pos), b = stats(neg);
  const pooled = Math.sqrt((a.ss + b.ss) / (pos.length + neg.length - 2));
  let wins = 0;
  for (const p of pos) for (const n of neg) wins += p > n ? 1 : p === n ? 0.5 : 0;
  return { cohenD: (a.mean - b.mean) / pooled, rocAuc: wins / (pos.length * neg.length) };
}

// Negative control confined to the benchmark.
function center(x, mu) {
  const y = Float32Array.from(x, (v, j) => v - mu[j]);
  const norm = Math.sqrt(dot(y, y)) || 1;
  return y.map(v => v / norm);
}

function background(rows) {
  let seed = 0x85ebca6b;
  function random() {
    seed ^= seed << 13; seed ^= seed >>> 17; seed ^= seed << 5;
    return (seed >>> 0) / 4294967296;
  }
  const { mean, std } = stats(Array.from({ length: 5000 }, () => {
    const i = Math.floor(random() * rows.length);
    const j = (i + 1 + Math.floor(random() * (rows.length - 1))) % rows.length;
    return dot(rows[i], rows[j]);
  }));
  return { mean, std };
}

function rankMetrics(ranks) {
  const average = fn => ranks.reduce((s, rank) => s + fn(rank), 0) / ranks.length;
  return { recall5: average(r => r <= 5), top1: average(r => r === 1), mrr10: average(r => r <= 10 ? 1 / r : 0) };
}

function rank(ids, q) {
  const i = ids.findIndex(id => q.expectedIds.includes(id));
  return i < 0 ? Infinity : i + 1;
}

function distractors() {
  const rows = [];
  for (const topic of ['日志索引', '版本发布', '缓存清理', '权限审计', '网关超时']) {
    for (const action of ['复查配置文件', '验证回退流程', '对比历史记录', '检查服务状态']) {
      for (const place of ['构建机', '测试集群', '预发布环境', '隔离节点']) {
        const seq = rows.length + 1;
        rows.push({ id: 'noise-' + seq, sessionId: 'ops-review', seq, role: 'assistant', kind: 'dialogue',
          t: '2026-11-01T00:00:00.000Z', text: `运维记录 OPS-${seq}，${topic}异常。在${place}${action}，等待复核。` });
      }
    }
  }
  return rows;
}

async function compareL0(env, queries, rankings, frame, source) {
  const engine = createReflexArcEngine({ db: env.db });
  const geometry = { mode: 'softwhite', frameId: frame.frameId, noiseMean: frame.noiseMean, noiseStd: frame.noiseStd };
  const result = {};
  try {
    for (const l0Mode of ['bypass', 'boost_only']) {
      const ranks = [];
      let intercepted = 0, falseIntercepts = 0, boosted = 0;
      for (const [i, q] of queries.entries()) {
        const recall = await engine.evokeMemory(q.query, {
          l0Mode, limit: 5, echoSourceId: source,
          vectorSearchFn: (_, { limit }) => ({
            geometry,
            results: rankings[i].filter(h => env.wordOrdToDocId.has(h.wordOrd)).slice(0, limit),
          }),
        });
        const ids = recall.items.map(item => env.ptrToDocId.get(item.ptr));
        const r = rank(ids, q);
        if (!q.shouldAbstain) ranks.push(r);
        if (recall.l0BoostApplied) boosted++;
        if (recall.l0Bypassed) {
          intercepted++;
          if (q.shouldAbstain || r > 5) falseIntercepts++;
        }
      }
      result[l0Mode] = { recall5: rankMetrics(ranks).recall5, intercepted, boosted, falseIntercepts,
        falseInterceptRate: falseIntercepts / queries.length };
    }
  } finally { engine.dispose(); }
  return result;
}

export async function runIsotropyBenchmark() {
  const { data } = loadBenchmarkFixture();
  const embedder = await resolveBenchmarkEmbedder();
  if (embedder.isSynthetic) console.warn(SYNTHETIC_WARNING);
  const extra = distractors();
  data.corpus.words.push(...extra);
  const env = await buildBenchmarkEnv(data, embedder);
  try {
    const source = env.db.prepare('SELECT echo_source_id FROM echo_index_sources').get().echo_source_id;
    const ids = [...env.allDocVectors.keys()];
    const docs = [...env.allDocVectors.values()];
    const frame = buildIsotropyFrame(docs, { source, modelKey: env.modelKey });
    const queries = [];
    for (const q of data.queries) queries.push(await embedder.embedQuery(q.query));
    const report = { model: embedder.modelId, modelHash: embedder.modelSpec.modelSha256,
      queries: queries.length, positives: data.queries.filter(q => !q.shouldAbstain).length,
      documents: ids.length, distractors: extra.length, M: frame.whitenK, eps: frame.whitenEps };
    for (const [name, transform] of Object.entries({
      raw: x => x, center: x => center(x, frame.mu), softwhite_adaptive: x => projectVector(x, frame),
    })) {
      const matrix = docs.map(transform);
      const pos = [], neg = [], ranks = [], holdout = [];
      const rankings = queries.map((v, i) => {
        const q = data.queries[i];
        const y = transform(v);
        const hits = matrix.map((row, j) => {
          const score = dot(y, row);
          return { id: ids[j], wordOrd: env.docMap.get(ids[j]).wordOrd, score, rawScore: dot(v, docs[j]),
            zScore: name === 'softwhite_adaptive' ? computeZScore(score, frame) : null };
        }).sort((a, b) => b.score - a.score);
        if (q.shouldAbstain) neg.push(hits[0].score);
        else {
          pos.push(hits[0].score);
          const r = rank(hits.map(h => h.id), q);
          ranks.push(r);
          if (i % 4 === 3) holdout.push(r);
        }
        return hits;
      });
      report[name] = { ...background(matrix), ...rankMetrics(ranks), ...separation(pos, neg),
        holdoutRecall5: rankMetrics(holdout).recall5 };
      if (name === 'softwhite_adaptive') report.l0 = await compareL0(env, data.queries, rankings, frame, source);
    }
    return report;
  } finally { env.cleanup(); }
}

if (process.argv[1] && import.meta.url === pathToFileURL(process.argv[1]).href) {
  const report = await runIsotropyBenchmark();
  for (const name of ['raw', 'center', 'softwhite_adaptive']) {
    const { mean, std } = report[name];
    console.log(`${name} cosine ${mean.toFixed(5)} ± ${std.toFixed(5)}`);
  }
  console.log(JSON.stringify(report, null, 2));
}
