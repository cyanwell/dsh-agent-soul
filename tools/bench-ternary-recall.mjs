#!/usr/bin/env node
/**
 * ECHO-T0 Wave 1 真库三进制数学验真基准（零写入 · 严格只读）
 *
 * 严格遵循 RFC-v3.3-TERNARY-ECHO-AND-HARNESS-EVOLUTION.md 第 6.1 节命题 2：
 *   - 只读加载真实生产库 meta.sqlite（兼容同目录 vectors.sqlite）
 *   - 双轨防虚高 Query 采样：
 *       * 轨 A（主判定，真实非对称 Query）：Golden 80 + 补充零隐私真实中文/技术问句，
 *         调用本机真实 Embedder（512d bge-small-zh / 1024d Qwen3-Embedding-0.6B）现场编码；
 *       * 轨 B（离线 word_ord ±2 排除基线）：均匀抽取库内窗口向量作 query，
 *         严格排除 |word_ord - q_word_ord| <= 2 的全部行，彻底消除自查与重叠窗泄漏。
 *   - 与 Rust 64-bit POPCNT 100% 逐位数学等价的 32-bit 位切片三进制内积：
 *       T_i = gamma * (1/D) * sum(|x_ij|), q_ij in {-1, 0, +1}
 *   - 网格扫描：gamma in {0.50..0.90} (9档) x M in {1024, 2048, 4096}
 *     对 N < 50,000 标明 UNDER_SAMPLED_CORPUS 并增测等效比例窗口 M_ratio = max(64, ceil(N * r)), r in {0.5%, 1%, 2%}
 *   - 同步对比（--precond raw|centered-fwht|both，默认 both）：
 *       [raw 基线]
 *         1) 1-trit (纯 POPCNT 整数点积，RFC 基准)
 *         2) 2-level Asymmetric Query (库端保持 1-trit 零增量，Query 拆成 2*hi + 1*lo 双三进制平面)
 *       [centered-fwht 增强（破解 BGE/Qwen3 强各向异性锥形分布与离群维）]
 *         3) 1-trit Centered+FWHT (去全局均值 μ + 固定符号 FWHT 正交旋转 + 每行 1×f32 最小二乘缩放 c_i)
 *         4) 2-level Centered+FWHT (同上库端，Query 端做 FWHT + 2*hi + 1*lo 双三进制平面)
 *   - 硬过关门槛：
 *       mean(recall@100) >= 0.995
 *       mean(recall@20)  >= 0.998
 *       mean(recall@10)  >= 0.999
 *       p05(recall@20)   >= 0.95
 *
 * 用法：
 *   node tools/bench-ternary-recall.mjs [--db <path>] [--model <prefix|all>] [--queries 120] [--track a|b|both] [--precond raw|centered-fwht|both] [--out <jsonPath>]
 */

import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { performance } from 'node:perf_hooks';
import { fileURLToPath } from 'node:url';
import { Worker, isMainThread, parentPort, workerData } from 'node:worker_threads';

const HERE = path.dirname(fileURLToPath(import.meta.url));
const REPO_ROOT = path.resolve(HERE, '..');
const DEFAULT_DB_PATH = process.env.AGENT_SOUL_META_DB || path.join(REPO_ROOT, 'data', 'meta.sqlite');
const GOLDEN_FIXTURE_PATH = path.join(REPO_ROOT, 'test', 'fixtures', 'echo-golden-benchmark.json');

const GAMMAS = [0.50, 0.55, 0.60, 0.65, 0.70, 0.75, 0.80, 0.85, 0.90];
const BASE_M_LIST = [1024, 2048, 4096];
const RATIO_LIST = [0.005, 0.01, 0.02];
const UNDER_SAMPLED_THRESHOLD = 50000;
const LEAVE_WINDOW_RADIUS = 2; // 轨 B 排除 |word_ord - q_word_ord| <= 2

const GATE = Object.freeze({
  recall100Mean: 0.995,
  recall20Mean: 0.998,
  recall10Mean: 0.999,
  recall20P05: 0.95,
});

// 40 条零隐私真实中文/技术/日常回忆补充问句（与 Golden 80 拼接组成 120 条轨 A 问句）
const SUPPLEMENTAL_REAL_QUERIES = [
  '如何用位切片三进制量化压缩高维向量内存并保持检索召回率？',
  'SQLite 在高并发只读查询时出现数据库锁定错误应该怎么排查？',
  'Windows 环境下 DirectML 显卡推理相比纯 CPU 加速比大概有多少？',
  '为什么对话上下文压缩时原地修改历史消息会击穿 Prefix Cache 缓存？',
  '在 Rust 里如何用运行时 CPUID 检测分发 AVX2 和 POPCNT 指令集？',
  '长对话记忆检索中 BM25 全文检索和稠密向量检索各自擅长哪类问题？',
  '怎样避免只读文件映射 memmap 在 Windows 上触发文件占用删除失败？',
  '增量同步向量的过程中如何判断缓存矩阵已经过期需要刷新？',
  '向量模型从 512 维升级到 1024 维之后磁盘快照体积和内存占用怎么变化？',
  '多路召回融合 RRF 排序与 Cross-Encoder 精排的延迟权衡是什么？',
  '在桌面端原生 UI 自绘顶栏中，窗口缩放后导航项重叠挤压怎么根治？',
  '为什么模型在长上下文里容易产生事实幻觉，怎么设计拒答与弃权机制？',
  'QQ 机器人收到图片和动画表情包时，多模态直传链路需要哪些安全校验？',
  '如何防止外部不可信网页或群聊文本里的提示词注入污染长期记忆库？',
  '在 Node.js 中用 SharedArrayBuffer 和 worker_threads 加速矩阵点积有哪些坑？',
  '为什么 int8 标量量化直接粗排会导致 Top-100 重合率掉到 88% 左右？',
  '双阶段检索里过采样窗口 M 应该选 1024、2048 还是 4096 更合适？',
  '如何给大型只读二进制派生缓存文件设计不可变代次切换与孤儿清理？',
  '图记忆多跳扩散在冷启动阶段还没有建图时有什么替代补救手段？',
  '帮我回忆一下之前讨论过的记忆分层架构：热库、冷分片和快照各自存什么？',
  '上次压测 20 万条句窗向量的冷启动加载耗时和单次扫描延迟分别是多少？',
  '本地离线部署 ONNX 模型时，怎么校验模型文件和 tokenizer 的 SHA256 指纹？',
  '在没有联网权限的内网或离线构建环境里，Cargo 依赖应该怎么提前缓存？',
  '什么是余弦相似度与 L2 归一化向量点积的数学等价性？',
  '如何验证两种量化实现（JavaScript 和 Rust）在每一个 bit 上完全一致？',
  '记忆检索评估里的 NDCG@20、MRR@10 和 Recall@100 分别衡量什么维度？',
  '在评测语义检索模型时，为什么直接拿库内文档查自己会导致指标严重虚高？',
  '如果用户连续发了好几条短消息，聊天机器人应该怎么做防抖合桶回复？',
  'DeepSeek API 的上下文前缀自动缓存机制对系统提示词顺序有什么要求？',
  '如何把每轮注入模型的记忆槽位和 Token 消耗记录下来方便事后审计？',
  '前端散点图里相邻两个数据点的文字标签发生轻微碰撞怎么优雅微调？',
  '在写自动化自检脚本时，为什么不能在正常降级路径往 stderr 打 error 日志？',
  '帮我找一下关于工作记忆状态机、目标约束和活跃文件追踪的设计讨论。',
  '当后台子进程正在持续写入 SQLite 数据库时，另一个进程只读查询安全吗？',
  '为什么按字符切分的滑动句窗比整段长文本做语义向量定位更精准？',
  '什么是 Asymmetric 2-Level Query 量化，为什么它不增加向量库存储体积？',
  '如何用统计分位数 p05 和最坏漏检分差来衡量近似最近邻检索的长尾风险？',
  '在 Windows PowerShell 5.1 里运行脚本和 Node 命令有哪些常见转义陷阱？',
  '最近一次代码质量评审里列出的高优先级回归缺陷都修完了吗？',
  '在单机 8GB 显存限制下，怎样兼顾本地大模型、向量编码和桌面流畅运行？',
];

// ============================================================================
// 预计算 16-bit POPCNT 查表（与 Rust u64::count_ones() 100% 数学等价）
// ============================================================================
const POPCNT16 = new Uint8Array(65536);
for (let i = 1; i < 65536; i += 1) {
  POPCNT16[i] = POPCNT16[i >>> 1] + (i & 1);
}

// ============================================================================
// 确定性随机符号 FWHT 正交旋转（P = (1/sqrt(D)) * H_D * diag(s), P^T P = I）
// ============================================================================
const FWHT_SIGN_SEED = 0x51a7c0de >>> 0;

function makeFwhtSigns(dim) {
  const signs = new Float32Array(dim);
  let s = FWHT_SIGN_SEED;
  for (let i = 0; i < dim; i += 1) {
    s = (Math.imul(s, 1664525) + 1013904223) >>> 0;
    signs[i] = (s & 1) ? 1 : -1;
  }
  return signs;
}

/**
 * 原地快速 Walsh-Hadamard 正交旋转（要求 dim 为 2 的幂，如 512 / 1024）。
 * 严格保内积：<P*q, P*x> == <q, x>，将离群维能量均匀摊平到全维度。
 */
function fwhtInPlace(vec, dim, signs) {
  for (let i = 0; i < dim; i += 1) vec[i] *= signs[i];
  for (let len = 1; len < dim; len <<= 1) {
    const step = len << 1;
    for (let i = 0; i < dim; i += step) {
      for (let j = 0; j < len; j += 1) {
        const u = vec[i + j];
        const v = vec[i + j + len];
        vec[i + j] = u + v;
        vec[i + j + len] = u - v;
      }
    }
  }
  const invSqrtD = 1 / Math.sqrt(dim);
  for (let i = 0; i < dim; i += 1) vec[i] *= invSqrtD;
}

// ============================================================================
// 数学与量化内核（主线程与 Worker 共用）
// ============================================================================

/**
 * 将单个 Float32 向量按 gamma 量化为 32-bit 位平面（1-trit）。
 * 规则：T = gamma * mean(|x|); x > T -> +1; x < -T -> -1; else 0.
 * 返回 { nnz, dotAbs }，其中 dotAbs = sum_{q_j != 0} |x_j| = <x, t>，
 * 最小二乘最优缩放因子 c_i = dotAbs / nnz。
 */
function quantize1TritVectorStats(src, srcOff, dim, gamma, posOut, negOut, wordOff) {
  let absSum = 0;
  for (let j = 0; j < dim; j += 1) {
    const v = src[srcOff + j];
    absSum += v < 0 ? -v : v;
  }
  const thresh = gamma * (absSum / dim);
  const words = dim >>> 5;
  let nnz = 0;
  let dotAbs = 0;
  for (let w = 0; w < words; w += 1) {
    let p = 0;
    let n = 0;
    const base = srcOff + (w << 5);
    for (let b = 0; b < 32; b += 1) {
      const v = src[base + b];
      if (v > thresh) {
        p |= (1 << b);
        nnz += 1;
        dotAbs += v;
      } else if (v < -thresh) {
        n |= (1 << b);
        nnz += 1;
        dotAbs -= v;
      }
    }
    posOut[wordOff + w] = p >>> 0;
    negOut[wordOff + w] = n >>> 0;
  }
  return { nnz, dotAbs };
}

