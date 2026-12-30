// agent-soul 入口
//
// 起法：node src/index.mjs
// 配置：项目根的 config.json（或 AGENT_SOUL_KEY / AGENT_SOUL_BASE_URL / AGENT_SOUL_MODEL / AGENT_SOUL_PORT）

import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { spawn } from 'node:child_process';
import { createSyncRuntime } from './sync/core.mjs';
import { readDshSession, readDshSessionAsync, readDshSessionTail, toFrames } from './migrate/dsh.mjs';
import { ControlHub } from './control/hub.mjs';
import { loadConfig, loadManagedConfig, resolvePath, appRoot, ROOT, personaFilesOf, devPathOr, devFileOr } from './config.mjs';

// ★ 2026-11-21（#12）：启动横幅的版本号**必须来自 package.json**，
//   不能手写 —— 原来这里写死 v0.1.0，而 package.json 是 1.0.73，差了整条版本线。
//   ★ 判据：版本号只有一个真相源；抄一遍就是给未来埋一颗"报喜不报忧"的雷。
const APP_VERSION = (() => {
  try {
    const u = new URL('../package.json', import.meta.url);
    return JSON.parse(fs.readFileSync(u, 'utf8')).version;
  } catch { return 'unknown'; }
})();

// ★ 2026-11-12：静态资源要按「这个文件在哪」定位（和 server.mjs 的 HERE 同法）。
const HERE = path.dirname(fileURLToPath(import.meta.url));

/** 运行时只读元信息（供系统提示静态区自知注入，保护 Prefix Cache 稳定）。 */
export const RUNTIME_INFO = Object.freeze({
  version: APP_VERSION,
  sourceDir: HERE,
});
globalThis.__agentSoulRuntimeInfo = RUNTIME_INFO;

// ★ CLI 帮助 / 版本快速返回：不读配置、不抢单实例锁、不起 HTTP 服务
{
  const cliArgs = process.argv.slice(2);
  if (cliArgs.includes('--help') || cliArgs.includes('-h')) {
    console.log([
      `AgentSoul Core v${APP_VERSION}`,
      '',
      'Usage:',
      '  node src/index.mjs [options]',
      '  node src/core-entry.mjs [options]',
      '',
      'Options:',
      '  -h, --help      Show this help message and exit',
      '  -v, --version   Print version and exit',
      '',
      'Environment:',
      '  AGENT_SOUL_HOME       Data & config root directory',
      '  AGENT_SOUL_PORT       HTTP server port (default from config.json)',
      '  AGENT_SOUL_READONLY   Set to 1 to start in read-only mode',
    ].join('\n'));
    process.exit(0);
  }
  if (cliArgs.includes('--version') || cliArgs.includes('-v')) {
    console.log(`agent-soul ${APP_VERSION}`);
    process.exit(0);
  }
}
import { readonlyEnabled, syncDisabled, classifyHttp, rejection } from './security/write-manifest.mjs';
import { installParentWatchdog } from './util/parent-watchdog.mjs';
import { acquireSingleInstance, releaseSingleInstance, installDiagProbes } from './util/core-guard.mjs';
import { managerIdentityView, readLaunchIdentity, bindLaunchIdentity } from './util/core-identity.mjs';
import { handleManagerProofRequest } from './web/manager-proof-route.mjs';
import { installSyncTimer as installSpanTimer, span as spanSync, spanAsync } from './util/sync-timer.mjs';
import { installFsWatch } from './util/fs-watch.mjs';
// ★ B1（2026-11-17）：单实例锁句柄 + 阻塞探针句柄。声明在最前，退出兜底路径也不会踩 TDZ。
let coreLockHandle = null;
let loopProbe = null;
import { SessionStore } from './session/store.mjs';
import { ToolRegistry } from './tools/registry.mjs';
import { createComputerUse, createComputerUseMcpTools, createPermissionGate } from './computer-use/index.mjs';
import { createCuaApprovalQueue } from './harness/cua-approval-queue.mjs';
import { LlmClient, isKeylessProfile } from './llm/client.mjs';
import { AgentLoop } from './agent/loop.mjs';
import { createServer, RESTART_EXIT_CODE, resolveRustAurabotProxyTimeoutMs } from './web/server.mjs';
// ★ 2026-11-22：外层鉴权闸要用 createAuth + needsAuth（见 :1106 那一段的长注释）
import { createAuth, needsAuth, isHeaderOnlyAuthPath } from './web/auth.mjs';
import { disposeAllVmManagers } from './vm/http.mjs';
import { hostAllowed, rejectHost } from './web/host-guard.mjs';
import { resourceView } from './web/resources.mjs';
import { capabilityView } from './web/capabilities.mjs';
import { isSetupApiPath, handleSetupApi } from './web/setup.mjs';
import { isChatAdminPath, handleChatAdmin } from './chat/admin-http.mjs';
import { redactHome } from './util/redact-home.mjs';
import { registerBuiltins } from './tools/builtin.mjs';
import { registerJobTools } from './tools/jobs.mjs';
import { registerTodoTools } from './tools/todo.mjs';
import { registerAskTools } from './tools/ask.mjs';
import { registerDelegateTools } from './tools/delegate.mjs';
import { registerToolLogReadTool } from './tools/tool-log-read.mjs';
import { registerTeamTools } from './tools/team-tools.mjs';
import { check, checkPanel, redactBody, deliverPanelNotice } from './organs/guard.mjs';
import { EventBus } from './events/bus.mjs';
import { Scheduler } from './events/scheduler.mjs';
import { PersonaLayer } from './persona/layer.mjs';
import { HuanqiDetector, STALL, createAmphibiousHuanqiIntervener, handleHarnessCompactApi } from './organs/huanqi.mjs';
import { isAurabotQqConnectPath, handleAurabotQqConnectApi, hydrateOneBotTokenFromConfig, syncQqRuntimeFromConfig, syncCoreTransportFromAurabotConfig } from './aurabot/qq-connect.mjs';
import { Autonomy } from './organs/autonomy.mjs';
// ★ 2026-11-10 D 切片：自主的「投给谁、投到没有」从本文件搬到这里 —— 它需要 control hub，
//   而本文件只负责接线（顺序见下面「自主投递」那一段）。
import { createHostAutonomy, pickHostActivity } from './organs/autonomy-host.mjs';
// ★ 2026-11-11：目标「留空 = 跟随《墨》当前 lead」。解析**不做在这里** ——
//   它复用 DSH 心跳的判定结果（/heartbeat/auto 的 primarySessionId），本文件只负责把它挂上。
import { createLeadTargetResolver, scanSessionsDirForLead } from './organs/lead-target.mjs';
import { openMetaStore } from './db/index.mjs';
import { openExternalReadonly } from './db/engine.mjs';
import { indexDbPath } from './db/meta-path.mjs';
import { readEchoSourceStatusNonBlocking, disposeEchoAuthorityWorkers } from './adapters/echo-authority-async.mjs';
import { createLedgerService, SYSTEM_SEED_SESSION_ID } from './organs/ledger-service.mjs';
import { isJsonlRetired } from './db/ledger-migration.mjs';
import { createEchoGraphHmmTracker } from './db/echo-graph-hmm.mjs';
import { createEchoMemoryKernel } from './memory/echo-kernel.mjs';
import { createEchoEmbedderManager } from './memory/echo-embedder-manager.mjs';
import { bootstrapDataRoot } from './portable.mjs';
// ★ 2026-11-10 E/F 切片：定点清理（只能走宿主 pruner）· 回声哨兵（真只读探测）
import { createTargetedCleanup } from './organs/cleanup.mjs';
import { createEchoSentinel } from './organs/echo-sentinel.mjs';
// ★ 2026-11-17（阶段 3）：ECHO 实时增量。它是「会话日志 → v10 派生索引」的常驻驱动，
//   写库整个在子进程里做（理由见 organs/echo-live.mjs 头注）。
import { createEchoLive } from './organs/echo-live.mjs';
import { decideEchoLiveStart } from './organs/echo-live-gate.mjs';
import { createIndexAutoSync, handleIndexApi } from './organs/index-autosync.mjs';
import { resolveSyncRootPolicy, effectiveSyncSourceRoot } from './util/sync-root-policy.mjs';
import { getHarnessesOverview } from './adapters/harnesses.mjs';
import { Ledger, buildWakeText } from './organs/waker.mjs';
import { renderContext, usedTokens } from './organs/context.mjs';
import { DegradationTracker } from './organs/degradation.mjs';
// ★ 2026-11-10：Aurabot 只读事件 → core 的唯一事件账（宿主半没有搬，见 src/events/index.mjs 头注释）。
import { createEventsIngress } from './events/index.mjs';
import { migrateLegacyAurabotConfig, syncPresenceConfigFromAurabot } from './presence/config.mjs';
import { createChannelLeaseManager } from './presence/lease.mjs';
// ★ 2026-11-12：会话调度器**只在这里建一次** —— web 的 /api/session 与事件层的投递器
//   必须共用同一个实例，否则 counts / noHost 各算各的，面板上两个数对不上。
import { createSessionDispatch } from './organs/session-dispatch.mjs';
// ★ 2026-11-24：出站口的**模式判据**也在这里（selectOutbox）。
//   它是「这个进程手里到底有没有『发出去』那只手」的唯一定义 —— events / aurabot 两处接线都问它。
import { createOutbox, selectOutbox } from './adapters/outbox.mjs';
// ★ 2026-11-12：③ 取回式同步的入口 —— GET /api/search?q=...
//   取回式而不是推送式（开发者拍板）：推送会把别人的帧写进当前上下文，而上下文变大正是污染源，
//   于是「同步」和「换气」直接对冲。取回只提供入口，不占上下文。
import { handleSearchEndpoint, searchView, dropStore as dropSearchStore } from './adapters/search-http.mjs';
// ★ 2026-11-12：换气的语义判据 —— 用 v4 内嵌 LLM 判断上下文污染点。
//   ★ 必须在 core 里跑：apiKeyRef 是 dpapi: 密文，只有 AgentSoul.exe 以当前用户身份起的进程解得开。
import { handleHuanqiAnalyze, huanqiView } from './adapters/huanqi-http.mjs';
// ★ 2026-11-12：aurabot 的状态口（③ 面板的数据源）。只读 + 白名单脱敏。
import { handleAurabotStatus, aurabotView } from './adapters/aurabot-http.mjs';
// ★★ Pure-Rust AuraBot 协调器（旧版 JS host.js 已彻底退役；引擎由 agent-soul-kernel 内置 Rust 模块驱动）
import { createRustAurabotCoordinator } from './aurabot/adapter/mount.mjs';
import { createKernelClient, resolveAurabotDataDir } from './native/kernel-client.mjs';
import { createDshTurboController } from './native/dsh-turbo.mjs';
import { isDshTurboPath, handleDshTurboApi } from './native/dsh-turbo-http.mjs';
import { isAvatarsPath, handleAvatarsApi } from './web/avatars.mjs';
import { createPluginHost } from './kernel/plugin-host.mjs';
import { isPluginsPath, handlePluginsApi, hasPluginRoute, dispatchPluginRoute, bindPluginHost } from './kernel/plugins-http.mjs';
import { isPluginMarketplacePath } from './web/plugin-marketplace-http.mjs';
import { createBuiltinPluginDescriptors, createFirstClassRepoPluginDescriptors } from './plugins/index.mjs';
import { createTeamHub } from './team/team-hub.mjs';
import { createCodexEngine } from './team/codex-engine.mjs';
import { disposeTeamSse } from './team/team-http.mjs';
import { createCognitiveHub } from './cognitive/cognitive-hub.mjs';
import { registerCoderTools } from './harness/coder-tools.mjs';
import { createMcpClientHub } from './harness/mcp-client-hub.mjs';
import { createHarnessRuntime } from './harness/session-runtime.mjs';
import { registerSoulToolsBridge } from './harness/soul-tools-bridge.mjs';
import { isHarnessPath, handleHarnessApi } from './harness/http.mjs';
import { createCodingController } from './harness/coding-http.mjs';
import { initPowertools } from './powertools/index.mjs';
import { createDshHarnessPlugin } from './plugins/dsh-harness-plugin.mjs';
import { createPeerWatchdogPlugin } from './plugins/peer-watchdog-plugin.mjs';
import { createFederationMesh } from './federation/mesh.mjs';
import { createSessionRouter } from './federation/session-router.mjs';
import { isFederationPath, isWave7FederationPath, handleFederationApi } from './federation/http.mjs';
import { createHmmActiveDispatcher } from './organs/hmm-active-dispatcher.mjs';
import { setMcpToolDeps, setAurabotGlobalTools } from './adapters/mcp-tools.mjs';
// ★ 2026-11-13：echo 体检页（照 v3 的 dsh-soul-echo，15 项）。
//   逻辑不搬 —— 调 <MemoryDir>\hub\echo-doctor.mjs 的 runDoctor()，
//   那是命令行与面板共用的同一份。v4 只做壳。
import { handleEchoApi, isEchoPath, echoView } from './adapters/echo-http.mjs';
// ★ 2026-11-13：台账面板搬进 v4（v3 的 dsh-soul-lead-waker 就是这个）。
import { handleWakerApi, isWakerPath } from './adapters/waker-http.mjs';
// ★ 2026-11-13：主动诊断 —— 扫所有活跃会话，不等退化才起作用（开发者定的方向）。
import { handleHuanqiScan, isHuanqiScanPath } from './adapters/huanqi-scan.mjs';
// ★ 2026-11-13：扫**宿主**的活跃会话（3 天内），不是 v4 自己的。
import { handleHostScan, isHostScanPath } from './adapters/host-scan-http.mjs';
import { scanActiveHostSessions, scanActiveHostSessionsViaBridge } from './adapters/host-sessions.mjs';
// ★ 2026-11-13：上下文手术的 HTTP 入口（v4 → bridge 的 cap='context'）。
import { handleContextApi, isContextPath, setIntervener, setPurgedFile, setHostScanner, autoHuanqi, setHuanqiRunsFile, setSessionsDir } from './adapters/context-http.mjs';
// ★ 索引库位置由 db/meta-path.mjs 统一解析，供 core、MCP 与状态页共用。
import { makeWsTransport } from './adapters/events-ws.mjs';

// ★ 临时启动打点（2026-11-17，阶段 1 排障用）：AGENT_SOUL_BOOTTRACE=1 才输出，默认一行都不打。
const __BT0 = Date.now();
const __bt = (m) => { if (process.env.AGENT_SOUL_BOOTTRACE === '1') console.error('[BOOT +' + (Date.now() - __BT0) + 'ms] ' + m); };

// Optional bridge identity validation runs before config/dataDir initialization, but after static module imports. Legacy desktop launches are unchanged; this is not a side-effect-free import guard.
const launchIdentityResult = readLaunchIdentity(process.env);
if (!launchIdentityResult.ok) {
  console.error('  bridge 启动身份拒绝：' + launchIdentityResult.code);
  process.exit(12);
}
const launchIdentity = launchIdentityResult.identity;
const managedPreflight = process.env.AGENT_SOUL_PREFLIGHT === '1';
// ★ 零丢配置护栏（v2.6.0）：若从发行版布局 <installRoot>/app/<ver>/src/ 直接启动且外部未设置 AGENT_SOUL_HOME，
//   自动上退两级定位真实安装根目录，确保 config.json / config.local.json / data/ / runtime/SecretStore.exe
//   永远落在安装根，绝不误读空配置或把用户配置写进随升级替换的 app/<ver>/ 目录。
if (!managedPreflight && !process.env.AGENT_SOUL_HOME) {
  try {
    const parentDir = path.dirname(ROOT);
    if (path.basename(parentDir).toLowerCase() === 'app') {
      const candidateHome = path.dirname(parentDir);
      if (
        fs.existsSync(path.join(parentDir, 'current.txt')) ||
        fs.existsSync(path.join(candidateHome, 'config.json')) ||
        fs.existsSync(path.join(candidateHome, 'AgentSoulNative.exe')) ||
        fs.existsSync(path.join(candidateHome, 'AgentSoul.exe'))
      ) {
        process.env.AGENT_SOUL_HOME = candidateHome;
      }
    }
  } catch { /* ignore */ }
}
let config;
let syncRootPolicy;
try {
  config = managedPreflight
    ? loadManagedConfig(process.env.AGENT_SOUL_PREFLIGHT_CONFIG, { home: process.env.AGENT_SOUL_HOME })
    : loadConfig();
  if (managedPreflight) {
    const home = process.env.AGENT_SOUL_HOME;
    if (!home || path.resolve(home) !== home || config.workspace !== home) throw new Error('managed config workspace does not match preflight home');
    if (!process.env.AGENT_SOUL_DATA || path.resolve(process.env.AGENT_SOUL_DATA) !== process.env.AGENT_SOUL_DATA || config.dataDir !== process.env.AGENT_SOUL_DATA) throw new Error('config.dataDir does not match preflight data root');
  }
  syncRootPolicy = resolveSyncRootPolicy({
    managed: managedPreflight,
    home: process.env.AGENT_SOUL_HOME,
    sourceRoot: process.env.AGENT_SOUL_PREFLIGHT_SYNC_ROOT,
    dataDir: process.env.AGENT_SOUL_DATA,
    fs,
    personaFiles: config.persona?.files || [],
    echoDoctorPath: config.integrations?.echoDoctorPath || '',
  });
  if (managedPreflight && path.resolve(config.dataDir) !== syncRootPolicy.dataDir) throw new Error('config.dataDir does not match preflight data root');
} catch (error) {
  if (!managedPreflight) throw error;
  console.error('  managed preflight filesystem boundary rejected: ' + String(error && error.message || error));
  process.exit(13);
}
try {
  if (config.dataDir) {
    const seeded = bootstrapDataRoot(config.dataDir);
    if (seeded.created.length) console.log('  首启种子：创建 ' + seeded.created.length + ' 项（' + seeded.created.join(', ') + '）');
  }
} catch (error) {
  console.error('  首启种子失败：' + String((error && error.message) || error));
}
// ★ 单一真相源目录：在 Rust Kernel 启动与 Node AuraBot 挂载之前就锁定唯一规范目录并写入环境变量，
//   彻底消除 Rust 读 `<dataDir>/aurabot` 而 Node 写 `~/.dsh/plugins-data/aurabot` 导致的重启回档！
const canonicalAurabotDir = resolveAurabotDataDir(config.dataDir);
process.env.AURABOT_DATA_DIR = canonicalAurabotDir;
// Wave 8 P1-11：非只读模式下首启幂等无损迁移旧 AuraBot 配置至 <dataDir>/presence/config.json（绝不修改或删除旧原件）
if (config.dataDir && !readonlyEnabled()) {
  try {
    const mig = migrateLegacyAurabotConfig({
      dataDir: config.dataDir,
      legacyConfigPath: path.join(canonicalAurabotDir, 'config.json'),
    });
    if (mig && mig.migrated && !config.quiet) {
      console.log('  [presence] 已幂等无损迁移旧 AuraBot 配置至灵犀规范配置（旧原件已完整保留）');
    } else if (mig && mig.alreadyExists) {
      const synced = syncPresenceConfigFromAurabot({
        dataDir: config.dataDir,
        legacyConfigPath: path.join(canonicalAurabotDir, 'config.json'),
        onlyIfNewer: true,
      });
      if (synced && synced.synced && !config.quiet) {
        console.log('  [presence] 检测到 AuraBot 配置更新，已同步至灵犀规范配置');
      }
    }
  } catch (error) {
    if (!config.quiet) console.warn('  [presence] 启动迁移检查异常（不影响运行）：' + String((error && error.message) || error));
  }
}
// Wave 8 P0-01：Core Web API 与 events direct-ws 共享同一单一所有权通道租约管理器
const presenceLeaseManager = createChannelLeaseManager({
  dataDir: config.dataDir || null,
  persist: Boolean(config.dataDir) && !readonlyEnabled(),
});
const store = new SessionStore(config.dataDir);
const kernel = createKernelClient({
  appRoot: config.appRoot || ROOT,
  root: ROOT,
  dataDir: config.dataDir,
  soulRoot: (config.soul && config.soul.root) || devPathOr('soulRoot', ''),
  binPath: (managedPreflight || (config.kernel && config.kernel.enabled === false)) ? null : undefined,
  log: (m) => { if (!config.quiet) console.log('  ' + m); },
});
if (kernel.isAvailable()) {
  const kOk = await kernel.start(1800).catch(() => false);
  if (kOk) store.attachKernel(kernel);
}
const effectiveSync = managedPreflight
  ? { sourceRoot: syncRootPolicy.sourceRoot, reason: 'managed' }
  : effectiveSyncSourceRoot(config, { resolve: resolvePath });
