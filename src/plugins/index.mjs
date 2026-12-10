// AgentSoul v4 内置核心插件注册清单组装器
//
// 职责：
//   1. 提供开箱即用、零副作用的内置示范插件 `soul-echo-telemetry`（只读路由 + 诊断工具 + MCP 工具 + 共享服务），
//      用于即时验证 PluginHost 的热加载、隔离日志与时光机快照体验。
//   2. 提供统一的 `createBuiltinPluginDescriptors(deps)`，方便 Lead 在 core-entry.mjs 中
//      将 `dsh-harness-plugin`、`peer-watchdog-plugin` 及其他内置能力适配插件无缝接入 PluginHost。

import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { PLUGIN_ID_RE } from '../kernel/plugin-host.mjs';
import { createCompanionWhatToEatPlugin } from './companion-what-to-eat.mjs';

/**
 * 将插件模块或描述符标准化为 PluginHost 可直接注册的内置描述符。
 */
export function normalizePluginDescriptor(raw, defaults = {}) {
  if (!raw || typeof raw !== 'object') return null;
  const mod = raw.default && typeof raw.default === 'object' ? raw.default : raw;
  const meta = (mod.meta && typeof mod.meta === 'object') ? mod.meta : {};
  const id = String(mod.id || meta.id || defaults.id || '').trim();
  if (!PLUGIN_ID_RE.test(id)) return null;

  const activate = typeof mod.activate === 'function' ? mod.activate : defaults.activate;
  const entryPath = typeof mod.entryPath === 'string' && mod.entryPath.trim()
    ? mod.entryPath.trim()
    : (typeof defaults.entryPath === 'string' && defaults.entryPath.trim() ? defaults.entryPath.trim() : undefined);

  if (typeof activate !== 'function' && !entryPath) return null;

  return {
    id,
    name: String(mod.name || meta.name || defaults.name || id),
    version: String(mod.version || meta.version || defaults.version || '1.0.0'),
    description: String(mod.description || meta.description || defaults.description || ''),
    category: String(mod.category || meta.category || defaults.category || 'core'),
    enabled: mod.enabled !== undefined ? Boolean(mod.enabled) : (defaults.enabled !== false),
    capabilities: Array.isArray(mod.capabilities)
      ? [...mod.capabilities]
      : (Array.isArray(meta.capabilities) ? [...meta.capabilities] : [...(defaults.capabilities || [])]),
    requires: Array.isArray(mod.requires)
      ? [...mod.requires]
      : (Array.isArray(meta.requires) ? [...meta.requires] : [...(defaults.requires || [])]),
    ...(entryPath ? { entryPath } : {}),
    ...(typeof activate === 'function' ? { activate } : {}),
    ...(typeof mod.deactivate === 'function' ? { deactivate: mod.deactivate } : {}),
    meta: { ...meta, ...(defaults.meta || {}) },
  };
}

/**
 * 内置轻量示范插件：`soul-echo-telemetry`
 * - 零副作用（绝不落盘、绝不改外部状态）
 * - 支持热重载（每次 reload 重新初始化计时器、重挂工具/路由/事件订阅）
 * - 暴露只读 HTTP 路由 `/api/p/soul-echo-telemetry/status`、诊断工具 `soul_telemetry_ping`、
 *   只读 MCP 工具 `soul_telemetry_status` 与共享服务 `telemetry`
 */