function quantize1TritVector(src, srcOff, dim, gamma, posOut, negOut, wordOff) {
  return quantize1TritVectorStats(src, srcOff, dim, gamma, posOut, negOut, wordOff).nnz;
}

/**
 * 将 Query 向量拆为 2-Level Asymmetric 三进制平面：
 *   u_j = clip(round(q_j / delta), -3, +3), delta = gamma * mean(|q|)
 *   u_j = 2 * hi_j + 1 * lo_j,  hi_j, lo_j in {-1, 0, +1}:
 *     +3 -> (+1, +1), +2 -> (+1, 0), +1 -> (0, +1), 0 -> (0, 0),
 *     -1 -> (0, -1),  -2 -> (-1, 0), -3 -> (-1, -1)
 * 这样在库端保持 1-trit 不变（0 体积增量）的情况下：
 *   score_2lvl = 2 * ternaryDot(hi, d) + ternaryDot(lo, d)
 */
function quantize2LevelQuery(qVec, dim, gamma) {
  let absSum = 0;
  for (let j = 0; j < dim; j += 1) {
    const v = qVec[j];
    absSum += v < 0 ? -v : v;
  }
  const delta = gamma * (absSum / dim);
  const invDelta = delta > 1e-12 ? (1 / delta) : 0;
  const words = dim >>> 5;
  const hiPos = new Uint32Array(words);
  const hiNeg = new Uint32Array(words);
  const loPos = new Uint32Array(words);
  const loNeg = new Uint32Array(words);

  for (let w = 0; w < words; w += 1) {
    let hp = 0, hn = 0, lp = 0, ln = 0;
    const base = w << 5;
    for (let b = 0; b < 32; b += 1) {
      const scaled = qVec[base + b] * invDelta;
      // 对称四舍五入并截断到 [-3, +3]
      let level = scaled >= 0 ? Math.floor(scaled + 0.5) : -Math.floor(-scaled + 0.5);
      if (level > 3) level = 3;
      else if (level < -3) level = -3;
      const bit = 1 << b;
      if (level === 3) { hp |= bit; lp |= bit; }
      else if (level === 2) { hp |= bit; }
      else if (level === 1) { lp |= bit; }
      else if (level === -1) { ln |= bit; }
      else if (level === -2) { hn |= bit; }
      else if (level === -3) { hn |= bit; ln |= bit; }
    }
    hiPos[w] = hp >>> 0;
    hiNeg[w] = hn >>> 0;
    loPos[w] = lp >>> 0;
    loNeg[w] = ln >>> 0;
  }
  return { hiPos, hiNeg, loPos, loNeg };
}

/**
 * 精确 Float32 点积（Float64 累加）。
 */
function exactDotF64(flat, docIdx, qVec, dim) {
  const off = docIdx * dim;
  let s0 = 0, s1 = 0, s2 = 0, s3 = 0;
  let j = 0;
  for (; j + 3 < dim; j += 4) {
    s0 += flat[off + j] * qVec[j];
    s1 += flat[off + j + 1] * qVec[j + 1];
    s2 += flat[off + j + 2] * qVec[j + 2];
    s3 += flat[off + j + 3] * qVec[j + 3];
  }
  let s = (s0 + s1) + (s2 + s3);
  for (; j < dim; j += 1) s += flat[off + j] * qVec[j];
  return s;
}

/**
 * 固定容量最小堆（用于精确 Float64 Top-K 及 norm 浮点 Top-M）。
 * 排序契约：score 降序，同分 idx 升序。
 * 堆顶为当前 Top-K 里最差的那个（score 最小；同分时 idx 最大）。
 */
class TopKMinHeap {
  constructor(k) {
    this.k = k;
    this.size = 0;
    this.scores = new Float64Array(k);
    this.indices = new Int32Array(k);
  }
  reset() {
    this.size = 0;
  }
  // 返回 true 若 a 比 b 更差（应该更靠近堆顶）
  _worse(sa, ia, sb, ib) {
    return sa < sb || (sa === sb && ia > ib);
  }
  push(score, idx) {
    const k = this.k;
    if (this.size < k) {
      let i = this.size;
      this.size += 1;
      const sc = this.scores;
      const id = this.indices;
      sc[i] = score;
      id[i] = idx;
      while (i > 0) {
        const p = (i - 1) >>> 1;
        if (this._worse(sc[i], id[i], sc[p], id[p])) {
          const ts = sc[p]; const ti = id[p];
          sc[p] = sc[i]; id[p] = id[i];
          sc[i] = ts; id[i] = ti;
          i = p;
        } else {
          break;
        }
      }
      return;
    }
    const sc = this.scores;
    const id = this.indices;
    if (score < sc[0] || (score === sc[0] && idx > id[0])) return;
    sc[0] = score;
    id[0] = idx;
    let i = 0;
    while (true) {
      const l = (i << 1) + 1;
      if (l >= k) break;
      const r = l + 1;
      let worst = l;
      if (r < k && this._worse(sc[r], id[r], sc[l], id[l])) worst = r;
      if (this._worse(sc[worst], id[worst], sc[i], id[i])) {
        const ts = sc[i]; const ti = id[i];
        sc[i] = sc[worst]; id[i] = id[worst];
        sc[worst] = ts; id[worst] = ti;
        i = worst;
      } else {
        break;
      }
    }
  }
  // 导出严格降序 (score desc, idx asc) 的 { indices: Int32Array, scores: Float64Array }
  toSorted() {
    const n = this.size;
    const order = new Int32Array(n);
    for (let i = 0; i < n; i += 1) order[i] = i;
    const sc = this.scores;
    const id = this.indices;
    order.sort((a, b) => (sc[b] - sc[a]) || (id[a] - id[b]));
    const outIdx = new Int32Array(n);
    const outSc = new Float64Array(n);
    for (let i = 0; i < n; i += 1) {
      const o = order[i];
      outIdx[i] = id[o];
      outSc[i] = sc[o];
    }
    return { indices: outIdx, scores: outSc };
  }
}

/**
 * 线性计数桶选 Top-M（针对小整数三进制内积，保证 (score desc, idx asc) 精确有序）。
 */
function selectTopMFromIntScores(intScores, n, excludeWordOrds, excludeCenter, maxM, minVal, maxVal) {
  const range = maxVal - minVal + 1;
  const offset = -minVal;
  const counts = new Int32Array(range);
  const doExclude = excludeCenter !== null && excludeCenter !== undefined;

  for (let i = 0; i < n; i += 1) {
    if (doExclude) {
      const diff = excludeWordOrds[i] - excludeCenter;
      if (diff >= -LEAVE_WINDOW_RADIUS && diff <= LEAVE_WINDOW_RADIUS) continue;
    }
    counts[intScores[i] + offset] += 1;
  }

  let acc = 0;
  let cutoffBucket = 0;
  for (let b = range - 1; b >= 0; b -= 1) {
    acc += counts[b];
    if (acc >= maxM) {
      cutoffBucket = b;
      break;
    }
  }
  const actualM = Math.min(maxM, acc);
  // 为 [cutoffBucket .. range-1] 建立前缀起始偏移
  const starts = new Int32Array(range - cutoffBucket);
  let pos = 0;
  for (let b = range - 1; b >= cutoffBucket; b -= 1) {
    starts[b - cutoffBucket] = pos;
    pos += counts[b];
  }
  const out = new Int32Array(actualM);
  const cutoffScore = cutoffBucket - offset;

  for (let i = 0; i < n; i += 1) {
    if (doExclude) {
      const diff = excludeWordOrds[i] - excludeCenter;
      if (diff >= -LEAVE_WINDOW_RADIUS && diff <= LEAVE_WINDOW_RADIUS) continue;
    }
    const s = intScores[i];
    if (s < cutoffScore) continue;
    const slotIdx = (s + offset) - cutoffBucket;
    const p = starts[slotIdx];
    if (p < actualM) {
      out[p] = i;
      starts[slotIdx] = p + 1;
    }
  }
  return out;
}

/**
 * 给定 Stage 0 选出的候选序列 candIndices（已按 Stage 0 降序排列）和多个 M 档位，
 * 对每个 M 跑精确 Float32 Stage 1 重排，并与 Ground-Truth 比较产出单 query 指标。
 */
function evaluateCandidatePrefixList(flat, dim, qVec, candIndices, mList, gt) {
  const maxM = Math.min(candIndices.length, mList[mList.length - 1]);
  // 预先对前 maxM 个候选计算精确 Float32 点积
  const exactScores = new Float64Array(maxM);
  for (let i = 0; i < maxM; i += 1) {
    exactScores[i] = exactDotF64(flat, candIndices[i], qVec, dim);
  }

  const gt100Set = gt.set100;
  const gt20Set = gt.set20;
  const gt10Set = gt.set10;
  const gt20Idx = gt.indices20;
  const gt20Sc = gt.scores20;
  const idcg20 = gt.idcg20;
  const k100 = gt.k100;
  const k20 = gt.k20;
  const k10 = gt.k10;

  const perM = [];
  const heap100 = new TopKMinHeap(k100);

  for (let mi = 0; mi < mList.length; mi += 1) {
    const M = Math.min(mList[mi], maxM);
    heap100.reset();
    for (let i = 0; i < M; i += 1) {
      heap100.push(exactScores[i], candIndices[i]);
    }
    const ranked = heap100.toSorted();
    const rIdx = ranked.indices;
    const rSc = ranked.scores;
    const rLen = rIdx.length;

    let hit100 = 0;
    let hit20 = 0;
    let hit10 = 0;
    const r20Set = new Set();
    let dcg20 = 0;

    for (let r = 0; r < rLen; r += 1) {
      const id = rIdx[r];
      if (gt100Set.has(id)) hit100 += 1;
      if (r < k20) {
        r20Set.add(id);
        if (gt20Set.has(id)) hit20 += 1;
        const gain = rSc[r] > 0 ? rSc[r] : 0;
        dcg20 += gain / Math.log2(r + 2);
      }
      if (r < k10 && gt10Set.has(id)) hit10 += 1;
    }

    const r20Floor = rLen >= k20 ? rSc[k20 - 1] : (rLen > 0 ? rSc[rLen - 1] : -Infinity);
    let maxMissedGap20 = 0;
    for (let g = 0; g < k20; g += 1) {
      if (!r20Set.has(gt20Idx[g])) {
        const gap = gt20Sc[g] - r20Floor;
        if (gap > maxMissedGap20) maxMissedGap20 = gap;
      }
    }

    perM.push({
      M: mList[mi],
      recall100: k100 > 0 ? hit100 / k100 : 1,
      recall20: k20 > 0 ? hit20 / k20 : 1,
      recall10: k10 > 0 ? hit10 / k10 : 1,
      ndcg20: idcg20 > 1e-12 ? (dcg20 / idcg20) : 1,
      maxMissedGap20,
    });
  }
  return perM;
}

