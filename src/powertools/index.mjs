// src/powertools/index.mjs —— Powertools 的装配点
//
// ★ core-entry.mjs 启动时调一次 initPowertools()：
//   ① 遥测绑定 dataDir（落盘 + 后台回填历史；只读模式只回填不写盘）；
//   ② 价格表存储（dataDir/powertools/pricing.json，没有文件 = 空表）；
//   ③ 实时状态：给 loop.turn 套观察者，并接上 Harness 运行态 / 后台任务 / 提问 / 待办。
// ★ server.mjs 的路由只调 getPowertools()：没初始化过（比如测试里单独起 createServer）
//   就用路由手里的依赖临时装一份 —— 只是少了后台任务 / 提问 / 待办这几路数据，不会报错。

import { configureTelemetry, getRequestStore } from './telemetry.mjs';
import { createPricingStore } from './pricing.mjs';
import { createLiveTracker } from './live.mjs';

let instance = null;

export function createPowertools({
  dataDir = null,
  loop = null,
  harnessRuntime = null,
  jobManager = null,
  questionStore = null,
  todoStore = null,
  sessionStore = null,
  requestStore = null,
  log = () => {},
} = {}) {
  const pricing = createPricingStore({ dataDir, log });
  const reqStore = requestStore || getRequestStore();
  const live = createLiveTracker({
    harnessRuntime, jobManager, questionStore, todoStore, sessionStore,
    requestStore: reqStore,
    getPricing: () => pricing.get(),
  });
  if (loop) live.observeLoop(loop);
  return { pricing, requestStore: reqStore, live, dataDir };
}

/** 启动时调用一次。persist=false（只读模式）时遥测只回填、不写盘。 */
export function initPowertools(opts = {}) {
  if (opts.dataDir) configureTelemetry({ dataDir: opts.dataDir, persist: opts.persist !== false });
  instance = createPowertools(opts);
  return instance;
}

/** 路由用：拿已初始化的实例；没有就按路由给的依赖临时装一份（不配置落盘）。 */
export function getPowertools(fallback = {}) {
  if (!instance) instance = createPowertools(fallback);
  return instance;
}

/** 测试用：清掉单例。 */
export function resetPowertools() {
  instance = null;
}