export function createSoulEchoTelemetryPlugin() {
  let bootGeneration = 0;

  return {
    id: 'soul-echo-telemetry',
    name: '灵魂回声遥测（内置示范）',
    version: '1.0.0',
    description: '零副作用轻量遥测示范插件：提供只读状态路由、诊断工具、只读 MCP 探针与插件事件计数，支持零重启热重载验证',
    category: 'telemetry',
    enabled: true,
    capabilities: ['tool', 'mcp', 'route', 'service', 'event'],
    requires: [],
    meta: {
      builtinDemo: true,
      readOnly: true,
      route: '/api/p/soul-echo-telemetry/status',
    },

    activate(ctx) {
      bootGeneration += 1;
      const gen = bootGeneration;
      const startedAt = Date.now();
      const startedIso = new Date(startedAt).toISOString();
      const recentEvents = [];
      const notes = [];
      let observedEvents = 0;

      const snapshot = () => {
        const hostServiceKeys = Object.keys(ctx.services || {}).sort();
        return {
          ok: true,
          plugin: ctx.id,
          version: ctx.meta.version,
          generation: gen,
          startedAt: startedIso,
          uptimeMs: Date.now() - startedAt,
          observedEvents,
          recentEvents: recentEvents.slice(-10),
          hostServices: hostServiceKeys,
          notesCount: notes.length,
        };
      };

      // 1. 订阅插件内核生命周期事件（卸载时自动退订）
      ctx.on('plugin:*', (ev) => {
        observedEvents += 1;
        recentEvents.push({
          type: ev && ev.type ? String(ev.type) : 'unknown',
          at: ev && ev.at ? ev.at : Date.now(),
        });
        if (recentEvents.length > 20) recentEvents.splice(0, recentEvents.length - 20);
      });

      // 2. 注册跨插件只读共享服务
      ctx.registerService('telemetry', {
        snapshot,
        recordNote(tag) {
          const clean = String(tag || '').trim().slice(0, 80);
          if (!clean) return false;
          notes.push({ tag: clean, at: new Date().toISOString() });
          if (notes.length > 30) notes.splice(0, notes.length - 30);
          return true;
        },
        listNotes() {
          return notes.map((n) => ({ ...n }));
        },
      });

      // 3. 注册只读诊断 Agent 工具
      ctx.registerTool({
        name: 'soul_telemetry_ping',
        description: '读取内置遥测插件的只读运行态与热重载代际计数（零副作用）',
        parameters: {
          type: 'object',
          properties: {
            tag: { type: 'string', description: '可选诊断标记（仅内存回显）' },
          },
        },
        digest: {
          kind: 'json',
          targetArgs: ['tag'],
          foldPolicy: 'turn-end',
        },
        handler: async (args = {}) => ({
          ...snapshot(),
          ...(args && args.tag ? { tag: String(args.tag).slice(0, 64) } : {}),
        }),
      });

      // 4. 注册只读动态 MCP 工具
      ctx.registerMcpTool({
        name: 'soul_telemetry_status',
        description: '获取 AgentSoul 插件微内核遥测示范状态（只读，不落盘）',
        readOnly: true,
        inputSchema: {
          type: 'object',
          properties: {},
        },
        handler: async () => snapshot(),
      });

      // 5. 注册只读动态 HTTP 路由
      ctx.registerRoute('GET', '/api/p/soul-echo-telemetry/status', () => snapshot());

      ctx.onDispose(() => {
        ctx.log('遥测插件第 ' + gen + ' 代实例已清理（累计观测事件 ' + observedEvents + ' 条）');
      });

      ctx.log('遥测插件第 ' + gen + ' 代实例已激活');
    },

    deactivate() {
      // 无外部句柄需要额外关闭；全部资源由 PluginContext 自动回收
    },
  };
}

/**
 * 统一组装内置核心插件描述符清单。
 *
 * @param {object} deps
 * @param {boolean} [deps.includeTelemetry=true] 是否包含内置示范遥测插件
 * @param {object|Function} [deps.dshHarnessPlugin] 可选 DSH Harness 适配插件（对象或工厂函数）
 * @param {object|Function} [deps.peerWatchdogPlugin] 可选 Peer Watchdog 守护插件（对象或工厂函数）
 * @param {Array<object|Function>} [deps.extraPlugins] 额外内置插件描述符或工厂函数列表
 * @returns {Array<object>} 标准化后的内置插件描述符数组
 */