// ============================================================================
// Worker 线程逻辑（并行 Ground-Truth & 并行网格扫描）
// ============================================================================
if (!isMainThread) {
  const {
    flatSab,
    wordOrdSab,
    dPosSab,
    dNegSab,
    scaleSab,
    meanSab,
    n,
    dim,
  } = workerData;

  const flat = new Float32Array(flatSab);
  const wordOrd = new Int32Array(wordOrdSab);
  const dPos = new Uint32Array(dPosSab);
  const dNeg = new Uint32Array(dNegSab);
  const docScale = new Float32Array(scaleSab);
  const meanVec = new Float32Array(meanSab);
  const words = dim >>> 5;
  const isPow2 = (dim & (dim - 1)) === 0;
  const fwhtSigns = isPow2 ? makeFwhtSigns(dim) : null;
  const tmpVec = new Float32Array(dim);

  // 复用缓冲区避免 GC
  const rawScores1 = new Int16Array(n);
  const rawScores2 = new Int16Array(n);

  function measureQuery(msg, qVec, center, floatFirst) {
    const { gamma, M, modeKey } = msg;
    const centered = modeKey.endsWith('CenteredFwht');
    const scaled = centered || modeKey.endsWith('Norm');
    const twoLevel = modeKey.startsWith('twoLevel');
    const top = new TopKMinHeap(100);
    const coarse = scaled ? new TopKMinHeap(M) : null;
    const scores = scaled ? null : rawScores1;
    const excluded = (i) => center != null && Math.abs(wordOrd[i] - center) <= LEAVE_WINDOW_RADIUS;

    function floatScan() {
      const start = performance.now();
      top.reset();
      for (let i = 0; i < n; i += 1) if (!excluded(i)) top.push(exactDotF64(flat, i, qVec, dim), i);
      top.toSorted();
      return performance.now() - start;
    }

    function ternarySearch() {
      const start = performance.now();
      let q = qVec;
      if (centered && fwhtSigns) {
        tmpVec.set(qVec);
        fwhtInPlace(tmpVec, dim, fwhtSigns);
        q = tmpVec;
      }
      let hiPos, hiNeg, loPos, loNeg;
      if (twoLevel) {
        ({ hiPos, hiNeg, loPos, loNeg } = quantize2LevelQuery(q, dim, gamma));
      } else {
        hiPos = new Uint32Array(words);
        hiNeg = new Uint32Array(words);
        quantize1TritVector(q, 0, dim, gamma, hiPos, hiNeg, 0);
      }
      const pop32 = (x) => POPCNT16[x & 0xffff] + POPCNT16[x >>> 16];
      const dot = (qp, qn, dp, dn) => pop32(qp & dp) + pop32(qn & dn) - pop32(qp & dn) - pop32(qn & dp);
      for (let i = 0; i < n; i += 1) {
        if (excluded(i)) continue;
        let score = 0;
        const base = i * words;
        for (let w = 0; w < words; w += 1) {
          const dp = dPos[base + w], dn = dNeg[base + w];
          const hi = dot(hiPos[w], hiNeg[w], dp, dn);
          score += twoLevel ? 2 * hi + dot(loPos[w], loNeg[w], dp, dn) : hi;
        }
        if (scaled) coarse.push(score * docScale[i], i);
        else scores[i] = score;
      }
      const range = twoLevel ? 3 * dim : dim;
      const candidates = scaled ? coarse.toSorted().indices
        : selectTopMFromIntScores(scores, n, wordOrd, center, M, -range, range);
      const split = performance.now();
      top.reset();
      for (const i of candidates) top.push(exactDotF64(flat, i, qVec, dim), i);
      top.toSorted();
      const end = performance.now();
      return { stage0Ms: split - start, stage1Ms: end - split, e2eMs: end - start };
    }

    if (floatFirst) {
      const floatScanMs = floatScan();
      return { ...ternarySearch(), floatScanMs };
    }
    return { ...ternarySearch(), floatScanMs: floatScan() };
  }

  parentPort.on('message', (msg) => {
    if (msg.type === 'measure_latency') {
      const { qVectors, excludeCenters } = msg;
      for (let i = 0; i < Math.min(5, qVectors.length); i += 1) {
        measureQuery(msg, qVectors[i], excludeCenters?.[i], i % 2 === 0);
      }
      const results = qVectors.map((q, i) => measureQuery(msg, q, excludeCenters?.[i], i % 2 === 0));
      parentPort.postMessage({ type: 'latency_done', results });
      return;
    }

    if (msg.type === 'gt') {
      const { qStart, qVectors, excludeCenters } = msg;
      const heap = new TopKMinHeap(100);
      const out = [];
      for (let qi = 0; qi < qVectors.length; qi += 1) {
        const qVec = qVectors[qi];
        const ex = excludeCenters ? excludeCenters[qi] : null;
        const doEx = ex !== null && ex !== undefined;
        heap.reset();
        let excludedCount = 0;
        for (let i = 0; i < n; i += 1) {
          if (doEx) {
            const diff = wordOrd[i] - ex;
            if (diff >= -LEAVE_WINDOW_RADIUS && diff <= LEAVE_WINDOW_RADIUS) {
              excludedCount += 1;
              continue;
            }
          }
          const s = exactDotF64(flat, i, qVec, dim);
          heap.push(s, i);
        }
        const sorted = heap.toSorted();
        out.push({
          qIdx: qStart + qi,
          indices: sorted.indices,
          scores: sorted.scores,
          excludedCount,
        });
      }
      parentPort.postMessage({ type: 'gt_done', results: out });
      return;
    }

    if (msg.type === 'quantize_chunk') {
      const { start, end, gamma, precond } = msg;
      const useCenteredFwht = precond === 'centered-fwht';
      let totalNnz = 0;
      for (let i = start; i < end; i += 1) {
        if (useCenteredFwht) {
          const off = i * dim;
          for (let j = 0; j < dim; j += 1) tmpVec[j] = flat[off + j] - meanVec[j];
          if (fwhtSigns) fwhtInPlace(tmpVec, dim, fwhtSigns);
          const { nnz, dotAbs } = quantize1TritVectorStats(tmpVec, 0, dim, gamma, dPos, dNeg, i * words);
          totalNnz += nnz;
          // 最小二乘最优投影缩放 c_i = <P*(x_i - μ), t_i> / nnz_i
          docScale[i] = nnz > 0 ? (dotAbs / nnz) : 0;
        } else {
          const { nnz } = quantize1TritVectorStats(flat, i * dim, dim, gamma, dPos, dNeg, i * words);
          totalNnz += nnz;
          docScale[i] = nnz > 0 ? (1 / Math.sqrt(nnz)) : 0;
        }
      }
      parentPort.postMessage({ type: 'quantize_done', totalNnz });
      return;
    }

    if (msg.type === 'eval_gamma') {
      const { qStart, qVectors, excludeCenters, gtList, gamma, mList, precond } = msg;
      const useCenteredFwht = precond === 'centered-fwht';
      const maxM = mList[mList.length - 1];
      const qPos = new Uint32Array(words);
      const qNeg = new Uint32Array(words);
      const scaledHeap1 = new TopKMinHeap(maxM);
      const scaledHeap2 = new TopKMinHeap(maxM);

      const perQueryOut = [];
      const pop = POPCNT16;

      for (let qi = 0; qi < qVectors.length; qi += 1) {
        const qVec = qVectors[qi];
        const ex = excludeCenters ? excludeCenters[qi] : null;
        const doEx = ex !== null && ex !== undefined;

        // 准备用于 Stage 0 量化的 Query 向量（centered-fwht 仅需对 q 做正交旋转 P*q，无需减均值！）
        let qForQuant = qVec;
        if (useCenteredFwht && fwhtSigns) {
          tmpVec.set(qVec);
          fwhtInPlace(tmpVec, dim, fwhtSigns);
          qForQuant = tmpVec;
        }

        // 1-trit Query 量化
        quantize1TritVector(qForQuant, 0, dim, gamma, qPos, qNeg, 0);
        // 2-level Query 量化
        const q2 = quantize2LevelQuery(qForQuant, dim, gamma);
        const hiPos = q2.hiPos;
        const hiNeg = q2.hiNeg;
        const loPos = q2.loPos;
        const loNeg = q2.loNeg;

        scaledHeap1.reset();
        scaledHeap2.reset();

        // 单遍扫描文档位平面，同时算出 1-trit 与 2-level 的 POPCNT 内积
        for (let i = 0; i < n; i += 1) {
          if (doEx) {
            const diff = wordOrd[i] - ex;
            if (diff >= -LEAVE_WINDOW_RADIUS && diff <= LEAVE_WINDOW_RADIUS) {
              rawScores1[i] = -32768;
              rawScores2[i] = -32768;
              continue;
            }
          }
          const base = i * words;
          let dot1 = 0;
          let dotHi = 0;
          let dotLo = 0;
          for (let w = 0; w < words; w += 1) {
            const dp = dPos[base + w];
            const dn = dNeg[base + w];

            // 1-trit POPCNT
            const qp = qPos[w];
            const qn = qNeg[w];
            let x = (qp & dp) >>> 0;
            let y = (qn & dn) >>> 0;
            let u = (qp & dn) >>> 0;
            let v = (qn & dp) >>> 0;
            dot1 += pop[x & 0xffff] + pop[x >>> 16]
                  + pop[y & 0xffff] + pop[y >>> 16]
                  - pop[u & 0xffff] - pop[u >>> 16]
                  - pop[v & 0xffff] - pop[v >>> 16];

            // 2-level hi POPCNT
            const hp = hiPos[w];
            const hn = hiNeg[w];
            x = (hp & dp) >>> 0;
            y = (hn & dn) >>> 0;
            u = (hp & dn) >>> 0;
            v = (hn & dp) >>> 0;
            dotHi += pop[x & 0xffff] + pop[x >>> 16]
                   + pop[y & 0xffff] + pop[y >>> 16]
                   - pop[u & 0xffff] - pop[u >>> 16]
                   - pop[v & 0xffff] - pop[v >>> 16];

            // 2-level lo POPCNT
            const lp = loPos[w];
            const ln = loNeg[w];
            x = (lp & dp) >>> 0;
            y = (ln & dn) >>> 0;
            u = (lp & dn) >>> 0;
            v = (ln & dp) >>> 0;
            dotLo += pop[x & 0xffff] + pop[x >>> 16]
                   + pop[y & 0xffff] + pop[y >>> 16]
                   - pop[u & 0xffff] - pop[u >>> 16]
                   - pop[v & 0xffff] - pop[v >>> 16];
          }
          const dot2 = (dotHi << 1) + dotLo;
          if (!useCenteredFwht) {
            rawScores1[i] = dot1;
            rawScores2[i] = dot2;
          }
          const sc = docScale[i];
          scaledHeap1.push(dot1 * sc, i);
          scaledHeap2.push(dot2 * sc, i);
        }

        // 重建 GT 快速查表结构
        const rawGt = gtList[qi];
        const k100 = rawGt.indices.length;
        const k20 = Math.min(20, k100);
        const k10 = Math.min(10, k100);
        const set100 = new Set();
        const set20 = new Set();
        const set10 = new Set();
        let idcg20 = 0;
        for (let r = 0; r < k100; r += 1) {
          const id = rawGt.indices[r];
          set100.add(id);
          if (r < k20) {
            set20.add(id);
            const g = rawGt.scores[r] > 0 ? rawGt.scores[r] : 0;
            idcg20 += g / Math.log2(r + 2);
          }
          if (r < k10) set10.add(id);
        }
        const gtObj = {
          set100,
          set20,
          set10,
          indices20: rawGt.indices.subarray(0, k20),
          scores20: rawGt.scores.subarray(0, k20),
          idcg20,
          k100,
          k20,
          k10,
        };

        if (useCenteredFwht) {
          const cand1CF = scaledHeap1.toSorted().indices;
          const cand2CF = scaledHeap2.toSorted().indices;
          perQueryOut.push({
            qIdx: qStart + qi,
            t1CF: evaluateCandidatePrefixList(flat, dim, qVec, cand1CF, mList, gtObj),
            t2CF: evaluateCandidatePrefixList(flat, dim, qVec, cand2CF, mList, gtObj),
          });
        } else {
          const cand1Raw = selectTopMFromIntScores(rawScores1, n, wordOrd, ex, maxM, -dim, dim);
          const cand2Raw = selectTopMFromIntScores(rawScores2, n, wordOrd, ex, maxM, -3 * dim, 3 * dim);
          const cand1Norm = scaledHeap1.toSorted().indices;
          const cand2Norm = scaledHeap2.toSorted().indices;
          perQueryOut.push({
            qIdx: qStart + qi,
            t1Raw: evaluateCandidatePrefixList(flat, dim, qVec, cand1Raw, mList, gtObj),
            t2Raw: evaluateCandidatePrefixList(flat, dim, qVec, cand2Raw, mList, gtObj),
            t1Norm: evaluateCandidatePrefixList(flat, dim, qVec, cand1Norm, mList, gtObj),
            t2Norm: evaluateCandidatePrefixList(flat, dim, qVec, cand2Norm, mList, gtObj),
          });
        }
      }

      parentPort.postMessage({ type: 'eval_gamma_done', results: perQueryOut });
      return;
    }
  });
}

