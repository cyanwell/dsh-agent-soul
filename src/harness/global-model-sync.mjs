/**
 * 全局模型同步模块 —— 打通「设置页全局模型 / 一键应用全局模型 → 各会话覆盖 + aurabot」通路。
 *
 * 支持的两种模式：
 * - mode = 'fixed'（统一指定模型）：把目标 provider/model 写入主 config.llm、统一（或清除）各会话模型覆盖、写入 aurabot 默认与 chatModels。
 * - mode = 'follow-host'（跟随宿主模型）：以当前主 config.llm 为准，清除各会话单独覆盖，并把 aurabot 的 model.model / model.provider 与 chatModels 默认留空，
 *   使其走 aurabot 内置「留空跟随 AgentSoul 核心」逻辑；同时把主 config.llm 推为当前宿主生效模型。
 */
import fs from 'node:fs';
import path from 'node:path';

export function atomicWriteJson(file, data) {
  fs.mkdirSync(path.dirname(file), { recursive: true });
  const tmp = `${file}.${process.pid}.${Date.now()}.tmp`;
  fs.writeFileSync(tmp, JSON.stringify(data, null, 2), 'utf8');
  fs.renameSync(tmp, file);
}

function clonePlain(obj) {
  try { return JSON.parse(JSON.stringify(obj ?? {})); } catch { return {}; }
}

export function readJsonSafe(file, fallback = null) {
  try {
    if (!fs.existsSync(file)) return fallback;
    return JSON.parse(fs.readFileSync(file, 'utf8'));
  } catch {
    return fallback;
  }
}

/**
 * 解析目标模型：优先显式传入的 model/provider，其次当前主 config.llm。
 */
export function resolveTargetModel({ model, provider, reasoningEffort, mainConfig = {} } = {}) {
  const mainLlm = mainConfig.llm && typeof mainConfig.llm === 'object' ? mainConfig.llm : {};
  const targetModel = String(model || mainLlm.model || '').trim();
  const targetProvider = String(provider || mainLlm.provider || '').trim();
  const targetEffort = reasoningEffort !== undefined ? reasoningEffort : mainLlm.reasoningEffort;
  if (!targetModel) throw new Error('全局模型同步需要非空 model（且主 config.llm.model 当前为空）');
  return { model: targetModel, provider: targetProvider, reasoningEffort: targetEffort };
}

/**
 * 构造跟随宿主 / 固定模型时的 aurabot 配置对象（纯函数，便于单测）。
 */
