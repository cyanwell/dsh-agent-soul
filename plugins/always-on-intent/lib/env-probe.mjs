/**
 * Real-PC Environment Sensor Probe & Open Drop-In Sensor Registry (v2.4).
 *
 * Combines:
 * 1) Built-in safe hardware/app discovery (cross-platform guarded; zero PII, zero keylogging, zero screenshots).
 * 2) Open user drop-in directory `<pluginDataDir>/sensors/` supporting:
 *    - Declarative `*.json` manifests (for external push scripts via POST /api/p/always-on-intent/signal)
 *    - Hosted `*.mjs` sensor scripts exporting `meta` + optional `probe(ctx)`, `poll(ctx)`, `onDesktopSample(sample, ctx)`, `start(ctx)`.
 *    - First-boot one-time seed from `sensors-builtin/` when `<pluginDataDir>/sensors/` does not yet exist
 *      (never overwrites user edits or deleted files).
 */

import { execFile } from 'node:child_process';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { pathToFileURL } from 'node:url';

const PROBE_CACHE_TTL_MS = 5 * 60 * 1000;
const SENSOR_KEY_RE = /^[a-z0-9][a-z0-9_-]{1,47}$/;
const KIND_RE = /^(?:[a-z0-9_]{2,40}|(?:sensor|life|task|custom):[a-z0-9_]{2,40})$/;

function execFileSafe(file, args, timeoutMs = 4500) {
  return new Promise((resolve) => {
    try {
      execFile(file, args, { timeout: timeoutMs, windowsHide: true, maxBuffer: 512 * 1024 }, (err, stdout) => {
        if (err) return resolve({ ok: false, stdout: '' });
        resolve({ ok: true, stdout: String(stdout || '').trim() });
      });
    } catch {
      resolve({ ok: false, stdout: '' });
    }
  });
}

function readJsonSafe(file, fallback = null) {
  try {
    if (!file || !fs.existsSync(file)) return fallback;
    return JSON.parse(fs.readFileSync(file, 'utf8').replace(/^\uFEFF/, ''));
  } catch {
    return fallback;
  }
}

function writeJsonAtomic(file, obj) {
  fs.mkdirSync(path.dirname(file), { recursive: true });
  const tmp = file + '.tmp';
  fs.writeFileSync(tmp, JSON.stringify(obj, null, 2), 'utf8');
  fs.renameSync(tmp, file);
}

async function probeNvidiaGpu() {
  const r = await execFileSafe('nvidia-smi', [
    '--query-gpu=name,utilization.gpu,memory.used,memory.total,temperature.gpu',
    '--format=csv,noheader,nounits',
  ]);
  if (!r.ok || !r.stdout) return { available: false };
  const line = r.stdout.split(/\r?\n/)[0] || '';
  const parts = line.split(',').map((x) => x.trim());
  if (parts.length < 5) return { available: false };
  const [name, utilStr, usedStr, totalStr, tempStr] = parts;
  const gpuUtilPct = Number(utilStr) || 0;
  const vramUsedMb = Number(usedStr) || 0;
  const vramTotalMb = Number(totalStr) || 0;
  const tempC = Number(tempStr) || 0;
  const vramUsedPct = vramTotalMb > 0 ? Math.round((vramUsedMb / vramTotalMb) * 100) : 0;
  return {
    available: true,
    name,
    gpuUtilPct,
    vramUsedMb,
    vramTotalMb,
    vramUsedPct,
    tempC,
  };
}

function scanStartMenuAppNames() {
  const names = new Set();
  if (process.platform !== 'win32') return names;
  const roots = [
    path.join(process.env.ProgramData || 'C:\\ProgramData', 'Microsoft', 'Windows', 'Start Menu', 'Programs'),
    path.join(process.env.APPDATA || '', 'Microsoft', 'Windows', 'Start Menu', 'Programs'),
  ].filter(Boolean);

  function walk(dir, depth = 0) {
    if (depth > 3) return;
    let entries;
    try {
      entries = fs.readdirSync(dir, { withFileTypes: true });
    } catch {
      return;
    }
    for (const ent of entries) {
      if (ent.isDirectory()) {
        walk(path.join(dir, ent.name), depth + 1);
      } else if (ent.name.toLowerCase().endsWith('.lnk')) {
        names.add(ent.name.slice(0, -4).toLowerCase());
      }
    }
  }
  for (const r of roots) walk(r, 0);
  return names;
}