// ============================================================================
// 主线程：CLI 解析、只读库探查、Embedder 编码、并行评测与裁决输出
// ============================================================================

function parseArgs(argv) {
  const opts = {
    db: DEFAULT_DB_PATH,
    synthetic: false,
    model: 'all',
    queries: 120,
    track: 'both',
    precond: 'both',
    mList: null,
    gammas: null,
    out: null,
    modelsRoot: null,
    bgeDir: null,
    qwen3Dir: null,
    device: null,
    workers: Math.max(1, Math.min(8, (os.cpus().length || 4))),
  };
  for (let i = 0; i < argv.length; i += 1) {
    const a = argv[i];
    const next = () => {
      if (i + 1 >= argv.length) throw new Error(`Missing value for ${a}`);
      i += 1;
      return argv[i];
    };
    if (a === '--synthetic') opts.synthetic = true;
    else if (a === '--db') opts.db = next();
    else if (a.startsWith('--db=')) opts.db = a.slice(5);
    else if (a === '--model') opts.model = next();
    else if (a.startsWith('--model=')) opts.model = a.slice(8);
    else if (a === '--queries') opts.queries = Math.max(1, parseInt(next(), 10));
    else if (a.startsWith('--queries=')) opts.queries = Math.max(1, parseInt(a.slice(10), 10));
    else if (a === '--track') opts.track = String(next()).toLowerCase();
    else if (a.startsWith('--track=')) opts.track = a.slice(8).toLowerCase();
    else if (a === '--precond') opts.precond = String(next()).toLowerCase();
    else if (a.startsWith('--precond=')) opts.precond = a.slice(10).toLowerCase();
    else if (a === '--m-list') opts.mList = next().split(',').map((s) => parseInt(s.trim(), 10)).filter((x) => Number.isFinite(x) && x > 0);
    else if (a.startsWith('--m-list=')) opts.mList = a.slice(9).split(',').map((s) => parseInt(s.trim(), 10)).filter((x) => Number.isFinite(x) && x > 0);
    else if (a === '--gammas') opts.gammas = next().split(',').map((s) => parseFloat(s.trim())).filter((x) => Number.isFinite(x) && x > 0);
    else if (a.startsWith('--gammas=')) opts.gammas = a.slice(9).split(',').map((s) => parseFloat(s.trim())).filter((x) => Number.isFinite(x) && x > 0);
    else if (a === '--out') opts.out = next();
    else if (a.startsWith('--out=')) opts.out = a.slice(6);
    else if (a === '--models-root') opts.modelsRoot = next();
    else if (a.startsWith('--models-root=')) opts.modelsRoot = a.slice(14);
    else if (a === '--bge-dir') opts.bgeDir = next();
    else if (a.startsWith('--bge-dir=')) opts.bgeDir = a.slice(10);
    else if (a === '--qwen3-dir') opts.qwen3Dir = next();
    else if (a.startsWith('--qwen3-dir=')) opts.qwen3Dir = a.slice(12);
    else if (a === '--device') opts.device = next();
    else if (a.startsWith('--device=')) opts.device = a.slice(9);
    else if (a === '--workers') opts.workers = Math.max(1, parseInt(next(), 10));
    else if (a.startsWith('--workers=')) opts.workers = Math.max(1, parseInt(a.slice(10), 10));
    else if (a === '-h' || a === '--help') {
      console.log(`Usage: node tools/bench-ternary-recall.mjs [options]
  --synthetic                       Use a deterministic diagnostic corpus (Track B)
  --db <path>                       SQLite path (default: ${DEFAULT_DB_PATH})
  --model <prefix|all>              Model key prefix or 'all' (default: all active models)
  --queries <N>                     Query count per track (default: 120)
  --track <a|b|both>                Track A (real asymmetric), Track B (word_ord ±2 exclusion), or both (default: both)
  --precond <raw|centered-fwht|both> Preconditioning mode (default: both)
  --out <jsonPath>                  Write full structured JSON report
  --models-root <dir>               Optional extra models root dir
  --bge-dir <dir>                   Optional explicit bge-small-zh dir
  --qwen3-dir <dir>                 Optional explicit qwen3-embedding-0.6b dir
  --device <dml|cpu>                Embedder device override
  --workers <N>                     Worker threads count (default: min(8, cpuCount))`);
      process.exit(0);
    }
  }
  if (!['a', 'b', 'both'].includes(opts.track)) {
    throw new Error(`Invalid --track=${opts.track} (expected a|b|both)`);
  }
  if (!['raw', 'centered-fwht', 'both'].includes(opts.precond)) {
    throw new Error(`Invalid --precond=${opts.precond} (expected raw|centered-fwht|both)`);
  }
  return opts;
}

function loadRealQueryTexts(limit) {
  const texts = [];
  const sources = [];
  if (fs.existsSync(GOLDEN_FIXTURE_PATH)) {
    const fixture = JSON.parse(fs.readFileSync(GOLDEN_FIXTURE_PATH, 'utf8'));
    const qs = Array.isArray(fixture.queries) ? fixture.queries : [];
    for (const q of qs) {
      if (q && typeof q.query === 'string' && q.query.trim()) {
        texts.push(q.query.trim());
        sources.push(`golden:${q.id || texts.length}`);
      }
    }
  }
  for (let i = 0; i < SUPPLEMENTAL_REAL_QUERIES.length; i += 1) {
    texts.push(SUPPLEMENTAL_REAL_QUERIES[i]);
    sources.push(`supp:${i + 1}`);
  }
  const actual = Math.min(limit, texts.length);
  return {
    texts: texts.slice(0, actual),
    sources: sources.slice(0, actual),
    goldenCount: sources.slice(0, actual).filter((s) => s.startsWith('golden:')).length,
    supplementalCount: sources.slice(0, actual).filter((s) => s.startsWith('supp:')).length,
  };
}

function resolveModelTier(modelId, dim) {
  const id = String(modelId || '').toLowerCase();
  if (id.includes('qwen3') || dim === 1024) return 'qwen3-0.6b';
  if (id.includes('bge-small-zh') || dim === 512) return 'bge-small-zh';
  return null;
}

function discoverExtraEmbedderDir(tier, opts, isEmbedderDirReady) {
  const explicit = tier === 'qwen3-0.6b' ? opts.qwen3Dir : opts.bgeDir;
  if (explicit && isEmbedderDirReady(explicit, tier)) return path.resolve(explicit);

  const subDir = tier === 'qwen3-0.6b' ? 'qwen3-embedding-0.6b' : 'bge-small-zh';
  const extraRoots = [
    opts.modelsRoot,
    process.env.ECHO_MODELS_ROOT,
    path.join(REPO_ROOT, 'models'),
    path.join(REPO_ROOT, 'data', 'models', 'embedder'),
    path.join(os.homedir(), 'Desktop', 'deepseek harness', 'agent soul', 'models'),
    path.join(os.homedir(), 'AppData', 'Local', 'agent-soul', 'models'),
    path.join(os.homedir(), 'AppData', 'Local', 'agent-soul', 'data', 'models', 'embedder'),
  ].filter(Boolean);

  for (const root of extraRoots) {
    const cand = path.join(root, subDir);
    if (isEmbedderDirReady(cand, tier)) return path.resolve(cand);
  }
  return null;
}

/**
 * 探测 meta.sqlite 与同目录 vectors.sqlite（全部 readOnly: true），列出全部句窗模型元信息。
 */
function inspectWindowModels(dbPath, openDatabase) {
  const absDb = path.resolve(dbPath);
  if (!fs.existsSync(absDb)) {
    throw new Error(`Database file not found: ${absDb}`);
  }
  const siblingVectors = path.basename(absDb).toLowerCase() === 'vectors.sqlite'
    ? null
    : path.join(path.dirname(absDb), 'vectors.sqlite');
  const candidateDbs = [];
  if (siblingVectors && fs.existsSync(siblingVectors) && fs.statSync(siblingVectors).isFile()) {
    candidateDbs.push({ label: 'vectors.sqlite', path: siblingVectors });
  }
  candidateDbs.push({ label: path.basename(absDb), path: absDb });

  const catalog = [];
  const seenKeys = new Set();

  for (const cand of candidateDbs) {
    const db = openDatabase(cand.path, { readOnly: true });
    try {
      const hasWin = db.prepare("SELECT 1 AS x FROM sqlite_master WHERE type='table' AND name='echo_word_windows'").get();
      const hasMod = db.prepare("SELECT 1 AS x FROM sqlite_master WHERE type='table' AND name='echo_vector_models'").get();
      if (!hasWin || !hasMod) continue;

      const metaMap = new Map();
      for (const m of db.prepare('SELECT model_key, model_id, dimension, preprocess_spec, created_at FROM echo_vector_models').all()) {
        metaMap.set(m.model_key, m);
      }

      const groups = db.prepare(
        'SELECT model_key, echo_source_id, COUNT(*) AS cnt, MIN(word_ord) AS min_word_ord, MAX(word_ord) AS max_word_ord FROM echo_word_windows GROUP BY model_key, echo_source_id',
      ).all();

      for (const g of groups) {
        const uniq = `${g.model_key}|${g.echo_source_id}`;
        if (seenKeys.has(uniq)) continue;
        seenKeys.add(uniq);
        const m = metaMap.get(g.model_key) || {};
        let preprocess = {};
        try { preprocess = JSON.parse(m.preprocess_spec || '{}'); } catch { /* ignore */ }
        catalog.push({
          dbPath: cand.path,
          dbLabel: cand.label,
          modelKey: g.model_key,
          shortKey: String(g.model_key).slice(0, 8),
          modelId: m.model_id || 'unknown',
          dimension: Number(m.dimension) || 0,
          echoSourceId: g.echo_source_id,
          rowCount: Number(g.cnt) || 0,
          minWordOrd: Number(g.min_word_ord),
          maxWordOrd: Number(g.max_word_ord),
          createdAt: m.created_at || null,
          hasIncludeInjected: Object.prototype.hasOwnProperty.call(preprocess, 'includeInjected'),
          preprocessSpec: preprocess,
          active: false,
          skipReason: null,
        });
      }
    } finally {
      db.close();
    }
  }

  // 对每个 (echoSourceId, modelId, dimension) 选出最新活跃模型：
  // 优先 hasIncludeInjected=true -> maxWordOrd 最大 -> rowCount 最大 -> createdAt 最新
  const bestByGroup = new Map();
  for (const item of catalog) {
    const gk = `${item.echoSourceId}|${item.modelId}|${item.dimension}`;
    const prev = bestByGroup.get(gk);
    if (!prev) {
      bestByGroup.set(gk, item);
      continue;
    }
    const better =
      (item.hasIncludeInjected !== prev.hasIncludeInjected && item.hasIncludeInjected) ||
      (item.hasIncludeInjected === prev.hasIncludeInjected && item.maxWordOrd > prev.maxWordOrd) ||
      (item.hasIncludeInjected === prev.hasIncludeInjected && item.maxWordOrd === prev.maxWordOrd && item.rowCount > prev.rowCount);
    if (better) bestByGroup.set(gk, item);
  }
  for (const item of catalog) {
    const gk = `${item.echoSourceId}|${item.modelId}|${item.dimension}`;
    if (bestByGroup.get(gk) === item) {
      item.active = true;
    } else {
      const winner = bestByGroup.get(gk);
      item.active = false;
      item.skipReason = `deprecated (superseded by ${winner.shortKey}..., maxWordOrd=${winner.maxWordOrd}, rows=${winner.rowCount})`;
    }
  }

  // 按维度升序排序（先 512d，再 1024d）
  catalog.sort((a, b) => (a.dimension - b.dimension) || (b.rowCount - a.rowCount));
  return catalog;
}