export function buildAurabotModelConfig(currentAbCfg, { mode, target, reasoningEffort } = {}) {
  const cfg = clonePlain(currentAbCfg);
  cfg.model = (cfg.model && typeof cfg.model === 'object' && !Array.isArray(cfg.model)) ? cfg.model : {};
  cfg.chatModels = (cfg.chatModels && typeof cfg.chatModels === 'object' && !Array.isArray(cfg.chatModels)) ? cfg.chatModels : {};

  if (mode === 'follow-host') {
    // 留空跟随 AgentSoul 核心（Rust config.rs: model.model 为空即回退核心 llm.model）
    cfg.model.model = '';
    cfg.model.provider = '';
    if (reasoningEffort !== undefined && reasoningEffort !== '') cfg.model.reasoningEffort = reasoningEffort;

    const cm = cfg.chatModels;
    for (const key of ['groupDefault', 'privateDefault']) {
      if (cm[key] && typeof cm[key] === 'object') {
        cm[key].model = '';
        cm[key].provider = '';
      }
    }
    for (const bucket of ['groups', 'privates', 'perChat', 'sessions']) {
      if (cm[bucket] && typeof cm[bucket] === 'object' && !Array.isArray(cm[bucket])) {
        for (const k of Object.keys(cm[bucket])) {
          if (cm[bucket][k] && typeof cm[bucket][k] === 'object') {
            cm[bucket][k].model = '';
            cm[bucket][k].provider = '';
          }
        }
      }
    }
    // 处理平铺的 "group:xxx" / "private:xxx" 键
    for (const k of Object.keys(cm)) {
      if ((k.startsWith('group:') || k.startsWith('private:')) && cm[k] && typeof cm[k] === 'object') {
        cm[k].model = '';
        cm[k].provider = '';
      }
    }
  } else {
    // fixed：统一指定模型
    cfg.model.model = target.model;
    if (target.provider) cfg.model.provider = target.provider;
    if (target.reasoningEffort !== undefined && target.reasoningEffort !== '') cfg.model.reasoningEffort = target.reasoningEffort;
    if (reasoningEffort !== undefined && reasoningEffort !== '') cfg.model.reasoningEffort = reasoningEffort;

    const cm = cfg.chatModels;
    cm.enabled = true;
    for (const key of ['groupDefault', 'privateDefault']) {
      cm[key] = (cm[key] && typeof cm[key] === 'object') ? cm[key] : {};
      cm[key].model = target.model;
      if (target.provider) cm[key].provider = target.provider;
      if (target.reasoningEffort !== undefined && target.reasoningEffort !== '') cm[key].reasoningEffort = target.reasoningEffort;
    }
    for (const bucket of ['groups', 'privates', 'perChat', 'sessions']) {
      if (cm[bucket] && typeof cm[bucket] === 'object' && !Array.isArray(cm[bucket])) {
        for (const k of Object.keys(cm[bucket])) {
          if (cm[bucket][k] && typeof cm[bucket][k] === 'object') {
            cm[bucket][k].model = target.model;
            if (target.provider) cm[bucket][k].provider = target.provider;
          }
        }
      }
    }
    for (const k of Object.keys(cm)) {
      if ((k.startsWith('group:') || k.startsWith('private:')) && cm[k] && typeof cm[k] === 'object') {
        cm[k].model = target.model;
        if (target.provider) cm[k].provider = target.provider;
      }
    }
  }
  return cfg;
}

/**
 * 执行全局模型同步。
 * @param {object} opts
 * @param {'fixed'|'follow-host'} [opts.mode]
 * @param {string} [opts.model]
 * @param {string} [opts.provider]
 * @param {string} [opts.reasoningEffort]
 * @param {'unify'|'clear'} [opts.sessionOverridePolicy] - 对历史会话覆盖的处理：统一为全局模型（unify，默认）或清除让其继承默认（clear）
 * @param {string} opts.mainConfigFile - 主 config.json 路径
 * @param {string} opts.aurabotConfigFile - aurabot config.json 路径
 * @param {object} [opts.harnessRuntime] - 运行中的 harnessRuntime 实例（提供内存热更新）
 * @param {Function} [opts.reloadCoreLlm] - 热重载核心 llm 回调
 * @param {Function} [opts.reloadAurabot] - 热重载 aurabot 配置回调（可 async）
 */