export function createBuiltinPluginDescriptors(deps = {}) {
  const descriptors = [];
  const seen = new Set();

  const pushNormalized = (candidate, defaults) => {
    if (!candidate) return;
    const resolved = typeof candidate === 'function' ? candidate(deps) : candidate;
    const norm = normalizePluginDescriptor(resolved, defaults);
    if (!norm || seen.has(norm.id)) return;
    seen.add(norm.id);
    descriptors.push(norm);
  };

  if (deps.includeTelemetry !== false) {
    pushNormalized(createSoulEchoTelemetryPlugin(), { category: 'telemetry' });
  }

  if (deps.includeWhatToEat !== false) {
    pushNormalized(createCompanionWhatToEatPlugin(), { category: 'companion' });
  }

  // 预留标准内置插件槽位：由 Lead 按需传入对应模块或工厂函数，避免强耦合未创建文件
  if (deps.dshHarnessPlugin) {
    pushNormalized(deps.dshHarnessPlugin, {
      id: 'dsh-harness-plugin',
      name: 'DSH 宿主桥接插件',
      category: 'harness',
    });
  }

  if (deps.peerWatchdogPlugin) {
    pushNormalized(deps.peerWatchdogPlugin, {
      id: 'peer-watchdog-plugin',
      name: '对等守护看门狗插件',
      category: 'watchdog',
    });
  }

  if (Array.isArray(deps.extraPlugins)) {
    for (const item of deps.extraPlugins) {
      pushNormalized(item, { category: 'core' });
    }
  }

  return descriptors;
}

// ═══════════════════════════════════════════════════════════
// 一等原生插件（first-class native plugins）
//
// ★ 为什么需要：soul-swarm / agent-committee / dejavu 是随发行版分发的
//   目录式插件（plugins/<id>/index.mjs），不需要用户手工装到 dataDir/plugins。
//   这一组函数把它们纳入「内置描述符」，让 PluginHost 和 HPA 都能直接装载。
//
// ★ 来源：v4main 分支的同名实现（移植到 dev，保持两侧行为一致）。
// ═══════════════════════════════════════════════════════════

const HERE_DIR = path.dirname(fileURLToPath(import.meta.url));

/**
 * 定位「发行版自带的 plugins 目录」。
 * 两处候选：仓库布局 <root>/plugins、安装包布局 <installRoot>/plugins。
 */
function resolveDefaultRepoPluginsDir() {
  const candidates = [
    path.resolve(HERE_DIR, '..', '..', 'plugins'),
    // 兼容发行包安装布局 app/<version>/src/plugins -> <installRoot>/plugins
    path.resolve(HERE_DIR, '..', '..', '..', '..', 'plugins'),
  ];
  for (const dir of candidates) {
    if (fs.existsSync(dir)) return dir;
  }
  return candidates[0];
}

const DEFAULT_REPO_PLUGINS_DIR = resolveDefaultRepoPluginsDir();

/** 一等原生插件的 id 白名单 */
export const FIRST_CLASS_REPO_PLUGIN_IDS = Object.freeze([
  'soul-swarm',
  'agent-committee',
  'dejavu',
  'always-on-intent',
  'acp-harness',
]);

/**
 * 把发行版自带的一等插件目录转成内置描述符。
 *
 * @param {object} [opts]
 * @param {string} [opts.repoPluginsDir] 仓库插件目录（缺省自动定位）
 * @param {string|null} [opts.userPluginsDir] 用户插件目录（用于避让旧副本）
 * @param {string[]} [opts.ids] 要纳入的插件 id
 * @returns {Array} 描述符数组（每条带 entryPath）
 */
