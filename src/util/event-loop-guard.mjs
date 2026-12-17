// src/util/event-loop-guard.mjs —— 基于 Node.js 原生 perf_hooks 的轻量事件循环延迟监测与繁忙期让出守卫
//
// 设计原则：
//   1. 零 JS setInterval 唤醒：底层依赖 libuv C++ monitorEventLoopDelay，不引入观测者效应；
//   2. 读时平滑重置：超过 windowMs 才自动采样滚动，防止历史单次尖峰长期粘滞；
//   3. 繁忙期背压让出：提供 yieldIfNeeded()，让长程磁盘扫描/索引构建在高负载下自动让出事件循环，
//      确保 /api/health、HEAD /api/health 与活跃 SSE 心跳享有最高响应优先级。

import { monitorEventLoopDelay } from 'node:perf_hooks';

const NS_PER_MS = 1_000_000;

function roundMs(ns) {
  if (!Number.isFinite(ns) || ns <= 0) return 0;
  return Math.round((ns / NS_PER_MS) * 100) / 100;
}

/**
 * 立刻让出事件循环一拍（优先 setImmediate 走 libuv check 阶段，避免 Windows setTimeout 1ms 粒度开销）。
 */
export function yieldEventLoop() {
  return new Promise((resolve) => {
    if (typeof setImmediate === 'function') setImmediate(resolve);
    else setTimeout(resolve, 0);
  });
}

/**
 * 创建轻量事件循环延迟守卫。
 *
 * @param {object} [opts]
 * @param {number} [opts.resolution=20]      采样分辨率（ms）
 * @param {number} [opts.busyThresholdMs=25] P95 超过该阈值视为事件循环承压
 * @param {number} [opts.windowMs=15000]     滑动窗口滚动周期（ms），避免历史尖峰粘滞
 */
export function createEventLoopGuard(opts = {}) {
  const resolution = Math.max(10, Math.min(100, Math.floor(Number(opts.resolution) || 20)));
  const busyThresholdMs = Math.max(10, Number(opts.busyThresholdMs) || 50);
  const windowMs = Math.max(2000, Number(opts.windowMs) || 15000);

  let histogram = null;
  let enabled = false;
  let windowStartedAt = Date.now();
  let lastSnapshot = null;
  let lastSnapshotAt = 0;
  let overloads = 0;
  let peakMaxMs = 0;

  function start() {
    if (enabled) return true;
    try {
      histogram = monitorEventLoopDelay({ resolution });
      histogram.enable();
      enabled = true;
      windowStartedAt = Date.now();
      return true;
    } catch {
      histogram = null;
      enabled = false;
      return false;
    }
  }

  function stop() {
    if (!enabled && !histogram) return;
    enabled = false;
    try {
      if (histogram) histogram.disable();
    } catch { /* ignore */ }
    histogram = null;
  }

  function sample(force = false) {
    const now = Date.now();
    if (!force && lastSnapshot && (now - lastSnapshotAt) < 250) {
      return lastSnapshot;
    }
    if (!enabled || !histogram) {
      lastSnapshot = {
        enabled: false,
        minMs: null,
        meanMs: null,
        p50Ms: null,
        p95Ms: null,
        p99Ms: null,
        maxMs: null,
        peakMaxMs: peakMaxMs || null,
        busy: false,
        busyThresholdMs,
        overloads,
        sampledAt: now,
      };
      lastSnapshotAt = now;
      return lastSnapshot;
    }

    const minMs = roundMs(histogram.min);
    const meanMs = roundMs(histogram.mean);
    const p50Ms = roundMs(histogram.percentile(50));
    const p95Ms = roundMs(histogram.percentile(95));
    const p99Ms = roundMs(histogram.percentile(99));
    const maxMs = roundMs(histogram.max);
    if (maxMs > peakMaxMs) peakMaxMs = maxMs;

    const busy = p95Ms >= busyThresholdMs || p99Ms >= busyThresholdMs * 2;
    if (busy) overloads += 1;

    if (now - windowStartedAt >= windowMs) {
      try { histogram.reset(); } catch { /* ignore */ }
      windowStartedAt = now;
    }

    lastSnapshot = {
      enabled: true,
      minMs,
      meanMs,
      p50Ms,
      p95Ms,
      p99Ms,
      maxMs,
      peakMaxMs,
      busy,
      busyThresholdMs,
      overloads,
      sampledAt: now,
    };
    lastSnapshotAt = now;
    return lastSnapshot;
  }

  function isBusy(thresholdMs = busyThresholdMs) {
    const snap = sample(false);
    if (!snap.enabled) return false;
    return Number(snap.p95Ms || 0) >= thresholdMs || Number(snap.p99Ms || 0) >= thresholdMs * 2;
  }

  /**
   * 协作式让出：当当前切片耗时达到 budgetMs，或事件循环已承压时，主动让出一拍。
   * 返回新的切片起始时间戳（Date.now()）。
   */
  async function yieldIfNeeded(sliceStartMs, budgetMs = 6) {
    const now = Date.now();
    const limit = isBusy() ? Math.min(2, budgetMs) : budgetMs;
    if (now - sliceStartMs >= limit) {
      await yieldEventLoop();
      return Date.now();
    }
    return sliceStartMs;
  }

  if (opts.autoStart !== false) {
    start();
  }

  return {
    start,
    stop,
    snapshot: (force = false) => sample(force),
    isBusy,
    yieldIfNeeded,
    get enabled() { return enabled; },
  };
}