export async function syncGlobalModel(opts = {}) {
  const {
    mode = 'fixed',
    model,
    provider,
    reasoningEffort,
    sessionOverridePolicy = 'unify',
    mainConfigFile,
    aurabotConfigFile,
    harnessRuntime = null,
    reloadCoreLlm = null,
    reloadAurabot = null,
  } = opts;

  if (!mainConfigFile || !aurabotConfigFile) throw new Error('syncGlobalModel 需要 mainConfigFile 与 aurabotConfigFile');
  if (!['fixed', 'follow-host'].includes(mode)) throw new Error(`不支持的模型同步 mode: ${mode}`);

  const mainCfg = readJsonSafe(mainConfigFile, {});
  const target = resolveTargetModel({ model, provider, reasoningEffort, mainConfig: mainCfg });

  // 1. 写主 config.llm（fixed 模式写目标模型；follow-host 模式保留主配置，仅补齐显式参数）
  mainCfg.llm = (mainCfg.llm && typeof mainCfg.llm === 'object') ? mainCfg.llm : {};
  if (mode === 'fixed') {
    mainCfg.llm.model = target.model;
    if (target.provider) mainCfg.llm.provider = target.provider;
    if (target.reasoningEffort !== undefined && target.reasoningEffort !== '') mainCfg.llm.reasoningEffort = target.reasoningEffort;
  } else {
    // 跟随宿主：主模型保持 target.model（若显式传了 model 也同步主配置）
    if (model) mainCfg.llm.model = target.model;
    if (provider) mainCfg.llm.provider = target.provider;
    if (reasoningEffort !== undefined && reasoningEffort !== '') mainCfg.llm.reasoningEffort = reasoningEffort;
  }
  atomicWriteJson(mainConfigFile, mainCfg);

  // 2. 处理会话级模型覆盖（内存 + 磁盘）
  const sessionResult = { updated: 0, cleared: 0, failed: 0, sessions: [] };
  let sessionConfigs = {};
  if (harnessRuntime && typeof harnessRuntime.listSessionModelConfigs === 'function') {
    sessionConfigs = harnessRuntime.listSessionModelConfigs() || {};
  } else {
    const smFile = path.join(path.dirname(aurabotConfigFile), '..', 'session-model-configs.json');
    sessionConfigs = readJsonSafe(smFile, {}) || {};
  }

  for (const sid of Object.keys(sessionConfigs)) {
    try {
      if (sessionOverridePolicy === 'clear') {
        if (harnessRuntime && typeof harnessRuntime.clearSessionModelConfig === 'function') {
          harnessRuntime.clearSessionModelConfig(sid);
        }
        delete sessionConfigs[sid];
        sessionResult.cleared++;
      } else {
        const patch = mode === 'follow-host'
          ? { model: mainCfg.llm.model, ...(mainCfg.llm.provider ? { provider: mainCfg.llm.provider } : {}) }
          : { model: target.model, ...(target.provider ? { provider: target.provider } : {}) };
        if (target.reasoningEffort) patch.reasoningEffort = target.reasoningEffort;
        if (harnessRuntime && typeof harnessRuntime.setSessionModelConfig === 'function') {
          harnessRuntime.setSessionModelConfig(sid, patch);
        } else {
          sessionConfigs[sid] = Object.assign({}, sessionConfigs[sid] || {}, patch);
        }
        sessionResult.updated++;
        sessionResult.sessions.push(sid);
      }
    } catch {
      sessionResult.failed++;
    }
  }

  // 若无 harnessRuntime（纯磁盘路径），直接原子写 session-model-configs.json
  if (!harnessRuntime) {
    const smFile = path.join(path.dirname(aurabotConfigFile), '..', 'session-model-configs.json');
    if (fs.existsSync(smFile) || Object.keys(sessionConfigs).length > 0) {
      atomicWriteJson(smFile, sessionConfigs);
    }
  }

  // 3. 写 aurabot 配置
  const curAb = readJsonSafe(aurabotConfigFile, {});
  const nextAb = buildAurabotModelConfig(curAb, {
    mode,
    target,
    reasoningEffort: mode === 'follow-host' ? reasoningEffort : undefined,
  });
  atomicWriteJson(aurabotConfigFile, nextAb);

  // 4. 触发热重载回调（尽力而为，失败不阻断磁盘已生效的事实，但记入回执）
  const hotReload = { coreLlm: false, aurabot: false, errors: [] };
  if (typeof reloadCoreLlm === 'function') {
    try {
      await reloadCoreLlm(mainCfg.llm);
      hotReload.coreLlm = true;
    } catch (e) {
      hotReload.errors.push('coreLlm: ' + String(e?.message || e));
    }
  }
  if (typeof reloadAurabot === 'function') {
    try {
      await reloadAurabot(nextAb);
      hotReload.aurabot = true;
    } catch (e) {
      hotReload.errors.push('aurabot: ' + String(e?.message || e));
    }
  }

  return {
    ok: true,
    mode,
    effectiveModel: mode === 'follow-host' ? (mainCfg.llm.model || '') : target.model,
    provider: mainCfg.llm.provider || target.provider || '',
    aurabotEffectiveModel: mode === 'follow-host' ? `follow-host(${mainCfg.llm.model})` : target.model,
    sessionOverrides: sessionResult,
    hotReload,
  };
}