export async function probeRunningProcessNames() {
  if (process.platform !== 'win32') {
    const r = await execFileSafe('ps', ['-A', '-o', 'comm=']);
    if (!r.ok || !r.stdout) return new Set();
    return new Set(
      r.stdout
        .split(/\r?\n/)
        .map((s) => path.basename(s.trim()).toLowerCase())
        .filter(Boolean)
    );
  }
  const r = await execFileSafe('powershell.exe', [
    '-NoProfile',
    '-NonInteractive',
    '-Command',
    '(Get-Process | Select-Object -ExpandProperty ProcessName -Unique) -join ","',
  ]);
  if (!r.ok || !r.stdout) return new Set();
  return new Set(
    r.stdout
      .split(',')
      .map((s) => s.trim().toLowerCase())
      .filter(Boolean)
  );
}

function seedBuiltinSensorsOnce(sensorsDir, builtinSensorsDir, log) {
  if (!sensorsDir || !builtinSensorsDir) return;
  if (fs.existsSync(sensorsDir)) return;
  try {
    fs.mkdirSync(sensorsDir, { recursive: true });
    if (!fs.existsSync(builtinSensorsDir)) return;
    for (const ent of fs.readdirSync(builtinSensorsDir, { withFileTypes: true })) {
      if (!ent.isFile()) continue;
      if (!ent.name.endsWith('.mjs') && !ent.name.endsWith('.json')) continue;
      const src = path.join(builtinSensorsDir, ent.name);
      const dst = path.join(sensorsDir, ent.name);
      if (!fs.existsSync(dst)) {
        fs.copyFileSync(src, dst);
      }
    }
  } catch (e) {
    log(`初始化默认外挂探针样本失败（不影响核心功能）：${String(e?.message || e)}`, 'warn');
  }
}

function normalizeDropInDescriptor(raw, filePath, mode) {
  if (!raw || typeof raw !== 'object') {
    throw new Error('缺少有效的 meta 对象');
  }
  const sensorKey = String(raw.sensorKey || path.basename(filePath, path.extname(filePath)))
    .trim()
    .toLowerCase();
  if (!SENSOR_KEY_RE.test(sensorKey)) {
    throw new Error(`sensorKey 非法（需匹配 ${SENSOR_KEY_RE}）：${sensorKey}`);
  }
  const supportedTriggerKinds = Array.isArray(raw.supportedTriggerKinds)
    ? raw.supportedTriggerKinds.map((x) => String(x || '').trim().toLowerCase()).filter((x) => KIND_RE.test(x))
    : [];
  if (!supportedTriggerKinds.length) {
    throw new Error('supportedTriggerKinds 至少需提供 1 个合法触发类型（如 sensor:my_event）');
  }
  const supportedTags = Array.isArray(raw.supportedTags)
    ? raw.supportedTags.map((x) => String(x || '').trim().toLowerCase()).filter(Boolean).slice(0, 12)
    : [];
  const domain = ['task', 'life', 'mixed'].includes(raw.domain) ? raw.domain : 'mixed';
  const pollIntervalMs = Number(raw.pollIntervalMs);
  return {
    sensorKey,
    label: String(raw.label || sensorKey).trim().slice(0, 48),
    available: raw.available !== false,
    enabledByDefault: raw.enabledByDefault !== false,
    origin: 'user_dropin',
    mode,
    fileName: path.basename(filePath),
    filePath,
    domain,
    privacyNote: String(raw.privacyNote || '用户自建外挂探针（仅输出结构化事件）').trim().slice(0, 160),
    supportedTriggerKinds,
    supportedTags,
    liveSample: String(raw.liveSample || (mode === 'mjs' ? '托管脚本探针已加载' : '外部推送清单已加载')).trim().slice(0, 160),
    pollIntervalMs: Number.isFinite(pollIntervalMs) && pollIntervalMs >= 5000 ? Math.min(3600_000, pollIntervalMs) : null,
  };
}