export function createFirstClassRepoPluginDescriptors({
  repoPluginsDir = DEFAULT_REPO_PLUGINS_DIR,
  userPluginsDir = null,
  ids = FIRST_CLASS_REPO_PLUGIN_IDS,
} = {}) {
  const out = [];
  if (!repoPluginsDir || !fs.existsSync(repoPluginsDir)) return out;

  for (const id of (Array.isArray(ids) ? ids : FIRST_CLASS_REPO_PLUGIN_IDS)) {
    const cleanId = String(id || '').trim();
    if (!PLUGIN_ID_RE.test(cleanId)) continue;

    const pluginDir = path.join(repoPluginsDir, cleanId);
    const manifestPath = path.join(pluginDir, 'plugin.json');
    if (!fs.existsSync(manifestPath)) continue;

    let mf = null;
    try {
      mf = JSON.parse(fs.readFileSync(manifestPath, 'utf8').replace(/^﻿/, ''));
    } catch {
      continue;
    }
    if (!mf || typeof mf !== 'object') continue;

    // 若用户目录已有同 id 插件：仅当用户副本未写 version 或 version >= 仓库内置版本时
    // 主动避让；旧版残余副本（如历史拷贝的 0.4.1）不得遮蔽更新的一等内置核心。
    if (userPluginsDir) {
      const userManifestPath = path.join(userPluginsDir, cleanId, 'plugin.json');
      if (fs.existsSync(userManifestPath)) {
        let userMf = null;
        try {
          userMf = JSON.parse(fs.readFileSync(userManifestPath, 'utf8').replace(/^﻿/, ''));
        } catch {
          userMf = null;
        }
        if (userMf && typeof userMf === 'object') {
          const userVer = String(userMf.version || '');
          const repoVer = String(mf.version || '');
          // 用户副本没写 version 或版本 >= 仓库版 → 让给用户副本
          if (!userVer || (userVer && compareSemverLoose(userVer, repoVer) >= 0)) {
            continue;
          }
        }
      }
    }

    const entryPath = path.join(pluginDir, 'index.mjs');
    if (!fs.existsSync(entryPath)) continue;

    out.push({
      id: cleanId,
      name: String(mf.name || cleanId),
      version: String(mf.version || '0.0.0'),
      description: String(mf.description || ''),
      category: String(mf.category || 'plugin'),
      enabled: mf.enabled !== false,
      capabilities: Array.isArray(mf.capabilities) ? [...mf.capabilities] : [],
      requires: Array.isArray(mf.requires) ? [...mf.requires] : [],
      entryPath,
      meta: { ...(mf.meta && typeof mf.meta === 'object' ? mf.meta : {}), firstClassNative: true },
    });
  }

  // 自动扫描同目录下的第三方 HPA 插件（支持 plugin.json 或 manifest.json）
  const seen = new Set(out.map((p) => p.id));
  try {
    for (const ent of fs.readdirSync(repoPluginsDir, { withFileTypes: true })) {
      if (!ent.isDirectory() || ent.name === 'test' || ent.name.startsWith('.')) continue;
      const pluginDir = path.join(repoPluginsDir, ent.name);
      const mfPath = fs.existsSync(path.join(pluginDir, 'plugin.json'))
        ? path.join(pluginDir, 'plugin.json')
        : path.join(pluginDir, 'manifest.json');
      if (!fs.existsSync(mfPath)) continue;
      let mf = null;
      try { mf = JSON.parse(fs.readFileSync(mfPath, 'utf8').replace(/^\uFEFF/, '')); } catch { continue; }
      if (!mf || typeof mf !== 'object') continue;
      const cleanId = String(mf.id || ent.name).trim();
      if (!PLUGIN_ID_RE.test(cleanId) || seen.has(cleanId)) continue;
      const entryPath = path.join(pluginDir, String(mf.main || 'index.mjs'));
      if (!fs.existsSync(entryPath)) continue;
      seen.add(cleanId);
      out.push({
        id: cleanId,
        name: String(mf.name || cleanId),
        version: String(mf.version || '1.0.0'),
        description: String(mf.description || ''),
        category: String(mf.category || 'plugin'),
        enabled: mf.enabled !== false,
        capabilities: Array.isArray(mf.capabilities) ? [...mf.capabilities] : ['tool'],
        requires: Array.isArray(mf.requires) ? [...mf.requires] : [],
        entryPath,
        meta: { ...(mf.meta && typeof mf.meta === 'object' ? mf.meta : {}), externalHpa: true },
      });
    }
  } catch { /* 扫描失败不影响内置核心 */ }

  return out;
}

/** 宽松版语义化比较：只比数字段，拿不准就当相等（0） */
function compareSemverLoose(a, b) {
  const pa = String(a).split('.').map((x) => parseInt(x, 10) || 0);
  const pb = String(b).split('.').map((x) => parseInt(x, 10) || 0);
  const n = Math.max(pa.length, pb.length);
  for (let i = 0; i < n; i++) {
    const x = pa[i] || 0;
    const y = pb[i] || 0;
    if (x !== y) return x < y ? -1 : 1;
  }
  return 0;
}