/**
 * 从只读 SQLite 加载单模型的连续 Float32 SharedArrayBuffer 与 wordOrd Int32Array。
 */
function loadModelVectorsReadOnly(modelEntry, openDatabase) {
  const t0 = performance.now();
  const db = openDatabase(modelEntry.dbPath, { readOnly: true });
  try {
    const countRow = db.prepare(
      'SELECT COUNT(*) AS n FROM echo_word_windows WHERE echo_source_id=? AND model_key=?',
    ).get(modelEntry.echoSourceId, modelEntry.modelKey);
    const n = Number(countRow.n);
    const dim = modelEntry.dimension;
    if (n <= 0 || dim <= 0 || (dim % 32) !== 0) {
      throw new Error(`Invalid vector matrix shape n=${n}, dim=${dim}`);
    }

    const flatSab = new SharedArrayBuffer(n * dim * 4);
    const flat = new Float32Array(flatSab);
    const wordOrdSab = new SharedArrayBuffer(n * 4);
    const wordOrd = new Int32Array(wordOrdSab);
    const meanAccum = new Float64Array(dim);

    let i = 0;
    let normMin = Infinity;
    let normMax = -Infinity;
    const stmt = db.prepare(
      'SELECT word_ord, vector_dimension, vector_blob FROM echo_word_windows WHERE echo_source_id=? AND model_key=? ORDER BY word_ord, window_ord',
    );
    const expectedBytes = dim * 4;

    for (const row of stmt.iterate(modelEntry.echoSourceId, modelEntry.modelKey)) {
      if (i >= n) break;
      const blob = row.vector_blob;
      if (!blob || blob.byteLength !== expectedBytes) {
        throw new Error(`Corrupt vector_blob at row ${i}: expected ${expectedBytes}B, got ${blob ? blob.byteLength : 0}B`);
      }
      wordOrd[i] = Number(row.word_ord);
      // 直接从底层 ArrayBuffer 复制 Float32（Little-Endian x86/ARM64），若未 4 字节对齐则走 DataView 兜底
      const off = i * dim;
      if ((blob.byteOffset & 3) === 0) {
        const srcF32 = new Float32Array(blob.buffer, blob.byteOffset, dim);
        flat.set(srcF32, off);
        for (let j = 0; j < dim; j += 1) meanAccum[j] += srcF32[j];
      } else {
        const view = new DataView(blob.buffer, blob.byteOffset, expectedBytes);
        for (let j = 0; j < dim; j += 1) {
          const v = view.getFloat32(j * 4, true);
          flat[off + j] = v;
          meanAccum[j] += v;
        }
      }
      // 抽样校验 L2 归一化（每 1000 条验 1 条 + 首尾）
      if (i < 5 || i === n - 1 || (i % 1000) === 0) {
        let sq = 0;
        for (let j = 0; j < dim; j += 1) {
          const v = flat[off + j];
          sq += v * v;
        }
        const norm = Math.sqrt(sq);
        if (norm < normMin) normMin = norm;
        if (norm > normMax) normMax = norm;
      }
      i += 1;
    }

    const meanSab = new SharedArrayBuffer(dim * 4);
    const meanVec = new Float32Array(meanSab);
    let meanNormSq = 0;
    let topMeanDim = 0;
    let topMeanVal = 0;
    for (let j = 0; j < dim; j += 1) {
      const m = i > 0 ? meanAccum[j] / i : 0;
      meanVec[j] = m;
      meanNormSq += m * m;
      if (Math.abs(m) > Math.abs(topMeanVal)) {
        topMeanVal = m;
        topMeanDim = j;
      }
    }

    const loadMs = Math.round(performance.now() - t0);
    return {
      n: i,
      dim,
      flatSab,
      flat,
      wordOrdSab,
      wordOrd,
      meanSab,
      meanVec,
      anisotropy: {
        meanVecNorm: Number(Math.sqrt(meanNormSq).toFixed(4)),
        avgPairwiseCosEst: Number(meanNormSq.toFixed(4)),
        topMeanDim,
        topMeanVal: Number(topMeanVal.toFixed(4)),
      },
      loadMs,
      normSampleMin: Number(normMin.toFixed(6)),
      normSampleMax: Number(normMax.toFixed(6)),
    };
  } finally {
    db.close();
  }
}

/**
 * 统计工具：mean / p05 / min（p05 为升序排序后下标 floor(0.05 * (len - 1))）
 */
function summarizeLatency(samples) {
  const percentile = (field) => {
    const sorted = samples.map((s) => s[field]).sort((a, b) => a - b);
    return Object.fromEntries([50, 95, 99].map((p) => [
      `p${p}`, sorted[Math.ceil(p * sorted.length / 100) - 1],
    ]));
  };
  const result = Object.fromEntries(['stage0Ms', 'stage1Ms', 'e2eMs', 'floatScanMs']
    .map((field) => [field, percentile(field)]));
  result.speedup = Object.fromEntries(['p50', 'p95', 'p99'].map((p) => [
    p, result.e2eMs[p] > 0 ? result.floatScanMs[p] / result.e2eMs[p] : null,
  ]));
  return { samples: samples.length, ...result };
}

function summarizeValues(vals) {
  if (!vals.length) return { mean: 0, p05: 0, min: 0 };
  const sorted = vals.slice().sort((a, b) => a - b);
  let sum = 0;
  for (let i = 0; i < sorted.length; i += 1) sum += sorted[i];
  const p05Idx = Math.floor(0.05 * (sorted.length - 1));
  return {
    mean: sum / sorted.length,
    p05: sorted[p05Idx],
    min: sorted[0],
  };
}

function judgeGate(r100, r20, r10) {
  const pass =
    r100.mean >= GATE.recall100Mean &&
    r20.mean >= GATE.recall20Mean &&
    r10.mean >= GATE.recall10Mean &&
    r20.p05 >= GATE.recall20P05;
  return pass ? 'PASS' : 'FAIL';
}

function aggregateMode(allQueryResults, fieldName, mList, zeroRatio) {
  const rows = [];
  for (let mi = 0; mi < mList.length; mi += 1) {
    const M = mList[mi];
    const r100Vals = [];
    const r20Vals = [];
    const r10Vals = [];
    const ndcgVals = [];
    let maxMissedGap20 = 0;

    for (let qi = 0; qi < allQueryResults.length; qi += 1) {
      const mObj = allQueryResults[qi][fieldName][mi];
      r100Vals.push(mObj.recall100);
      r20Vals.push(mObj.recall20);
      r10Vals.push(mObj.recall10);
      ndcgVals.push(mObj.ndcg20);
      if (mObj.maxMissedGap20 > maxMissedGap20) maxMissedGap20 = mObj.maxMissedGap20;
    }

    const r100 = summarizeValues(r100Vals);
    const r20 = summarizeValues(r20Vals);
    const r10 = summarizeValues(r10Vals);
    const ndcg20 = summarizeValues(ndcgVals);
    const verdict = judgeGate(r100, r20, r10);

    rows.push({
      M,
      recall100: { mean: round6(r100.mean), p05: round6(r100.p05), min: round6(r100.min) },
      recall20: { mean: round6(r20.mean), p05: round6(r20.p05), min: round6(r20.min) },
      recall10: { mean: round6(r10.mean), p05: round6(r10.p05), min: round6(r10.min) },
      ndcg20: round6(ndcg20.mean),
      zero_ratio: round6(zeroRatio),
      max_missed_score_gap: round6(maxMissedGap20),
      verdict,
    });
  }
  return rows;
}

function round6(v) {
  return Number(Number(v).toFixed(6));
}

function pct(v) {
  return (v * 100).toFixed(2) + '%';
}

/**
 * 并行 Worker 池调度器
 */
class BenchWorkerPool {
  constructor(numWorkers, sharedData) {
    this.workers = [];
    this.n = sharedData.n;
    const selfFile = fileURLToPath(import.meta.url);
    for (let i = 0; i < numWorkers; i += 1) {
      const w = new Worker(selfFile, { workerData: sharedData });
      this.workers.push(w);
    }
  }

  runQuantize(n, gamma, precond = 'raw') {
    const k = this.workers.length;
    const chunk = Math.ceil(n / k);
    const promises = [];
    for (let wi = 0; wi < k; wi += 1) {
      const start = wi * chunk;
      const end = Math.min(n, start + chunk);
      if (start >= end) continue;
      promises.push(new Promise((resolve, reject) => {
        const w = this.workers[wi];
        const onMsg = (m) => {
          if (m.type === 'quantize_done') {
            w.off('message', onMsg);
            w.off('error', onErr);
            resolve(m.totalNnz);
          }
        };
        const onErr = (e) => {
          w.off('message', onMsg);
          reject(e);
        };
        w.on('message', onMsg);
        w.on('error', onErr);
        w.postMessage({ type: 'quantize_chunk', start, end, gamma, precond });
      }));
    }
    return Promise.all(promises).then((arr) => arr.reduce((a, b) => a + b, 0));
  }

  runGroundTruth(qVectors, excludeCenters) {
    const qTotal = qVectors.length;
    const k = Math.min(this.workers.length, qTotal);
    const chunk = Math.ceil(qTotal / k);
    const promises = [];
    for (let wi = 0; wi < k; wi += 1) {
      const qStart = wi * chunk;
      const qEnd = Math.min(qTotal, qStart + chunk);
      if (qStart >= qEnd) continue;
      const subQ = qVectors.slice(qStart, qEnd);
      const subEx = excludeCenters ? excludeCenters.slice(qStart, qEnd) : null;
      promises.push(new Promise((resolve, reject) => {
        const w = this.workers[wi];
        const onMsg = (m) => {
          if (m.type === 'gt_done') {
            w.off('message', onMsg);
            w.off('error', onErr);
            resolve(m.results);
          }
        };
        const onErr = (e) => {
          w.off('message', onMsg);
          reject(e);
        };
        w.on('message', onMsg);
        w.on('error', onErr);
        w.postMessage({ type: 'gt', qStart, qVectors: subQ, excludeCenters: subEx });
      }));
    }
    return Promise.all(promises).then((parts) => {
      const merged = new Array(qTotal);
      for (const p of parts) {
        for (const r of p) merged[r.qIdx] = r;
      }
      return merged;
    });
  }