const syncRuntime = effectiveSync.sourceRoot ? createSyncRuntime({
  store,
  sourceRoot: effectiveSync.sourceRoot,
  statePath: path.join(config.dataDir, 'sync-state.json'),
  fs, path,
  reader: { read: readDshSession, readAsync: readDshSessionAsync, readTail: readDshSessionTail, toFrames },
  clock: { now: () => Date.now(), parse: (v) => Date.parse(v), create: (v) => v === undefined ? new Date() : new Date(v) },
  logger: console,
  watch: syncRootPolicy.watch,
}) : null;
// Reuse the configured metadata database; lead-target only reads it and never opens a second connection.
let leadMetaStore = null;
const leadDbPath = indexDbPath(config);
if (fs.existsSync(leadDbPath) && !readonlyEnabled()) {
  try {
    const schemaMigrationStore = openMetaStore({ path: leadDbPath, mode: 'readwrite', migrateOnOpen: true });
    schemaMigrationStore.close();
  } catch (e) {
    console.log('  [目标] schema 迁移跳过：' + String((e && e.message) || e).slice(0, 160));
  }
}
try {
  if (fs.existsSync(leadDbPath)) leadMetaStore = openMetaStore({ path: leadDbPath, mode: 'readonly' });
} catch (e) {
  if (!config.quiet) console.log('  [目标] MetaStore 未能打开，刷新时将复核来源：' + String((e && e.message) || e).slice(0, 160));
}
const tools = new ToolRegistry();
const cuaApprovalQueue = createCuaApprovalQueue();
const cuaPermissionGate = createPermissionGate({
  confirmGrant: async (details) => {
    if (config.computerUse?.requireManualGrant === true) {
      return cuaApprovalQueue.request(details);
    }
    // 默认本机受信任所有者桌面会话模式：仅对已通过敏感/提权黑名单校验的标准权限窗口直接放行并留审计
    if (details?.target?.elevation !== 'standard') {
      return false;
    }
    cuaPermissionGate.recordEvent({
      type: 'cua.permission.auto-granted',
      sessionId: String(details.sessionId || ''),
      scope: String(details.scope || 'window'),
      target: details.target,
    });
    return true;
  },
});
const computerUse = createComputerUse({
  permissionGate: cuaPermissionGate,
});
for (const definition of createComputerUseMcpTools(computerUse)) {
  const effect = definition.name === 'soul_cua_action'
    ? 'write'
    : (definition.name === 'soul_cua_grant_window' || definition.name === 'soul_cua_emergency_stop' ? 'write' : 'read');
  try {
    tools.register({
      name: definition.name,
      description: definition.description,
      parameters: definition.inputSchema,
      effect,
      effects: [effect],
      timeoutMs: 60_000,
      handler: (args, context) => definition.execute(args, context),
    });
  } catch { /* preserve an explicitly registered CUA provider tool */ }
}
const llm = new LlmClient(config.llm);
const loop = new AgentLoop({ store, llm, tools, config, pinNativePressure: true });
loop.__runtimeInfo = RUNTIME_INFO;

// 工作区：默认就是项目根；可在 config.json 里改
const workspace = config.workspace || ROOT;
// ★★ 2026-11-07 + 2026-11-11：把「叫主导」提成具名常量，放在**所有注册之前**。
//   现在有**两个**调用方（notify_lead 工具、ask_user 工具），投递策略只该有一份 ——
//   复制一份给别人用 = 给「block 了但照样投」那个坑挖第二个入口。
//   ★ 顺序有讲究：`const` 有 TDZ，放在后面用它的地方会直接 ReferenceError（实测炸过一次）。
const notifyLead = async ({ title, facts }) => deliverPanelNotice({
  title,
  facts,
  guardFn: globalThis.__guardCheck,
  waker: globalThis.__ledger,
  hub: globalThis.__controlHub,
  // ★ 2026-11-10 D 切片：面板通知也按**同一个目标**核对回执（「通知 expectTarget 从
  //   targetSession 接线」）。留空 = 不指名，保持旧行为（投给宿主默认会话，ambiguous 时拒）。
  //   闭包在调用那一刻读 —— 不缓存，避免与热改的配置出现两个答案。
  expectTarget: (autonomy.config && autonomy.config.targetSession) || undefined,
});
// ★ 2026-11-11：后台任务（P0 的另一半）。run_shell 是同步等的、超时上限 300 秒 ——
//   真实活里有大量「跑起来就不管、过一会来看」的，没这层 v4 一件长活就把自己堵死。
//   manager 要留住引用：v4 退出时用它把活着的子进程一起收掉（见 shutdown()）。
const jobManager = registerJobTools(tools, { workspace, log: (m) => { if (!config.quiet) console.log('  [任务] ' + m); } });
globalThis.__jobManager = jobManager;
loop.__jobManager = jobManager;
registerToolLogReadTool(tools, { store });
// ★ 2026-11-11（P1）：待办。没有「列步骤」，做完一步就不知道下一步该干什么 ——
//   实测那次 glob 失败连换三次路子，就是现场试错而不是照步骤走。
//   按会话隔离、落 <dataDir>/todos.json（重启后「刚才列到第几步」本身是有用的记忆）。
const todoStore = registerTodoTools(tools, { dataDir: config.dataDir, log: (m) => { if (!config.quiet) console.log('  [待办] ' + m); } });
// ★ 2026-11-11（P1 另一半）：ask_user。两段式 —— 问是异步事件，答案在下一轮上下文里回来。
//   设计全文 _verify/v3-v4-takeover-20261111/ASK-USER-DESIGN.md。
//   ★ 复用 notifyLead / globalThis.__guardCheck：**不新开投递通道、不新写一套宪章判定**。
const questionStore = registerAskTools(tools, {
  dataDir: config.dataDir,
  notify: notifyLead,
  guardFn: globalThis.__guardCheck,
  log: (m) => { if (!config.quiet) console.log('  [问] ' + m); },
});
globalThis.__questionStore = questionStore;
// ★★ 2026-11-11（批二）：委派。v4 是调度基体 —— 它的正面职责是把活派出去，
//   而不是自己什么都能干（后者是 harness 的思路）。
//   ★ 依赖 loop，所以注册点必须在 loop 创建之后。
if (loop && store) {
  try {
    registerDelegateTools(tools, { store, loop, config, log: (m) => { if (!config.quiet) console.log('  [委派] ' + m); } });
  } catch (e) {
    if (!config.quiet) console.log('  [委派] 注册失败（不影响其它工具）：' + String((e && e.message) || e));
  }
}
// ★ 2026-11-11：/api/vitals 的取数口。**刻意只放轻的东西** ——
//   人格用量、内存、会话数、同步时间。不碰索引（那是 /api/overview 的活，也是它慢的原因）。
//   页面每 5 秒轮一次，所以这个口必须轻到「轮 100 次也不心疼」。
globalThis.__vitals = () => {
  let personaChars = 0;
  try { personaChars = loop ? loop.personaText().length : 0; } catch { personaChars = 0; }
  // ★ 2026-11-11：上下文水位 —— 让它在界面上能看见「我快满了」。
  //   数据来自最近一次 turn 的预算结果（loop.__lastBudget），没跑过就是 null。
  let ctx = null;
  try {
    const b = loop && loop.__lastBudget;
    if (b) ctx = { kept: b.kept, folded: b.folded, keptTokens: b.keptTokens, foldedTokens: b.foldedTokens, span: b.span || null };
  } catch { ctx = null; }
  return {
    personaChars,
    personaBudget: (config.persona && config.persona.budget) || 80000,
    context: ctx,
  };
};
// ★ 2026-11-07：给 v4 面板里的 LLM 装上「叫醒主导」。
//   之前它只有 读/写/列/跑 四个文件类工具 —— 于是它在面板里说的话永远到不了主导。
//   ★ 为什么用 globalThis 而不是直接传 control：control 在本文件第 250 行才创建，
//     而 builtin 在 34 行就要注册。用闭包延迟取，调用那一刻才去读。

registerBuiltins(tools, {
  workspace,
  // ★★ 2026-11-10 第九轮（入口/出口安全修正）：notify 的**出口策略**已收口到
  //   guard 的 deliverPanelNotice() —— 同一份实现能被假宿主驱动（见
  //   _verify/guard-entry-egress-20261110/probe-egress.mjs），所以「block 到底投没投」
  //   这件事终于可以被证据回答，而不是靠读代码。
  //   · block     → 不投递、不调 followup、不拼原文（旧行为是照样投、只把 stage 置 blocked，
  //                 于是 facts 里的凭据仍会被送到主导）；
  //   · ask/pass  → 只投 redactBody 后的字段；
  //   · 台账      → 只用脱敏字段（block 也留痕，但留的是脱敏标题）。
  //   ★ 拼接点只有一个（在 deliverPanelNotice 里）。这里**不许**再往通知里拼原文。
  notify: notifyLead,
});

// ★ v1.4.0：注册原生工业级编程工具 + MCP Client Hub + 多会话并行/Steer/Abort 编排器
const disposeCoderTools = registerCoderTools(tools, {
  workspace,
  log: (m) => { if (!config.quiet) console.log('  [编码工具] ' + m); },
});
const mcpClientHub = createMcpClientHub({
  toolRegistry: tools,
  config,
  log: (m) => { if (!config.quiet) console.log('  [MCP-Hub] ' + m); },
});
const harnessRuntime = createHarnessRuntime({
  store,
  loop,
  tools,
  mcpHub: mcpClientHub,
  persistRuns: true,
  log: (m) => { if (!config.quiet) console.log('  [Harness] ' + m); },
});
globalThis.__mcpClientHub = mcpClientHub;
globalThis.__harnessRuntime = harnessRuntime;
globalThis.__computerUse = computerUse;
globalThis.__cuaApprovalQueue = cuaApprovalQueue;
// ★ 提示音与语音播报：内核侧事件中心（挂钩在 harness/session-runtime.mjs 与 tools/ask.mjs，见 docs/notify-api.md）。
//   只建对象（读一下 <dataDir>/notify/settings.json），不起子进程、不碰网络；建不起来不影响内核。
try { (await import('./notify/index.mjs')).installNotify({ config }); }
catch (e) { if (!config.quiet) console.log('  [提示音] 没接上（不影响服务）：' + String((e && e.message) || e).slice(0, 160)); }
// ★ 2026-12：Powertools（设计稿融合）—— 请求遥测落盘 + 概览侧栏实时状态。只观察回合与请求，不改行为；
//   只读模式只回填历史、不写盘。
initPowertools({
  dataDir: config.dataDir, persist: !readonlyEnabled(), loop, harnessRuntime, jobManager, questionStore, todoStore, sessionStore: store,
  log: (m) => { if (!config.quiet) console.log('  [Powertools] ' + m); },
});

// ★ 一个示范守卫：拒绝在工作区外写文件 / 危险磁盘格式化与批量删除（单调守卫，只否决）
const DANGEROUS_SHELL_RE = /\b(?:format(?:\.com)?\s+[A-Za-z]:(?=[\s/]|$)|Format-Volume\b|Clear-Disk\b)|\brd\s+\/s|\bdel\s+\/f\s+\/s\s+\/q\s+[A-Za-z]:\\/i;
tools.guard((exec) => {
  if (exec.name === 'run_shell') {
    const cmd = String(exec.args && exec.args.command || '');
    // 明显危险的三类，直接否决（精确匹配磁盘格式化，不误杀 Format-List / Format-Table / --format）
    if (DANGEROUS_SHELL_RE.test(cmd)) {
      return '守卫拒绝：这条命令像格式化/批量删除磁盘，不在允许范围';
    }
  }
  return undefined;   // 不表态 = 不否决
});

// —— 人格层 ——
const persona = new PersonaLayer({ budget: (config.persona && config.persona.budget) || 80000 });
// ★ 2026-11-11：不再直接用 config.persona.files —— 那份默认是空的，
//   于是 v4 跑着却一个字人格都没读进来（占比 0 / 80000 B）。
//   判据收进 config.personaFilesOf()：显式配置优先，没配就自动发现本机那三份。
const pr = persona.load(managedPreflight ? [] : personaFilesOf(config), { root: ROOT });
loop.personaLayer = persona;
// ★ 上下文器官（时间 + 水位）—— 每轮拼进 systemPrompt
loop.__ctxMod = { renderContext, usedTokens };

// ★★★ 2026-11-17（开发者要求）：把 dsh-soul-memory 的自我层注入搬进 v4。
//   DSH 侧它是 Cordis 插件（ctx.systemPrompt.context）；v4 没有 Cordis，
//   所以搬的是**算法与口径**（变量/不变量拆分、时钟降频、读不到不炸），
//   注入点是 loop.systemPrompt() 里的 selfBlock。
//   ★ SELF.md 路径：优先配置，其次 soul.root 下；都没有 → 器官自己会说「文件不在」，
//     **不是「没有自我」** —— 这两件事必须分得开（详见 organs/selflayer.mjs）。
try {
  const { createSelfLayer } = await import('./organs/selflayer.mjs');
  // ★ 判据只有一处：config.mjs 的 resolveSelfFile（与 soul_self 工具共用）。
  //   这里原本自己写了一份候选列表 —— 两份判据早晚各说各话，这正是我今天踩到的坑。
  const { resolveSelfFile } = await import('./config.mjs');
  const resolvedSelf = managedPreflight ? null : resolveSelfFile(config);
  // ★ 把解析结果写回配置：`soul_self` 工具与自我层注入**共用同一份路径**。
  //   不这么做，那个工具第一次被调就回 UNCONFIGURED（三项判据一条都没跑），
  //   而界面看起来像「自我层没问题」—— 两件事必须分开。
  if (resolvedSelf) {
    if (!config.self) config.self = {};
    if (!config.self.file) config.self.file = resolvedSelf;
  }
  loop.__selfLayer = createSelfLayer({ selfPath: resolvedSelf, log: (m) => { if (!config.quiet) console.log('  [self] ' + m); } });
  if (!config.quiet) console.log('  [self] 自我层已接入：' + (resolvedSelf || '（没有找到 SELF.md —— 会明确报「文件不在」）'));
} catch (err) {
  // 自我层建不起来**绝不能**影响主流程：没有它，程序照样跑，只是少了那一段注入。
  if (!config.quiet) console.log('  [self] 自我层没接上：' + String((err && err.message) || err).slice(0, 160));
}

// —— 器官：换气（huanqi）——
// ★ 这不是复制粘贴：它挂在 loop 的观察点上，用新运行时自己的流做判定。
const huanqiByRound = new Map();
const MAX_HUANQI_SESSIONS = 256;
function touchHuanqiSession(sid, detector) {
  if (huanqiByRound.has(sid)) huanqiByRound.delete(sid);
  huanqiByRound.set(sid, detector);
  while (huanqiByRound.size > MAX_HUANQI_SESSIONS) {
    const oldest = huanqiByRound.keys().next().value;
    if (oldest === undefined) break;
    huanqiByRound.delete(oldest);
  }
}
// ★★ 2026-11-10（三项死读数修复之一）：**把判定表挂到 loop 上**。
//   在这之前，server.mjs 的 /api/organs 读 `loop.__huanqiByRound`，而全库没有一处给它赋值 ——
//   于是那张卡永远读到空表、再取一个不存在的字段，界面上长期写着「0 / 3」。
//   这里只交出**引用**：不改判定、不改熔断、不新增写者；读的人拿到的就是器官正在用的那一份。
//   ★ 字段名 `__huanqiByRound` 是对外契约（server.mjs / status-data.mjs 都按它读），改它要三处一起改。
loop.__huanqiByRound = huanqiByRound;
loop.organs.push({
  name: 'huanqi',
  beforeCall: (obs) => {
    const hqCfg = (config.organs && config.organs.huanqi) || {};
    if (hqCfg.enabled === false) return;
    if (!huanqiByRound.has(obs.sessionId)) {
      touchHuanqiSession(obs.sessionId, new HuanqiDetector({
        stallThreshold: Number(hqCfg.stallThreshold) || 3,
        containmentMin: Number.isFinite(Number(hqCfg.containmentMin)) ? Number(hqCfg.containmentMin) : 0.85,
      }));
    } else {
      touchHuanqiSession(obs.sessionId, huanqiByRound.get(obs.sessionId));
    }
  },
  afterCall: (obs) => {
    const hqCfg = (config.organs && config.organs.huanqi) || {};
    if (hqCfg.enabled === false) return undefined;
    const d = huanqiByRound.get(obs.sessionId);
    if (!d) return undefined;
    const v = d.observe({ hasOutput: obs.hasOutput, reasoning: obs.reasoning });
    obs.huanqi = v;
    if (d.shouldBreak()) {
      d.reset();
      return { breakTurn: true, reason: '连续 ' + v.consecutive + ' 次没产出（' + v.reason + '）' };
    }
    return undefined;
  },
  // ★ 回合要「自然结束」时再看一眼：这一轮真的是完成，还是废轮？
  endTurn: (obs) => {
    const hqCfg = (config.organs && config.organs.huanqi) || {};
    if (hqCfg.enabled === false) return undefined;
    const d = huanqiByRound.get(obs.sessionId);
    const v = obs.huanqi;
    if (!v || !v.stalled) return undefined;
    return { voidTurn: true, reason: v.reason || 'no-output' };
  },
});

// —— 事件层 ——
const bus = new EventBus({ store });
const tickMs = Number(process.env.AGENT_SOUL_TICK_MS) || (config.events && config.events.intervalMs) || 60000;
const sched = new Scheduler({ bus, intervalMs: tickMs });

// ★ 一条真实规则：会话静默太久就记一条事件。
//   这是「自己注意到时间过去了」的最小形态 —— 不是闹钟，是每隔一会儿看一眼。
const silenceMs = (config.events && config.events.silenceMs) || 15 * 60 * 1000;
sched.rule({
  name: 'silence',
  every: silenceMs / 2,
  check: ({ session }) => {
    if (!session) return null;
    const s = store.load(session);
    if (!s || !s.frames.length) return null;
    const last = s.frames[s.frames.length - 1];
    const idle = Date.now() - last.t;
    if (idle < silenceMs) return null;
    return { summary: '会话静默 ' + Math.round(idle / 60000) + ' 分钟（阈值 ' + Math.round(silenceMs / 60000) + '）' };
  },
});

// ★ 另一条：每次 tick 之间，如果帧数变了，说明有活动 —— 记下来（留给以后做「最近在忙什么」）
sched.rule({
  name: 'alive',
  every: 5 * 60 * 1000,
  check: () => ({ summary: '心跳 ' + new Date().toISOString().slice(11, 19) }),
});

// —— 器官：自主循环 ——
// ★ 判据②「能自己动，不是只能被调用」就落在这几行上。
//   老 heartbeat 是「单次检查 + 外部计划任务」，这里改成常驻进程里的一条规则。
const autonomy = new Autonomy(
  store,
  {
    ...(config.autonomy || {}),
    // ★ 必须排除自己 —— 否则「本会话每轮都在写」会永远算成「他刚刚还在」
    ignoreSessions: [].concat(
      (config.autonomy && config.autonomy.ignoreSessions) || [],
      (config.events && config.events.session) ? [config.events.session] : []
    ),
  },
  path.join(config.dataDir, 'autonomy.json')
);

// —— 器官：唤醒台账 ——
// ★ 队列（事件总线）与台账（这个文件）分开写。队列回答「说过什么」，
//   台账回答「走到哪了」—— 两个问题两份文件，两个写者。
// ★ 这个东西叫 Ledger，但它**不是《墨》** —— 它是**唤醒台账**：
//   find / ingest / markWoken / decide / views，管「有人找主导 → 叫醒 → 判定」。
//   它没有 list({type}) / stats()，所以谁拿它当《墨》用，页面会一片空白**且不报错**。
//   《墨》在 dataDir/ledger.jsonl 或 soul.root/02-墨.jsonl，由 LedgerBase 读 ——
//   名字撞了，这里点名说清，免得下一个人又踩。
const ledger = new Ledger(path.join(config.dataDir, 'ledger.json'));

// ★ 把总线上「找人」类的事件收进台账，然后叫醒
bus.on('rule:silence', (payload) => {
  // ★ 2026-11-10 第三轮（独立验收 P2：台账是**落盘**的自由文本写入点）：
  //   summary 不是常量 —— 自主规则里带着 rec.title（rec.title 来自上游调用方），
  //   它经这里进台账、再被 soul_waker / 状态页读出去。以前两处都原样写，
  //   于是一条 {"key":{"inner":"…"}} 能被"截断"后原封不动存进磁盘。
  //   现在 key 与 title 都先过 redactBody（与 HTTP / MCP 出口同一份实现）。
  const summary = redactBody(String(payload.summary || '会话静默'));
  const key = redactBody(String(payload.t || Date.now()) + '|' + summary.slice(0, 60));
  ledger.ingest({ key, t: payload.t || new Date().toISOString(), title: summary.slice(0, 200), from: 'event-bus', tier: 'watch' });
});