/**
 * 从启停状态里找「这个 .mjs 文件对应的已停用条目」。
 * sensorKey 写在脚本的 meta 里，不 import 拿不到，所以停用时按文件名记一份（fileName）；
 * 旧版状态没记文件名的，按「文件名即 sensorKey」的默认约定兜底。
 */
function findDisabledDropInByFile(registryState, fileName) {
  const fileKey = path.basename(fileName, path.extname(fileName)).toLowerCase();
  for (const [sensorKey, st] of Object.entries(registryState || {})) {
    if (!st || st.enabled !== false) continue;
    if (st.fileName ? st.fileName === fileName : sensorKey === fileKey) return { sensorKey, st };
  }
  return null;
}

/** 已停用、未加载的脚本探针占位描述（只用停用时记下的展示信息，保证面板里还能看到并重新启用） */
function buildDisabledDropInDescriptor(sensorKey, st, filePath) {
  const strList = (v, max) => (Array.isArray(v) ? v.map((x) => String(x || '').trim()).filter(Boolean).slice(0, max) : []);
  return {
    sensorKey,
    label: String(st.label || sensorKey).trim().slice(0, 48),
    available: false,
    enabledByDefault: true,
    origin: 'user_dropin',
    mode: 'mjs',
    fileName: path.basename(filePath),
    filePath,
    domain: ['task', 'life', 'mixed'].includes(st.domain) ? st.domain : 'mixed',
    privacyNote: '已停用：脚本未加载',
    supportedTriggerKinds: strList(st.supportedTriggerKinds, 24),
    supportedTags: strList(st.supportedTags, 12),
    liveSample: '已停用（脚本未加载、未执行 probe）',
    pollIntervalMs: null,
    enabled: false,
    hardwareAvailable: false,
  };
}

/**
 * Scan `<sensorsDir>` for user drop-in `*.json` manifests and `*.mjs` sensor modules.
 * Every file is strictly isolated with try/catch so one broken user script never breaks the plugin.
 * ★ 已停用的 `*.mjs` 探针既不 import（import 即执行脚本顶层代码）也不跑 probe()。
 */
