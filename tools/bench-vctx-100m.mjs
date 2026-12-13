#!/usr/bin/env node
// tools/bench-vctx-100m.mjs —— VCTX-100M 真实 100 MiB 临时语料端到端压测脚本。
//
// 纪律：
//   1. 100 MiB 临时语料与缓存全部生成在 os.tmpdir()，finally 中无条件彻底删除，绝不留在仓库内；
//   2. 实测全部量化门禁：
//      - 100 MiB Worker+VM 异步 scanLines 耗时 < 800 ms
//      - Worker 堆内存增量 < 16 MB
//      - 主线程 monitorEventLoopDelay() P99 < 25 ms（Windows）/ < 5 ms（Linux）
//      - 跨 realm Array.isArray & instanceof Object 100% 合法
//      - 零 LLM 结构树 100 MiB 挂载 < 5000 ms 且脱值无泄露
//      - 两阶段预算仲裁 30 轮连续增长 overflows === 0
//      - MMU 128 MiB 内存 LRU 换出 + 热切 < 10 ms + 冷载 < 100 ms + 磁盘 LRU 淘汰

import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { monitorEventLoopDelay } from 'node:perf_hooks';
import { CorpusPager, L0_PAGE_BYTES } from '../src/vctx/corpus-pager.mjs';
import { buildStructTree, inspectWaypointValueLeak } from '../src/vctx/struct-tree.mjs';
import { simulateBudgetTurns, VCTX_ADDED_LLM_TOOLS } from '../src/vctx/budget-arbiter.mjs';
import { CorpusMMU, DEFAULT_MAX_MEMORY_BYTES, DEFAULT_MAX_DISK_BYTES } from '../src/vctx/corpus-mmu.mjs';

const TARGET_CORPUS_BYTES = 100 * 1024 * 1024; // 100.00 MiB = 104,857,600 bytes
const WRITE_BLOCK_BYTES = 256 * 1024;
const ELU_P99_LIMIT_MS = process.platform === 'win32' ? 25 : 5;

function generate100MiBLogFile(filePath) {
  const normalLine = '2026-12-13T03:00:00Z INFO scheduler heartbeat worker_pool steady ok module=core_router latency_ok\n';
  const errorLine = '2026-12-13T03:00:01Z ERROR storage_engine checksum_retry recovered module=rbq_cache action=reload_segment\n';

  // 构造 256 KiB 复用写块（每 64 行插入 1 条 ERROR，100 MiB 约 ~16,000 条 ERROR 命中）
  const chunks = [];
  let blockBytes = 0;
  let lineIdx = 0;
  while (blockBytes < WRITE_BLOCK_BYTES) {
    const line = (lineIdx % 64 === 0) ? errorLine : normalLine;
    chunks.push(line);
    blockBytes += Buffer.byteLength(line, 'utf8');
    lineIdx += 1;
  }
  const blockBuf = Buffer.from(chunks.join(''), 'utf8');

  const fd = fs.openSync(filePath, 'w');
  try {
    let written = 0;
    while (written < TARGET_CORPUS_BYTES) {
      const remain = TARGET_CORPUS_BYTES - written;
      const toWrite = Math.min(blockBuf.length, remain);
      fs.writeSync(fd, blockBuf, 0, toWrite, null);
      written += toWrite;
    }
  } finally {
    fs.closeSync(fd);
  }
  return fs.statSync(filePath).size;
}