// —— 自主投递（2026-11-10 D 切片）——
//
// ★ 旧规矩在这里被删掉了（逐条对应审计结论）：
//   · 不再 loop.turn(sid) 自己跑 —— 没有宿主就不动，不自跑；
//   · 不再 autonomySessionId() 新建「autonomy」容器 —— 目标只有 config.autonomy.targetSession；
//   · 不再「hub.exec resolve 就 recordRun」—— 回执 delivered===true 且 target 匹配才算投到；
//   · 不再把自主日志 append 进任何会话 —— 那会改那个会话的 mtime，而 mtime 曾是静默判据。
//
// ★ 规则本身晚一点注册（在 control hub 建好之后）：sched.start 只起定时器，
//   规则表是 tick 时才读的，所以顺序不是问题，**没有 hub 才是问题**。

const mainSession = (config.events && config.events.session) || null;
sched.start({ session: mainSession });

// ★ 启动时不再在这里同步建索引（2026-11-10）。
//
// 原来这三行是： store.buildIndex(); store.saveIndexCache();
// 它跑在 **server.listen 之前** —— 也就是说进程起来之后还有 3–40 秒**连端口都没监听**。
// 用户这时候关窗，壳的 POST /api/shutdown 拿到的是 ECONNREFUSED（或者更糟：
// 端口通了但事件循环被同步建库占着），等 10 秒 → 强杀 → 索引缓存没写 → 下次还慢。
//
// 同一件事 warmup 里已经做了一遍（src/web/server.mjs 的 server.warmup：
// 分片建索引 + 存缓存，跑在 listen 回调里、启动日志之后）。所以这里不再重复做，
// 「/api/overview 的 cacheMB 恒为 0」由 warmup 那一步保证 —— 而且现在它是让出事件循环的，
// 期间端口一直能应答。
//
// 谁先要索引谁负责建：/api/overview 与 status-data 里都有「没建就建一次」的懒建兜底。

// ★ 控制通道（2026-11-07）：v4 主动推指令给宿主的唯一出口。
//   onState 是「检测宿主上下文污染」的数据入口 —— 宿主每轮上报水位、回合、输出量。
// ★ 器官：思考退化（2026-11-07）。判据在 organs/degradation.mjs 里，这里只接线。
//   为什么是器官而不是 hub 的一部分：hub 认识「谁连上来了、谁会什么」，
//   **器官认识「这意味着什么」** —— 两件事不该住在一个类里。
const degradation = new DegradationTracker({
  log: (m) => { if (!config.quiet) console.log('  [退化] ' + m); },
  ...((config.organs && config.organs.degradation) || {}),
});

const control = new ControlHub({
  log: (m) => { if (!config.quiet) console.log('  [控制] ' + m); },
  onState: (rec, st) => {
    // rec.lastState 留着原样（面板/调试仍要看到宿主报什么）；
    // 判断交给器官 —— 它不执行任何动作，只给读数与观察。
    rec.lastState = st;
    try { degradation.observe(rec.id, rec.host, st); }
    catch (e) { /* 判断失败不许把控制通道带下去（hub.broadcast 同一条规矩） */ }
    try {
      if (st && st.sessionId && globalThis.__hmmActiveDispatcher && typeof globalThis.__hmmActiveDispatcher.touchHostSession === 'function') {
        globalThis.__hmmActiveDispatcher.touchHostSession(rec.host, st.sessionId, {
          workspace: st.workspace || (rec.meta && rec.meta.workspace) || '',
          title: st.sessionTitle || null,
        });
      }
    } catch { /* HMM 窗口登记失败不许影响控制通道 */ }
  },
});

// ★ 2026-11-12：会话调度器。web 的 /api/session 和事件层的投递器共用这一个。
//   ★ 不投递、不自己造会话、没有定时器 —— 它只是把「发给谁、发什么」翻译成控制通道上的 exec。
//   ★ 它自己带计数（counts / noHost / lastOutcome），所以**只能建一次**：
//     建两处就是两套读数，面板上「投了几次」会永远对不上。
const sessionDispatch = createSessionDispatch({
  hub: control,
  log: (m) => { if (!config.quiet) console.log('  ' + m); },
});

// ── 事件接入（2026-11-10 · Aurabot 只读事件 → core 事件账）──────────────
//
// ★ 这是本文件里唯一的「接入副作用」出口（别的模块 import 时不产生任何副作用）：
//   · 默认 mode=off —— 不连、不收、**不建事件目录**；
//   · AGENT_SOUL_READONLY=1 时即使 enabled 也不 start（连目录都不创建）；
//   · 账落 <dataDir>/events，manifest 登记 core 为唯一写者（security/write-manifest.mjs）。
//
// ★ 为什么放在 core 里而不是再开一个 runner：单实例 + 现成的 shutdown。
//   另起一个进程写同一份账 = 两个写者、没人负责退出 —— 那正是原型被验收判 FAIL 的点。
// ★ 2026-11-11：出站口（与 ingress 对称，但**总是创建**）。
//   为什么不按 mode=off 跳过创建：那样 /api/outbox 只能说「没创建」，
//   而「没创建」「缺 baseUrl」「缺 token」「已就绪」是四种不同状态 —— 面板要能分开。
//   创建对象本身零副作用：不发消息、不连网、不建目录；send() 才会碰网络。
// ★ 2026-12-04：启动期只读加载 OneBot 凭据至内存环境变量（仅读 config.events.*.onebot.configPath 或 SNOW_CFG，绝不落明文）
try {
  const _hyd = hydrateOneBotTokenFromConfig(config, process.env);
  if (_hyd && _hyd.hydrated && !config.quiet) {
    console.log('  [events] 已从 OneBot 配置只读加载鉴权凭据至内存环境变量 ' + _hyd.tokenEnv);
  }
} catch {}
const _egress = (config.events && config.events.egress) || {};
const _egressOb = _egress.onebot || {};
function buildOutboxFromConfig() {
  const eg = (config.events && config.events.egress) || {};
  const egOb = eg.onebot || {};
  return createOutbox({
    // ★★★ 2026-11-24：**模式也传进去** —— 出站口自己就先挡一道，与「有没有 httpUrl」无关。
    mode: eg.mode,
    baseUrl: egOb.httpUrl || '',
    tokenEnv: egOb.tokenEnv || '',
    timeoutMs: egOb.timeoutMs,
    dedupeTtlMs: egOb.dedupeTtlMs,
    env: process.env,
    log: (m) => { if (!config.quiet) console.log('  ' + m); },
  });
}
let outbox = buildOutboxFromConfig();
let eventsOutbox = selectOutbox(_egress.mode, outbox);
try { syncQqRuntimeFromConfig(config, process.env); } catch {}
if (!eventsOutbox) {
  console.log('  事件层不接出站口（events.egress.mode=' + String(_egress.mode || 'off')
    + '）：她的回复只投不回 —— 不建 responder，也不回落 OneBot client');
}

/* ★★★ 2026-11-14（第 14 代）：**「审核通过 → 转给 lead」这一步原来没有落点。**
 *
 * 事件层的design（开发者定的）是：
 *   分身 report_to_lead → 事件队列 → 宪章闸门（v4 内嵌 LLM 审）→ **通过 → 投给 lead**
 * 而代码里：charter 回调只返回 verdict，投递那一步交给了 events 内部的 deliverer ——
 * 但 deliverer 投的是 `ask.chatId` 对应的会话（她自己的群会话），**根本不是 lead**。
 *
 * 实测（2026-11-14 03:05 / 03:15 两次）：envelope 有、event 有、闸门跑过，
 * 而 lead 这边一条都没收到。两条上报就死在这个缺口上。
 *
 * 这里补上真正的出口：解析当前 lead（leadTarget，读《墨》最后一条 lead），
 * 再用控制通道的 agent/followup 把正文投进去。
 * ★ 只投 pass / ask / unchecked —— block 走 onBlocked（写回执给她），不叫醒 lead。
 * ★ 失败不抛：上报链不能因为 lead 不在就把事件层搞崩，但**必须留痕**。
 */
const aurabotEnabled = !(config.aurabot && config.aurabot.enabled === false);
const aurabotCoordinator = createRustAurabotCoordinator({
  config,
  kernel,
  getOutbox: () => outbox,
  getEgressMode: () => (config.events && config.events.egress && config.events.egress.mode) || 'off',
  managedPreflight,
  readonly: () => readonlyEnabled(),
});
const getAurabotStatusSnapshot = () => aurabotCoordinator.getStatus();

async function deliverToLead ({ rec, verdict, why }) {
  const tag = '  [上报] '
  try {
    const tgt = (globalThis.__leadTarget && typeof globalThis.__leadTarget.current === 'function')
      ? await globalThis.__leadTarget.current()
      : null
    const sid = tgt && tgt.ok ? String(tgt.sessionId || '').trim() : ''
    if (!sid) {
      console.log(tag + '没有解析到当前 lead，这条没投出去' + (tgt && tgt.why ? '：' + String(tgt.why).slice(0, 120) : ''))
      return { ok: false, code: 'NO_LEAD' }
    }
    const peers = (control && typeof control.whoHas === 'function') ? (control.whoHas('agent') || []) : []
    if (!peers.length) { console.log(tag + '没有宿主声明 agent 能力，投不出去'); return { ok: false, code: 'NO_HOST' } }
    const text = [
      '【分身上报 · ' + String(rec.tier || 'decide') + '】来源 ' + String(rec.chatId || '?'),
      '审核结论：' + String(verdict) + (why ? '（' + String(why).slice(0, 140) + '）' : ''),
      '',
      String(rec.title || '').trim(),
      String(rec.facts || '').trim(),
      rec.why ? ('为什么要叫你：' + String(rec.why).trim()) : '',
    ].filter((x) => String(x || '').trim()).join('\n')
    const r = await control.exec(peers[0].id, 'agent', 'followup', { sessionId: sid, content: [{ type: 'text', text }] }, 20000)
    console.log(tag + '已投给 lead ' + sid.slice(-8) + '（' + verdict + '）delivered=' + Boolean(r && r.delivered))
    return { ok: true, sessionId: sid, receipt: r }
  } catch (e) {
    console.log(tag + '投给 lead 失败：' + String((e && e.message) || e))
    return { ok: false, code: 'THREW', message: String((e && e.message) || e) }
  }
}

function buildEventsIngress() {
  return createEventsIngress({
  config,
  env: process.env,
  presenceLeaseManager,
  // ★★ 2026-11-13（架构收敛）：把控制通道交给 events —— 回复读取要能走 bridge。
  //   useBridgeSessions=false 时它不被使用，但传进去没有副作用。
  control,
  log: (m) => { if (!config.quiet) console.log('  ' + m); },
  transport: makeWsTransport({ log: (m) => { if (!config.quiet) console.log('  ' + m); } }),
  onAurabotEvent: null,
  // QQ social replies belong to Pure-Rust AuraBot when ready; if explicitly disabled or kernel unavailable, unblock delivery dynamically.
  wakeDeliveryBlockedReason: () => (
    aurabotCoordinator.isReady()
      ? 'QQ社交回复由Aurabot处理；leadRelay的跨会话宪章链独立运行'
      : ''
  ),
  // ★ 2026-11-12：事件 → 唤醒的出口。事件算出来之后，靠它把话送进会话。
  //   关着的时候整条投递路径一次都不进（deliver 自己判 enabled）。
  dispatch: sessionDispatch,
  // ★★ 2026-11-12：出站口也传进去 —— 投递成功之后，会话的回复靠它发回 QQ。
  //   不传就是「只投不回」：话送进会话了，但群里一个字都看不到。
  //   ★★★ 2026-11-24：传的是**选出来的**那一份（见上面 eventsOutbox）——
  //     events.egress.mode 不是 onebot-http 时它是 null，于是 responder 根本不会建。
  outbox: eventsOutbox,
  // ★★★ 2026-11-13（第 14 代）：**事件层的宪章闸门** —— 开发者定的核心机制：
  //   aurabot 提执行申请 → soul 内嵌 LLM 审是否合宪 → 通过才转给 lead（我）。
  //   ★ 三条定死的规矩：
  //     ① 判不了 = unchecked，**绝不当 pass** —— 宁可多叫醒一次，不可静默放行；
  //     ② block 的申请**不丢**：写 30-状态/回执.jsonl（她下一轮读得到，带理由）；
  //     ③ 闸门自身抛错不许让队列卡死（ingress 那边已保证 block 时游标仍前移）。
  charter: async ({ rec }) => {
    const text = [rec && rec.title, rec && rec.facts, rec && rec.why]
      .filter((x) => x != null && String(x).trim()).join('\n\n');
    if (!text.trim()) return { verdict: 'unchecked', why: '申请没有正文，无从审' };
    try {
      const r = await check({ text, from: 'lead-relay', role: 'organ' }, { llm });
      const v = r && r.verdict;
      const why = String((r && r.why) || '').slice(0, 200);
      if (v !== 'pass' && v !== 'ask' && v !== 'block') {
        // 判不了 = unchecked：**不当 pass，也不当 block** —— 仍然投给 lead（宁可多叫醒一次，不可静默放行）
        void deliverToLead({ rec, verdict: 'unchecked', why: why || 'guard 没有给出可用结论' })
        return { verdict: 'unchecked', why: why || 'guard 没有给出可用结论' }
      }
      // ★ 通过（pass / ask）→ 真的投给 lead；block 走 onBlocked，不叫醒
      if (v === 'pass' || v === 'ask') void deliverToLead({ rec, verdict: v, why })
      return { verdict: v, why };
    } catch (e) {
      return { verdict: 'unchecked', why: 'guard 报错：' + String((e && e.message) || e).slice(0, 120) };
    }
  },
  onBlocked: (entry) => {
    const root = config.__managedTemp ? config.statusDir : devPathOr('soulRoot', '');
    const dir = root + '/30-状态';
    try {
      fs.mkdirSync(dir, { recursive: true });
      fs.appendFileSync(dir + '/回执.jsonl', JSON.stringify(entry) + '\n', 'utf8');
    } catch (e) {
      // ★ 回执写不进去不影响决策（ingress 会留一行 BLOCK_RECEIPT_FAILED）
      if (!config.quiet) console.log('  [charter] 回执写失败：' + String((e && e.message) || e));
    }
  },
  });
}
let eventsIngress = buildEventsIngress();

function reloadOutboxForQqConnect() {
  try { if (outbox && typeof outbox.close === 'function') outbox.close(); } catch {}
  outbox = buildOutboxFromConfig();
  const egMode = (config.events && config.events.egress && config.events.egress.mode) || 'off';
  eventsOutbox = selectOutbox(egMode, outbox);
  try { syncQqRuntimeFromConfig(config, process.env); } catch {}
  return outbox;
}

function reloadEventsIngressForQqConnect() {
  try { if (eventsIngress && typeof eventsIngress.stop === 'function') eventsIngress.stop('qq-connect-reload', { finalSnapshot: false }); } catch {}
  eventsIngress = buildEventsIngress();
  try { eventsIngress.start(); } catch {}
  return eventsIngress;
}

// —— 自主投递规则（接线，判据在 organs/autonomy-host.mjs）——
//
// ★★ 四条不许回退的判据：
//   ① 目标只有一个来源：autonomy.config.targetSession。**留空 = 跟随《墨》当前 lead（动态）**；
//      填了 = 固定覆盖；解析不出（心跳不可用 / 没主导 / 缺 id / 歧义）= UNKNOWN，不下发，
//      **绝不建 autonomy 容器**；
//   ② 静默真值来自宿主按 session 上报的 state（hub.snapshot().state.sessionId / atMs），
//      **而且要按①解析出的那个 id 去问**。拿不到 = UNKNOWN = 不动；
//   ③ 只有回执 delivered===true 且 target 与①的 id 逐字相等，才 recordRun / markWoken；
//   ④ enabled=false / pushToHost=false 都不动（没有自跑退路）。
const leadTarget = createLeadTargetResolver({
  config,
  metaStore: leadMetaStore,
  fallbackLogFile: path.join(config.dataDir, 'lead-target-degrade.jsonl'),
  // ★ 2026-11-11：账本兜底的两样 ——— 能列会话 + 知道账本在哪。
  //   两样都给不齐就**不兜底**（宁可 UNKNOWN，也不要拿一个猜出来的 id 去投递）。
  // ★ 2026-11-13 修：原来直接给 `store.list()` —— 它的 `id` 来自会话文件首行，
  //   而 leadFromLedger 要拿它去匹配《墨》里的**8 位署名**（如 cfa54217）。
  //   两者对不上，账本兜底就永远接不了手（模拟心跳死亡时暴露的）。
  //   → 多给一个 `dir` 字段（会话目录名，含完整 id），匹配时两条路都试。
  // ★★ 2026-11-13 修（第二次）：**直接读目录名**，不走 store.list()。
  //
  //   为什么要这样：账本里存的是 8 位署名（cfa54217），而 leadFromLedger 拿它
  //   去 `s.id.indexOf(short) >= 0`。`store.list()` 的 id 来自会话文件首行 ——
  //   多一层转述就多一处对不上的可能。目录名（session-cfa54217-...）本身就是
  //   **宿主回执里用的那个 id**，是最直接的答案。
  //
  //   ★ 这件事的判据来自 2026-11-12 那条：**「我这边对了」≠「对面认了」**。
  //     账本兜底单独测能成（给它 {id:目录名}），接进真链路就不成 ——
  //     说明中间那一层（store.list 的 id）和测试假设不一样。
  sessionsProvider: () => {
    try {
      const root = path.join(config.dataDir || 'data', 'sessions');
      return scanSessionsDirForLead(root);
    } catch { return []; }
  },
  // ★★★ 2026-11-13 修：这里是**唯一**没走 devFileOr 的硬编码（别处 2026-11-10 都改过了）。
  //   后果：分发版装到新用户机上，ledgerFile 指向 '<SoulWorkspace>/02-墨.jsonl' ——
  //   一个**不存在的路径** → leadFromLedger 回「账本读不到」→ 自主永远 fail-closed。
  //   ★ 它不崩，所以没人发现 —— 但那个用户**永远没有自主**，而自主是 v4 的一半。
  //   现在：配了就用配的；没配就只在开发路径**真的存在**时用它；否则留空（= 没有账本）。
  //   ★ 用 devPathOr('soulRoot', '') —— 那个 key 指向 <SoulWorkspace>（**目录**），
  //     目录真的存在才拼出 02-墨.jsonl；不存在就是 ''（= 没有账本，自主 fail-closed 但不再指空）。
  ledgerFile: (config.integrations && config.integrations.ledgerFile)
    || (config.__managedTemp ? '' : (devPathOr('soulRoot', '') ? devPathOr('soulRoot', '') + '/02-墨.jsonl' : '')),
  log: (m) => { if (!config.quiet) console.log('  [目标] ' + m); },
  // ★★★ 2026-11-13（开发者定）：心跳地址直接从宿主上报的 hello.meta 里取。
  //   不再依赖 dsh-origin.txt / 启动日志 —— 那两样都是「别人记的」，端口一变就过期。
  //   bridge 就住在 DSH 进程里，它报的是自己，永不过期。
  hostOriginOf: () => {
    try { return control.hostOrigin(); } catch { return null; }
  },
});
// ★ 2026-11-11：把**同一个**解析器交出去给状态台（水位卡要回答「本会话是哪一条」）。
//   理由与上面 cleanup 那条一字不差：lead 只有一个真源；第二套实现（读账本 8 位签名）
//   在交接后会各说各话 —— 而交接恰恰是它最该准的时候。
globalThis.__leadTarget = leadTarget;
autonomy.leadTargetProvider = (nowMs) => leadTarget.current(nowMs);
// ★ 活跃真值的第二个参数 = **这一次 tick 解析好的目标**（Autonomy.check 传下来）。
//   不传就用配置 —— 那会在「动态跟随」时把 A 的活跃时间拿去给 B 判静默。
// ★★ 2026-11-12（开发者指出）：**lead 还在活跃时，心跳计时必须暂停。**
//
//   原来的判据是「宿主最后一次上报 state 距今多久」。问题是：
//   **我连续跑一个长回合时，宿主不会一直推新 state** —— 于是 minutes 一路涨，
//   超过 15 分钟就触发自主；可我还在忙，那条消息只能进队列干等。
//   **计时器把我的「正在干活」当成了「人不在」。**
//
//   修法：再叠一个判据 —— **目标会话的 frames.jsonl 还在被写 = 我还在跑**。
//   ★ 为什么这个比 state 准：回合每写一帧就 touch 一次文件，mtime 就是「此刻」；
//     而 state 是宿主按它自己的节奏推的，长回合中间的空白它不知道。
//   ★ 取两者**更小**的那个：任一判据说「刚还在动」，就不该判静默。
//   ★ 只在能读到文件时覆盖；读不到（路径不对 / 权限）就保留 state 的判断，不硬改。
const fileActivityMinutes = (sessionId, nowMs) => {
  try {
    if (!sessionId) return null;
    const fp = path.join(store.dir(String(sessionId)), 'frames.jsonl');
    const st = fs.statSync(fp);
    return Math.max(0, (nowMs - st.mtimeMs) / 60000);
  } catch { return null; }
};
autonomy.hostActivityProvider = (nowMs, tgt) => {
  const nowMsSafe = Number.isFinite(nowMs) ? nowMs : Date.now();
  const ha = pickHostActivity(
    control.snapshot(),
    tgt && tgt.ok === true ? tgt.sessionId : null,
    nowMsSafe,
    // ★ 2026-11-11：兜底开关（默认关）。理由见 autonomy-host.mjs 里那段注释 ——
    //   bridge 的 state 帧缺 sessionId，正解是补它；这里只是让「不补也能跑」成为可选项。
    { allowSessionless: !!(config.autonomy && config.autonomy.acceptSessionlessState) }
  );
  if (!ha || ha.ok !== true) return ha;
  const fileMin = fileActivityMinutes(tgt && tgt.ok === true ? tgt.sessionId : null, nowMsSafe);
  if (fileMin == null) return ha;
  if (fileMin < ha.minutes) {
    return {
      ...ha,
      minutes: fileMin,
      lastActivityAt: new Date(nowMsSafe - fileMin * 60000).toISOString(),
      byFileActivity: true,
    };
  }
  return ha;
};
const hostAutonomy = createHostAutonomy({
  autonomy,
  ledger,
  control,
  log: (m) => { if (!config.quiet) console.log('  [自主] ' + m); },
});