export async function scanDropInSensors({
  sensorsDir = '',
  registryState = {},
  probeCtx = {},
  log = () => {},
} = {}) {
  const descriptors = [];
  const loadedModules = [];
  const loadErrors = [];
  let registryChanged = false;

  if (!sensorsDir) {
    return { descriptors, loadedModules, loadErrors, registryChanged };
  }
  try {
    fs.mkdirSync(sensorsDir, { recursive: true });
  } catch {
    return { descriptors, loadedModules, loadErrors, registryChanged };
  }

  let files = [];
  try {
    files = fs
      .readdirSync(sensorsDir, { withFileTypes: true })
      .filter((e) => e.isFile() && !e.name.startsWith('_') && !e.name.startsWith('.'))
      .map((e) => e.name)
      .sort((a, b) => a.localeCompare(b));
  } catch (e) {
    loadErrors.push({ file: sensorsDir, error: String(e?.message || e) });
    return { descriptors, loadedModules, loadErrors, registryChanged };
  }

  const seenKeys = new Set();
  for (const name of files) {
    const ext = path.extname(name).toLowerCase();
    if (ext !== '.json' && ext !== '.mjs') continue;
    const fullPath = path.join(sensorsDir, name);

    try {
      if (ext === '.json') {
        const raw = JSON.parse(fs.readFileSync(fullPath, 'utf8').replace(/^\uFEFF/, ''));
        const desc = normalizeDropInDescriptor(raw, fullPath, 'json_push');
        if (seenKeys.has(desc.sensorKey)) {
          throw new Error(`sensorKey 重复：${desc.sensorKey}`);
        }
        seenKeys.add(desc.sensorKey);
        const enabledOverride = registryState[desc.sensorKey]?.enabled;
        desc.enabled = typeof enabledOverride === 'boolean' ? enabledOverride : desc.enabledByDefault;
        desc.available = Boolean(desc.available && desc.enabled);
        descriptors.push(desc);
      } else if (ext === '.mjs') {
        // ★ 先查启停状态再 import：已停用的脚本一行都不执行
        const disabledHit = findDisabledDropInByFile(registryState, name);
        if (disabledHit) {
          if (seenKeys.has(disabledHit.sensorKey)) {
            throw new Error(`sensorKey 重复：${disabledHit.sensorKey}`);
          }
          seenKeys.add(disabledHit.sensorKey);
          descriptors.push(buildDisabledDropInDescriptor(disabledHit.sensorKey, disabledHit.st, fullPath));
          continue;
        }

        const st = fs.statSync(fullPath);
        const url = `${pathToFileURL(fullPath).href}?m=${Math.floor(st.mtimeMs)}`;
        const mod = await import(url);
        const metaObj = mod.meta || mod.default?.meta;
        const desc = normalizeDropInDescriptor(metaObj, fullPath, 'mjs');
        if (seenKeys.has(desc.sensorKey)) {
          throw new Error(`sensorKey 重复：${desc.sensorKey}`);
        }
        seenKeys.add(desc.sensorKey);

        const enabledOverride = registryState[desc.sensorKey]?.enabled;
        desc.enabled = typeof enabledOverride === 'boolean' ? enabledOverride : desc.enabledByDefault;

        if (!desc.enabled) {
          // 停用（或默认不启用）：不跑 probe()、不交给 runner。
          // 旧版状态没记文件名、sensorKey 又和文件名不同时，这次只能先 import 才认得出来；
          // 补记文件名，下次扫描起就不再 import。
          const cur = registryState[desc.sensorKey];
          if (cur && cur.enabled === false && cur.fileName !== name) {
            Object.assign(cur, pickDropInDisplayMeta(desc));
            registryChanged = true;
          }
          desc.hardwareAvailable = false;
          desc.available = false;
          desc.liveSample = '已停用（未执行 probe）';
          descriptors.push(desc);
          continue;
        }

        let hwAvailable = desc.available;
        if (typeof mod.probe === 'function') {
          try {
            const pRes = await mod.probe(probeCtx);
            if (pRes && typeof pRes === 'object') {
              if (typeof pRes.available === 'boolean') hwAvailable = pRes.available;
              if (typeof pRes.liveSample === 'string' && pRes.liveSample.trim()) {
                desc.liveSample = pRes.liveSample.trim().slice(0, 160);
              }
            }
          } catch (pe) {
            hwAvailable = false;
            desc.liveSample = `probe 异常：${String(pe?.message || pe).slice(0, 80)}`;
            loadErrors.push({ file: name, sensorKey: desc.sensorKey, error: `probe: ${String(pe?.message || pe)}` });
          }
        }
        desc.hardwareAvailable = hwAvailable;
        desc.available = Boolean(hwAvailable && desc.enabled);
        descriptors.push(desc);
        loadedModules.push({ desc, mod });
      }
    } catch (e) {
      const msg = String(e?.message || e);
      loadErrors.push({ file: name, error: msg });
      log(`加载外挂探针 ${name} 失败（已跳过隔离）：${msg}`, 'warn');
    }
  }

  return { descriptors, loadedModules, loadErrors, registryChanged };
}

/** 停用时随状态一起记下的展示信息（文件名用于下次扫描免 import 认出它） */
function pickDropInDisplayMeta(desc) {
  if (!desc || !desc.fileName) return {};
  return {
    fileName: desc.fileName,
    label: desc.label,
    domain: desc.domain,
    supportedTriggerKinds: Array.isArray(desc.supportedTriggerKinds) ? [...desc.supportedTriggerKinds] : [],
    supportedTags: Array.isArray(desc.supportedTags) ? [...desc.supportedTags] : [],
  };
}

