/**
 * 既视感 3.0 插件配置与路径解析（零核心相对导入、零个人硬编码）。
 *
 * 运行时可在 <pluginDataDir>/config.json 覆写任意字段，例如：
 * {
 *   "userLabel": "用户",
 *   "assistantLabel": "助手",
 *   "dbPath": "",
 *   "extraNonHumanPrefixes": [],
 *   "worker": { "enabled": true, "intervalSec": 300, "idleMinutes": 15 }
 * }
 */

import fs from 'node:fs';
import path from 'node:path';
import { openSqlite } from './db.mjs';

export const DEFAULT_PLUGIN_CONFIG = Object.freeze({
  userLabel: '用户',
  assistantLabel: '助手',
  dbPath: '',
  metaDbPath: '',
  graphDbPath: '',
  modelDir: '',
  extraNonHumanPrefixes: [],
  worker: Object.freeze({
    enabled: true,
    intervalSec: 300,
    idleMinutes: 15,
    maxEpisodesPerTick: 5,
    firstDelayMs: 60_000,
  }),
  engine: Object.freeze({}),
});

function safeReadJson(file) {
  try {
    if (!file || !fs.existsSync(file)) return null;
    const raw = fs.readFileSync(file, 'utf8').replace(/^\uFEFF/, '');
    const obj = JSON.parse(raw);
    return obj && typeof obj === 'object' && !Array.isArray(obj) ? obj : null;
  } catch {
    return null;
  }
}

export function loadPluginConfig(pluginDataDir, overrides = {}) {
  const fileCfg = pluginDataDir ? safeReadJson(path.join(pluginDataDir, 'config.json')) : null;
  const src = {
    ...DEFAULT_PLUGIN_CONFIG,
    ...(fileCfg || {}),
    ...(overrides || {}),
    worker: {
      ...DEFAULT_PLUGIN_CONFIG.worker,
      ...((fileCfg && fileCfg.worker) || {}),
      ...((overrides && overrides.worker) || {}),
    },
    engine: {
      ...DEFAULT_PLUGIN_CONFIG.engine,
      ...((fileCfg && fileCfg.engine) || {}),
      ...((overrides && overrides.engine) || {}),
    },
  };
  src.userLabel = String(src.userLabel || '用户').trim() || '用户';
  src.assistantLabel = String(src.assistantLabel || '助手').trim() || '助手';
  src.extraNonHumanPrefixes = Array.isArray(src.extraNonHumanPrefixes)
    ? src.extraNonHumanPrefixes.map((x) => String(x || '').trim()).filter(Boolean)
    : [];
  return src;
}

export function resolveMetaDbPath(hostConfig, dataDir, pluginCfg = {}) {
  if (pluginCfg.metaDbPath && String(pluginCfg.metaDbPath).trim()) {
    return path.resolve(String(pluginCfg.metaDbPath).trim());
  }
  const echoLiveDb = hostConfig?.echoLive?.dbPath;
  if (echoLiveDb && String(echoLiveDb).trim()) {
    return path.resolve(String(echoLiveDb).trim());
  }
  const libDir = hostConfig?.memory?.libraryDir;
  if (libDir && String(libDir).trim()) {
    const idxFile = String(hostConfig?.memory?.indexFile || 'meta.sqlite').trim() || 'meta.sqlite';
    return path.resolve(String(libDir).trim(), idxFile);
  }
  const baseData = dataDir || hostConfig?.dataDir || process.cwd();
  return path.resolve(baseData, 'meta.sqlite');
}

export function resolveGraphDbPath(hostConfig, metaDbPath, pluginCfg = {}) {
  if (pluginCfg.graphDbPath && String(pluginCfg.graphDbPath).trim()) {
    return path.resolve(String(pluginCfg.graphDbPath).trim());
  }
  if (process.env.SOUL_ECHO_GRAPH && process.env.SOUL_ECHO_GRAPH.trim()) {
    return path.resolve(process.env.SOUL_ECHO_GRAPH.trim());
  }
  const echoLiveGraph = hostConfig?.echoLive?.graphPath;
  if (echoLiveGraph && String(echoLiveGraph).trim()) {
    return path.resolve(String(echoLiveGraph).trim());
  }
  if (!metaDbPath) return '';
  const dir = path.dirname(metaDbPath);
  if (!dir || dir === '.') return '';
  return path.join(dir, 'echo-graph.db');
}

function hasBeliefCardsTable(dbFile) {
  if (!dbFile || !fs.existsSync(dbFile)) return false;
  let db = null;
  try {
    db = openSqlite(dbFile, { mode: 'readonly' });
    const row = db.prepare("SELECT 1 AS ok FROM sqlite_master WHERE type='table' AND name='belief_cards' LIMIT 1").get();
    return Boolean(row && row.ok);
  } catch {
    return false;
  } finally {
    try { if (db) db.close(); } catch {}
  }
}

/**
 * 解析既视感自身数据库路径：
 *   1. 若配置了 pluginCfg.dbPath，直接使用；
 *   2. 若同目录已有 echo-graph.db 且已存在 belief_cards 表（老用户平滑升级），自动复用零迁移零丢卡；
 *   3. 否则（全新用户安装），落在 <pluginDataDir>/dejavu.db，保持与核心库彻底隔离。
 */
export function resolveDejaVuDbPath({ pluginDataDir, graphDbPath, pluginCfg = {} }) {
  if (pluginCfg.dbPath && String(pluginCfg.dbPath).trim()) {
    return path.resolve(String(pluginCfg.dbPath).trim());
  }
  if (graphDbPath && hasBeliefCardsTable(graphDbPath)) {
    return graphDbPath;
  }
  const dir = pluginDataDir || (graphDbPath ? path.dirname(graphDbPath) : process.cwd());
  return path.resolve(dir, 'dejavu.db');
}

export function resolveModelDir({ dataDir, hostConfig, pluginCfg = {} }) {
  const cands = [];
  if (pluginCfg.modelDir && String(pluginCfg.modelDir).trim()) {
    cands.push(path.resolve(String(pluginCfg.modelDir).trim()));
  }
  if (process.env.ECHO_BGE_MODEL_DIR && process.env.ECHO_BGE_MODEL_DIR.trim()) {
    cands.push(path.resolve(process.env.ECHO_BGE_MODEL_DIR.trim()));
  }
  const appRoot = hostConfig?.appRoot || (dataDir ? path.resolve(dataDir, '..') : '');
  if (appRoot) {
    cands.push(path.resolve(appRoot, 'models', 'bge-small-zh'));
  }
  if (dataDir) {
    cands.push(path.resolve(dataDir, '..', 'models', 'bge-small-zh'));
  }
  cands.push(path.resolve(process.cwd(), 'models', 'bge-small-zh'));
  for (const c of cands) {
    if (fs.existsSync(path.join(c, 'package.json')) || fs.existsSync(path.join(c, 'onnx'))) {
      return c;
    }
  }
  return cands[0] || path.resolve(process.cwd(), 'models', 'bge-small-zh');
}