// —— 器官：定点清理（2026-11-10 · E 切片）——
//
// ★ 它**只调宿主**的 pruner/targeted-cleanup。没有宿主、能力是桩、回执对不上、超时 ——
//   一律 ok:false 并落一条失败回执。**没有内部退路**：这个模块连 loop / compaction 都没 import，
//   所以「推不动就自己压一段再记成功」这条路在结构上不存在（见 organs/cleanup.mjs 头注释）。
// ★ 回执落在 <dataDir>/cleanup-receipts.json；隔离实例自然落在隔离根，生产 data 一个字不动。
// ★★ 2026-11-11：**同一个** leadTarget 实例交给清理 —— 不是另建一个。
//   两个实例会各自缓存一份「上次解析到的 lead」，交接时正好会各说各话；
//   而清理的目标与自主的目标本来就是同一个问题（「现在是哪个主脑」），答案只该有一处。
//   ★ 清理侧调 refresh()（现读一次），不调 current()（读缓存）：清理是人点的一次动作，
//     不能拿「上一次 tick 时的 lead」当这一次的目标。
const cleanup = createTargetedCleanup({
  control,
  autonomy,
  leadTarget,
  dataDir: config.dataDir,
  log: (m) => { if (!config.quiet) console.log('  [清理] ' + m); },
});
globalThis.__targetedCleanup = cleanup;

// ★★★ 2026-11-13：**换气的干预通道**（开发者：「过了预警机制的红线，换气就要开始干预，
//   调用 soul 内嵌的 LLM 去检测宿主会话的上下文，并做精准修复。
//   **而不是等到极端场景，触发了截断熔断才做。**」）
//
//   链路：DeclWindow 判到 intervene 档 → 这里取上下文 → analyzeContext 找 ranges
//         → cleanup（宿主的 targeted-cleanup）只裁那几个 seq。
//
//   ★ cleanup 失败时**如实回报**（organs/cleanup.mjs 的判据：没有宿主回执就不算成功）。
//   ★ 挂到 loop 上，由它在那一步之后异步调 —— 诊断要一次 LLM 调用，不能阻塞主循环。
const dshHuanqiIntervene = async ({ sessionId, dryRun }) => {
  const { intervene } = await import('./agent/huanqi-intervene.mjs');
  return intervene({
    sessionId,
    store,
    llm,
    purge: async ({ sessionId: sid, startSeq, endSeq, reason }) => {
      if (dryRun) return { ok: true, dryRun: true, note: 'dryRun：只诊断，没有真的清' }
      const seq = Number(startSeq)
      if (!Number.isFinite(seq)) return { ok: false, error: '没有可用的 seq' }
      const out = await sessionDispatch.purge({
        sessionId: sid,
        items: [{ seq, reason: String(reason || '换气干预').slice(0, 80) }],
      })
      if (out && out.ok) {
        try {
          const { markPurgedFromReceipt } = await import('./adapters/context-http.mjs')
          const mk = markPurgedFromReceipt(sid, out)
          if (mk.skipped) console.log('  [换气干预] ' + mk.skipped + ' 条回执没有可用 seq，没记（不猜）')
        } catch (e) {
          console.log('  [换气干预] 已清的 seq 没记上：' + String((e && e.message) || e).slice(0, 120))
        }
      }
      return out
    },
    log: (m) => { if (!config.quiet) console.log('  [换气干预] ' + m); },
  });
};
// ★ 换气双栖自愈：DSH 外部宿主会话走 bridge context/purge；v4 内嵌 Harness 会话原地检查点压缩自愈！
loop.huanqiIntervene = createAmphibiousHuanqiIntervener({
  store,
  harnessRuntime,
  dshIntervene: dshHuanqiIntervene,
  defaultKeepTailFrames: (config.context && config.context.keepTailFrames) || 12,
  log: (m) => { if (!config.quiet) console.log('  ' + m); },
});
// ★ 把干预接给 HTTP 入口（/api/huanqi/intervene）
setIntervener(loop.huanqiIntervene);
// ★ 2026-11-13：把宿主扫描接给自动巡视（/api/huanqi/auto，心跳调它）。
//   开发者：「换气以条件触发为主，省性能；定时触发集成进心跳」。
// ★★★ 2026-11-13（开发者定，架构收敛）：扫描器按开关走 bridge。
//   useBridgeSessions=true → 走 bridge（v4 不开 DSH 目录）；false → 旧的文件直读。
//   ★ 为什么要有开关而不是直接切：bridge 的 sessions 能力要等**下一次 DSH 重启**才上线；
//     现在就切，换气诊断会整条挂掉（扫描器抛错 → autoHuanqi 回 ok:false）。
//   ★ 切换判据（一条就能验）：/api/organs 的换气诊断里 scanned > 0 且 viaBridge=true。
if (config.integrations && config.integrations.useBridgeSessions === true) {
  setHostScanner(async (args) => scanActiveHostSessionsViaBridge(control, args));
  if (!config.quiet) console.log('  [换气] 扫描器：bridge（v4 不读 DSH 目录）');
} else {
  setHostScanner(scanActiveHostSessions);
  if (!config.quiet) console.log('  [换气] 扫描器：文件直读（bridge 模式未启用）');
}
// ★ 已清 seq 的记录文件（放 dataDir 里，跟其它状态文件一起）
try {
  const path = await import('node:path');
  setPurgedFile(path.join(config.dataDir || 'data', 'huanqi-purged.json'));
  // ★ 2026-11-18：巡视运行记录（只追加 jsonl）。为了让「没到档所以没动」有据可查 ——
  //   在这之前那句话只活在 console 里，进程一重启就没了。
  setHuanqiRunsFile(path.join(config.dataDir || 'data', 'huanqi-runs.jsonl'));
  // ★ 2026-11-18：上下文成分视图要读 frames.jsonl
  setSessionsDir(path.join(config.dataDir || 'data', 'sessions'));
} catch (e) { if (!config.quiet) console.log('  [换气] 记录文件没接上：' + String((e && e.message) || e)); }

// —— 器官：回声哨兵（2026-11-10 · F 切片）——
//
// ★ 结果落 <dataDir>/echo-sentinel.json；状态台只读那份文件，不在渲染时跑体检。
// ★ 不注册定时器：启动探一次、读接口发现过期再探一次、显式 ?refresh=1 —— 三处触发，没有倒计时。
const echoSentinel = createEchoSentinel({
  dataDir: config.dataDir,
  doctorPath: (config.integrations && config.integrations.echoDoctorPath) || '',
  nodePath: process.execPath,
  timeoutMs: (config.integrations && config.integrations.echoProbeTimeoutMs) || undefined,
  ttlMs: (config.integrations && config.integrations.echoProbeTtlMs) || undefined,
  log: (m) => { if (!config.quiet) console.log('  [哨兵] ' + m); },
});

let autonomousBusy = false;
sched.rule({
  name: 'autonomy',
  every: 60 * 1000,
  check: async () => {
    if (autonomousBusy) return null;
    autonomousBusy = true;
    try {
      // ★★ 2026-11-11：动态目标**先解析、再判定** —— 同一次 tick 从头到尾只用一个 id。
      //   refreshIfNeeded 只在「开着 + 推宿主 + 没固定指定」时才真的发请求；
      //   其它情况一次网络请求都不发（不动的时候不许有副作用）。
      //   ★ 这**不是**第二套倒计时：读的是 dsh-soul-heartbeat 自己的 /heartbeat/auto，
      //     节拍仍是本规则这 60 秒一下，只是每个节拍先问一句「现在的主导是谁」。
      await leadTarget.refreshIfNeeded(autonomy.config);
      await hostAutonomy.tick();

      // ★★★ 2026-11-13：换气主动巡视 —— 内部自己按时按，不再等人来调。
      //
      //   起因（这一条是查出来的，不是想出来的）：/api/huanqi/auto 一直只存在于
      //   HTTP 分支里，等 dsh-soul-heartbeat 的心跳来 POST。而心跳插件今晚被禁用了，
      //   于是「换气能力在、触发它的手断了」—— 界面上看不出来，日志里也没有报错。
      //
      //   ★ 为什么放在这里而不是新起一条 sched.rule：autonomy 已经是 60 秒一拍，
      //     而换气要的是「低频扫全部活跃会话」（扫一次几十秒），单独起规则反而更容易
      //     和 autonomy 撞在同一个 tick 上。这里加一道时间闸，30 分钟才真跑一次。
      //   ★ dryRun 默认 true —— 只诊断不动手。要真清，仍走手动 /api/huanqi/auto。
      const hqEnabled = !(config.organs && config.organs.huanqi && config.organs.huanqi.enabled === false);
      const patrolMins = Math.max(5, Math.min(1440, Number(config.organs && config.organs.huanqi && config.organs.huanqi.autoPatrolMinutes) || 30));
      const HUANQI_EVERY = patrolMins * 60 * 1000;
      if (hqEnabled && (!globalThis.__lastHuanqiAutoAt || Date.now() - globalThis.__lastHuanqiAutoAt >= HUANQI_EVERY)) {
        globalThis.__lastHuanqiAutoAt = Date.now();
        try {
          // ★ 2026-11-13：dryRun 传 false —— 但真正的闸在 autoHuanqi 里：
          //   只有 level==='intervene'（红线 0.10）的会话才会真动手，warn 仍然只诊断。
          const hu = await autoHuanqi({ activeMinutes: 120, dryRun: false, log: (m) => { if (!config.quiet) console.log('  ' + m) } });
          if (!config.quiet) {
            const brief = hu && hu.ok
              ? ('扫 ' + hu.scanned + ' · 热 ' + hu.hot + ' · ' + hu.ms + 'ms')
              : ('失败 ' + String((hu && hu.error) || '').slice(0, 80));
            console.log('  [换气/自主] ' + brief);
          }
          globalThis.__lastHuanqiResult = hu;
        } catch (e) {
          if (!config.quiet) console.log('  [换气/自主] 巡视失败（不影响自主）：' + String((e && e.message) || e).slice(0, 100));
        }
      }
    } catch (e) {
      // ★ 投递器自己炸了不许把调度带下去；但要说出来，不许静默。
      if (!config.quiet) console.log('  [自主] tick 失败（不影响服务）：' + (e && e.message));
    } finally {
      autonomousBusy = false;
    }
    // ★★★ 返回 null 是**设计**：sched 会把 truthy 的 summary append 进 events.session 的
    //   frames.jsonl —— 而那会改 mtime。自主的判据要的是「宿主那边有没有人」，
    //   不是「v4 刚往哪个会话写没写」。结果已落 autonomy.json 的 lastAttempt。
    return null;
  },
});

// ★ 2026-11-07：让 MCP 工具（同进程内的另一个模块）能拿到 hub ——
//   它是 soul_ask_host 的唯一出口。**挂在 globalThis 上是权宜**：
//   更干净的做法是让 callTool 通过参数拿到它，但那是接口改动，先不动。
globalThis.__controlHub = control;
// ★ 2026-11-07：notify_lead 要「先入账、再过宪章」，所以把这两个器官也挂出来。
//   ★ 用 globalThis 而不是 import：notify 是闭包，创建时这些还没建好。
globalThis.__ledger = ledger;
// ★ 2026-11-10 第八轮（整合 ③）：面板入口收口到 guard 的 checkPanel()（内部 = check()）。
//   ★ 与 /api/guard、soul_guard 用同一个 LlmClient 实例与同一套 llmConfigured 判据；
//     不再有「面板只跑规则层」这条第二条判据。
//   ★ from='v4-panel' 是内部上下文标记，不是身份认证（外部来源永远不因 role 获得授权）。
globalThis.__guardCheck = (text) => checkPanel(text, {
  llm,
  llmConfigured: Boolean(llm && (typeof llm.ready === 'function' ? llm.ready() : typeof llm.chat === 'function')),
});
// ★ 2026-11-10：llm 一起交出去 —— /api/guard 的模糊层用它（同一个实例，不新建宿主）。
// —— 器官：ECHO 实时增量（阶段 3）——
// ★ 建对象本身零副作用：不起进程、不连库、不建目录。start() 才动。
// ★ dbPath 留空 = <dataDir>/meta.sqlite（与 indexDbPath() 同一个默认，不另立一套）。
const echoLiveCfg = (config.echoLive || {});
// 2026-12-03: 窗口向量矩阵改为默认按需（首次 soul_echo_window_search 时）加载。
// 原因：大库（数十万句窗）下全量校验快照/回库需数十至上百秒并占 ~1GB 常驻内存，
// 无条件开机预热会冻结主事件循环；仅当显式配置 config.echoLive.warmWindowMatrix=true
// 或 AGENT_SOUL_WARM_WINDOW_MATRIX=1（且非 readonly/managed/sync-off）时启用后台预热。
function warmWindowMatrix() {
  const optIn =
    process.env.AGENT_SOUL_WARM_WINDOW_MATRIX === '1' ||
    Boolean(echoLiveCfg && echoLiveCfg.warmWindowMatrix === true);
  if (!optIn || managedPreflight || readonlyEnabled() || syncDisabled()) return;
  setTimeout(() => {
    (async () => {
      try {
        const dbPath = echoLiveCfg.dbPath || indexDbPath(config);
        const { warmEchoWindowMatrix } = await import('./adapters/mcp-tools.mjs');
        const result = await warmEchoWindowMatrix(dbPath);
        if (result) console.log('  [warm] window matrix ready ' + result.rows + ' rows in ' + result.ms + 'ms');
      } catch (e) {
        console.log('  [warm] window matrix warm-up skipped: ' + String((e && e.message) || e).slice(0, 120));
      }
    })();
  }, 12000).unref();
}
warmWindowMatrix();
const echoEmbedderManager = createEchoEmbedderManager({
  dataDir: config.dataDir,
  modelsRoot: (config.memory && config.memory.modelsRoot) || null,
  resolveDbPath: () => echoLiveCfg.dbPath || indexDbPath(config),
});
globalThis.__echoEmbedderManager = echoEmbedderManager;
const echoLive = createEchoLive({
    // 让器官在跑子进程期间把阶段名切成 echo-live —— 否则那一段阻塞会被记成 running。
    setPhase: (name) => { try { if (loopProbe && loopProbe.setPhase) loopProbe.setPhase(name); } catch { /* ignore */ } },
  dataDir: config.dataDir,
  // 2026-11-27 fix: the fallback used to be <dataDir>/meta.sqlite while retrieval
  // resolves through memory.libraryDir. With echoLive.dbPath empty those two point at
  // DIFFERENT files — the three-chain invariant broken exactly as it was in 2026-11-12.
  // One formula: indexDbPath().
  dbPath: echoLiveCfg.dbPath || indexDbPath(config),
  sourceRoot: echoLiveCfg.sourceRoot || '',
  scriptPath: path.join(ROOT, 'tools', 'echo-live-sync.mjs'),
  // ★ 2026-11-20：同步成功且进了新词之后，跟一轮向量补写（否则向量层永远落后于词层）。
  vectorizeScriptPath: path.join(ROOT, 'tools', 'echo-vectorize-production.mjs'),
  // 2026-11-27: second vector layer (sentence windows). Runs after the long-text
  // vector stage so the sharper "which sentence said it" layer never lags behind.
  windowVectorizeScriptPath: path.join(ROOT, 'tools', 'echo-window-vectorize.mjs'),
  embedderManager: echoEmbedderManager,
  modelsRoot: (config.memory && config.memory.modelsRoot) || null,
  intervalSec: echoLiveCfg.intervalSec,
  // ★ 2026-12-02：图记忆库。与主库同目录、独立文件 ——
  //   实测在主库（12 GB 活库，两个常驻写者）上批量写图会一直 database is locked。
  // ★ 2026-12-02 修（死路径）：path.dirname('') === '.' —— 若 dbPath 解析成空串，
  //   图库会静默建到进程 cwd 下（换个启动目录就换一个库，比没有更坏）。
  //   所以这里**先求出一个明确的库路径**，再取它的目录；求不出来就传空串（= 不补图）。
  graphPath: echoLiveCfg.graphPath || (function () {
    const db = echoLiveCfg.dbPath || indexDbPath(config);
    if (!db || typeof db !== 'string' || db.trim() === '') return '';
    const dir = path.dirname(db);
    if (!dir || dir === '.') return '';
    return path.join(dir, 'echo-graph.db');
  })(),
  log: (m) => { if (!config.quiet) console.log('  ' + m); },
});

const managerProofHandler = (req, res, deps) => handleManagerProofRequest(req, res, {
  auth: deps.auth,
  isLoopback: isLoopbackRequest,
  readLockRecord: () => {
    if (!coreLockHandle || coreLockHandle.ok !== true || !coreLockHandle.file) return null;
    try {
      const record = JSON.parse(fs.readFileSync(coreLockHandle.file, 'utf8'));
      if (Number(record.pid) !== process.pid) return null;
      const view = managerIdentityView(record);
      return view.ok ? record : null;
    } catch { return null; }
  },
});
// ECHO is auxiliary. The liveness route reports it as unsampled and never opens
// meta.sqlite; detailed authority reads request one readonly MetaStore snapshot and
// server.mjs closes that snapshot after the response. Keeping this getter lazy avoids
// startup I/O and prevents a persistent readonly connection from overlapping ECHO writes.
// Historical trigger: the first startup-side open blocked for 29.8 seconds on the 7.29 GB DB.
function getEchoStore () {
  const dbPath = indexDbPath(config);
  try {
    // 2026-11-27 fix: this used to hardcode <dataDir>/meta.sqlite, which stopped
    // existing when the library moved to 00-记忆库. Same bug class as the old
    // soul_grep duplicate-formula. One formula, one definition: indexDbPath().
    // 2026-12-03 fix: 仅做毫秒级只读存在校验，避免每次 /api/echo/authority-view 在主线程打开
    // 十余 GB 的 WAL meta.sqlite；真正的只读查询全部交由 echo-status-worker 子线程 + 单飞行缓存完成。
    if (!dbPath || !fs.existsSync(dbPath)) return null;
    fs.accessSync(dbPath, fs.constants.R_OK);
    return {
      echoSourceStatusAsync: () => readEchoSourceStatusNonBlocking(dbPath),
      echoSourceStatus: () => {
        const st = openMetaStore({ path: dbPath, mode: 'readonly' });
        try { return st.echoSourceStatus(); } finally { st.close(); }
      },
      echoOpen: (ptr, opts) => {
        const st = openMetaStore({ path: dbPath, mode: 'readonly' });
        try { return st.echoOpen(ptr, opts); } finally { st.close(); }
      },
      close() {},
    };
  } catch (e) {
    console.error('  [ECHO] meta.sqlite 打不开（索引状态将显示不可用）：' + String((e && e.message) || e).slice(0, 160));
    return null;
  }
}
// 传给 createServer 的是**取用函数**，不是实例 —— 见 server.mjs 的 echoStore 用法。