/** Classify real detected software ecosystem + drop-in sensors into EnvironmentCatalog. */
export function buildEnvironmentCatalogFromSnapshot({
  gpu = { available: false },
  ramTotalGb = 16,
  runningProcs = new Set(),
  installedApps = new Set(),
  soulDataDir = '',
  hostKind = process.platform === 'win32' ? 'windows_desktop' : `${process.platform}_desktop`,
  dropInSensors = [],
  dropInErrors = [],
  sensorsDir = '',
} = {}) {
  const hasAny = (patterns) => {
    for (const p of patterns) {
      for (const x of runningProcs) if (x.includes(p)) return true;
      for (const x of installedApps) if (x.includes(p)) return true;
    }
    return false;
  };

  const hasDevAi = hasAny(['antigravity', 'dsh', 'code', 'visual studio', 'github desktop', 'node', 'python', 'cursor']);
  const hasCreativeGpu = gpu.available && (gpu.vramTotalMb >= 6000 || hasAny(['premiere', 'comfy', 'blender', 'davinci', 'obs']));
  const hasGaming = hasAny(['steam', 'epic games', 'ea app']);
  const hasModding = hasAny(['cheat engine', 'gametrainer', 'mod']);
  const hasSocialQq = hasAny(['qq', 'wechat', 'discord', 'telegram']) || (soulDataDir && fs.existsSync(path.join(soulDataDir, 'events')));
  const hasRemote = hasAny(['tailscale', 'todesk', 'parsec', 'clash']);
  const hasOffice = hasAny(['excel', 'word', 'powerpoint', 'feishu', 'lark', 'dingtalk', 'wps', 'teams']);

  const detectedDomains = [];
  if (hasDevAi) detectedDomains.push('dev_ai');
  if (hasCreativeGpu) detectedDomains.push('gpu_creative');
  if (hasGaming) detectedDomains.push('gaming');
  if (hasModding) detectedDomains.push('game_modding');
  if (hasSocialQq) detectedDomains.push('social_im');
  if (hasRemote) detectedDomains.push('remote_home_pc');
  if (hasOffice) detectedDomains.push('office_docs');

  const builtinSensors = [
    {
      sensorKey: 'windows_foreground',
      label: '窗口切换与输入节奏探针',
      origin: 'builtin',
      mode: 'builtin',
      enabled: true,
      available: true,
      domain: 'mixed',
      privacyNote: '仅采集应用名、分类、停留时长与空闲秒数，零截屏零键录',
      supportedTriggerKinds: ['stuck_bounce', 'error_dialog', 'leisure_steady', 'session_wrap', 'idle_return'],
      supportedTags: ['dev_work', 'doc_search', 'steady_media', 'late_night'],
      liveSample: `运行中进程数=${runningProcs.size}`,
    },
    {
      sensorKey: 'gpu_vram',
      label: '独显算力与显存水位探针（nvidia-smi）',
      origin: 'builtin',
      mode: 'builtin',
      enabled: true,
      available: Boolean(gpu.available),
      domain: 'task',
      privacyNote: '仅读取 GPU 占用率、显存占用百分比与温度，用于防爆显存与渲染完工提醒',
      supportedTriggerKinds: ['sensor:gpu_vram_high', 'sensor:render_job_done', 'task:comfyui_oom_risk'],
      supportedTags: ['vram_high', 'gpu_idle_after_load', 'local_ai_render'],
      liveSample: gpu.available
        ? `${gpu.name} · 负载 ${gpu.gpuUtilPct}% · 显存 ${gpu.vramUsedMb}/${gpu.vramTotalMb}MB (${gpu.vramUsedPct}%) · ${gpu.tempC}°C`
        : '未检测到 NVIDIA 独显（不可用）',
    },
    {
      sensorKey: 'game_mod_detector',
      label: '游戏本体 vs MOD调试双态识别探针',
      origin: 'builtin',
      mode: 'builtin',
      enabled: true,
      available: Boolean(hasGaming || hasModding),
      domain: 'mixed',
      privacyNote: '区分全屏打游戏（勿扰）与调试工具/IDE 联动调 MOD（任务排障），并在长局游戏退出后触发轻陪伴',
      supportedTriggerKinds: ['sensor:game_session_end', 'task:mod_debug_stuck', 'life:post_game_chat'],
      supportedTags: ['fullscreen_game', 'post_game', 'mod_debugging'],
      liveSample: hasGaming || hasModding
        ? `已识别：${[hasGaming ? '游戏平台/客户端' : null, hasModding ? 'MOD调试工具' : null].filter(Boolean).join(' + ')}`
        : '当前环境未检测到常见游戏或 MOD 工具',
    },
    {
      sensorKey: 'away_presence',
      label: '离座归来与远程衔接探针',
      origin: 'builtin',
      mode: 'builtin',
      enabled: true,
      available: true,
      domain: 'life',
      privacyNote: '仅统计本机超过 2 小时空闲后的首次回归事件，用于归来轻问候或同步离线期间完工任务',
      supportedTriggerKinds: ['sensor:away_return', 'life:welcome_back', 'task:remote_return_sync'],
      supportedTags: ['away_return', 'long_absence', 'evening_home'],
      liveSample: hasRemote ? '检测到远程/组网环境（适合回家后轻同步）' : '基于系统空闲时长统计',
    },
    {
      sensorKey: 'social_idle',
      label: '轻量生活陪伴与社交空闲窗口探针',
      origin: 'builtin',
      mode: 'builtin',
      enabled: true,
      available: true,
      domain: 'life',
      privacyNote: '仅观察非高强度输入时的晚间/休闲/社交空闲停顿，绝不读取聊天正文',
      supportedTriggerKinds: ['life:evening_winddown', 'life:tea_or_meal_break', 'life:late_night_companion', 'sensor:social_idle_window'],
      supportedTags: ['life_companion', 'casual_idle', 'late_night', 'weekend_leisure'],
      liveSample: hasSocialQq ? '检测到本地 IM / Soul 事件通道' : '通用空闲节奏窗口',
    },
    {
      sensorKey: 'fs_downloads',
      label: '下载目录与工作区收尾探针',
      origin: 'builtin',
      mode: 'builtin',
      enabled: true,
      available: true,
      domain: 'task',
      privacyNote: '仅统计新增文件数量或长工作段切换，不读文件内容',
      supportedTriggerKinds: ['download_burst', 'sensor:git_dirty_wrap', 'task:build_error_loop'],
      supportedTags: ['downloads_burst', 'repo_wrap', 'office_docs'],
      liveSample: hasOffice ? '办公文档/表格环境可用' : '通用文件与项目目录可用',
    },
    {
      sensorKey: 'timer_schedule',
      label: '用户/模型可控定时提醒探针',
      origin: 'builtin',
      mode: 'builtin',
      enabled: true,
      available: true,
      domain: 'mixed',
      privacyNote: '持久定时需经用户审批（PROPOSED→TRIAL/ACTIVE），临时单次挂载受 chainDepth<=1 限制',
      supportedTriggerKinds: ['model_timer', 'model_watch', 'life:cat_or_plant_care'],
      supportedTags: ['scheduled_check', 'ephemeral_followup'],
      liveSample: '本地时钟驱动就绪',
    },
  ];

  const builtinKeys = new Set(builtinSensors.map((s) => s.sensorKey));
  const mergedDropIns = [];
  for (const d of dropInSensors || []) {
    if (!d || !d.sensorKey || builtinKeys.has(d.sensorKey)) continue;
    mergedDropIns.push(d);
  }
  const availableSensors = [...builtinSensors, ...mergedDropIns];

  const enabledSensors = availableSensors.filter((s) => s.available);
  const promptBlock = [
    `环境类型：${hostKind} | 内存：${ramTotalGb}GB | 独显：${gpu.available ? `${gpu.name} (${gpu.vramTotalMb}MB VRAM)` : '无独显'}`,
    `已探明软件域：${detectedDomains.join(', ') || 'general'}`,
    `本机可用结构化探针（内置 ${builtinSensors.filter((s) => s.available).length} 个 + 用户外挂 ${mergedDropIns.filter((s) => s.available).length} 个；提案新触发点时只允许使用以下 available=true 的 sensorKey 与 triggerKind）：`,
    ...enabledSensors.map(
      (s) =>
        `- [${s.sensorKey}] (${s.domain}${s.origin === 'user_dropin' ? ', 外挂' : ''}) ${s.label} → 支持 triggerKind: ${s.supportedTriggerKinds.join(', ')} | tags: ${s.supportedTags.join(', ')}`
    ),
  ].join('\n');

  return {
    schema: 'agent-soul/always-on-env-catalog/v2.4',
    probedAt: new Date().toISOString(),
    hostKind,
    sensorsDir,
    hardware: { ramTotalGb, gpu },
    detectedDomains,
    availableSensors,
    dropInCount: mergedDropIns.length,
    dropInErrors,
    promptBlock,
  };
}