async function runBench() {
  const tmpRoot = fs.mkdtempSync(path.join(os.tmpdir(), 'vctx-100m-bench-'));
  let report = null;
  let failedGates = [];

  try {
    const corpusFile = path.join(tmpRoot, 'corpus-100m.log');
    const resultDir = path.join(tmpRoot, 'results');
    const mmuCacheDir = path.join(tmpRoot, 'rabitq-cache');
    const mmuDiskTestDir = path.join(tmpRoot, 'rabitq-disk-lru');

    const tGen0 = performance.now();
    const actualBytes = generate100MiBLogFile(corpusFile);
    const generateMs = Math.round((performance.now() - tGen0) * 100) / 100;

    // 1. 挂载 100 MiB 语料（2 KiB/页 = 51,200 页）
    const pager = new CorpusPager({ resultDir });
    const mounted = pager.mount('bench100m', corpusFile);

    // 2. 实测 Worker + node:vm 异步 scanLines + 主线程 monitorEventLoopDelay
    const h = monitorEventLoopDelay({ resolution: 10 });
    h.enable();
    let mainLoopTicks = 0;
    const heartbeat = setInterval(() => { mainLoopTicks += 1; }, 5);

    const scanScript = `
      const stats = await corpus.scanLines(
        'bench100m',
        (acc, line, meta) => {
          acc.totalLines += 1;
          if (line.indexOf(' ERROR ') >= 0) {
            acc.errorCount += 1;
            if (acc.samplePtrs.length < 32) {
              acc.samplePtrs.push(meta.ptr);
            }
          }
          return acc;
        },
        { totalLines: 0, errorCount: 0, samplePtrs: [] }
      );
      return {
        totalLines: stats.totalLines,
        errorCount: stats.errorCount,
        sampleCount: stats.samplePtrs.length,
        firstPtr: stats.samplePtrs[0] || null,
        isArrayOk: Array.isArray(stats.samplePtrs),
        isObjectOk: stats instanceof Object,
      };
    `;

    const tScan0 = performance.now();
    const scanOut = await pager.execCorpusScript('bench100m', scanScript, { timeoutMs: 30_000 });
    const wallScanMs = Math.round((performance.now() - tScan0) * 100) / 100;

    clearInterval(heartbeat);
    h.disable();
    const eventLoopP99Ms = Math.round((h.percentile(99) / 1e6) * 100) / 100;
    const workerScanMs = scanOut.stats ? scanOut.stats.elapsedMs : wallScanMs;
    const workerHeapDeltaMb = scanOut.stats
      ? Math.round((scanOut.stats.peakHeapDeltaBytes / (1024 * 1024)) * 100) / 100
      : -1;

    // 3. 零 LLM 结构树 100 MiB L1 挂载 + 脱值校验
    const tree = buildStructTree(pager, 'bench100m', { mode: 'text', mutability: 'static' });
    const slot3 = tree.getSlot3Skeleton();
    const macroPack = tree.packMacroNavigation('storage engine checksum recovery', { branches: 1 });
    const devalueCheck = inspectWaypointValueLeak(macroPack.text);

    // 4. 两阶段预算仲裁 30 轮连续增长仿真
    const budgetSim = simulateBudgetTurns({
      turns: 30,
      B_total: 20_000,
      C_S123: 3200,
      initialS4: 1200,
      s4GrowthPerTurn: 950,
      C_S6_reserve: 900,
    });

    // 5. MMU 128 MiB 内存 LRU 换出（5 × 36 MiB = 180 MiB > 128 MiB）+ 热切 / 冷载延迟
    const mmu = new CorpusMMU({
      cacheDir: mmuCacheDir,
      maxMemoryBytes: DEFAULT_MAX_MEMORY_BYTES,
      maxDiskBytes: DEFAULT_MAX_DISK_BYTES,
    });
    const vecSize = 36 * 1024 * 1024; // 36 MiB / corpus，3 个即 108 MiB，第 4/5 个触发内存 LRU 换出
    const vecTemplate = Buffer.alloc(vecSize, 0x5a);
    const corpusIds = ['lib_a', 'lib_b', 'lib_c', 'lib_d', 'lib_e'];
    for (let i = 0; i < corpusIds.length; i++) {
      vecTemplate[0] = i + 1;
      mmu.putIndex(corpusIds[i], {
        symbols: { init_marker: [i + 1] },
        quantizedVectors: Buffer.from(vecTemplate),
        vectorDim: 128,
        vectorStrideBytes: 16,
        pageCount: 51200,
      });
    }
    const mmuAfterLoad = mmu.stats();
    const hotSwitch = mmu.switchCorpus('lib_e'); // 热库命中
    const coldSwitch = mmu.switchCorpus('lib_a'); // 已被换出至磁盘，冷库 SSD 重载 + SHA-256 校验
    const mmuAfterSwitch = mmu.stats();

    // 5b. 磁盘 LRU 配额淘汰验证（使用 4 MiB 磁盘配额写入 5 × 1 MiB 触发严格磁盘换出）
    const diskMmu = new CorpusMMU({
      cacheDir: mmuDiskTestDir,
      maxMemoryBytes: 2 * 1024 * 1024,
      maxDiskBytes: 4 * 1024 * 1024,
    });
    const oneMb = Buffer.alloc(1024 * 1024 - 4096, 0x3c);
    for (let i = 0; i < 5; i++) {
      oneMb[0] = i;
      diskMmu.putIndex(`disk_${i}`, {
        symbols: { k: [i + 1] },
        quantizedVectors: Buffer.from(oneMb),
        pageCount: 100,
      });
    }
    const diskStats = diskMmu.stats();

    // 门禁判定
    const gates = {
      corpus100MiBExact: actualBytes === TARGET_CORPUS_BYTES && mounted.totalPages === TARGET_CORPUS_BYTES / L0_PAGE_BYTES,
      scanOk: Boolean(scanOut.ok && scanOut.tier === 'inline'),
      scanUnder800ms: workerScanMs < 800,
      workerHeapUnder16MB: workerHeapDeltaMb >= 0 && workerHeapDeltaMb < 16,
      mainLoopP99UnderLimit: eventLoopP99Ms < ELU_P99_LIMIT_MS,
      crossRealmValid: Boolean(scanOut.result?.isArrayOk && scanOut.result?.isObjectOk),
      structTreeUnder5000ms: tree.buildMs < 5000,
      devaluedWaypointsClean: devalueCheck.clean,
      budgetOverflowsZero: budgetSim.overflows === 0 && budgetSim.maxTotal <= 20_000,
      zeroAddedLlmTools: VCTX_ADDED_LLM_TOOLS.length === 0,
      mmuMemoryUnder128MiB: mmuAfterLoad.memoryBytesUsed <= DEFAULT_MAX_MEMORY_BYTES
        && mmuAfterSwitch.memoryBytesUsed <= DEFAULT_MAX_MEMORY_BYTES
        && mmuAfterSwitch.peakMemoryBytes <= DEFAULT_MAX_MEMORY_BYTES
        && mmuAfterSwitch.memoryReservedBytes === 0
        && mmuAfterLoad.memoryEvictions >= 2,
      mmuHotSwitchUnder10ms: hotSwitch.tier === 'hot' && hotSwitch.elapsedMs < 10,
      mmuColdLoadUnder100ms: coldSwitch.tier === 'cold' && coldSwitch.elapsedMs < 100,
      mmuDiskLruUnderQuota: diskStats.diskBytesUsed <= diskStats.maxDiskBytes
        && diskStats.peakDiskBytes <= diskStats.maxDiskBytes
        && diskStats.diskReservedBytes === 0
        && diskStats.diskEvictions >= 1,
    };

    failedGates = Object.entries(gates).filter(([, ok]) => !ok).map(([k]) => k);

    report = {
      ok: failedGates.length === 0,
      platform: process.platform,
      nodeVersion: process.version,
      corpus: {
        bytes: actualBytes,
        miB: Math.round((actualBytes / (1024 * 1024)) * 100) / 100,
        totalPages: mounted.totalPages,
        generateMs,
      },
      scan: {
        ok: scanOut.ok,
        tier: scanOut.tier,
        workerScanMs,
        wallScanMs,
        workerHeapDeltaMb,
        mainLoopP99Ms: eventLoopP99Ms,
        mainLoopLimitMs: ELU_P99_LIMIT_MS,
        mainLoopTicks,
        totalLines: scanOut.result?.totalLines ?? 0,
        errorCount: scanOut.result?.errorCount ?? 0,
        sampleCount: scanOut.result?.sampleCount ?? 0,
        firstPtr: scanOut.result?.firstPtr ?? null,
        isArrayOk: Boolean(scanOut.result?.isArrayOk),
        isObjectOk: Boolean(scanOut.result?.isObjectOk),
      },
      structTree: {
        buildMs: tree.buildMs,
        l1Count: tree.getL1().length,
        slot3Tokens: slot3.tokens,
        macroPackTokens: macroPack.tokens,
        devaluedClean: devalueCheck.clean,
      },
      budget: {
        turns: budgetSim.turns,
        maxTotal: budgetSim.maxTotal,
        overflows: budgetSim.overflows,
        halveCount: budgetSim.halveCount,
        halveRecoveries: budgetSim.halveRecoveries,
        addedLlmTools: VCTX_ADDED_LLM_TOOLS.length,
      },
      mmu: {
        memoryBytesUsedMiB: Math.round((mmuAfterSwitch.memoryBytesUsed / (1024 * 1024)) * 100) / 100,
        peakMemoryMiB: Math.round((mmuAfterSwitch.peakMemoryBytes / (1024 * 1024)) * 100) / 100,
        maxMemoryMiB: DEFAULT_MAX_MEMORY_BYTES / (1024 * 1024),
        memoryEvictions: mmuAfterSwitch.memoryEvictions,
        hotSwitchMs: hotSwitch.elapsedMs,
        coldLoadMs: coldSwitch.elapsedMs,
        diskLruEvictions: diskStats.diskEvictions,
        diskBytesUsedMiB: Math.round((diskStats.diskBytesUsed / (1024 * 1024)) * 100) / 100,
        peakDiskMiB: Math.round((diskStats.peakDiskBytes / (1024 * 1024)) * 100) / 100,
        diskQuotaMiB: Math.round((diskStats.maxDiskBytes / (1024 * 1024)) * 100) / 100,
      },
      gates,
      failedGates,
    };
  } finally {
    // 无条件彻底清理 100 MiB 临时语料与缓存目录
    fs.rmSync(tmpRoot, { recursive: true, force: true });
  }

  const tempCleaned = !fs.existsSync(tmpRoot);
  if (report) {
    report.tempCleaned = tempCleaned;
    if (!tempCleaned) {
      report.ok = false;
      report.failedGates.push('tempCleaned');
    }
    console.log(JSON.stringify(report, null, 2));
  }
  process.exit(report && report.ok ? 0 : 1);
}

runBench().catch((err) => {
  console.error('bench-vctx-100m fatal error:', err);
  process.exit(1);
});
