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

const HERE_DIR = path.dirname(fileURLToPath(import.meta.url));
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
export const FIRST_CLASS_REPO_PLUGIN_IDS = Object.freeze([
  'soul-swarm',
  'agent-committee',
  'dejavu',
  'always-on-intent',
  'soul-vm-bridge',
]);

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

  const mergedMeta = { ...meta, ...(defaults.meta || {}) };
  if (!mergedMeta.ui) {
    const fallbackUi = (mod.ui && typeof mod.ui === 'object')
      ? { ...mod.ui }
      : ((mod.panelUrl || mod.webUrl) ? { webUrl: mod.panelUrl || mod.webUrl } : null);
    if (fallbackUi) mergedMeta.ui = fallbackUi;
  }

  return {
    id,
    name: String(mod.name || meta.name || defaults.name || id),
    version: String(mod.version || meta.version || defaults.version || '1.0.0'),
    description: String(mod.description || meta.description || defaults.description || ''),
    category: String(mod.category || meta.category || defaults.category || 'core'),
    ns: String(mod.ns || meta.ns || defaults.ns || 'standard'),
    spc: String(mod.spc || meta.spc || defaults.spc || '1.0'),
    isolation: String(mod.isolation || meta.isolation || defaults.isolation || 'worker'),
    enabled: mod.enabled !== undefined ? Boolean(mod.enabled) : (defaults.enabled !== false),
    capabilities: Array.isArray(mod.capabilities)
      ? [...mod.capabilities]
      : (Array.isArray(meta.capabilities) ? [...meta.capabilities] : [...(defaults.capabilities || [])]),
    requires: Array.isArray(mod.requires)
      ? [...mod.requires]
      : (Array.isArray(meta.requires) ? [...meta.requires] : [...(defaults.requires || [])]),
    optional: Array.isArray(mod.optional)
      ? [...mod.optional]
      : (Array.isArray(meta.optional) ? [...meta.optional] : [...(defaults.optional || [])]),
    ...(entryPath ? { entryPath } : {}),
    ...(typeof activate === 'function' ? { activate } : {}),
    ...(typeof mod.deactivate === 'function' ? { deactivate: mod.deactivate } : {}),
    meta: mergedMeta,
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
    ns: 'standard',
    spc: '1.0',
    isolation: 'inline',
    enabled: true,
    capabilities: ['tool', 'mcp', 'route', 'service', 'event'],
    requires: [],
    optional: [],
    meta: {
      builtinDemo: true,
      readOnly: true,
      route: '/api/p/soul-echo-telemetry/status',
      ui: {
        nativePanel: 'echo',
        webUrl: '/echo',
        navLabel: 'ECHO 遥测',
      },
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

  if (deps.includeCompanionWhatToEat !== false) {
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

function compareSemver(a, b) {
  const pa = String(a || '').trim().replace(/^v/i, '').split('.').map((x) => parseInt(x, 10) || 0);
  const pb = String(b || '').trim().replace(/^v/i, '').split('.').map((x) => parseInt(x, 10) || 0);
  const len = Math.max(pa.length, pb.length, 3);
  for (let i = 0; i < len; i++) {
    const da = pa[i] || 0;
    const db = pb[i] || 0;
    if (da > db) return 1;
    if (da < db) return -1;
  }
  return 0;
}

/**
 * 将仓库内置的一等核心插件（soul-swarm / agent-committee / dejavu / always-on-intent）转换为内置描述符：
 *   - 无需用户手动复制到 <dataDir>/plugins 即可开箱启用（含全部 /api/p/* 兼容路由与 MCP 工具）；
 *   - 若用户目录 userPluginsDir 已安装同 id 副本：
 *     · 若用户副本未声明版本或版本 >= 内置版本，自动让位给用户副本；
 *     · 若用户副本为明显过期的旧版本（version < 内置版本，如旧版 soul-swarm 0.4.1），
 *       则优先加载更新的仓库内置版本，避免旧代码遮蔽新 API（同时保留用户 data/ 目录中的运行时数据）。
 */
export function createFirstClassRepoPluginDescriptors({
  repoPluginsDir = DEFAULT_REPO_PLUGINS_DIR,
  userPluginsDir = null,
  ids = FIRST_CLASS_REPO_PLUGIN_IDS,
  readonly = false,
} = {}) {
  const out = [];
  if (!repoPluginsDir || !fs.existsSync(repoPluginsDir)) return out;

  for (const id of (Array.isArray(ids) ? ids : FIRST_CLASS_REPO_PLUGIN_IDS)) {
    const cleanId = String(id || '').trim();
    if (!PLUGIN_ID_RE.test(cleanId)) continue;

    const pluginDir = path.join(repoPluginsDir, cleanId);
    const pluginJsonPath = path.join(pluginDir, 'plugin.json');
    const altManifestPath = path.join(pluginDir, 'manifest.json');
    const manifestPath = fs.existsSync(pluginJsonPath) ? pluginJsonPath : altManifestPath;
    if (!fs.existsSync(manifestPath)) continue;

    let mf = null;
    try {
      mf = JSON.parse(fs.readFileSync(manifestPath, 'utf8').replace(/^\uFEFF/, ''));
    } catch {
      continue;
    }
    if (!mf || typeof mf !== 'object') continue;

    // 若用户目录已有同 id 插件：仅当用户副本未写 version 或 version 严格高于仓库内置版本（>）时主动避让；
    // 同版本号或更低版本的旧用户副本不得遮蔽官方修复的一等内置核心。
    if (userPluginsDir) {
      const userPluginJson = path.join(userPluginsDir, cleanId, 'plugin.json');
      const userAltManifest = path.join(userPluginsDir, cleanId, 'manifest.json');
      const userManifestPath = fs.existsSync(userPluginJson) ? userPluginJson : userAltManifest;
      if (fs.existsSync(userManifestPath)) {
        let userMf = null;
        try {
          userMf = JSON.parse(fs.readFileSync(userManifestPath, 'utf8').replace(/^\uFEFF/, ''));
        } catch {}
        const userVer = userMf && userMf.version ? String(userMf.version).trim() : '';
        const repoVer = String(mf.version || '1.0.0').trim();
        if (!userVer || compareSemver(userVer, repoVer) > 0) {
          continue;
        }
      }
    }

    const mainRel = String(mf.main || 'index.mjs').trim();
    const entryPath = path.resolve(pluginDir, mainRel);
    if (!fs.existsSync(entryPath)) continue;

    const requires = Array.isArray(mf.requires) ? mf.requires.map(String) : [];
    if (cleanId === 'agent-committee' && !requires.includes('soul-swarm')) {
      requires.push('soul-swarm');
    }

    // 安全默认：高权虚拟机操控桥接插件（soul-vm-bridge）默认关闭，需用户显式启用后才向对话工具集暴露 VM 工具。
    const defaultEnabled = cleanId === 'soul-vm-bridge' ? false : true;
    const enabled = mf.enabled !== undefined ? Boolean(mf.enabled) : defaultEnabled;

    const norm = normalizePluginDescriptor({
      id: cleanId,
      name: String(mf.name || cleanId),
      version: String(mf.version || '1.0.0'),
      description: String(mf.description || ''),
      category: String(mf.category || (cleanId === 'dejavu' ? 'cognitive' : 'team')),
      enabled,
      capabilities: Array.isArray(mf.capabilities) ? mf.capabilities.map(String) : ['service', 'route', 'mcp'],
      requires,
      entryPath,
      ...(mf.ui && typeof mf.ui === 'object' ? { ui: mf.ui } : {}),
      ...(mf.panelUrl ? { panelUrl: mf.panelUrl } : {}),
      ...(mf.webUrl ? { webUrl: mf.webUrl } : {}),
      meta: {
        ...(mf.meta && typeof mf.meta === 'object' ? mf.meta : {}),
        firstClassNative: true,
        ...(readonly ? { readonly: true } : {}),
      },
    });
    if (norm) out.push(norm);
  }
  return out;
}