  runEvalGamma(qVectors, excludeCenters, gtList, gamma, mList, precond = 'raw') {
    const qTotal = qVectors.length;
    const k = Math.min(this.workers.length, qTotal);
    const chunk = Math.ceil(qTotal / k);
    const promises = [];
    for (let wi = 0; wi < k; wi += 1) {
      const qStart = wi * chunk;
      const qEnd = Math.min(qTotal, qStart + chunk);
      if (qStart >= qEnd) continue;
      const subQ = qVectors.slice(qStart, qEnd);
      const subEx = excludeCenters ? excludeCenters.slice(qStart, qEnd) : null;
      const subGt = gtList.slice(qStart, qEnd);
      promises.push(new Promise((resolve, reject) => {
        const w = this.workers[wi];
        const onMsg = (m) => {
          if (m.type === 'eval_gamma_done') {
            w.off('message', onMsg);
            w.off('error', onErr);
            resolve(m.results);
          }
        };
        const onErr = (e) => {
          w.off('message', onMsg);
          reject(e);
        };
        w.on('message', onMsg);
        w.on('error', onErr);
        w.postMessage({ type: 'eval_gamma', qStart, qVectors: subQ, excludeCenters: subEx, gtList: subGt, gamma, mList, precond });
      }));
    }
    return Promise.all(promises).then((parts) => {
      const merged = new Array(qTotal);
      for (const p of parts) {
        for (const r of p) merged[r.qIdx] = r;
      }
      return merged;
    });
  }

  async measureLatency(track, modeKey, gamma, M) {
    const precond = modeKey.endsWith('CenteredFwht') ? 'centered-fwht' : 'raw';
    await this.runQuantize(this.n, gamma, precond);
    const worker = this.workers[0];
    return new Promise((resolve, reject) => {
      const onError = (err) => { worker.off('message', onMessage); reject(err); };
      const onMessage = ({ type, results }) => {
        if (type !== 'latency_done') return;
        worker.off('message', onMessage);
        worker.off('error', onError);
        resolve(summarizeLatency(results));
      };
      worker.on('message', onMessage);
      worker.once('error', onError);
      worker.postMessage({
        type: 'measure_latency', qVectors: track.vectors, excludeCenters: track.excludeCenters, modeKey, gamma, M,
      });
    });
  }

  async close() {
    await Promise.all(this.workers.map((w) => w.terminate()));
  }
}

/**
 * 选出推荐最优配置：
 *   优先满足全部硬门禁 PASS，再按 M 最小 -> recall@100.mean 最大 -> recall@20.mean 最大 -> max_missed_score_gap 最小排序。
 */
function pickRecommendation(gridByGamma, modeKey, targetMList) {
  const candidates = [];
  for (const gEntry of gridByGamma) {
    const rows = gEntry[modeKey] || [];
    for (const r of rows) {
      if (!targetMList.includes(r.M)) continue;
      candidates.push({ gamma: gEntry.gamma, mode: modeKey, ...r });
    }
  }
  const passed = candidates.filter((c) => c.verdict === 'PASS');
  const pool = passed.length > 0 ? passed : candidates;
  pool.sort((a, b) => {
    if (passed.length > 0 && a.M !== b.M) return a.M - b.M;
    if (b.recall100.mean !== a.recall100.mean) return b.recall100.mean - a.recall100.mean;
    if (b.recall20.mean !== a.recall20.mean) return b.recall20.mean - a.recall20.mean;
    return a.max_missed_score_gap - b.max_missed_score_gap;
  });
  return {
    anyPassed: passed.length > 0,
    passCount: passed.length,
    totalCombos: candidates.length,
    best: pool[0] || null,
  };
}

function buildMList(n, customMList = null) {
  const underSampled = n < UNDER_SAMPLED_THRESHOLD;
  const set = new Set();
  const ratioMList = [];
  if (underSampled && !customMList) {
    for (const r of RATIO_LIST) {
      const mr = Math.min(n, Math.max(64, Math.ceil(n * r)));
      ratioMList.push({ ratio: r, M: mr });
      set.add(mr);
    }
    // 当 N 极小导致 M_ratio 全部 < 100 时，补充中等观测窗口 (128/256/512) 以便观察完整 R@100 曲线
    if (ratioMList.every((x) => x.M < 100)) {
      for (const extra of [128, 256, 512]) {
        if (extra < n) set.add(extra);
      }
    }
  }
  const sourceBase = (Array.isArray(customMList) && customMList.length > 0) ? customMList : BASE_M_LIST;
  const baseMList = [];
  for (const m of sourceBase) {
    if (m <= n) {
      baseMList.push(m);
      set.add(m);
    }
  }
  if (baseMList.length === 0) {
    baseMList.push(n);
    set.add(n);
  }
  const allM = Array.from(set).sort((a, b) => a - b);
  return { underSampled, baseMList, ratioMList, allM };
}

/**
 * 启动前 1ms Bit-Exact 数学等价自检：
 * 验证 32-bit 位平面 POPCNT16 内积与朴素逐维三进制内积 100% 零偏差（与 Rust 64-bit POPCNT 逐位等价）。
 */
function selfTestBitExactEquivalence() {
  let seed = 20261211 >>> 0;
  const rand = () => {
    seed = (Math.imul(seed, 1664525) + 1013904223) >>> 0;
    return (seed / 4294967296) * 2 - 1;
  };
  for (const dim of [512, 1024]) {
    const words = dim >>> 5;
    const dPos = new Uint32Array(words);
    const dNeg = new Uint32Array(words);
    const qPos = new Uint32Array(words);
    const qNeg = new Uint32Array(words);
    const dVec = new Float32Array(dim);
    const qVec = new Float32Array(dim);
    for (let j = 0; j < dim; j += 1) { dVec[j] = rand(); qVec[j] = rand(); }
    for (const gamma of [0.5, 0.7, 0.9]) {
      const dNnz = quantize1TritVector(dVec, 0, dim, gamma, dPos, dNeg, 0);
      quantize1TritVector(qVec, 0, dim, gamma, qPos, qNeg, 0);
      const q2 = quantize2LevelQuery(qVec, dim, gamma);

      // 朴素标量参考计算
      let dAbs = 0, qAbs = 0;
      for (let j = 0; j < dim; j += 1) { dAbs += Math.abs(dVec[j]); qAbs += Math.abs(qVec[j]); }
      const dT = gamma * (dAbs / dim);
      const qT = gamma * (qAbs / dim);
      const invDelta = qT > 1e-12 ? (1 / qT) : 0;
      let naive1 = 0, naive2 = 0, naiveNnz = 0;
      for (let j = 0; j < dim; j += 1) {
        const dt = dVec[j] > dT ? 1 : (dVec[j] < -dT ? -1 : 0);
        if (dt !== 0) naiveNnz += 1;
        const qt = qVec[j] > qT ? 1 : (qVec[j] < -qT ? -1 : 0);
        naive1 += qt * dt;
        const sc = qVec[j] * invDelta;
        let lv = sc >= 0 ? Math.floor(sc + 0.5) : -Math.floor(-sc + 0.5);
        if (lv > 3) lv = 3; else if (lv < -3) lv = -3;
        naive2 += lv * dt;
      }

      // 位平面 POPCNT 计算
      let bit1 = 0, bitHi = 0, bitLo = 0;
      for (let w = 0; w < words; w += 1) {
        const dp = dPos[w], dn = dNeg[w];
        const pop32 = (v) => POPCNT16[v & 0xffff] + POPCNT16[v >>> 16];
        bit1 += pop32((qPos[w] & dp) >>> 0) + pop32((qNeg[w] & dn) >>> 0)
              - pop32((qPos[w] & dn) >>> 0) - pop32((qNeg[w] & dp) >>> 0);
        bitHi += pop32((q2.hiPos[w] & dp) >>> 0) + pop32((q2.hiNeg[w] & dn) >>> 0)
               - pop32((q2.hiPos[w] & dn) >>> 0) - pop32((q2.hiNeg[w] & dp) >>> 0);
        bitLo += pop32((q2.loPos[w] & dp) >>> 0) + pop32((q2.loNeg[w] & dn) >>> 0)
               - pop32((q2.loPos[w] & dn) >>> 0) - pop32((q2.loNeg[w] & dp) >>> 0);
      }
      const bit2 = (bitHi << 1) + bitLo;
      if (dNnz !== naiveNnz || bit1 !== naive1 || bit2 !== naive2) {
        throw new Error(`BIT_EXACT_SELFTEST_FAILED dim=${dim} gamma=${gamma}: nnz=${dNnz}/${naiveNnz} dot1=${bit1}/${naive1} dot2=${bit2}/${naive2}`);
      }
    }
    // FWHT 正交保内积自检：<P*q, P*d> == <q, d>
    const signs = makeFwhtSigns(dim);
    let dotBefore = 0;
    for (let j = 0; j < dim; j += 1) dotBefore += dVec[j] * qVec[j];
    const rd = new Float32Array(dVec);
    const rq = new Float32Array(qVec);
    fwhtInPlace(rd, dim, signs);
    fwhtInPlace(rq, dim, signs);
    let dotAfter = 0;
    for (let j = 0; j < dim; j += 1) dotAfter += rd[j] * rq[j];
    if (Math.abs(dotBefore - dotAfter) > 1e-4) {
      throw new Error(`FWHT_ORTHOGONALITY_FAILED dim=${dim}: before=${dotBefore} after=${dotAfter}`);
    }
  }
}

function printTrackTable(title, grid, modeKey, modeLabel, filterMList) {
  console.log(`\n  [${title} · ${modeLabel}]`);
  console.log(
    '  gamma |     M | R@100(mean/p05/min)     | R@20(mean/p05/min)      | R@10(mean) | NDCG@20  | zero%  | maxGap20 | Gate',
  );
  console.log('  ' + '-'.repeat(110));
  for (const g of grid) {
    for (const r of g[modeKey]) {
      if (filterMList && !filterMList.includes(r.M)) continue;
      const r100s = `${pct(r.recall100.mean)}/${pct(r.recall100.p05)}/${pct(r.recall100.min)}`;
      const r20s = `${pct(r.recall20.mean)}/${pct(r.recall20.p05)}/${pct(r.recall20.min)}`;
      console.log(
        `  ${g.gamma.toFixed(2).padStart(5)} | ${String(r.M).padStart(5)} | ${r100s.padEnd(23)} | ${r20s.padEnd(23)} | ${pct(r.recall10.mean).padStart(10)} | ${r.ndcg20.toFixed(6)} | ${pct(r.zero_ratio).padStart(6)} | ${r.max_missed_score_gap.toFixed(6)} | ${r.verdict}`,
      );
    }
  }
}