export function createEnvProbe({ dataDir = '', pluginDataDir = '', builtinSensorsDir = '', log = () => {} } = {}) {
  const cachePath = pluginDataDir ? path.join(pluginDataDir, 'env-catalog.json') : '';
  const sensorsDir = pluginDataDir ? path.join(pluginDataDir, 'sensors') : '';
  const registryStatePath = pluginDataDir ? path.join(pluginDataDir, 'sensor-registry-state.json') : '';

  seedBuiltinSensorsOnce(sensorsDir, builtinSensorsDir, log);

  const registryState = readJsonSafe(registryStatePath, {}) || {};
  let cached = readJsonSafe(cachePath, null);
  let lastProbedMs = 0;
  let loadedModules = [];

  function saveRegistryState() {
    if (!registryStatePath) return;
    try {
      writeJsonAtomic(registryStatePath, registryState);
    } catch (e) {
      log(`保存外挂探针启停状态失败：${String(e?.message || e)}`, 'warn');
    }
  }

  async function probe(force = false) {
    const now = Date.now();
    if (!force && cached && loadedModules.length > 0 && now - lastProbedMs < PROBE_CACHE_TTL_MS) {
      return cached;
    }
    const [gpu, runningProcs] = await Promise.all([probeNvidiaGpu(), probeRunningProcessNames()]);
    const installedApps = scanStartMenuAppNames();
    const ramTotalGb = Math.round((os.totalmem() / 1024 ** 3) * 10) / 10;

    const dropIn = await scanDropInSensors({
      sensorsDir,
      registryState,
      probeCtx: { gpu, ramTotalGb, runningProcs, installedApps, dataDir, pluginDataDir, sensorsDir },
      log,
    });
    loadedModules = dropIn.loadedModules;
    if (dropIn.registryChanged) saveRegistryState();

    cached = buildEnvironmentCatalogFromSnapshot({
      gpu,
      ramTotalGb,
      runningProcs,
      installedApps,
      soulDataDir: dataDir,
      hostKind: process.platform === 'win32' ? 'windows_desktop' : `${process.platform}_desktop`,
      dropInSensors: dropIn.descriptors,
      dropInErrors: dropIn.loadErrors,
      sensorsDir,
    });
    lastProbedMs = now;

    if (cachePath) {
      try {
        writeJsonAtomic(cachePath, cached);
      } catch (e) {
        log(`保存环境探针缓存失败：${String(e?.message || e)}`, 'warn');
      }
    }
    return cached;
  }

  async function rescan() {
    return await probe(true);
  }

  async function setSensorEnabled(sensorKey, enabled) {
    const key = String(sensorKey || '').trim().toLowerCase();
    if (!SENSOR_KEY_RE.test(key)) {
      throw new Error(`无效 sensorKey：${sensorKey}`);
    }
    // 外挂脚本探针连同文件名与展示信息一起记：停用后下次扫描按文件名认出它，不再 import
    const known = ((cached && cached.availableSensors) || []).find(
      (s) => s && s.sensorKey === key && s.origin === 'user_dropin'
    );
    registryState[key] = {
      ...(registryState[key] || {}),
      ...pickDropInDisplayMeta(known),
      enabled: Boolean(enabled),
      updatedAt: new Date().toISOString(),
    };
    saveRegistryState();
    return await probe(true);
  }

  return {
    probe,
    rescan,
    setSensorEnabled,
    getCatalog: () => cached,
    getLoadedModules: () => loadedModules,
    getSensorsDir: () => sensorsDir,
  };
}