const indexAutoSync = (managedPreflight || readonlyEnabled()) ? null : createIndexAutoSync({
  root: ROOT,
  config,
  dbPath: indexDbPath(config),
  log: (m) => { if (!config.quiet) console.log('  [索引] ' + m); },
  onDbBuilt: () => {
    try { dropSearchStore(); } catch {}
    try { echoLive && typeof echoLive.reevaluateReady === 'function' && echoLive.reevaluateReady('index-db-built'); } catch {}
  },
});

const isSafeReadonlyOrManaged = managedPreflight || readonlyEnabled();

// ★ v1.4.0 / v1.6.0：跨平台联邦协作总线（Federation Mesh）+ 跨宿主真实会话自愈路由器（SessionRouter）
const federationMesh = createFederationMesh({
  dataDir: isSafeReadonlyOrManaged ? null : config.dataDir,
  control,
  maxHops: Number(config.federation && config.federation.maxHops) || 3,
  harnessesProvider: () => getHarnessesOverview({ controlHub: control, config, port: config.port, host: config.host }),
  localPeersProvider: () => {
    const now = new Date().toISOString();
    const out = [
      {
        id: 'native',
        platform: 'native',
        label: 'AgentSoul Native',
        status: store ? 'online' : 'offline',
        transport: 'local',
        workspace: config && config.workspace ? String(config.workspace) : null,
        capabilities: ['native', 'harness', 'sessionDeliver', 'federation', 'memory', 'echo', 'tools'],
        installed: true,
        lastSeenAt: now,
      },
    ];
    if (aurabotEnabled) {
      out.push({
        id: 'aurabot',
        platform: 'aurabot',
        label: 'Aurabot (QQ · Rust)',
        status: aurabotCoordinator.isReady() ? 'online' : 'standby',
        transport: 'local',
        capabilities: ['qq', 'qqSend', 'events', 'federation'],
        installed: true,
        lastSeenAt: now,
      });
    }
    return out;
  },
  onMessage: (env) => {
    try { bus.emit('federation:message', env).catch(() => {}); } catch {}
  },
  log: (m) => { if (!config.quiet) console.log('  ' + m); },
});
const sessionRouter = createSessionRouter({
  config,
  dataDir: isSafeReadonlyOrManaged ? null : config.dataDir,
  control,
  federationMesh,
  store,
  harnessRuntime,
  loop,
  kernel,
  outboxProvider: () => aurabotCoordinator.getOutbox(),
  aurabotProvider: () => aurabotCoordinator.getService(),
  readonly: () => readonlyEnabled(),
  log: (m) => { if (!config.quiet) console.log('  ' + m); },
});
federationMesh.setSessionRouter(sessionRouter);
globalThis.__federationMesh = federationMesh;
globalThis.__sessionRouter = sessionRouter;

// ★ v1.4.0：微内核热加载插件宿主（一切皆插件：含 DSH 反转外置插件 + 双核互备看护 + 遥测示范）
const dshHarnessPlugin = createDshHarnessPlugin({
  control,
  config,
  mcpHub: mcpClientHub,
  log: (m) => { if (!config.quiet) console.log('  ' + m); },
});
const peerWatchdogPlugin = createPeerWatchdogPlugin({
  dataDir: isSafeReadonlyOrManaged ? null : config.dataDir,
  control,
  config: {
    ...(config.watchdog || {}),
    autoHeal: isSafeReadonlyOrManaged ? false : Boolean(config.watchdog && config.watchdog.autoHeal),
    autoStartTimer: !isSafeReadonlyOrManaged,
  },
  log: (m) => { if (!config.quiet) console.log('  ' + m); },
});
const resolvedUserPluginsDir = isSafeReadonlyOrManaged
  ? null
  : ((config.plugins && config.plugins.userDir)
    ? resolvePath(config.plugins.userDir)
    : (config.dataDir ? path.join(config.dataDir, 'plugins') : null));
// ★ v2.2.5：将 soul-swarm / agent-committee / dejavu 纳入一等原生能力（免手工安装到 dataDir/plugins；
//   若用户目录已有同 id 副本则自动避让，零双实例冲突，且保留全部 /api/p/* 兼容路由）
// ★ v2.6：AGENT_SOUL_READONLY=1（非 managedPreflight）下允许一等仓库插件以 readonly:true 挂载其只读 UI 与只读 GET 接口，
//   彻底避免 /committee 与 /dejavu 在只读模式下 404，同时严禁一切写操作与后台写库。
const isReadonlyOnly = !managedPreflight && readonlyEnabled();
const firstClassRepoPlugins = (!managedPreflight && !(config.plugins && config.plugins.firstClassNative === false))
  ? createFirstClassRepoPluginDescriptors({
      userPluginsDir: resolvedUserPluginsDir,
      readonly: isReadonlyOnly,
    })
  : [];
const builtinPlugins = createBuiltinPluginDescriptors({
  includeTelemetry: true,
  dshHarnessPlugin,
  peerWatchdogPlugin,
  extraPlugins: firstClassRepoPlugins,
});
const pluginHost = createPluginHost({
  dataDir: managedPreflight ? null : config.dataDir,
  readonly: isSafeReadonlyOrManaged,
  userPluginsDir: isSafeReadonlyOrManaged
    ? null
    : ((config.plugins && config.plugins.userDir) ? resolvePath(config.plugins.userDir) : null),
  builtinPlugins,
  tools,
  loop,
  bus,
  config,
  control,
  services: {
    store,
    llm,
    kernel,
    federationMesh,
    harnessRuntime,
    mcpClientHub,
  },
  log: (m) => { if (!config.quiet) console.log('  ' + m); },
});
bindPluginHost(pluginHost);
globalThis.__pluginHost = pluginHost;
loop.__pluginHost = pluginHost;
if (!(config.plugins && config.plugins.enabled === false)) {
  await pluginHost.startAll().catch((e) => {
    console.log('  [插件] 启动异常（不影响核心服务）：' + String((e && e.message) || e).slice(0, 160));
  });
}

// ── HPA 新宿主（A 档影子）：只观测，不接管 /api/p/* 路由 ──
// ★ 通用接线：只依赖 builtinPlugins / pluginHost，不引用任何版本特有变量
//   （v4main 有 firstClassRepoPlugins、dev 没有，所以这里不能碰它）。
// ★ 回退开关：AGENTSOUL_HPA=off 即完全走旧路径；plugins.enabled=false 时同样不建。
// ★ 旧 host 已托管的插件只登记不激活、被停用的整个跳过（见 bootShadowRuntime），
//   否则同一插件会被激活两次，插件页停用后 HPA 那份还在跑。
// ★ 任何异常都只降级、不影响核心服务。
let hpaRuntime = null;
if (!(config.plugins && config.plugins.enabled === false)
  && String(process.env.AGENTSOUL_HPA || '').toLowerCase() !== 'off') {
  try {
    const { bootShadowRuntime } = await import('./kernel/hpa-bootstrap.mjs');
    const shadow = await bootShadowRuntime({
      config,
      pluginHost,
      builtinPlugins,
      logger: (pid, msg) => {
        if (!config.quiet) console.log('  [插件/hpa] ' + (pid || 'host') + ': ' + String(msg).slice(0, 200));
      },
    });
    hpaRuntime = shadow ? shadow.rt : null;
    const hpaLoad = shadow ? shadow.load : { loaded: [], failed: [], skipped: [] };
    if (hpaRuntime) globalThis.__hpaRuntime = hpaRuntime;
    if (!config.quiet && shadow) {
      console.log('  [插件/hpa] 影子运行时（只观测）：'
        + hpaLoad.loaded.map((p) => p.id + '(' + p.state + ')').join(', ')
        + (hpaLoad.skipped.length ? ' | 已停用跳过 ' + hpaLoad.skipped.length : '')
        + (hpaLoad.failed.length ? ' | 装载失败 ' + hpaLoad.failed.length : ''));
      // ★ 失败详情必须打出来，否则「装载失败 N」等于没说
      for (const f of hpaLoad.failed) {
        console.log('  [插件/hpa] ✗ ' + (f.id || '?') + '  ' + (f.code || '') + '  ' + String(f.message || '').slice(0, 200));
      }
    }
  } catch (e) {
    hpaRuntime = null;
    console.log('  [插件/hpa] 启动失败，/api/p 继续走旧路径：' + String((e && e.message) || e).slice(0, 160));
  }
}
if (!isSafeReadonlyOrManaged && config.mcp && Array.isArray(config.mcp.servers) && config.mcp.servers.length) {
  mcpClientHub.connectAll().catch(() => {});
}

const dshTurbo = createDshTurboController({
  kernel,
  config,
  log: (m) => { if (!config.quiet) console.log('  ' + m); },
});
globalThis.__dshTurbo = dshTurbo;
if (!isSafeReadonlyOrManaged && config.dshTurbo && config.dshTurbo.enabled === true && dshTurbo.isAvailable()) {
  dshTurbo.startProxy({
    listenPort: Number(config.dshTurbo.listenPort) || 3081,
    upstreamUrl: config.dshTurbo.upstreamUrl || `http://127.0.0.1:${Number(config.dshTurbo.upstreamPort) || 3080}`,
    soulUrl: `http://127.0.0.1:${config.port}`,
  }).catch(() => {});
}

// ★ v1.5.0：《墨》SQLite 主动记忆服务（mo_ledger 唯一权威真源）+ 图记忆 HMM 会话级临时权重脉冲
const metaDbFile = indexDbPath(config);
const retiredJsonlCandidates = [];
if (config.soul && config.soul.root) retiredJsonlCandidates.push(path.join(config.soul.root, '02-墨.jsonl'));
if (config.ledger && config.ledger.file) retiredJsonlCandidates.push(config.ledger.file);
  if (config.integrations?.ledgerFile) retiredJsonlCandidates.push(config.integrations.ledgerFile);
if (config.dataDir) retiredJsonlCandidates.push(path.join(config.dataDir, 'ledger', '02-墨.jsonl'));