async function encodeTrackAQueries(modelEntry, queryPack, opts, embedMod) {
  const tier = resolveModelTier(modelEntry.modelId, modelEntry.dimension);
  if (!tier) {
    return { skipped: true, reason: `No local embedder tier mapping for model_id=${modelEntry.modelId} dim=${modelEntry.dimension}` };
  }
  const resolvedDir =
    discoverExtraEmbedderDir(tier, opts, embedMod.isEmbedderDirReady) ||
    embedMod.resolveEmbedderModelDir(tier, {
      dataDir: path.join(REPO_ROOT, 'data'),
      modelsRoot: opts.modelsRoot,
    });

  if (!resolvedDir || !embedMod.isEmbedderDirReady(resolvedDir, tier)) {
    return { skipped: true, reason: `Local embedder files not installed for tier=${tier}` };
  }

  const t0 = performance.now();
  try {
    const embedder = await embedMod.createEchoEmbedder({
      tier,
      modelDir: resolvedDir,
      device: opts.device || undefined,
    });
    const device = typeof embedder.device === 'function' ? embedder.device() : 'unknown';
    const vectors = [];
    const batchSize = tier === 'qwen3-0.6b' ? 8 : 16;
    for (let i = 0; i < queryPack.texts.length; i += batchSize) {
      const batch = queryPack.texts.slice(i, i + batchSize);
      const out = await embedder.embedQueries(batch);
      for (const item of out) {
        if (item.vector.length !== modelEntry.dimension) {
          throw new Error(`Embedder dim ${item.vector.length} != DB dim ${modelEntry.dimension}`);
        }
        vectors.push(item.vector);
      }
    }
    return {
      skipped: false,
      tier,
      modelDir: resolvedDir,
      device,
      modelId: embedder.fingerprint.modelId,
      queryPrefix: embedder.fingerprint.queryPrefix,
      encodeMs: Math.round(performance.now() - t0),
      vectors,
    };
  } catch (err) {
    return {
      skipped: true,
      tier,
      modelDir: resolvedDir,
      reason: String((err && err.message) || err),
    };
  }
}

function sampleTrackBQueries(flat, wordOrd, n, dim, wantQ) {
  const qCount = Math.min(wantQ, n);
  const vectors = [];
  const excludeCenters = [];
  const sampledIndices = [];
  // 均匀跨全库步长抽样（固定偏移 0.5 步长，完全确定性且覆盖早中晚全时段）
  const step = n / qCount;
  for (let q = 0; q < qCount; q += 1) {
    const idx = Math.min(n - 1, Math.floor((q + 0.5) * step));
    const v = new Float32Array(dim);
    v.set(flat.subarray(idx * dim, (idx + 1) * dim));
    vectors.push(v);
    excludeCenters.push(wordOrd[idx]);
    sampledIndices.push(idx);
  }
  return { vectors, excludeCenters, sampledIndices };
}

function loadSyntheticVectors(n, dim) {
  const flatSab = new SharedArrayBuffer(n * dim * 4);
  const wordOrdSab = new SharedArrayBuffer(n * 4);
  const meanSab = new SharedArrayBuffer(dim * 4);
  const flat = new Float32Array(flatSab);
  const wordOrd = new Int32Array(wordOrdSab);
  const mean = new Float32Array(meanSab);
  let state = 20261212;
  for (let i = 0; i < n; i += 1) {
    wordOrd[i] = i + 1;
    let norm = 0;
    for (let j = 0; j < dim; j += 1) {
      state = (Math.imul(state, 1664525) + 1013904223) >>> 0;
      const x = state / 2 ** 31 - 1;
      flat[i * dim + j] = x;
      norm += x * x;
    }
    for (let j = 0; j < dim; j += 1) {
      const k = i * dim + j;
      flat[k] /= Math.sqrt(norm);
      mean[j] += flat[k] / n;
    }
  }
  return {
    n, dim, flat, wordOrd, flatSab, wordOrdSab, meanSab, loadMs: 0, normSampleMin: 1, normSampleMax: 1,
    anisotropy: { meanVecNorm: Math.hypot(...mean), avgPairwiseCosEst: null, topMeanDim: 0, topMeanVal: mean[0] },
  };
}

async function benchmarkSingleModel(modelEntry, opts, queryPack, openDatabase, embedMod) {
  console.log('\n' + '='.repeat(114));
  console.log(
    `[MODEL] ${modelEntry.shortKey}... | ${modelEntry.modelId} | dim=${modelEntry.dimension} | rows=${modelEntry.rowCount.toLocaleString()} | db=${modelEntry.dbLabel}`,
  );
  console.log('='.repeat(114));

  const mInfo = buildMList(modelEntry.rowCount, opts.mList);
  if (mInfo.underSampled) {
    console.log(
      `  [!] UNDER_SAMPLED_CORPUS (N=${modelEntry.rowCount} < ${UNDER_SAMPLED_THRESHOLD}): adding ratio windows ${mInfo.ratioMList.map((x) => `${(x.ratio * 100).toFixed(1)}%->M=${x.M}`).join(', ')}`,
    );
  }

  // 1. 只读加载全部 Float32 向量
  const loaded = opts.synthetic ? loadSyntheticVectors(modelEntry.rowCount, modelEntry.dimension)
    : loadModelVectorsReadOnly(modelEntry, openDatabase);
  const float32Mb = (loaded.n * loaded.dim * 4) / (1024 * 1024);
  const ternaryBitsMb = (loaded.n * (loaded.dim / 32) * 4 * 2) / (1024 * 1024);
  const scaleF32Mb = (loaded.n * 4) / (1024 * 1024);
  const tvecDiskMb = (loaded.n * Math.ceil(loaded.dim / 5)) / (1024 * 1024);
  console.log(
    `  Loaded ${loaded.n.toLocaleString()} x ${loaded.dim}d in ${loaded.loadMs} ms | Float32=${float32Mb.toFixed(1)} MB -> BitSliced=${ternaryBitsMb.toFixed(1)} MB (+${scaleF32Mb.toFixed(1)} MB f32 scales = ${(ternaryBitsMb + scaleF32Mb).toFixed(1)} MB, ${(float32Mb / (ternaryBitsMb + scaleF32Mb)).toFixed(1)}x) | .tvec~${tvecDiskMb.toFixed(1)} MB | norm=[${loaded.normSampleMin}, ${loaded.normSampleMax}]`,
  );
  console.log(
    `  Anisotropy: ||mean_vec||=${loaded.anisotropy.meanVecNorm} (avg pairwise cos ≈ ${loaded.anisotropy.avgPairwiseCosEst}), topMeanDim=d${loaded.anisotropy.topMeanDim} (${loaded.anisotropy.topMeanVal})`,
  );

  // 2. 准备共享位平面缓冲区 & 启动 Worker 池
  const words = loaded.dim >>> 5;
  const dPosSab = new SharedArrayBuffer(loaded.n * words * 4);
  const dNegSab = new SharedArrayBuffer(loaded.n * words * 4);
  const scaleSab = new SharedArrayBuffer(loaded.n * 4);
  const pool = new BenchWorkerPool(opts.workers, {
    flatSab: loaded.flatSab,
    wordOrdSab: loaded.wordOrdSab,
    dPosSab,
    dNegSab,
    scaleSab,
    meanSab: loaded.meanSab,
    n: loaded.n,
    dim: loaded.dim,
  });

  const modelReport = {
    modelKey: modelEntry.modelKey,
    shortKey: modelEntry.shortKey,
    modelId: modelEntry.modelId,
    dimension: loaded.dim,
    echoSourceId: modelEntry.echoSourceId,
    dbPath: modelEntry.dbPath,
    rowCount: loaded.n,
    underSampledCorpus: mInfo.underSampled,
    anisotropy: loaded.anisotropy,
    mWindows: {
      base: mInfo.baseMList,
      ratio: mInfo.ratioMList,
      all: mInfo.allM,
    },
    memoryProjection: {
      float32RamMb: Number(float32Mb.toFixed(2)),
      bitSlicedRamMb: Number(ternaryBitsMb.toFixed(2)),
      scaleF32RamMb: Number(scaleF32Mb.toFixed(2)),
      centeredFwhtTotalRamMb: Number((ternaryBitsMb + scaleF32Mb).toFixed(2)),
      compressionRatioRaw: Number((float32Mb / ternaryBitsMb).toFixed(2)),
      compressionRatioCenteredFwht: Number((float32Mb / (ternaryBitsMb + scaleF32Mb)).toFixed(2)),
      tvecDiskEstimateMb: Number(tvecDiskMb.toFixed(2)),
    },
    loadMs: loaded.loadMs,
    normSample: { min: loaded.normSampleMin, max: loaded.normSampleMax },
    tracks: {},
  };

  try {
    // 准备轨 A 与轨 B Query 集合及 Ground-Truth
    const activeTracks = [];

    if (opts.track === 'a' || opts.track === 'both') {
      console.log(`  [Track A] Encoding ${queryPack.texts.length} real asymmetric queries (golden=${queryPack.goldenCount}, supp=${queryPack.supplementalCount})...`);
      const enc = opts.synthetic ? { skipped: true, reason: 'Synthetic corpus supports Track B only' }
        : await encodeTrackAQueries(modelEntry, queryPack, opts, embedMod);
      if (enc.skipped) {
        console.log(`  [Track A] SKIPPED: ${enc.reason}`);
        modelReport.tracks.trackA = { skipped: true, reason: enc.reason };
      } else {
        console.log(`  [Track A] Encoded ${enc.vectors.length} queries in ${enc.encodeMs} ms via tier=${enc.tier} device=${enc.device} dir=${enc.modelDir}`);
        const tGt = performance.now();
        const gt = await pool.runGroundTruth(enc.vectors, null);
        const gtMs = Math.round(performance.now() - tGt);
        console.log(`  [Track A] Exact Float32 Ground-Truth (${enc.vectors.length} queries) done in ${gtMs} ms`);
        activeTracks.push({
          key: 'trackA',
          label: 'Track A (Real Asymmetric)',
          vectors: enc.vectors,
          excludeCenters: null,
          gt,
          meta: {
            skipped: false,
            queryCount: enc.vectors.length,
            goldenCount: queryPack.goldenCount,
            supplementalCount: queryPack.supplementalCount,
            tier: enc.tier,
            device: enc.device,
            modelDir: enc.modelDir,
            queryPrefix: enc.queryPrefix,
            encodeMs: enc.encodeMs,
            groundTruthMs: gtMs,
          },
          grid: [],
        });
      }
    }

    if (opts.track === 'b' || opts.track === 'both') {
      const tb = sampleTrackBQueries(loaded.flat, loaded.wordOrd, loaded.n, loaded.dim, opts.queries);
      const tGt = performance.now();
      const gt = await pool.runGroundTruth(tb.vectors, tb.excludeCenters);
      const gtMs = Math.round(performance.now() - tGt);
      const avgExcluded = gt.reduce((s, x) => s + x.excludedCount, 0) / gt.length;
      console.log(
        `  [Track B] Exact Float32 GT (word_ord ±2 exclusion) (${tb.vectors.length} queries, excl |Δword_ord|<=${LEAVE_WINDOW_RADIUS}, avgExcl=${avgExcluded.toFixed(1)} rows/q) done in ${gtMs} ms`,
      );
      activeTracks.push({
        key: 'trackB',
        label: 'Track B (word_ord ±2 exclusion)',
        vectors: tb.vectors,
        excludeCenters: tb.excludeCenters,
        gt,
        meta: {
          skipped: false,
          queryCount: tb.vectors.length,
          leaveWindowRadius: LEAVE_WINDOW_RADIUS,
          avgExcludedRowsPerQuery: Number(avgExcluded.toFixed(2)),
          groundTruthMs: gtMs,
        },
        grid: [],
      });
    }

    // 3. 逐档 gamma 量化库端位平面并评估全部 M 与全部模式
    const totalDims = loaded.n * loaded.dim;
    const runRaw = opts.precond === 'raw' || opts.precond === 'both';
    const runCF = opts.precond === 'centered-fwht' || opts.precond === 'both';

    const gammaList = (Array.isArray(opts.gammas) && opts.gammas.length > 0) ? opts.gammas : GAMMAS;
    for (const gamma of gammaList) {
      const rowByTrack = new Map();
      for (const tr of activeTracks) {
        const entry = { gamma };
        tr.grid.push(entry);
        rowByTrack.set(tr, entry);
      }

      if (runRaw) {
        const tQ = performance.now();
        const totalNnz = await pool.runQuantize(loaded.n, gamma, 'raw');
        const quantMs = Math.round(performance.now() - tQ);
        const zeroRatio = 1 - totalNnz / totalDims;

        for (const tr of activeTracks) {
          const tE = performance.now();
          const perQuery = await pool.runEvalGamma(tr.vectors, tr.excludeCenters, tr.gt, gamma, mInfo.allM, 'raw');
          const evalMs = Math.round(performance.now() - tE);
          const entry = rowByTrack.get(tr);
          entry.zeroRatioRaw = round6(zeroRatio);
          entry.quantRawMs = quantMs;
          entry.evalRawMs = evalMs;
          entry.oneTritRaw = aggregateMode(perQuery, 't1Raw', mInfo.allM, zeroRatio);
          entry.twoLevelRaw = aggregateMode(perQuery, 't2Raw', mInfo.allM, zeroRatio);
          entry.oneTritNorm = aggregateMode(perQuery, 't1Norm', mInfo.allM, zeroRatio);
          entry.twoLevelNorm = aggregateMode(perQuery, 't2Norm', mInfo.allM, zeroRatio);
        }
        process.stdout.write(`  gamma=${gamma.toFixed(2)} [raw]           done (zero=${pct(zeroRatio)}, quant=${quantMs}ms)\n`);
      }

      if (runCF) {
        const tQ = performance.now();
        const totalNnz = await pool.runQuantize(loaded.n, gamma, 'centered-fwht');
        const quantMs = Math.round(performance.now() - tQ);
        const zeroRatio = 1 - totalNnz / totalDims;

        for (const tr of activeTracks) {
          const tE = performance.now();
          const perQuery = await pool.runEvalGamma(tr.vectors, tr.excludeCenters, tr.gt, gamma, mInfo.allM, 'centered-fwht');
          const evalMs = Math.round(performance.now() - tE);
          const entry = rowByTrack.get(tr);
          entry.zeroRatioCenteredFwht = round6(zeroRatio);
          entry.quantCenteredFwhtMs = quantMs;
          entry.evalCenteredFwhtMs = evalMs;
          entry.oneTritCenteredFwht = aggregateMode(perQuery, 't1CF', mInfo.allM, zeroRatio);
          entry.twoLevelCenteredFwht = aggregateMode(perQuery, 't2CF', mInfo.allM, zeroRatio);
        }
        process.stdout.write(`  gamma=${gamma.toFixed(2)} [centered-fwht] done (zero=${pct(zeroRatio)}, quant=${quantMs}ms)\n`);
      }
    }

    // 4. 打印报表 & 自动裁决
    for (const tr of activeTracks) {
      const primaryMList = mInfo.allM;
      const modesToShow = [];
      if (runRaw) {
        modesToShow.push(
          ['oneTritRaw', '1-Trit Pure POPCNT (Raw Baseline)'],
          ['twoLevelRaw', '2-Level Asymmetric Query (Raw)'],
          ['oneTritNorm', '1-Trit Normalized (Raw / sqrt(nnz))'],
          ['twoLevelNorm', '2-Level Normalized (Raw / sqrt(nnz))'],
        );
      }
      if (runCF) {
        modesToShow.push(
          ['oneTritCenteredFwht', '1-Trit Centered+FWHT (+LS scale)'],
          ['twoLevelCenteredFwht', '2-Level Asymmetric Centered+FWHT (+LS scale)'],
        );
      }

      for (const [mKey, mLabel] of modesToShow) {
        printTrackTable(tr.label, tr.grid, mKey, mLabel, primaryMList);
      }

      const recMScope = (mInfo.underSampled && mInfo.ratioMList.length > 0)
        ? Array.from(new Set(mInfo.ratioMList.map((x) => x.M)))
        : mInfo.baseMList;

      const recs = {
        scopeM: recMScope,
        underSampledPreliminary: mInfo.underSampled,
      };
      const baseRecs = (mInfo.underSampled && mInfo.ratioMList.length > 0) ? { scopeM: mInfo.baseMList } : null;

      console.log(`\n  >>> [${tr.label}] VERDICT SUMMARY (scope M=${JSON.stringify(recMScope)}${mInfo.underSampled && mInfo.ratioMList.length > 0 ? ' [UNDER_SAMPLED_CORPUS ratio-equiv]' : ''}):`);
      if (mInfo.underSampled && recMScope.length > 0 && recMScope.every((m) => m < 100)) {
        console.log('      [Note] M_ratio < 100 physically caps R@100 <= M/100; refer to R@20/R@10 and re-verify once N >= 50,000.');
      }
      const latency = {};
      for (const [mKey, mLabel] of modesToShow) {
        const rec = pickRecommendation(tr.grid, mKey, recMScope);
        recs[mKey] = rec;
        if (baseRecs) baseRecs[mKey] = pickRecommendation(tr.grid, mKey, mInfo.baseMList);
        const b = rec.best;
        if (!b) continue;
        console.log(
          `      ${mLabel.padEnd(44)}: ${rec.anyPassed ? 'PASS' : 'FAIL'} (${rec.passCount}/${rec.totalCombos}) | best γ=${b.gamma.toFixed(2)}, M=${b.M} | R@100=${pct(b.recall100.mean)} (p05=${pct(b.recall100.p05)}) | R@20=${pct(b.recall20.mean)} (p05=${pct(b.recall20.p05)}) | R@10=${pct(b.recall10.mean)} | maxGap20=${b.max_missed_score_gap.toFixed(6)}`,
        );
        const timing = await pool.measureLatency(tr, mKey, b.gamma, b.M);
        latency[mKey] = { gamma: b.gamma, M: b.M, ...timing };
        const fmt = (key) => ['p50', 'p95', 'p99'].map((p) => timing[key][p]?.toFixed(3) ?? 'n/a').join('/');
        console.log(`        P50/P95/P99 stage0Ms=${fmt('stage0Ms')} stage1Ms=${fmt('stage1Ms')} e2eMs=${fmt('e2eMs')} floatScanMs=${fmt('floatScanMs')} speedup=${fmt('speedup')}x`);
      }
      if (baseRecs) recs.baseWindowRecommendations = baseRecs;

      modelReport.tracks[tr.key] = {
        ...tr.meta,
        recommendations: recs,
        latencyScope: 'Single-worker search from an embedded query through ranked results. Index build, embedding and worker IPC excluded.',
        latency,
        grid: tr.grid,
      };
    }
  } finally {
    await pool.close();
  }

  return modelReport;
}

export async function runTernaryBenchmark(argv = process.argv.slice(2)) {
  selfTestBitExactEquivalence();
  const opts = parseArgs(argv);
  const { openDatabase } = await import('../src/db/engine.mjs');
  const embedMod = await import('./echo-embed.mjs');

  console.log('ECHO-T0 Wave 1 Ternary Recall Benchmark (STRICT READ-ONLY | Bit-Exact & FWHT SelfTest: PASS)');
  console.log(`DB: ${opts.synthetic ? 'synthetic (in-memory)' : path.resolve(opts.db)} | model=${opts.model} | queries=${opts.queries} | track=${opts.track} | precond=${opts.precond} | workers=${opts.workers}`);
  console.log(`Hard Gates: mean(R@100)>=${pct(GATE.recall100Mean)}, mean(R@20)>=${pct(GATE.recall20Mean)}, mean(R@10)>=${pct(GATE.recall10Mean)}, p05(R@20)>=${pct(GATE.recall20P05)}`);

  const catalog = opts.synthetic ? [{
    modelKey: 'synthetic', shortKey: 'synthetic', modelId: 'synthetic-diagnostic', dimension: 128,
    rowCount: 512, minWordOrd: 1, maxWordOrd: 512, active: true, dbLabel: 'in-memory', dbPath: null,
    skipReason: null, echoSourceId: null,
  }] : inspectWindowModels(opts.db, openDatabase);
  console.log('\nDiscovered echo_word_windows models:');
  for (const m of catalog) {
    console.log(
      `  - ${m.shortKey}... | ${m.modelId} (${m.dimension}d) | rows=${m.rowCount.toLocaleString()} | wordOrd=[${m.minWordOrd}..${m.maxWordOrd}] | active=${m.active}${m.skipReason ? ' | ' + m.skipReason : ''}`,
    );
  }

  let selected;
  if (opts.model === 'all') {
    selected = catalog.filter((m) => m.active);
  } else {
    const prefixes = opts.model.split(',').map((s) => s.trim().toLowerCase()).filter(Boolean);
    selected = catalog.filter((m) => prefixes.some((p) => m.modelKey.toLowerCase().startsWith(p)));
  }
  if (selected.length === 0) {
    throw new Error(`No models matched --model=${opts.model}`);
  }

  const queryPack = loadRealQueryTexts(opts.queries);
  const fullReport = {
    schema: 'echo-t0-ternary-recall-bench/1',
    generatedAt: new Date().toISOString(),
    dbPath: opts.synthetic ? null : path.resolve(opts.db),
    synthetic: opts.synthetic,
    options: {
      model: opts.model,
      queries: opts.queries,
      track: opts.track,
      precond: opts.precond,
      workers: opts.workers,
      fwhtSignSeed: FWHT_SIGN_SEED,
    },
    gates: GATE,
    discoveredModels: catalog.map((m) => ({
      modelKey: m.modelKey,
      shortKey: m.shortKey,
      modelId: m.modelId,
      dimension: m.dimension,
      rowCount: m.rowCount,
      minWordOrd: m.minWordOrd,
      maxWordOrd: m.maxWordOrd,
      active: m.active,
      skipReason: m.skipReason,
      dbLabel: m.dbLabel,
    })),
    results: [],
  };

  for (const entry of selected) {
    const res = await benchmarkSingleModel(entry, opts, queryPack, openDatabase, embedMod);
    fullReport.results.push(res);
  }

  if (opts.out) {
    const outAbs = path.resolve(opts.out);
    fs.mkdirSync(path.dirname(outAbs), { recursive: true });
    fs.writeFileSync(outAbs, JSON.stringify(fullReport, null, 2), 'utf8');
    console.log(`\n[OK] Full JSON report written to: ${outAbs}`);
  }
  return fullReport;
}

if (isMainThread && process.argv[1] && fs.realpathSync(process.argv[1]) === fs.realpathSync(fileURLToPath(import.meta.url))) {
  runTernaryBenchmark().catch((err) => {
    console.error('[FATAL]', err && err.stack ? err.stack : err);
    process.exitCode = 1;
  });
}