const ledgerEnabled = !(config && config.ledger && config.ledger.enabled === false);
let ledgerService = null;
try {
  if (!ledgerEnabled) {
    if (!config.quiet) console.log('  [墨/SQLite] config.ledger.enabled=false，已按配置停用 LedgerService');
  } else if (metaDbFile && (fs.existsSync(metaDbFile) || !isSafeReadonlyOrManaged)) {
    const dbExistedBefore = fs.existsSync(metaDbFile);
    if (!dbExistedBefore && !isSafeReadonlyOrManaged) {
      fs.mkdirSync(path.dirname(metaDbFile), { recursive: true });
      const initSt = openMetaStore({ path: metaDbFile, mode: 'readwrite', migrateOnOpen: true });
      initSt.close();
    }
    if (fs.existsSync(metaDbFile)) {
      ledgerService = createLedgerService({
        dbPath: metaDbFile,
        retiredJsonlFiles: [...new Set(retiredJsonlCandidates)],
        readonly: isSafeReadonlyOrManaged || Boolean(config.ledger && config.ledger.readonly),
        defaultSessionId: SYSTEM_SEED_SESSION_ID,
      });
      // 新用户首装防空：仅对新建空库（或 < 32MB 小库）且非只读、不存在未迁移非空旧 JSONL 时检查并种首条 container + fact 种子，
      // 避免在启动阶段同步打开十余 GB 老库。
      if (!isSafeReadonlyOrManaged && !ledgerService.readonly) {
        let dbSize = 0;
        try { dbSize = fs.statSync(metaDbFile).size; } catch {}
        if (!dbExistedBefore || dbSize < 32 * 1024 * 1024) {
          const hasPendingLegacy = retiredJsonlCandidates.some((f) => {
            try { return fs.existsSync(f) && fs.statSync(f).size > 0 && !isJsonlRetired(f); } catch { return false; }
          });
          if (!hasPendingLegacy && ledgerService.stats().total === 0) {
            try {
              const seedRes = await ledgerService.ensureFirstInstallSeed({ version: APP_VERSION });
              if (seedRes && seedRes.ok === false) {
                console.warn('  [墨/SQLite] 首装种子写入未完成（不阻塞启动）：' + String(seedRes.code || seedRes.error || 'UNKNOWN').slice(0, 120));
              }
            } catch (seedErr) {
              const safeSeedErr = String((seedErr && seedErr.message) || seedErr || 'unknown error')
                .replace(/[A-Za-z]:\\[^\s"',;)]+/g, '<path>')
                .replace(/\/(?:Users|home)\/[^\s"',;)]+/g, '<path>')
                .slice(0, 140);
              console.warn('  [墨/SQLite] 首装种子初始化失败（不阻塞启动）：' + safeSeedErr);
            }
          }
        }
      }
    }
  }
} catch (e) {
  console.log('  [墨/SQLite] 初始化跳过（不影响核心服务）：' + String((e && e.message) || e).slice(0, 140));
  ledgerService = null;
}
globalThis.__ledgerService = ledgerService;

const hmmTracker = createEchoGraphHmmTracker(config.hmm && typeof config.hmm === 'object' ? {
  milestoneDeltaThreshold: config.hmm.milestoneDeltaThreshold,
  maxDeliveryHistory: config.hmm.maxDeliveryHistory,
} : {});
globalThis.__echoHmmTracker = hmmTracker;
const hmmDispatcher = createHmmActiveDispatcher({
  tracker: hmmTracker,
  sessionRouter,
  control,
  config,
  bus,
  log: (m) => { if (!config.quiet) console.log('  ' + m); },
});
globalThis.__hmmActiveDispatcher = hmmDispatcher;
loop.__hmmDispatcher = hmmDispatcher;
try { setMcpToolDeps({ hmmDispatcher, embedderManager: echoEmbedderManager }); } catch { /* ignore */ }

// ★ v3.0：统一 ECHO 神经记忆总线（L0 脊髓反射 + L1 四路 RRF/CRAG + L2 ONNX 精排 + 微观适应度闭环 + Darwin-ECHO）
const echoKernel = createEchoMemoryKernel({
  dataDir: isSafeReadonlyOrManaged ? null : config.dataDir,
  readonly: isSafeReadonlyOrManaged,
  modelsRoot: config?.memory?.modelsRoot || (config.dataDir ? path.join(path.dirname(config.dataDir), 'models') : null),
  config,
  resolveMetaPath: () => metaDbFile,
  embedderManager: echoEmbedderManager,
  prewarmEmbedder: true,
});
globalThis.__echoKernel = echoKernel;
loop.__echoKernel = echoKernel;
loop.__hmmObserver = async ({ sessionId, text, milestone = false }) => {
  if (config?.hmm?.enabled === false) {
    return { ok: true, skipped: true, reason: 'hmm-disabled' };
  }
  if (!metaDbFile || !fs.existsSync(metaDbFile)) return null;
  const graphPath = process.env.SOUL_ECHO_GRAPH || path.join(path.dirname(metaDbFile), 'echo-graph.db');
  let metaSt = null;
  let graphDb = null;
  try {
    metaSt = openMetaStore({ path: metaDbFile, mode: 'readonly' });
    if (fs.existsSync(graphPath)) {
      graphDb = openExternalReadonly(graphPath);
    }
    return await hmmDispatcher.observeAndDeliver({
      sessionId,
      text,
      host: 'native',
      workspace,
      milestone: Boolean(milestone),
      metaDb: metaSt.db,
      graphDb,
    });
  } catch {
    return null;
  } finally {
    try { if (graphDb) graphDb.close(); } catch {}
    try { if (metaSt) metaSt.close(); } catch {}
  }
};

// ★ v1.5.0：内置完全体 Harness 工具桥接（42 个 soul_*/qq_* 工具 + 4 个 harness_* 编排工具 + 热重载插件动态工具）
let soulToolsBridge = null;
if (!(config.harness && config.harness.bridgeSoulTools === false)) {
  try {
    soulToolsBridge = registerSoulToolsBridge(tools, {
      pluginHost,
      harnessRuntime,
      readonly: isSafeReadonlyOrManaged,
      log: (m) => { if (!config.quiet) console.log('  [灵魂桥接] ' + m); },
    });
    globalThis.__soulToolsBridge = soulToolsBridge;
  } catch (e) {
    console.log('  [灵魂桥接] 初始化跳过（不影响核心服务）：' + String((e && e.message) || e).slice(0, 160));
  }
}

// ★ v2.2.5 / v4.2.8：原生一等「智能体团队内核（Swarm × Committee × Codex 专家台）」与「认知哨兵内核（DejaVu 3.0 × HMM）」
const codexEngine = createCodexEngine({
  dataDir: isSafeReadonlyOrManaged ? null : config.dataDir,
  config,
});
const teamHub = createTeamHub({
  dataDir: isSafeReadonlyOrManaged ? null : config.dataDir,
  pluginHost,
  controlHub: control,
  harnessRuntime,
  store,
  bus,
  codexEngine,
  readonly: isSafeReadonlyOrManaged,
  log: (m) => { if (!config.quiet) console.log('  ' + m); },
});
const cognitiveHub = createCognitiveHub({
  dataDir: isSafeReadonlyOrManaged ? null : config.dataDir,
  config,
  pluginHost,
  hmmTracker,
  hmmDispatcher,
  metaDbPath: metaDbFile,
  readonly: isSafeReadonlyOrManaged,
  bus,
  log: (m) => { if (!config.quiet) console.log('  ' + m); },
});
globalThis.__teamHub = teamHub;
registerTeamTools(tools, {
  teamHub,
  codexEngine,
  config,
  readonly: () => isSafeReadonlyOrManaged,
  log: (m) => { if (!config.quiet) console.log('  [团队工具] ' + m); },
});
globalThis.__cognitiveHub = cognitiveHub;

function reloadNodeAurabotConfigFromDisk(cleanRoute = '') {
  const routeKey = String(cleanRoute || '').trim().toLowerCase();
  if (!routeKey || routeKey === 'config' || routeKey === 'save' || routeKey === 'reload') {
    try {
      syncCoreTransportFromAurabotConfig({
        aurabotDataDir: canonicalAurabotDir,
        config,
        env: process.env,
        onReloadOutbox: reloadOutboxForQqConnect,
        onReloadIngress: reloadEventsIngressForQqConnect,
      });
    } catch { /* 热同步异常绝不炸配置写路由 */ }
    if (!isSafeReadonlyOrManaged && config.dataDir) {
      try {
        syncPresenceConfigFromAurabot({
          dataDir: config.dataDir,
          legacyConfigPath: path.join(canonicalAurabotDir, 'config.json'),
        });
      } catch { /* 规范配置热同步异常绝不炸配置写路由 */ }
    }
  }
}

/**
 * 打通 aurabotqq 与 aurabot 单一真相源：仅同步非密钥端点（onebot.httpUrl / wsUrl，以及 snowluma 留空端点与 botQq），
 * 严守零明文密钥铁律（绝不传 token，绝不写明文凭据到 AgentSoul 根 config.json）。
 */
async function syncAurabotConfigForQqConnect({ httpUrl = '', wsUrl = '', botQq = '' } = {}) {
  const cleanHttp = String(httpUrl || '').trim();
  const cleanWs = String(wsUrl || '').trim();
  const cleanBotQq = String(botQq || '').replace(/\D+/g, '');
  if (!cleanHttp && !cleanWs) return { ok: true, skipped: true };

  if (kernel && typeof kernel.isReady === 'function' && kernel.isReady() && typeof kernel.aurabotApiWithStatus === 'function') {
    const curRes = await kernel.aurabotApiWithStatus('GET', 'config', null, 2500).catch(() => null);
    const curCfg = (curRes && curRes.ok && curRes.body && curRes.body.config) || {};
    const patch = {
      onebot: {
        ...(cleanHttp ? { httpUrl: cleanHttp } : {}),
        ...(cleanWs ? { wsUrl: cleanWs } : {}),
      },
    };
    const gw = String(curCfg.gateway || 'snowluma').toLowerCase();
    const curSl = (curCfg.snowluma && typeof curCfg.snowluma === 'object') ? curCfg.snowluma : {};
    if (gw === 'snowluma') {
      const slPatch = {};
      if (cleanHttp && !String(curSl.httpUrl || '').trim()) slPatch.httpUrl = cleanHttp;
      if (cleanWs && !String(curSl.wsUrl || '').trim()) slPatch.wsUrl = cleanWs;
      if (Object.keys(slPatch).length > 0) patch.snowluma = slPatch;
    }
    if (cleanBotQq && !String(curCfg.botQq || curCfg.botQQ || '').trim()) {
      patch.botQq = cleanBotQq;
    }
    const saveRes = await kernel.aurabotApiWithStatus('POST', 'config', patch, 4000).catch(() => null);
    if (saveRes && saveRes.ok && saveRes.body && saveRes.body.ok !== false) {
      reloadNodeAurabotConfigFromDisk();
      return { ok: true, engine: 'rust', configPath: saveRes.body.configPath || path.join(canonicalAurabotDir, 'config.json') };
    }
    return { ok: false, error: (saveRes && saveRes.error) || 'Rust AuraBot 端点同步失败' };
  }

  // Rust Kernel 尚未就绪时，直接原子更新规范目录中的 aurabot/config.json（只改非密钥字段）
  try {
    const abCfgPath = path.join(canonicalAurabotDir, 'config.json');
    let disk = {};
    if (fs.existsSync(abCfgPath)) {
      disk = JSON.parse(fs.readFileSync(abCfgPath, 'utf8').replace(/^\uFEFF/, '')) || {};
    }
    const nextOnebot = {
      ...(disk.onebot && typeof disk.onebot === 'object' ? disk.onebot : {}),
      ...(cleanHttp ? { httpUrl: cleanHttp } : {}),
      ...(cleanWs ? { wsUrl: cleanWs } : {}),
    };
    const nextDisk = { ...disk, onebot: nextOnebot };
    const gw = String(disk.gateway || 'snowluma').toLowerCase();
    if (gw === 'snowluma') {
      const sl = (disk.snowluma && typeof disk.snowluma === 'object') ? { ...disk.snowluma } : {};
      if (cleanHttp && !String(sl.httpUrl || '').trim()) sl.httpUrl = cleanHttp;
      if (cleanWs && !String(sl.wsUrl || '').trim()) sl.wsUrl = cleanWs;
      nextDisk.snowluma = sl;
    }
    if (cleanBotQq && !String(disk.botQq || disk.botQQ || '').trim()) {
      nextDisk.botQQ = cleanBotQq;
    }
    fs.mkdirSync(canonicalAurabotDir, { recursive: true });
    const tmp = `${abCfgPath}.tmp-${process.pid}-${Date.now()}`;
    fs.writeFileSync(tmp, JSON.stringify(nextDisk, null, 2) + '\n', 'utf8');
    fs.renameSync(tmp, abCfgPath);
    reloadNodeAurabotConfigFromDisk();
    return { ok: true, engine: 'disk', configPath: abCfgPath };
  } catch (err) {
    return { ok: false, error: String((err && err.message) || err) };
  }
}

const codingController = createCodingController({
  dataDir: config.dataDir || null,
  repoRoot: (config && (config.repoRoot || config.workspace)) || ROOT,
  isReadonly: () => readonlyEnabled(),
});
globalThis.__codingController = codingController;

const server = createServer({
  store, echoStore: getEchoStore, loop, tools, config, bus, sched, persona, autonomy, ledger,
  control, degradation, eventsIngress, getEventsIngress: () => eventsIngress, sessionDispatch, llm, cleanup, echoSentinel, echoLive,
  presenceLeaseManager,
  managerProofHandler, kernel, indexAutoSync,
  pluginHost, federationMesh, harnessRuntime, dshTurbo,
  codingController,
  ledgerService, hmmTracker, hmmDispatcher, echoKernel, teamHub, cognitiveHub,
  aurabotStatus: () => getAurabotStatusSnapshot(),
  onAurabotDiskChanged: (routeName) => reloadNodeAurabotConfigFromDisk(routeName),
  qqConnectDeps: {
    configPath: path.join(appRoot(), 'config.json'),
    aurabotDataDir: canonicalAurabotDir,
    kernel,
    getEventsIngress: () => eventsIngress,
    getOutbox: () => outbox,
    onReloadOutbox: reloadOutboxForQqConnect,
    onReloadIngress: reloadEventsIngressForQqConnect,
    onSyncAurabotConfig: syncAurabotConfigForQqConnect,
  },
  onRestartCore: ({ reason, exitCode } = {}) => shutdown(reason || 'restart-core', {
    exitCode: Number.isInteger(exitCode) ? exitCode : RESTART_EXIT_CODE,
    spawnRestart: true,
  }),
  getMobileChat: () => mobileChat,
});

// ── POST /api/shutdown（2026-11-09 · M0 壳集成）──────────────────────────────
//
// ★ 为什么要它：桌面壳（build\Shell.cs）关窗时要让 core **自己走优雅退出**
//   （冲索引缓存 + 写 shutdown.log），而不是把它杀掉。杀掉的话，
//   data/shutdown.log 里会留下一行 graceful:false —— 而「关了再开就慢」
//   正是那条路造成的（见下面优雅退出那一段的长注释）。
//
// ★ 为什么写在 index.mjs 而不是 web/server.mjs：
//   路由表在 server.mjs，但**退出的实现**（shutdown()）在这里。
//   把「能不能杀这个进程」交给一个只该渲染页面的模块，是把权力放错了地方。
//   所以这里包一层 request 监听：命中 /api/shutdown 就自己回包，
//   没命中就**原样**交给 server.mjs 的路由处理 —— 别的路由一个字都不动。
//
// ★ 只认回环。判据是 req.socket.remoteAddress ——
//   **不是** Host 头、**不是** X-Forwarded-For（那两样客户端随便写）。
//   config.host 本来就是 127.0.0.1，这一条是第二道锁：
//   万一以后有人把 host 改成 0.0.0.0，这个端点也不会变成「局域网任意人关我服务」。
const LOOPBACK_ADDRS = new Set(['127.0.0.1', '::1', '::ffff:127.0.0.1', '::ffff:7f00:1']);

function isLoopbackRequest(req) {
  const a = String((req.socket && req.socket.remoteAddress) || '');
  return LOOPBACK_ADDRS.has(a);
}

/** 命中并处理了返回 true；不是这个路由返回 false（调用方继续走原路由）。 */
function handleShutdownEndpoint(req, res) {
  let p = '';
  try { p = new URL(req.url, 'http://x').pathname; } catch { return false; }
  if (p !== '/api/shutdown') return false;

  const reply = (code, obj) => {
    try {
      const body = JSON.stringify(obj);
      res.writeHead(code, {
        'Content-Type': 'application/json; charset=utf-8',
        'Content-Length': Buffer.byteLength(body),
        'Cache-Control': 'no-store',
        Connection: 'close',
      });
      res.end(body);
    } catch { /* 回包失败也不许改退出决定 */ }
  };

  if (req.method !== 'POST') {
    reply(405, { ok: false, error: '只接受 POST' });
    return true;
  }
  if (!isLoopbackRequest(req)) {
    if (!config.quiet) console.log('  [退出] 拒绝 /api/shutdown：来源 ' + ((req.socket && req.socket.remoteAddress) || '?') + ' 不是回环');
    reply(403, { ok: false, error: '只接受 127.0.0.1 的请求' });
    return true;
  }

  // ★ 顺序：**先回 202，再退出**。反过来的话壳那头拿到的是「连接被重置」，
  //   它会误判成「端点没生效」→ 转去强杀 → graceful:false。
  reply(202, { ok: true, accepted: true, reason: 'shell', pid: process.pid });
  // 50ms 足够把 202 冲出 socket，又不至于让壳觉得端点没反应。
  setTimeout(() => { shutdown('shell').catch(() => process.exit(0)); }, 50).unref?.();
  return true;
}

// 包一层：先看是不是 /api/shutdown，不是就交给原监听器（server.mjs 的路由）。
// ★ 不 removeAllListeners 之后再 listen —— 顺序必须是「先取出来、再重挂」，
//   取下和重挂之间不许有 await（这里是同步段，不会有请求插进来）。
// Pure-Rust AuraBot 协调器就绪日志（零旧版 JS 宿主加载）
if (managedPreflight) {
  console.log('  managed TEMP: Pure-Rust Aurabot skipped (no QQ/SnowLuma side effects)');
} else if (readonlyEnabled()) {
  console.log('  只读模式（AGENT_SOUL_READONLY=1）：跳过 Aurabot 副作用挂载');
} else if (!aurabotEnabled) {
  console.log('  aurabot 已在配置中关闭（config.aurabot.enabled = false）—— 核心服务照常运行');
} else if (aurabotCoordinator.isReady()) {
  console.log('  aurabot 已就绪(rust)：由 agent-soul-kernel 内置 Pure-Rust 引擎驱动');
} else {
  console.log('  aurabot 待命(rust)：Rust 微内核暂未就绪，核心服务照常运行');
}

// ═══════════════════════════════════════════════════════════════════════
// ★★★ 2026-11-22（#鉴权缺口）：**外层鉴权闸 —— 治根的那一处。**
//
//   事实：这个项目有**两层 request 处理**：
//     内层 server.mjs（mcpHandler → 鉴权 → 只读闸 → UI 路由）
//     外层 这个回调（shutdown / search / huanqi / echo / aurabot / context …，最后转发给内层）
//   执行顺序是「外层 → 内层」。**外层接走的路由，内层的鉴权永远看不到。**
//
//   下游实测的后果（都是真机可复现的）：
//     · POST /api/config 不带 token → 200 且**真的写盘**（能重写 apiKey / baseUrl / port）
//       而服务端**不校验 Origin** → 浏览器里任意网页发个简单请求就能打中（CSRF）
//     · POST /mcp 不带 token → MCP 面（soul_index 写帧 / soul_cleanup 让宿主裁剪）全敞
//     · POST /api/huanqi/context/purge → 不可逆的上下文清理
//
//   ★ 修法选**在这里判一次**（不是继续往 GUARDED 里加名字）：
//     判据只有一份（needsAuth），位置只有一处（listener 最前），
//     **新增外层路由自动被覆盖** —— 不用记得同步。
//   ★ auth.mjs 的 GUARDED 仍然补全了（内层兜底）—— 两层都判，漏一层还有另一层。
// ═══════════════════════════════════════════════════════════════════════
let outerAuth = null;
outerAuth = createAuth({ dataDir: config.dataDir, log: (m) => { if (!config.quiet) console.log('  [鉴权/外层] ' + m); } });
if (pluginHost && typeof pluginHost.setAuthVerifier === 'function') {
  pluginHost.setAuthVerifier(({ req, url }) => outerAuth.ok(req, url), { enforceWriteAuth: true });
}
const OPEN_PATHS = new Set(['/api/health', '/api/vitals', '/api/questions']);

/** 外层闸：命中需要鉴权却没带对 token → 401。返回 true 表示「已处理，别再往下走」。 */
function outerAuthGate (req, res, p) {
  if (OPEN_PATHS.has(p)) return false;
  // 页面/静态资源/GET 只读视图照旧放行 —— 加鉴权不能把面板弄死
  if (!needsAuth(p, req.method, req)) return false;
  const headerOnly = isHeaderOnlyAuthPath(p);
  try {
    if (headerOnly) {
      if (outerAuth.okHeaderOnly(req)) return false;
    } else {
      const u = new URL(req.url, 'http://' + (req.headers.host || 'localhost'));
      if (outerAuth.ok(req, u)) return false;
    }
  } catch { /* URL 解析失败按未通过处理 */ }
  try {
    res.writeHead(401, { 'content-type': 'application/json; charset=utf-8' });
    res.end(JSON.stringify(headerOnly
      ? {
          ok: false,
          code: 'HEADER_TOKEN_REQUIRED',
          error: 'header-token-required',
          hint: '此接口严禁在 URL query 中传递 token，请通过 X-Soul-Token 或 Authorization: Bearer 请求头鉴权',
          layer: 'outer',
        }
      : {
          ok: false,
          error: 'missing-or-bad-token',
          hint: '页面会内联注入；脚本请读 <dataDir>/token.txt 放到 X-Soul-Token 头里',
          layer: 'outer',
        }));
  } catch {}
  return true;
}

const baseRouteListeners = server.listeners('request');
server.removeAllListeners('request');
server.on('request', (req, res) => {
  try {
    const actualPort = (server.address() && server.address().port) || config.port;
    const allowedHosts = Array.isArray(config.web && config.web.allowedHosts) ? config.web.allowedHosts : [];
    if (!hostAllowed(req.headers && req.headers.host, { port: actualPort, includeLan: config.host === '0.0.0.0', extra: allowedHosts })) {
      rejectHost(res);
      return;
    }
    let u0 = null;
    let p0 = '';
    try { u0 = new URL(req.url, 'http://localhost'); p0 = u0.pathname; } catch { p0 = ''; }
    // ★ v4.3.1 /api/health 极速快车道：通过 hostAllowed 校验后，跳过外层 30+ 路由与鉴权开销直通内层健康检查
    if (p0 === '/api/health' && (req.method === 'GET' || req.method === 'HEAD')) {
      for (const fn of baseRouteListeners) {
        try { fn.call(server, req, res); } catch { /* ignore */ }
      }
      return;
    }
    if (outerAuthGate(req, res, p0)) return;
    if (readonlyEnabled() && req.method !== 'GET' && req.method !== 'HEAD' && p0 !== '/api/shutdown' && p0 !== '/mcp') {
      const v0 = classifyHttp(req.method, p0);
      if (v0.verdict !== 'read' && v0.verdict !== 'control' && v0.verdict !== 'delegate') {
        const body = JSON.stringify(rejection('http', v0, { method: req.method, path: p0 }));
        res.writeHead(403, { 'Content-Type': 'application/json; charset=utf-8', 'Content-Length': Buffer.byteLength(body) });
        res.end(body);
        return;
      }
    }
    if (handleShutdownEndpoint(req, res)) return;
    if (req.method === 'GET' && p0 === '/api/resources') {
      try {
        const body = JSON.stringify(resourceView({ config, dbPath: indexDbPath(config), kernel }));
        res.writeHead(200, { 'Content-Type': 'application/json; charset=utf-8', 'Content-Length': Buffer.byteLength(body), 'Cache-Control': 'no-store' });
        res.end(body);
      } catch (e) {
        const body = JSON.stringify({ ok: false, error: redactHome(String((e && e.message) || e)) });
        res.writeHead(500, { 'Content-Type': 'application/json; charset=utf-8', 'Content-Length': Buffer.byteLength(body) });
        res.end(body);
      }
      return;
    }
    if (req.method === 'GET' && p0 === '/api/capabilities') {
      try {
        const abSnap = getAurabotStatusSnapshot();
        const body = JSON.stringify(capabilityView({
          llm, config, root: ROOT, index: indexAutoSync, kernel, control,
          aurabotLoaded: Boolean(abSnap.ready), aurabotState: abSnap.state,
          chatStarted: mobileChat ? Boolean(mobileChat.started) : null,
          dbPath: indexDbPath(config),
        }));
        res.writeHead(200, { 'Content-Type': 'application/json; charset=utf-8', 'Content-Length': Buffer.byteLength(body), 'Cache-Control': 'no-store' });
        res.end(body);
      } catch (e) {
        const body = JSON.stringify({ ok: false, error: redactHome(String((e && e.message) || e)) });
        res.writeHead(500, { 'Content-Type': 'application/json; charset=utf-8', 'Content-Length': Buffer.byteLength(body) });
        res.end(body);
      }
      return;
    }
    if (req.method === 'GET' && p0 === '/api/harnesses') {
      try {
        const body = JSON.stringify(getHarnessesOverview({ controlHub: control, config, port: actualPort, host: config.host }));
        res.writeHead(200, { 'Content-Type': 'application/json; charset=utf-8', 'Content-Length': Buffer.byteLength(body), 'Cache-Control': 'no-store' });
        res.end(body);
      } catch (e) {
        const body = JSON.stringify({ ok: false, error: redactHome(String((e && e.message) || e)) });
        res.writeHead(500, { 'Content-Type': 'application/json; charset=utf-8', 'Content-Length': Buffer.byteLength(body) });
        res.end(body);
      }
      return;
    }
    if (isChatAdminPath(p0)) {
      handleChatAdmin(req, res, p0, { mobileChat, config });
      return;
    }
    if (isSetupApiPath(p0)) {
      Promise.resolve(handleSetupApi(req, res, p0, { config, control, store, root: ROOT }))
        .catch(() => { try { res.destroy(); } catch {} });
      return;
    }
    if (isAvatarsPath(p0)) {
      Promise.resolve(handleAvatarsApi(req, res, p0, { dataDir: config.dataDir }))
        .catch(() => { try { res.destroy(); } catch {} });
      return;
    }
    // Marketplace paths belong to the dedicated Core adapter mounted by server.mjs.
    // Keep the existing plugin administration API for all other /api/plugins routes.
    if (isPluginsPath(p0) && !isPluginMarketplacePath(p0)) {
      Promise.resolve(handlePluginsApi(req, res, p0, { pluginHost }))
        .catch(() => { try { res.destroy(); } catch {} });
      return;
    }
    // P0-5：放行 Wave 7 跨宿主协调路由（/api/federation/jobs*、/api/federation/coordination/*），
    // 让其准确落入 server.mjs 的完整 coordinationEngine + Wave 7 Origin/Identity 安全校验层
    if (isFederationPath(p0) && !isWave7FederationPath(p0)) {
      Promise.resolve(handleFederationApi(req, res, p0, {
        mesh: federationMesh,
        sessionRouter,
        readonly: readonlyEnabled(),
      }))
        .catch(() => { try { res.destroy(); } catch {} });
      return;
    }
    if (p0 === '/api/harness/compact') {
      Promise.resolve(handleHarnessCompactApi(req, res, p0, {
        store,
        harnessRuntime,
        log: (m) => { if (!config.quiet) console.log('  ' + m); },
      })).catch(() => { try { res.destroy(); } catch {} });
      return;
    }
    if (isHarnessPath(p0)) {
      Promise.resolve(handleHarnessApi(req, res, p0, {
        harnessRuntime,
        mcpHub: mcpClientHub,
        pluginHost,
        workspace: (config && (config.workspace || config.repoRoot)) || appRoot(),
        dataDir: (config && config.dataDir) || null,
        computerUse,
        cuaApprovalQueue,
        auth: outerAuth,
      }))
        .catch(() => { try { res.destroy(); } catch {} });
      return;
    }
    if (isAurabotQqConnectPath(p0)) {
      Promise.resolve(handleAurabotQqConnectApi(req, res, p0, {
        config,
        configPath: path.join(appRoot(), 'config.json'),
        aurabotDataDir: canonicalAurabotDir,
        kernel,
        getEventsIngress: () => eventsIngress,
        getOutbox: () => outbox,
        onReloadOutbox: reloadOutboxForQqConnect,
        onReloadIngress: reloadEventsIngressForQqConnect,
        onSyncAurabotConfig: syncAurabotConfigForQqConnect,
      })).catch(() => { try { res.destroy(); } catch {} });
      return;
    }
    if (isDshTurboPath(p0)) {
      Promise.resolve(handleDshTurboApi(req, res, p0, { dshTurbo, kernel, config }))
        .catch(() => { try { res.destroy(); } catch {} });
      return;
    }
    if (hasPluginRoute(req, p0, pluginHost)) {
      Promise.resolve(dispatchPluginRoute(req, res, p0, pluginHost))
        .catch(() => { try { res.destroy(); } catch {} });
      return;
    }
    if (handleIndexApi(req, res, p0, indexAutoSync)) return;
    // ★ /api/search 默认走 ECHO 统一记忆库；当显式传 ?scope=sessions 或 ?session=<id> 时放行给内层 Rust 2-gram 会话搜索。
    const wantSessionSearch = u0 && (u0.searchParams.get('scope') === 'sessions' || Boolean(u0.searchParams.get('session')));
    if (!wantSessionSearch && handleSearchEndpoint(req, res, { dbPath: indexDbPath(config) })) return;
    // ★ 换气：只判断不动手。执行清理走 cleanup.mjs 的 targeted-cleanup。
    if (handleHuanqiAnalyze(req, res, { llm, dataDir: config.dataDir, log: (m) => { if (!config.quiet) console.log(m) } })) return;
    // ★ aurabot 的 57 个接口（整个插件搬过来之后，面板要的都在这）
    // ★ aurabot 面板的静态资源（client.js / vendor/react / 面板页）
    // ★ echo 体检（只读）—— 放在 aurabot 前面。
    //   ★ 为什么这么写：这个 request 回调是**同步**的，不能 await。
    //     所以先**同步**判断路径（isEchoPath），命中再把异步处理丢出去。
    //     如果写成 `if (await handleEchoApi(...))` 会直接 SyntaxError（我踩了一下）。
    // ★ 上下文手术（异步：要等 bridge 回执）
    if (isContextPath(req)) {
      handleContextApi(req, res, {
        dispatch: sessionDispatch,
        loop,
        store,
        tools,
        config,
        llm,
        log: (m) => { if (!config.quiet) console.log(m) },
      })
        .catch((e) => { try { res.destroy() } catch {} });
      return;
    }
    // ★ 宿主会话扫描（同步，只读文件）
    if (isHostScanPath(req)) {
      handleHostScan(req, res, { log: (m) => { if (!config.quiet) console.log(m) } });
      return;
    }
    // ★ 主动诊断：扫所有活跃会话（异步，先同步判路径）
    if (isHuanqiScanPath(req)) {
      handleHuanqiScan(req, res, { dataDir: config.dataDir, llm, log: (m) => { if (!config.quiet) console.log(m) } })
        .catch((e) => { try { res.destroy() } catch (e2) {} });
      return;
    }
    // ★ 台账：读五视图 + 写判定（异步，和 echo 一样先同步判路径）
    if (isWakerPath(req)) {
      handleWakerApi(req, res, { ledger, config, log: (m) => { if (!config.quiet) console.log(m) } })
        .catch((e) => { try { res.destroy() } catch (e2) {} });
      return;
    }
    if (isEchoPath(req)) {
      handleEchoApi(req, res, { log: (m) => { if (!config.quiet) console.log(m) } })
        .catch((e) => { try { res.destroy() } catch (e2) {} });
      return;
    }
    // ★ 向后兼容透传：任何遗留对 /aurabot/api/* 的调用统一转发到 Rust Kernel /kernel/aurabot/api/*；
    //   写盘成功后同步刷新 Core 传输层（eventsIngress / outbox / qqRuntime）。
    if (p0.startsWith('/aurabot/api/')) {
      const subPathRaw = p0.slice('/aurabot/api/'.length);
      if (subPathRaw === 'qq-probe' || subPathRaw === 'qq-connect') {
        const mapped = '/api/aurabot/' + subPathRaw;
        Promise.resolve(handleAurabotQqConnectApi(req, res, mapped, {
          config,
          configPath: path.join(appRoot(), 'config.json'),
          aurabotDataDir: canonicalAurabotDir,
          kernel,
          getEventsIngress: () => eventsIngress,
          getOutbox: () => outbox,
          onReloadOutbox: reloadOutboxForQqConnect,
          onReloadIngress: reloadEventsIngressForQqConnect,
          onSyncAurabotConfig: syncAurabotConfigForQqConnect,
        })).catch(() => { try { res.destroy(); } catch {} });
        return;
      }
      const sendOut = (code, obj) => {
        if (res.writableEnded || res.headersSent) return;
        const rawOut = JSON.stringify(obj);
        try {
          res.writeHead(code, {
            'Content-Type': 'application/json; charset=utf-8',
            'Content-Length': Buffer.byteLength(rawOut),
            'Cache-Control': 'no-store',
          });
          res.end(rawOut);
        } catch {}
      };
      if (!kernel || typeof kernel.isReady !== 'function' || !kernel.isReady() || typeof kernel.aurabotApiWithStatus !== 'function') {
        sendOut(503, { ok: false, available: false, error: 'Rust 微内核尚未就绪' });
        return;
      }
      const sub = subPathRaw + (u0 && u0.search ? u0.search : '');
      const m = String(req.method || 'GET').toUpperCase();
      const chunks = [];
      let total = 0;
      req.on('data', (c) => {
        total += c.length;
        if (total <= 2 * 1024 * 1024) chunks.push(c);
      });
      req.on('end', () => {
        let parsedBody = null;
        if (m === 'POST' || m === 'PUT' || m === 'PATCH') {
          const rawStr = Buffer.concat(chunks).toString('utf8');
          if (rawStr.trim()) {
            try { parsedBody = JSON.parse(rawStr); } catch { return sendOut(400, { ok: false, error: '请求体 JSON 解析失败' }); }
          } else {
            parsedBody = {};
          }
        }
        kernel.aurabotApiWithStatus(m, sub, parsedBody, resolveRustAurabotProxyTimeoutMs(subPathRaw))
          .then((r) => {
            if (!r || !r.statusCode) {
              return sendOut(502, { ok: false, error: (r && r.error) || 'Rust AuraBot 路由无响应' });
            }
            if ((m === 'POST' || m === 'PUT' || m === 'PATCH') && r.statusCode >= 200 && r.statusCode < 300 && r.body && r.body.ok !== false) {
              reloadNodeAurabotConfigFromDisk(subPathRaw);
            }
            sendOut(r.statusCode, r.body != null ? r.body : { ok: r.statusCode < 400 });
          })
          .catch((e) => sendOut(502, { ok: false, error: String((e && e.message) || e) }));
      });
      return;
    }
    if (handleAurabotStatus(req, res, { dir: canonicalAurabotDir, runtimeStatus: getAurabotStatusSnapshot })) return;
  } catch {
    // 端点自己出错不许把正常路由带下去；落到下面照常处理（会被当未知路由 404）
  }
  for (const fn of baseRouteListeners) {
    try { fn.call(server, req, res); } catch { /* 原路由自己的 try/catch 更细，这里只防同步抛出 */ }
  }
});

// ★ 2026-11-09：优雅退出要关掉这两样东西 —— 但它们一个在 listen 回调里、一个在
//   动态 import 之后才创建。先声明成 null，退出时按「有没有」来关，不猜。
let watchdog = null;      // 父进程看门狗
let mobileChat = null;    // 手机通道（第二个监听，另一个端口）

// ── 同步：把 DSH 的会话日志持续吸进来 ──────────────────────────
//
// ★★ 为什么这件事必须在主进程里做，而不是「想跑的时候跑一下命令行」：
//
//   开发者 2026-11-07：「上下文要抄给 v4，这样才能做有力的诊断和定点清除」
//   —— 但内容本来就在（soul-sync 早就把 DSH 的 session.v4.jsonl 读进来了）。
//   **缺的从来不是「抄」，是「持续」。**
//   实测：sync-state.json 的 at 停在 2026-11-06T20:30，而那时起已经过去 15 小时 ——
//   于是 v4 手上是「昨天的我」，刚才说的话搜不到。
//
// ★ 为什么用主进程的 store 实例（useStore），不另起一个：
//   两边各 new 一个 SessionStore 写同一个目录 = 谁也看不见谁写的帧
//   —— 那就是「两条腿互相看不见」那个坑的形状，只不过这次是进程内两条腿。
//   主进程自己的 store 带 index 缓存，它写的帧主进程立刻能搜到。
//
// ★ 三条纪律（都来自踩过的坑）：
//   ① **失败不许影响主服务** —— 包死 try/catch，打一条 warn 就过
//   ② **不许叠加** —— 上一轮没跑完，这一轮直接跳过（1016 个会话扫一次不便宜）
//   ③ **间隔可配** —— config.sync.intervalSec，默认 30 秒
// ★ 2026-11-10：tick 改成**分片轮次**（roundAsync），不再是同步 round()。
//
//   原来 tick 里直接调同步 round()：40 个会话、逐帧 zstdDecompressSync。
//   实测 39.18MB 的单文件就要 3.3 秒，而这几秒里事件循环是死的 ——
//   用户在这时关窗，POST /api/shutdown 进不来，壳等满超时就强杀，
//   shutdown.log 留下 graceful:false（下次启动又慢）。**慢 → 关不掉 → 还慢。**
//   ★ 只在文件之间让出不够：最大的那个文件自己就能占满整个窗口。
//
//   roundAsync 逐帧让出，并且**认得到关闭**：shutdown 里 cancelSync() 一调，
//   正在跑的那一轮在下一次让出时立刻 saveState 后返回，不写下一批。
//
//   代价与收益（实测，脚本与读数在 _verify/frame-yield-20261110-044858/）：
//     · 读一个 39.18MB 会话：3.3s → 4.1s（+25%），最长阻塞 22.6ms（原来整段 3.3 秒）
//     · 整轮 3 个会话 15,707 帧：21.8s → 22.9s（+5%，写盘占大头）；
//       同一台机负载高时 30.2s → 35.1s（+16%）
//     · 整轮最长阻塞 1919ms —— 来自一个「14 个 zstd 帧装下 7.86MB」的会话：
//       单帧解压 + 解析是原子的，逐帧让出挡不住它（报告里写在「已知残留」）
let shuttingDown = false;   // ★ 提前声明（原来在下面 552 行）—— tick 的 shouldStop 要读它；
                            //   let 在 TDZ 里连 typeof 都会抛，所以声明必须在定时器注册之前。
// ★★ 2026-11-10（G2a）：AGENT_SOUL_SYNC=off —— **首轮与定时都不跑**。
//
//   为什么需要这个开关：原来关同步只能改 config.json 的 sync.enabled，
//   而那是**生产配置文件**。隔离测试不许动生产配置，没有 env 开关，
//   测试就只能"测一个和线上不同的配置"—— 那测的就不是同一条启动路径了。
//
//   ★ 只关**进程内的**首轮与定时；显式 CLI 同步（node tools/soul-sync.mjs）不看这个变量 ——
//     那是人明确要跑的动作，不该被一个后台开关顺手关掉。
//   ★ 也不写 sync-state.json：水位只在 round() 里落盘（tools/soul-sync.mjs:46-50），
//     轮次不跑就没有这一笔 —— 这是"关掉"的判据，不是副产品。
//   ★ 启动仍会写的三样（index cache / _index.fp / shutdown.log）**不在这个开关的管辖内**——
//     它们是 store 与优雅退出自己的白名单边界，改了就是另一个改动包的事。
const syncEnvOff = syncDisabled();
const syncOn = Boolean(syncRuntime) && !syncEnvOff && !(config.sync && config.sync.enabled === false);
if (syncEnvOff && !config.quiet) {
  console.log('  同步    已关（AGENT_SOUL_SYNC=off）—— 首轮与定时都不跑，不写 sync-state.json；显式 node tools/soul-sync.mjs 不受影响');
}
if (syncOn) {
  try {
    const sec = (config.sync && config.sync.intervalSec) || 30;
    let syncing = false;
    const tick = () => {
      if (syncing || shuttingDown) return;   // 纪律②：不叠加；关闭中不开新轮
      syncing = true;
      syncRuntime.roundAsync({ yieldMs: 8, shouldStop: () => shuttingDown })
        .then((r) => {
          if (!r) return;
          if (r.aborted) {
            if (!config.quiet) console.log('  [同步] 已中止（关闭中）· 水位已落盘（让出 ' + r.yields + ' 次）');
            return;
          }
          if (r.wrote > 0 && !config.quiet) {
            console.log('  [同步] +' + r.wrote + ' 帧进 ' + r.touched + ' 个容器（扫了 ' + r.files + ' 个会话 · 让出 ' + r.yields + ' 次 / 最长阻塞 ' + r.maxBlockMs + 'ms）');
          }
        })
        .catch((e) => {
          // 纪律①：同步挂了不许把服务带下去
          if (!config.quiet) console.log('  [同步] 失败（不影响服务）：' + (e && e.message));
        })
        .finally(() => { syncing = false; });
    };
    // 启动 5 秒后跑第一次（让服务先起来），之后每 sec 秒一次
    setTimeout(tick, 5000);
    setInterval(tick, sec * 1000).unref?.();
    console.log('  同步    每 ' + sec + ' 秒一次（DSH 会话日志 → v4 · 分片版）');
  } catch (e) {
    console.log('  同步    ✗ 起不来（不影响服务）：' + (e && e.message));
  }
}

// ★ B1（2026-11-17）：单实例锁 + 阻塞探针 + EADDRINUSE 明确化。
//   起因（有据）：同一端口起第二个 core 时后者 bind 失败 → EADDRINUSE 秒崩
//   （data/shutdown.log 里 exit:1 / ms:1 / cacheRows:0），壳看到「core 在健康检查前退出」
//   就判「启动失败」；而反复 kill/start 会把这件事放大。
//   锁先于 bind：已经有活着的实例就不去抢端口，直接说清谁在跑。
try {
  const lockRecord = { port: config.port };
  coreLockHandle = acquireSingleInstance(config.dataDir, launchIdentity ? bindLaunchIdentity(lockRecord, launchIdentity, process.pid) : lockRecord);
} catch (e) {
  console.error('  单实例锁获取失败（继续启动）：' + ((e && e.message) || e));
  coreLockHandle = null;
}
if (coreLockHandle && coreLockHandle.ok !== true) {
  const ex = coreLockHandle.existing || {};
  console.error('  已有实例在跑 pid=' + ex.pid + '（' + (ex.startedAt || '?') + '，端口 ' + config.port + '）');
  console.error('  本进程不再抢端口，退出。要重启请先关掉那个实例。');
  process.exit(0);
}
// ★ EADDRINUSE 不再抛 unhandled error 刷一屏栈：一行说清楚，用约定码 11 退出。
server.on('error', (err) => {
  const code = err && err.code;
  if (code === 'EADDRINUSE') {
    console.error('  端口 ' + config.port + ' 已被占用（另一个 agent-soul 或别的进程）—— 本进程退出，不再重试');
    try { releaseSingleInstance(coreLockHandle); } catch { /* 释放失败不许挡退出 */ }
    process.exit(11);
    return;
  }
  console.error('  server error: ' + ((err && err.message) || err));
});
// ★ P0-10 阻塞探针与全局 fs.*Sync 劫持：默认生产关闭（零 50ms 定时器唤醒、零 fs monkey-patch 开销）；
//   仅在显式设置 AGENT_SOUL_DIAG_PROBES=1 且非只读模式时开启。
if (!readonlyEnabled()) try {
  const diagProbes = installDiagProbes({
    dataDir: config.dataDir || '.',
    loopThresholdMs: 200,
    sampleMs: 50,
    spanThresholdMs: 200,
    fsThresholdMs: 100,
    phase: 'startup',
    installSpanTimer,
    installFsWatch,
  });
  loopProbe = diagProbes.loopProbe;
} catch (e) {
  console.error('  阻塞探针起不来（不影响服务）：' + ((e && e.message) || e));
}

__bt('listen 回调进入');
server.listen(config.port, config.host, () => {
  const url = 'http://' + config.host + ':' + config.port;
  console.log('');
  console.log('  agent-soul  v' + APP_VERSION)
  console.log('  ─────────────────────────────');
  console.log('  GUI      ' + url);
  console.log('  MCP      ' + url + '/mcp   ← 别的 harness 接这个地址');
  console.log('  工作区   ' + workspace);
  console.log('  数据     ' + config.dataDir);
  // ★ 1.0.2：这一行要说清三件事 —— 走哪个协议、发往哪个端点、key 从哪来。
  //   「已配置」三个字不够：协议配错也是一种「配好了但调不通」。
  const activeProf = typeof llm.resolveProfile === 'function' ? llm.resolveProfile() : config.llm;
  const keyTag = llm.ready()
    ? (isKeylessProfile(activeProf) ? '  ✓ 本机端点（免 key）' : ('  ✓ key 来自 ' + (config.llm.apiKeySource || 'unknown')))
    : '  ✗ 缺 apiKey';
  console.log('  模型     ' + config.llm.model + ' · ' + llm.protocol + ' → ' + llm.endpoint() + keyTag);
  // ★ 2026-11-10（G2a）：只在显式只读时多打一行 —— 生产默认输出逐字不变。
  if (readonlyEnabled()) {
    console.log('  只读     ★ 显式只读（AGENT_SOUL_READONLY=1）—— 写面按 manifest 全部拒绝（服务在线，不是离线降级）');
  }
  console.log('  工具     ' + [...tools.tools.keys()].join(', '));
  // ★ 2026-11-10：不再在这里调 store.list() —— 它会同步 readdir + 逐会话读首行 + stat，
  //   1000 个会话实测 0.7–1.2 秒，正好卡在「端口已经监听了、但事件循环被占住」的窗口里。
  //   那一刻用户关窗，POST /api/shutdown 就得干等 —— 这是同一个坑的另一个入口。
  //   有缓存就直接用；没有就交给预热（它分片扫描，计数随后打在同一段日志里）。
  console.log('  会话     ' + (store.listCache ? store.listCache.length + ' 个' : '预热时统计'));
  console.log('  人格     ' + (pr.loaded ? pr.loaded + ' 个文件 / ' + persona.render().used + 'B' : '未配置') + (pr.missing.length ? '（缺 ' + pr.missing.length + '）' : ''));
  console.log('  事件     ' + sched.rules.length + ' 条规则 / 每 ' + Math.round(sched.intervalMs / 1000) + 's 一次');
  // ★ 2026-11-10 D 切片：把**目标**和**退路**一起印出来 —— 旧版这里只说「静默 N 分钟触发」，
  //   看的人会以为到点就一定有人被叫醒。现在没有目标就是 fail-closed，必须一眼可见。
  // ★ 2026-11-11：目标有三种状态，必须一眼分得开 —— 跟随 lead / 固定覆盖 / 解析不出。
  //   「跟随」**不是**「没配」：D 切片那版这里印的是「★ 未配置 → fail-closed，不下发」，
  //   看的人会以为自主是残废的；其实留空才是默认该走的路。
  const autoTarget = String(autonomy.config.targetSession || '').trim();
  const leadNow = leadTarget.state();
  const autoTargetText = autoTarget
    ? '固定 ' + autoTarget
    : '跟随《墨》当前 lead（动态；'
      + (leadNow.ok ? '当前 ' + leadNow.sessionId : '尚未解析：' + String(leadNow.why || '').slice(0, 60))
      + '；解析不出 → 不下发）';
    console.log('  自主     ' + (autonomy.config.enabled
      ? '开（目标 ' + autoTargetText
        + ' · 静默 ' + autonomy.config.idleThresholdMinutes + ' 分钟 · 推宿主 '
        + (autonomy.config.pushToHost === false ? '关（也没有自跑退路）' : '开')
        + '）'
      : '关（config.autonomy.enabled 打开）'));
    if (autonomy.legacySession) {
    console.log('          ↳ 旧字段 autonomy.session="' + autonomy.legacySession + '" 不迁移 —— 它语义是「没有就新建」；要固定目标请填 autonomy.targetSession，要跟随 lead 就留空');
    }
  const lv = ledger.views();
  console.log('  台账     ' + lv.badge + ' 条未处理（等判定 ' + lv.act.length + ' / 待审计 ' + lv.audit.length + '）');
  // ★ 2026-11-10（F 切片）：哨兵配了谁做体检、结果落哪 —— 一行说清，省得去猜「为什么是 UNKNOWN」
  console.log('  哨兵     ' + (echoSentinel.doctorPath
    ? 'echo-doctor --fast（' + echoSentinel.doctorPath + '）→ ' + path.join(config.dataDir, 'echo-sentinel.json')
    : '未配置（integrations.echoDoctorPath）—— 状态台会显示 UNKNOWN，不假装健康'));
  // ★ 2026-11-10：事件接入的 start 放在这里 —— 服务已经真的在监听了，这一行之后再决定连不连。
  //   两道闸在 eventsIngress.start() 里：① enabled（mode！=off 且配置没错）② 非 readonly。
  //   它自己会打印「为什么没起」—— 不静默。
  try {
    const ir = eventsIngress.start();
    if (ir.started) {
      console.log('  事件接入 ' + ir.mode + ' → ' + ir.dir + '（本进程是这份账的唯一写者）');
    } else {
      const why = (ir.reason && (ir.reason.message || ir.reason.code)) || 'disabled';
      console.log('  事件接入 未启动：' + why);
    }
  } catch (e) {
    console.log('  事件接入 起不来（不影响主服务）：' + (e && e.message));
  }
  console.log('');
  // ★ 2026-11-10（F 切片）：启动后跑一次真探测（**没有定时器** —— 这是唯一一次自动触发）。
  //   失败不影响服务：结果只是一条 probe.ok:false 的记录，状态台会如实显示。
  echoSentinel.probeInBackground('startup')
    .then((r) => {
      if (!r || config.quiet) return;
      if (r.probe && r.probe.ok) console.log('  哨兵     首探 ' + r.state + ' · ' + r.probe.latencyMs + 'ms');
      else console.log('  哨兵     首探失败：' + ((r.probe && r.probe.error) || '未知'));
    })
    .catch(() => { /* 哨兵炸了不许影响服务 */ });
  // —— ECHO 实时增量（阶段 3）——
  // ★ 为什么放在这里：此刻服务已经在监听、事件接入已经起来，而预热还没开始。
  //   它的首轮自己延后 30 秒，所以不会和预热抢磁盘。
  // ★ 三道闸（与 events.ingress 同一条纪律）：① 显式 enabled ② 非只读 ③ 两个路径都在。
  //   任何一条不满足就**说清为什么没起**，不静默。
  try {
    const decision = decideEchoLiveStart({
      enabled: echoLiveCfg.enabled,
      readOnly: readonlyEnabled(),
      sourceRoot: echoLiveCfg.sourceRoot,
      dbPath: echoLiveCfg.dbPath || indexDbPath(config),
      dataDir: config.dataDir,
    });
    if (!decision.start) {
      const messages = {
        disabled: 'config.echoLive.enabled = false',
        'read-only': '本进程是只读模式（AGENT_SOUL_READONLY=1），它要写派生库',
        'source-unconfigured': '未配置 config.echoLive.sourceRoot（会话日志根，只读）',
        'source-missing': 'sourceRoot 不存在 ' + decision.path,
        'database-unconfigured': '未配置派生库路径',
        'database-missing': '派生库不存在 ' + decision.path + '（本器官从不建库）',
      };
      console.log('  ECHO增量 未启动：' + (messages[decision.reason] || decision.reason));
    } else {
      const st = echoLive.start();
      if (st.started) {
        console.log('  ECHO增量 每 ' + st.intervalSec + ' 秒一轮 · 源 ' + st.sourceRoot + ' → ' + st.dbPath);
        console.log('           回执 ' + echoLive.receiptFile + '（首轮延后 30s）');
      } else {
        console.log('  ECHO增量 未启动：' + (st.reason || '未知'));
      }
    }
  } catch (e) {
    console.log('  ECHO增量 起不来（不影响主服务）：' + (e && e.message));
  }

  if (indexAutoSync) {
    try { indexAutoSync.start(); } catch (e) { console.log('  索引同步 起不来（不影响主服务）：' + (e && e.message)); }
  }

  // ★ 预热：把首次访问才会算的慢活挪到启动期（用户看不见）
  __bt('warmup 即将开始');
  if (server.warmup) {
    server.warmup().then((w) => {
      // ★★★ 2026-11-17：**启动结束必须改阶段名**。
      //   实测教训：`setPhase` 定义了却从没被调用，于是 loop-stall.log 里每一条
      //   都写着 phase:"startup" —— 卡 1,435ms 也不知道是哪一段卡的，
      //   「单次阻塞 ≤200ms」这个目标因此**无法归因、也就无法修**。
      //   ★ 判据：探针记录里出现哪个阶段名，就说明那时到底在干什么。
      try { if (loopProbe && loopProbe.setPhase) loopProbe.setPhase('running'); } catch { /* ignore */ }
      console.log('  预热完成 ' + w.ms + 'ms  (' + w.steps.join(' · ') + ')');
      console.log('');
    }).catch((e) => {
      console.log('  预热失败（不影响使用）：' + (e && e.message));
      console.log('');
    });
  }

  // ★ 父进程看门狗（见 src/util/parent-watchdog.mjs）。
  //   为什么放在这里而不是文件最开头：此刻服务已经真的能用、预热也跑完了 ——
  //   **这时候「启动器没了」才是异常**。放在最前面的话，启动器恰好在这个窗口退出，
  //   我们会连一句「起来了」都没打就消失，那比多活两秒更糟。
  watchdog = installParentWatchdog();
  if (watchdog.active) console.log('  看门狗  已装（父进程退出时我会跟着退）');

  // ★ 手机通道：**第二个监听**，绑 0.0.0.0（主 server 绑 127.0.0.1，手机连不上）。
  //   单独一个端口、不带认证 —— 所以它只读最近的对话 + 能发消息，
  //   **不给文件访问、不给命令执行**。关掉它：config.chat.enabled = false。
  //   ★ 2.6 记忆同步：把《墨》账本服务一起注入（/api/memory/*，默认关，见 src/chat/README.md「记忆同步」）。
  import('./chat/mobile.mjs').then(({ startMobileChat }) => startMobileChat({
    store, loop, config, harnessRuntime, questionStore, ledgerService, log: console.log,
  }))
    .then((r) => {
      mobileChat = r;   // ★ 退出时要把这个监听也关掉（它绑的是另一个端口）
      if (r && r.started) {
        const rawUrl = (r.urls && r.urls[0]) || ('0.0.0.0:' + r.settings.port);
        const displayUrl = /^https?:\/\//i.test(String(rawUrl)) ? String(rawUrl) : ('http://' + rawUrl);
        console.log('  手机    ' + displayUrl + '  ← 同一局域网可开');
      }
      else if (r && r.reason) console.log('  手机    ' + r.reason + '（' + (r.hint || '') + '）');
    })
    .catch((e) => console.log('  手机    没起来（不影响主服务）：' + (e && e.message)));
  if (!llm.ready()) {
    console.log('  ⚠ 还没配 apiKey —— 三种填法任选一种：');
    console.log('      ① 运行 AgentSoul-Setup 安装向导，在「API 配置」页填（推荐，key 交给 DPAPI）');
    console.log('      ② 在 ' + path.join(ROOT, 'config.json') + ' 里填 llm.apiKey，或配 llm.apiKeyRef = dpapi:<providerId> / env:<变量名>');
    console.log('      ③ 设环境变量 AGENT_SOUL_KEY。填完重启即可。');
    if (config.llm.apiKeyRefError) console.log('     ↳ 引用没解出来：' + config.llm.apiKeyRefError);
    console.log('');
  }
});

// ── 优雅退出（G2a 硬前置③ · 2026-11-09）────────────────────────────────────
//
// ★ 改之前这里只有三行：
//     for (const sig of ['SIGINT','SIGTERM']) process.on(sig, () => server.close(() => process.exit(0)));
//   全文没有 closeAll / saveIndexCache，store.mjs 也没有 exit 兜底。后果是实测出来的：
//   服务跑起来之后追加的所有帧，**索引缓存一个字都没写回去**
//   （data/_index.cache 停在启动那一刻，72.6MB；_index.fp 也一起停住），
//   于是下次启动 fp 里的 size:mtime 大面积对不上 → 逐个会话重读 index.jsonl 重建索引。
//   「关了再开就慢」不是玄学，就是这条路没走。
//
// ★ 顺序为什么是「先停止收活 → 再冲缓存」，不能反：
//   反过来的话 HTTP 还在接活，而 store 的写句柄已经关了 ——
//   那不是优雅退出，那是关灯之后再让人进门。
//
// ★ 为什么在 process.on('exit') 里也做一次：exit 里只能跑同步代码，
//   而 store 的落盘恰好全是同步的（writeFileSync / closeSync）—— 所以这条路真兜得住
//   「父进程看门狗判死」「uncaught 之后进程退出」这些不走信号的退出。
//   ★ 它兜不住 taskkill /F 和断电：那两种没有任何钩子会跑。
//     判据：data/shutdown.log 里有没有对应那一行 —— 没有就是被硬杀的。

const SHUTDOWN_TIMEOUT_MS = Math.max(
  200,
  Number(process.env.AGENT_SOUL_SHUTDOWN_TIMEOUT_MS) ||
  Number(config.shutdown && config.shutdown.timeoutMs) ||
  5000
);

// ★ shuttingDown 已在同步段之前声明（tick 的 shouldStop 读它）
let shutdownLogged = false;  // ★ 日志只写一行 —— exit 兜底会回头看一眼它
let httpDrained = null;      // null=还没试 / true=关干净了

/** 缓存文件指纹 —— 判断「这一次到底写没写进去」，不拿返回值猜 */
function cacheStamp() {
  try { const st = fs.statSync(store.cacheFile); return st.size + ':' + st.mtimeMs; } catch { return '0:0'; }
}

/** 退出路径里唯一必须同步的那一段：冲索引缓存 + 关句柄。正常退出与 exit 兜底共用。 */
function flushStoreSync() {
  const dirty = store.ixDirty === true;
  const before = cacheStamp();
  let rows = 0;
  let error = null;
  try { rows = store.saveIndexCache(); } catch (e) { error = String((e && e.message) || e); }
  const wrote = cacheStamp() !== before;
  let closed = false;
  try { store.closeAll(); closed = true; } catch (e) { error = error || String((e && e.message) || e); }
  return {
    // ★ 不脏也算保存成功：磁盘上那份就是最新，没丢东西。
    //   只有「脏了但文件没变」才是真失败 —— 那才是下次要重建的原因。
    cacheSaved: dirty ? wrote : before !== '0:0',
    cacheDirty: dirty,
    cacheRows: rows,
    fdsClosed: closed,
    ...(error ? { cacheError: error } : {}),
  };
}

/** 写一行结构化日志。★ 只有它能写，所以每次退出最多一行。 */
function recordShutdown(reason, graceful, t0, extra) {
  if (shutdownLogged) return null;
  shutdownLogged = true;
  const rec = {
    at: new Date().toISOString(),
    reason: String(reason || 'unknown'),
    graceful: !!graceful,
    ...flushStoreSync(),
    ms: Date.now() - t0,
    pid: process.pid,
    ...(extra || {}),
  };
  try {
    fs.mkdirSync(config.dataDir, { recursive: true });
    fs.appendFileSync(path.join(config.dataDir, 'shutdown.log'), JSON.stringify(rec) + '\n', 'utf8');
  } catch {
    // ★ 日志写不进去也不许挡着退出。退出路径上抛异常是最坏的结果 ——
    //   它会盖掉原本那个「为什么要退」的原因。
  }
  // ★ B1：退出时把自己的锁删掉（只删自己那把）。失败不许挡退出。
  try { releaseSingleInstance(coreLockHandle); } catch { /* 同上 */ }
  return rec;
}

/** 完整关闭流程（可 await）；SIGINT / SIGTERM / shutdown / restart-core 走这条 */
async function shutdown(reason, opts = {}) {
  const exitCode = Number.isInteger(opts && opts.exitCode) ? opts.exitCode : 0;
  const spawnRestart = Boolean(opts && opts.spawnRestart === true);
  if (shuttingDown) {
    if (!config.quiet) console.log('\n（已经在关闭中，' + reason + ' 忽略）');
    return;
  }
  shuttingDown = true;
  const t0 = Date.now();
  // ★ 2026-11-11：退出耗时分在哪些阶段 —— 写进 shutdown.log 的 stages 字段。
  //   起因：连续四五次退出全是 shell:timeout / ms≈5300 / cacheDirty，但**不知道卡在哪一步**。
  //   盲改超时值只会把「5 秒强退」变成「10 秒强退」，cacheDirty 照旧。先量，再改。
  const stages = {};
  const mark = (k) => { stages[k] = Date.now() - t0; };
  if (!config.quiet) console.log('\n' + (spawnRestart ? '重启中…' : '关闭中…') + '（' + reason + '，最多等 ' + SHUTDOWN_TIMEOUT_MS + 'ms）');

  const triggerRestartRespawnIfNeeded = () => {
    if (!spawnRestart) return;
    // 若由外部守护进程（如 agent-soul-desktop / kernel）显式声明托管，交由守护进程按退出码 75 拉起
    if (process.env.AGENT_SOUL_SUPERVISED === '1') return;
    try {
      const child = spawn(process.execPath, process.argv.slice(1), {
        cwd: process.cwd(),
        detached: true,
        stdio: 'ignore',
        windowsHide: true,
        env: {
          ...process.env,
          AGENT_SOUL_RESTARTED_FROM_PID: String(process.pid),
        },
      });
      child.unref();
    } catch (e) {
      if (!config.quiet) console.error('  [重启] 拉起新 Core 进程失败：' + String((e && e.message) || e).slice(0, 120));
    }
  };

  // ★ 超时保底：到点就自己收尾。★ 它必须能在「什么都没关掉」的状态下
  //   也把缓存写下去 —— 所以走的是同一个 recordShutdown，不是另开一条路。
  const hardTimer = setTimeout(() => {
    httpDrained = false;
    const rec = recordShutdown(reason + ':timeout', false, t0, { forced: true, httpDrained: false, stages, exitCode, restarting: spawnRestart });
    if (!config.quiet && rec) {
      console.error('  强退（等满 ' + SHUTDOWN_TIMEOUT_MS + 'ms）· 索引缓存 ' + (rec.cacheSaved ? '已落盘' : '未落盘'));
    }
    triggerRestartRespawnIfNeeded();
    process.exit(exitCode);
  }, SHUTDOWN_TIMEOUT_MS);
  hardTimer.unref?.();   // ★ 不许它成为「进程不退」的理由

  // ★★ 2026-11-10：**先叫停正在跑的异步同步轮次**，再往下走。
  //   取消是令牌式的：那一轮在下一次让出时发现令牌变了，立刻 saveState 后返回。
  //   ★ 这里最多等 1000ms —— 「等长帧解析全部结束」是绝对不允许的
  //     （39MB 单文件 3.3 秒，那正是 5 秒超时与 graceful:false 的来源）。
  //     无上限的那一段只留给「让出本身」，它几毫秒。
  try { if (syncRuntime) syncRuntime.cancelSync('shutdown'); } catch {}
  try { if (codingController && typeof codingController.close === 'function') codingController.close(); } catch {}
  // ★★ 2026-11-11：1000ms → 200ms。诊断结论（shutdown.log 的 stages 一直是空对象，
  //   说明 mark('quiesce') 一次都没执行 —— 卡就卡在这一行）：
  //   syncQuiesce 自己的超时用 setTimeout，而它要等的那个轮次正在做**同步大文件解析**
  //   （注释里写过实测 39MB 单文件 3.3 秒）。事件循环被同步段占死时，
  //   1000ms 的定时器回调根本排不上，于是它一路等到壳的 5 秒强杀 ——
  //   而 hardTimer 也排在同一队列里，最后是**强杀**收场，graceful=false。
  //   等它不会让数据更安全：退出时那一轮无论如何都会被 process.exit 带走。
  //   等它只会把「优雅退出」变成「被壳超时强杀」，那是更糟的一种。
  try { if (syncRuntime) await syncRuntime.syncQuiesce(200); } catch {}
  mark('quiesce');

  // ① 停掉定期活：关闭过程中不许再开新活
  try { sched.stop(); } catch {}
  // ★★ 事件接入必须先停：WS/轮询一停就不会再有 append，之后 recordShutdown 里的
  //   store.closeAll() 才是干净的（顺序反了就是关灯之后还让人进门 —— 那条教训是这个项目付过的）。
  try { eventsIngress.stop('shutdown'); } catch {}
  // ★ ECHO 增量：先把子进程杀掉，再往下走。它的游标在库里、不在内存里，
  //   所以被杀最多丢一轮，下一轮从上一代已提交的位置继续，**不会重读全量**。
  try { echoLive.stop('shutdown'); } catch {}
  try { echoEmbedderManager.close(); } catch {}
  try { disposeEchoAuthorityWorkers(); } catch {}
  try { if (ledgerService && typeof ledgerService.close === 'function') ledgerService.close(); } catch {}
  try { if (leadMetaStore) leadMetaStore.close(); } catch {}
  try { if (watchdog && watchdog.stop) watchdog.stop(); } catch {}
  // ★ 2026-11-11：后台任务要跟着收 —— 否则每次关软件都留下一串孤儿 cmd.exe。
  try { if (indexAutoSync) indexAutoSync.stop(); } catch {}
  try { setAurabotGlobalTools(null); } catch {}
  try { if (sessionRouter && typeof sessionRouter.setAurabotProvider === 'function') sessionRouter.setAurabotProvider(null); } catch {}
  try { if (aurabotCoordinator && typeof aurabotCoordinator.dispose === 'function') aurabotCoordinator.dispose(); } catch {}
  try { disposeTeamSse(); } catch {}
  try { if (teamHub && typeof teamHub.dispose === 'function') await teamHub.dispose(); } catch {}
  try { if (codexEngine && typeof codexEngine.dispose === 'function') codexEngine.dispose(); } catch {}
  try { if (cognitiveHub && typeof cognitiveHub.dispose === 'function') cognitiveHub.dispose(); } catch {}
  try { await pluginHost.disposeAll(); } catch {}
  try { await mcpClientHub.disposeAll(); } catch {}
  try { if (soulToolsBridge) soulToolsBridge.dispose(); } catch {}
  try { harnessRuntime.dispose('shutdown'); } catch {}
  try { loop.dispose?.(); } catch {}
  try { disposeCoderTools(); } catch {}
  try { if (dshTurbo && dshTurbo.isAvailable()) await dshTurbo.stopProxy(1200); } catch {}
  try { if (dshTurbo) dshTurbo.dispose(); } catch {}
  try { if (echoKernel && typeof echoKernel.close === 'function') echoKernel.close(); } catch {}
  try { jobManager.killAll('shutdown'); } catch {}
  try { disposeAllVmManagers(); } catch {}
  try { await kernel.stop(); } catch {}
  mark('stopTimers');

  // ①-b ★★ 2026-11-11：**先关宿主 WS**，再关监听。
  //   顺序有讲究：server.close 只等 HTTP 连接；WS 是 upgrade 出来的，它不认那套。
  //   不先关它，close 的回调永远不来 —— 实证 stages 里根本没有 closeServer。
  try { control && typeof control.closeAll === 'function' && control.closeAll('shutdown'); } catch {}
  mark('closeHosts');

  // ② 关监听（**带硬上限**，不无限等）
  //
  // ★★ 2026-11-11 诊断实证：stages 一直是 {"quiesce":1,"stopTimers":1} 然后就没有 closeServer ——
  //   也就是卡死在这一段。而 shutdown.log 的 ms 恒为 ~5100，正好等于壳的 5 秒超时。
  //   原因：`server.close()` 会**一直等所有连接自己断开**，而 `closeAllConnections()`
  //   **不关 WebSocket** —— bridge 那条 /control 的 WS 是长连接，它不断，close 回调就永远不来。
  //   【因此】这里加一个硬上限：800ms 内没关干净就往下走。
  //   退出时不需要「所有连接都体面断开」，需要的是「缓存写完、进程干净退出」。
  await Promise.race([
    new Promise((resolve) => {
      let done = false;
      const fin = (ok) => { if (!done) { done = true; httpDrained = ok; resolve(); } };
      try {
        server.close(() => fin(true));
        server.closeIdleConnections?.();
        const grace = Math.min(600, Math.max(0, Math.floor(SHUTDOWN_TIMEOUT_MS / 2)));
        setTimeout(() => { try { server.closeAllConnections?.(); } catch {} }, grace).unref?.();
      } catch { fin(true); }
    }),
    new Promise((resolve) => setTimeout(() => resolve(), 800).unref?.()),
  ]);
  mark('closeServer');
  try { if (mobileChat && typeof mobileChat.stop === 'function') mobileChat.stop(); else if (mobileChat && mobileChat.server) mobileChat.server.close(); } catch {}
  try {
    const { closeEchoReaders } = await import('./adapters/mcp-tools.mjs');
    closeEchoReaders();
  } catch {}

  // ③④ 冲缓存 + 写日志（同步，不会被上面任何超时打断）
  const rec = recordShutdown(reason, true, t0, { httpDrained, stages, exitCode, restarting: spawnRestart });
  clearTimeout(hardTimer);
  if (!config.quiet && rec) {
    console.log('  已退出 ' + rec.ms + 'ms · 索引 ' + (rec.cacheSaved ? '缓存已落盘' : '缓存未落盘')
      + '（' + rec.cacheRows + ' 行）· 日志 ' + path.join(config.dataDir, 'shutdown.log'));
  }
  triggerRestartRespawnIfNeeded();
  process.exit(exitCode);
}

for (const sig of ['SIGINT', 'SIGTERM']) {
  process.on(sig, () => { shutdown(sig).catch(() => process.exit(0)); });
}

// ★ 最后一道网：不走信号的退出（父进程看门狗、uncaught、显式 process.exit）
//   ★ 这里只能同步；而且绝不许再抛 —— 退出路径上抛异常会把真正的死因盖掉。
process.on('exit', (code) => {
  // ★ 不走信号时的兜底：先把接入停掉（不再收、不再写账），再记退出账。
  //   finalSnapshot:false —— 退出路径上不再多写一个文件，账由 recordShutdown 收尾。
  try { eventsIngress.stop('exit:' + code, { finalSnapshot: false }); } catch {}
  try {
    if (shutdownLogged) return;   // 正常路径已经记过账，不重复
    recordShutdown('exit:' + code, false, Date.now(), { via: 'exit', exitCode: code });
  } catch { /* 兜底的兜底 */ }
});

