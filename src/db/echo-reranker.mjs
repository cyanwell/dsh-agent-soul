/**
 * AgentSoul P1 · 硬件感知 Cross-Encoder 精排推荐、受控按需下载与 ONNX 推理封装
 *
 * 设计铁律：
 *   1. 安装包 0 体积增量 —— 模型按需下载到 `<dataDir>/models/reranker/<tier>/`，默认未安装时毫秒级透明直通。
 *   2. 硬件探测异步非阻塞、带超时（3s）与进程级缓存，绝不卡主线程、绝不暴露任何用户名/主机名/磁盘绝对路径。
 *   3. 三档清晰推荐：
 *        - v2-m3（首选强力档：BAAI/bge-reranker-v2-m3 ONNX INT8，~550 MB）
 *        - base（轻量省电档：BAAI/bge-reranker-base ONNX INT8，~280 MB）
 *        - off（极简零下载档：纯 P0 三路 RRF + CRAG，< 30 ms）
 *   4. 受控白名单下载：入口 URL 仅允许 https://hf-mirror.com/... 或 https://huggingface.co/...，
 *      重定向每跳校验防 SSRF，流式进度追踪 + 单飞防重 + 中途取消 + `.tmp -> rename` 原子落盘。
 *   5. ONNX Runtime 推理支持 DirectML/CUDA GPU 自动回落 CPU + Sigmoid 概率校准。
 */

import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import crypto from 'node:crypto';
import { execFile } from 'node:child_process';
import { promisify } from 'node:util';
import { pipeline } from 'node:stream/promises';
import { Readable } from 'node:stream';

const execFileAsyncDefault = promisify(execFile);

export const ALLOWED_RERANKER_HOSTS = Object.freeze([
  'hf-mirror.com',
  'huggingface.co',
]);

const ALLOWED_RERANKER_HOST_SET = new Set(ALLOWED_RERANKER_HOSTS);

// HuggingFace / hf-mirror 下载大模型权重时会 302 到其受控 LFS/CDN 节点，仅允许 https 且匹配受控后缀
const ALLOWED_REDIRECT_HOST_SUFFIXES = Object.freeze([
  '.hf.co',
  '.huggingface.co',
  '.hf-mirror.com',
]);

const DEFAULT_PROBE_TIMEOUT_MS = 3000;
const DEFAULT_DOWNLOAD_TIMEOUT_MS = 30 * 60 * 1000;
const MAX_SINGLE_MODEL_FILE_BYTES = 1536 * 1024 * 1024; // 1.5 GB 硬顶防磁盘撑爆
const MAX_REDIRECTS = 5;

const INTEGRATED_GPU_RE = /\b(?:microsoft\s+basic|uhd\s+graphics|iris\s+(?:xe|plus|pro)?\s*graphics|hd\s+graphics|radeon\(tm\)\s+graphics|vega\s+\d+\s+graphics|virtual|vmware|parallels|citrix|remote\s+desktop|qxl|hyper-v|mirage)\b/i;
const DISCRETE_GPU_RE = /\b(?:nvidia|geforce|rtx|gtx|quadro|tesla|titan|radeon\s+rx|radeon\s+pro|radeon\s+vii|firepro|intel\(r\)\s+arc|intel\s+arc)\b/i;

export const RERANKER_TIERS = Object.freeze({
  'v2-m3': Object.freeze({
    tier: 'v2-m3',
    modelId: 'BAAI/bge-reranker-v2-m3',
    onnxRepo: 'onnx-community/bge-reranker-v2-m3-ONNX',
    displayName: '最强精排 · bge-reranker-v2-m3',
    shortName: 'bge-reranker-v2-m3 (ONNX INT8)',
    approxSizeMb: 550,
    approxBytes: 550 * 1024 * 1024,
    maxSeqLength: 512,
    latencyHint: 'GPU 15–35 ms / CPU 90–180 ms',
    recommendedFor: '4 GB+ 独显（GPU 加速，显存忙自动回落 CPU）或 16 GB 内存 + 8 核以上 CPU',
    strengths: '中英多语 + 长文本 + 否定词/细节语义精排最强',
    files: Object.freeze([
      Object.freeze({
        name: 'model_quantized.onnx',
        remotePath: 'onnx/model_quantized.onnx',
        approxBytes: 540 * 1024 * 1024,
        required: true,
      }),
      Object.freeze({
        name: 'tokenizer.json',
        remotePath: 'tokenizer.json',
        approxBytes: 10 * 1024 * 1024,
        required: true,
      }),
      Object.freeze({
        name: 'config.json',
        remotePath: 'config.json',
        approxBytes: 4 * 1024,
        required: true,
      }),
    ]),
  }),
  base: Object.freeze({
    tier: 'base',
    modelId: 'BAAI/bge-reranker-base',
    onnxRepo: 'Xenova/bge-reranker-base',
    displayName: '轻量省电 · bge-reranker-base',
    shortName: 'bge-reranker-base (ONNX INT8)',
    approxSizeMb: 280,
    approxBytes: 280 * 1024 * 1024,
    maxSeqLength: 512,
    latencyHint: '纯 CPU Top-30 约 50–90 ms',
    recommendedFor: '无 4 GB 独显但具备 8 GB 以上内存的常规电脑',
    strengths: '体积减半、纯 CPU 流畅运行，精度与速度最均衡',
    files: Object.freeze([
      Object.freeze({
        name: 'model_quantized.onnx',
        remotePath: 'onnx/model_quantized.onnx',
        approxBytes: 274 * 1024 * 1024,
        required: true,
      }),
      Object.freeze({
        name: 'tokenizer.json',
        remotePath: 'tokenizer.json',
        approxBytes: 6 * 1024 * 1024,
        required: true,
      }),
      Object.freeze({
        name: 'config.json',
        remotePath: 'config.json',
        approxBytes: 4 * 1024,
        required: true,
      }),
    ]),
  }),
  off: Object.freeze({
    tier: 'off',
    modelId: null,
    onnxRepo: null,
    displayName: '暂不安装 · 仅用 P0 混合检索',
    shortName: '纯 P0 三路 RRF + CRAG（零下载）',
    approxSizeMb: 0,
    approxBytes: 0,
    maxSeqLength: 0,
    latencyHint: '< 30 ms（零额外内存）',
    recommendedFor: '内存 < 8 GB 或追求零磁盘占用的轻量离线环境',
    strengths: '零模型下载、零显存占用，直接靠 P0 三路 RRF + CRAG 提速',
    files: Object.freeze([]),
  }),
});

export const DOWNLOADABLE_TIERS = Object.freeze(['v2-m3', 'base']);
export const ALL_TIERS = Object.freeze(['v2-m3', 'base', 'off']);

// ── 安全工具函数 ─────────────────────────────────────────────────────────────

export function sanitizeErrorMessage(err) {
  const raw = String((err && err.message) || err || 'unknown error').slice(0, 260);
  return raw
    .replace(/[A-Za-z]:\\[^\s"',;)]+/g, '<local-path>')
    .replace(/\/(?:Users|home)\/[^\s"',;)]+/g, '<local-path>');
}

function isWithinDir(baseDir, targetPath) {
  const rel = path.relative(path.resolve(baseDir), path.resolve(targetPath));
  return Boolean(rel) && !rel.startsWith('..') && !path.isAbsolute(rel);
}

function sanitizeGpuName(raw) {
  const s = String(raw || '')
    .replace(/[\r\n\t]+/g, ' ')
    .replace(/\s{2,}/g, ' ')
    .trim();
  if (!s) return null;
  // 去掉可能混入的本机路径片段
  if (/[A-Za-z]:\\|\/Users\/|\/home\//i.test(s)) return null;
  return s.slice(0, 96);
}

function isPrivateOrLocalHost(hostname) {
  const h = String(hostname || '').trim().toLowerCase().replace(/^\[|\]$/g, '');
  if (!h) return true;
  if (h === 'localhost' || h === '::1' || h.endsWith('.local') || h.endsWith('.internal')) return true;
  if (/^127\./.test(h) || /^10\./.test(h) || /^192\.168\./.test(h) || /^169\.254\./.test(h) || /^0\./.test(h)) return true;
  const m172 = /^172\.(\d+)\./.exec(h);
  if (m172) {
    const oct = Number(m172[1]);
    if (oct >= 16 && oct <= 31) return true;
  }
  return false;
}

/**
 * 严格白名单校验：入口模型下载 URL 仅允许 https://hf-mirror.com/... 或 https://huggingface.co/...
 */
export function isAllowedRerankerUrl(rawUrl) {
  if (typeof rawUrl !== 'string' || !rawUrl.trim()) return false;
  let u;
  try {
    u = new URL(rawUrl.trim());
  } catch {
    return false;
  }
  if (u.protocol !== 'https:') return false;
  if (u.username || u.password) return false;
  if (u.port && u.port !== '443') return false;
  const host = u.hostname.toLowerCase();
  if (isPrivateOrLocalHost(host)) return false;
  return ALLOWED_RERANKER_HOST_SET.has(host);
}

/**
 * 重定向目标校验：仅允许 https、无凭据、非内网，且域名为主白名单或受控 HF/mirror LFS 域。
 */
export function isAllowedRedirectUrl(rawUrl) {
  if (isAllowedRerankerUrl(rawUrl)) return true;
  if (typeof rawUrl !== 'string' || !rawUrl.trim()) return false;
  let u;
  try {
    u = new URL(rawUrl.trim());
  } catch {
    return false;
  }
  if (u.protocol !== 'https:') return false;
  if (u.username || u.password) return false;
  if (u.port && u.port !== '443') return false;
  const host = u.hostname.toLowerCase();
  if (isPrivateOrLocalHost(host)) return false;
  return ALLOWED_REDIRECT_HOST_SUFFIXES.some((sfx) => host.endsWith(sfx) && host.length > sfx.length);
}

export function buildModelFileUrl(tier, remotePath, { useMirror = true } = {}) {
  const spec = RERANKER_TIERS[tier];
  if (!spec || !spec.onnxRepo) {
    throw new Error(`不支持下载的精排档位：${String(tier)}`);
  }
  const cleanRel = String(remotePath || '').replace(/^\/+/, '');
  if (!cleanRel || cleanRel.includes('..') || cleanRel.includes('\\')) {
    throw new Error(`非法的模型文件相对路径：${cleanRel}`);
  }
  const origin = useMirror ? 'https://hf-mirror.com' : 'https://huggingface.co';
  const url = `${origin}/${spec.onnxRepo}/resolve/main/${cleanRel}`;
  if (!isAllowedRerankerUrl(url)) {
    throw new Error('模型下载 URL 未通过白名单校验');
  }
  return url;
}

// ── 硬件探测（异步非阻塞 + 3s 超时 + 缓存 + 脱敏） ───────────────────────────

let _cachedHardwareProfile = null;
let _inflightHardwareProbe = null;

export function resetHardwareProfileCache() {
  _cachedHardwareProfile = null;
  _inflightHardwareProbe = null;
}

function classifyWindowsGpuCandidate(name, vramMb, compatibility = '') {
  const cleanName = sanitizeGpuName(name);
  if (!cleanName) return null;
  const combined = `${cleanName} ${String(compatibility || '')}`;
  const isIntegrated = INTEGRATED_GPU_RE.test(combined) && !DISCRETE_GPU_RE.test(combined);
  const isDiscrete = !isIntegrated && (DISCRETE_GPU_RE.test(combined) || vramMb >= 2048);
  // Windows Win32_VideoController.AdapterRAM 是 uint32，上限 4293918720 (~4095 MB)，
  // 若独显报出 4095 MB（uint32 截断），向上对齐到 4096 MB 避免误判为 < 4GB 独显。
  let normalizedVram = Number.isFinite(vramMb) && vramMb > 0 ? Math.round(vramMb) : 0;
  if (isDiscrete && normalizedVram >= 4094 && normalizedVram <= 4095) {
    normalizedVram = 4096;
  }
  return {
    name: cleanName,
    vramMb: normalizedVram,
    isDiscrete,
  };
}

function parseNvidiaSmiOutput(stdout) {
  const lines = String(stdout || '').split(/\r?\n/).map((l) => l.trim()).filter(Boolean);
  let best = null;
  for (const line of lines) {
    const parts = line.split(',');
    if (parts.length < 2) continue;
    const rawName = parts.slice(0, -1).join(',').trim();
    const rawMb = Number(String(parts[parts.length - 1]).replace(/[^0-9.]/g, ''));
    const name = sanitizeGpuName(rawName);
    if (!name || !Number.isFinite(rawMb) || rawMb <= 0) continue;
    const cand = { name, vramMb: Math.round(rawMb), isDiscrete: true };
    if (!best || cand.vramMb > best.vramMb) best = cand;
  }
  return best;
}

function parseCimVideoControllersOutput(stdout) {
  const text = String(stdout || '').trim();
  if (!text) return null;
  let parsed;
  try {
    parsed = JSON.parse(text);
  } catch {
    return null;
  }
  const rows = Array.isArray(parsed) ? parsed : [parsed];
  const candidates = [];
  for (const row of rows) {
    if (!row || typeof row !== 'object') continue;
    const rawBytes = Number(row.AdapterRAM);
    const vramMb = Number.isFinite(rawBytes) && rawBytes > 0 ? rawBytes / (1024 * 1024) : 0;
    const c = classifyWindowsGpuCandidate(row.Name, vramMb, row.AdapterCompatibility);
    if (c) candidates.push(c);
  }
  if (!candidates.length) return null;
  candidates.sort((a, b) => {
    if (a.isDiscrete !== b.isDiscrete) return a.isDiscrete ? -1 : 1;
    return b.vramMb - a.vramMb;
  });
  return candidates[0];
}

async function probeWindowsGpu({ execFileAsync = execFileAsyncDefault, timeoutMs = DEFAULT_PROBE_TIMEOUT_MS } = {}) {
  // 1) 优先 nvidia-smi（精准显存，不受 WMI uint32 4GB 截断）
  try {
    const res = await execFileAsync(
      'nvidia-smi',
      ['--query-gpu=name,memory.total', '--format=csv,noheader,nounits'],
      { timeout: timeoutMs, windowsHide: true, maxBuffer: 256 * 1024 },
    );
    const best = parseNvidiaSmiOutput(res && res.stdout);
    if (best) {
      return {
        hasDiscreteGpu: true,
        gpuName: best.name,
        gpuVramMb: best.vramMb,
        gpuVendor: 'nvidia',
        probeSource: 'nvidia-smi',
      };
    }
  } catch {
    // 无 NVIDIA 驱动或超时，平滑回落到 PowerShell Win32_VideoController
  }

  // 2) 回落 PowerShell Get-CimInstance Win32_VideoController
  try {
    const psCmd = 'Get-CimInstance Win32_VideoController | Select-Object Name,AdapterRAM,AdapterCompatibility | ConvertTo-Json -Compress';
    const res = await execFileAsync(
      'powershell.exe',
      ['-NoProfile', '-NonInteractive', '-ExecutionPolicy', 'Bypass', '-Command', psCmd],
      { timeout: timeoutMs, windowsHide: true, maxBuffer: 512 * 1024 },
    );
    const best = parseCimVideoControllersOutput(res && res.stdout);
    if (best) {
      return {
        hasDiscreteGpu: Boolean(best.isDiscrete),
        gpuName: best.name,
        gpuVramMb: best.vramMb,
        gpuVendor: /nvidia/i.test(best.name) ? 'nvidia' : (/amd|radeon/i.test(best.name) ? 'amd' : (/intel/i.test(best.name) ? 'intel' : 'other')),
        probeSource: 'win32-cim',
      };
    }
  } catch {
    // 探测失败不抛错，回落为纯 CPU 画像
  }

  return {
    hasDiscreteGpu: false,
    gpuName: null,
    gpuVramMb: 0,
    gpuVendor: null,
    probeSource: 'cpu-fallback',
  };
}

export function formatHardwareSummary(hw) {
  const h = hw || {};
  const parts = [];
  if (Number.isFinite(h.cpuCores) && h.cpuCores > 0) parts.push(`${h.cpuCores} 核 CPU`);
  if (Number.isFinite(h.totalRamGb) && h.totalRamGb > 0) {
    const ramStr = Number.isInteger(h.totalRamGb) ? String(h.totalRamGb) : h.totalRamGb.toFixed(1).replace(/\.0$/, '');
    parts.push(`${ramStr} GB 内存`);
  }
  if (h.hasDiscreteGpu && Number.isFinite(h.gpuVramMb) && h.gpuVramMb > 0) {
    const vramGb = Math.round((h.gpuVramMb / 1024) * 10) / 10;
    const vramStr = Number.isInteger(vramGb) ? String(vramGb) : vramGb.toFixed(1).replace(/\.0$/, '');
    parts.push(`${vramStr} GB 独显`);
  } else if (h.hasDiscreteGpu) {
    parts.push('独立显卡');
  } else if (h.gpuName) {
    parts.push('集成显卡');
  } else {
    parts.push('纯 CPU 模式');
  }
  return parts.join(' · ');
}

/**
 * 异步非阻塞探测本机硬件画像（带进程级缓存、绝不暴露任何用户隐私路径）。
 * 支持通过 opts 注入 mock：osMod / execFileAsync / probeGpu / platform / timeoutMs / forceRefresh。
 */
export async function detectHardwareProfile(opts = {}) {
  const hasCustomDeps = Boolean(opts && (opts.osMod || opts.execFileAsync || opts.probeGpu || opts.platform));
  const useCache = !hasCustomDeps && opts.forceRefresh !== true;
  if (useCache && _cachedHardwareProfile) {
    return { ..._cachedHardwareProfile };
  }
  if (useCache && _inflightHardwareProbe) {
    const shared = await _inflightHardwareProbe;
    return { ...shared };
  }

  const runProbe = async () => {
    const osApi = (opts && opts.osMod) || os;
    const platform = String((opts && opts.platform) || (typeof osApi.platform === 'function' ? osApi.platform() : process.platform));
    const arch = String(typeof osApi.arch === 'function' ? osApi.arch() : process.arch);
    let cpus = [];
    try {
      cpus = typeof osApi.cpus === 'function' ? (osApi.cpus() || []) : [];
    } catch {
      cpus = [];
    }
    const cpuCores = Math.max(1, Array.isArray(cpus) ? cpus.length : 1);
    let totalMemBytes = 0;
    try {
      totalMemBytes = typeof osApi.totalmem === 'function' ? Number(osApi.totalmem() || 0) : 0;
    } catch {
      totalMemBytes = 0;
    }
    const totalRamGb = totalMemBytes > 0
      ? Math.round((totalMemBytes / (1024 ** 3)) * 10) / 10
      : 0;

    let gpu = {
      hasDiscreteGpu: false,
      gpuName: null,
      gpuVramMb: 0,
      gpuVendor: null,
      probeSource: 'none',
    };

    if (opts && typeof opts.probeGpu === 'function') {
      try {
        const g = await opts.probeGpu();
        if (g && typeof g === 'object') {
          gpu = {
            hasDiscreteGpu: Boolean(g.hasDiscreteGpu),
            gpuName: sanitizeGpuName(g.gpuName),
            gpuVramMb: Number.isFinite(Number(g.gpuVramMb)) ? Math.max(0, Math.round(Number(g.gpuVramMb))) : 0,
            gpuVendor: g.gpuVendor ? String(g.gpuVendor).slice(0, 24) : null,
            probeSource: g.probeSource ? String(g.probeSource).slice(0, 32) : 'custom',
          };
        }
      } catch {
        gpu.probeSource = 'custom-error';
      }
    } else if (platform === 'win32') {
      gpu = await probeWindowsGpu({
        execFileAsync: (opts && opts.execFileAsync) || execFileAsyncDefault,
        timeoutMs: Number(opts && opts.timeoutMs) > 0 ? Number(opts.timeoutMs) : DEFAULT_PROBE_TIMEOUT_MS,
      });
    } else {
      // Linux / macOS 尝试轻量 nvidia-smi（若存在）
      try {
        const execFn = (opts && opts.execFileAsync) || execFileAsyncDefault;
        const res = await execFn(
          'nvidia-smi',
          ['--query-gpu=name,memory.total', '--format=csv,noheader,nounits'],
          { timeout: Number(opts && opts.timeoutMs) > 0 ? Number(opts.timeoutMs) : DEFAULT_PROBE_TIMEOUT_MS, maxBuffer: 256 * 1024 },
        );
        const best = parseNvidiaSmiOutput(res && res.stdout);
        if (best) {
          gpu = {
            hasDiscreteGpu: true,
            gpuName: best.name,
            gpuVramMb: best.vramMb,
            gpuVendor: 'nvidia',
            probeSource: 'nvidia-smi',
          };
        }
      } catch {
        gpu.probeSource = 'cpu-fallback';
      }
    }

    const profile = {
      platform,
      arch,
      cpuCores,
      totalRamGb,
      hasDiscreteGpu: Boolean(gpu.hasDiscreteGpu),
      gpuName: gpu.gpuName,
      gpuVramMb: gpu.gpuVramMb,
      gpuVendor: gpu.gpuVendor,
      probeSource: gpu.probeSource,
      summary: '',
      detectedAt: new Date().toISOString(),
    };
    profile.summary = formatHardwareSummary(profile);
    return profile;
  };

  if (useCache) {
    _inflightHardwareProbe = runProbe();
    try {
      const result = await _inflightHardwareProbe;
      _cachedHardwareProfile = result;
      return { ...result };
    } finally {
      _inflightHardwareProbe = null;
    }
  }

  return await runProbe();
}

// ── 纯函数：三档智能推荐引擎 ──────────────────────────────────────────────────

/**
 * 纯函数：根据硬件画像推荐最合适的本机 Cross-Encoder 精排档位与大白话理由。
 *
 * 规则：
 *   1. `hasDiscreteGpu && gpuVramMb >= 4096` -> `v2-m3`（GPU DirectML/CUDA 加速，显存忙自动回落 CPU）
 *   2. `totalRamGb >= 16 && cpuCores >= 8`   -> `v2-m3`（高配 CPU 直接胜任最强精排）
 *   3. `totalRamGb >= 8`                     -> `base`（轻量省电，纯 CPU Top-30 约 50–90 ms）
 *   4. `totalRamGb < 8`                      -> `off`（极简零下载，纯 P0 三路 RRF + CRAG，< 30 ms）
 */
export function recommendRerankerTier(hw) {
  const h = hw && typeof hw === 'object' ? hw : {};
  const cpuCores = Number.isFinite(Number(h.cpuCores)) ? Math.max(0, Math.floor(Number(h.cpuCores))) : 0;
  const totalRamGb = Number.isFinite(Number(h.totalRamGb)) ? Math.max(0, Number(h.totalRamGb)) : 0;
  const hasDiscreteGpu = Boolean(h.hasDiscreteGpu);
  const gpuVramMb = Number.isFinite(Number(h.gpuVramMb)) ? Math.max(0, Math.round(Number(h.gpuVramMb))) : 0;
  const gpuName = sanitizeGpuName(h.gpuName);
  const summary = h.summary || formatHardwareSummary({ cpuCores, totalRamGb, hasDiscreteGpu, gpuVramMb, gpuName });

  if (hasDiscreteGpu && gpuVramMb >= 4096) {
    const vramGb = Math.round((gpuVramMb / 1024) * 10) / 10;
    const gpuLabel = gpuName ? `${gpuName}（约 ${vramGb} GB 显存）` : `约 ${vramGb} GB 独立显卡`;
    return {
      recommendedTier: 'v2-m3',
      tier: 'v2-m3',
      modelId: RERANKER_TIERS['v2-m3'].modelId,
      executionMode: 'gpu-with-cpu-fallback',
      headline: '推荐安装最强精排档 · bge-reranker-v2-m3（GPU 加速）',
      reason: `检测到你的电脑配有 ${gpuLabel}，强烈推荐安装 bge-reranker-v2-m3（约 550 MB）：中文、多语、长文本和否定词精排最准，平时走 DirectML/CUDA GPU 加速，显存被游戏或绘图占用时会自动无缝回落到 CPU。`,
      summary,
    };
  }

  if (totalRamGb >= 16 && cpuCores >= 8) {
    return {
      recommendedTier: 'v2-m3',
      tier: 'v2-m3',
      modelId: RERANKER_TIERS['v2-m3'].modelId,
      executionMode: 'cpu',
      headline: '推荐安装最强精排档 · bge-reranker-v2-m3（高配 CPU）',
      reason: `你的电脑拥有 ${cpuCores} 核 CPU 与 ${totalRamGb} GB 内存，算力充足，推荐直接安装最强档 bge-reranker-v2-m3（约 550 MB）：多语、长文本和否定词精排表现最佳，纯 CPU 运行也足够流畅。`,
      summary,
    };
  }

  if (totalRamGb >= 8) {
    return {
      recommendedTier: 'base',
      tier: 'base',
      modelId: RERANKER_TIERS.base.modelId,
      executionMode: 'cpu',
      headline: '推荐安装轻量省电档 · bge-reranker-base',
      reason: `你的电脑内存约 ${totalRamGb} GB（无 4 GB+ 独立显卡），推荐轻量省电档 bge-reranker-base（约 280 MB）：体积只有旗舰版一半，纯 CPU 对 Top-30 候选精排仅约 50–90 ms，省内存又不卡顿。`,
      summary,
    };
  }

  return {
    recommendedTier: 'off',
    tier: 'off',
    modelId: null,
    executionMode: 'p0-only',
    headline: '推荐极简零下载档 · 直接使用内置 P0 混合检索',
    reason: `检测到本机内存低于 8 GB（约 ${totalRamGb || '?'} GB），推荐先不下载本地精排模型，直接用内置 P0 三路 RRF + CRAG 混合检索（< 30 ms，零磁盘占用、零额外内存压力），后续换机或升级内存后随时可再安装。`,
    summary,
  };
}

// ── 模型目录与安装状态检查 ────────────────────────────────────────────────────

export function rerankerModelsRoot(dataDir) {
  return path.resolve(String(dataDir || '.'), 'models', 'reranker');
}

export function rerankerTierDir(dataDir, tier) {
  if (!DOWNLOADABLE_TIERS.includes(tier)) {
    throw new Error(`非法精排档位：${String(tier)}`);
  }
  const root = rerankerModelsRoot(dataDir);
  const dir = path.join(root, tier);
  if (!isWithinDir(root, dir)) {
    throw new Error('模型目录越界');
  }
  return dir;
}

export function inspectTierInstallation(dataDir, tier) {
  if (tier === 'off') {
    return {
      tier: 'off',
      installed: true,
      installedBytes: 0,
      missingFiles: [],
      manifest: null,
    };
  }
  const spec = RERANKER_TIERS[tier];
  if (!spec) {
    return { tier, installed: false, installedBytes: 0, missingFiles: ['unknown-tier'], manifest: null };
  }
  const dir = rerankerTierDir(dataDir, tier);
  const missingFiles = [];
  let installedBytes = 0;

  for (const f of spec.files) {
    const fp = path.join(dir, f.name);
    try {
      const st = fs.statSync(fp);
      if (st.isFile() && st.size > 0) {
        installedBytes += st.size;
      } else if (f.required) {
        missingFiles.push(f.name);
      }
    } catch {
      if (f.required) missingFiles.push(f.name);
    }
  }

  let manifest = null;
  const manifestPath = path.join(dir, 'manifest.json');
  try {
    if (fs.existsSync(manifestPath)) {
      manifest = JSON.parse(fs.readFileSync(manifestPath, 'utf8'));
    }
  } catch {
    manifest = null;
  }

  return {
    tier,
    installed: missingFiles.length === 0,
    installedBytes,
    missingFiles,
    manifest: manifest
      ? {
          tier: manifest.tier || tier,
          modelId: manifest.modelId || spec.modelId,
          useMirror: Boolean(manifest.useMirror),
          installedAt: manifest.installedAt || null,
        }
      : null,
  };
}

function cleanupTmpFiles(dir) {
  if (!dir || !fs.existsSync(dir)) return;
  try {
    for (const ent of fs.readdirSync(dir, { withFileTypes: true })) {
      if (ent.isFile() && /\.tmp-/.test(ent.name)) {
        try { fs.unlinkSync(path.join(dir, ent.name)); } catch {}
      }
    }
  } catch {}
}

function atomicWriteJson(filePath, obj) {
  fs.mkdirSync(path.dirname(filePath), { recursive: true });
  const tmp = `${filePath}.tmp-${process.pid}-${crypto.randomBytes(4).toString('hex')}`;
  try {
    fs.writeFileSync(tmp, JSON.stringify(obj, null, 2) + '\n', 'utf8');
    fs.renameSync(tmp, filePath);
  } catch (err) {
    try { fs.unlinkSync(tmp); } catch {}
    throw err;
  }
}

// ── 受控白名单流式下载与安装管理器 ──────────────────────────────────────────

async function fetchWithAllowedRedirects(initialUrl, { fetchFn, signal, maxRedirects = MAX_REDIRECTS } = {}) {
  if (!isAllowedRerankerUrl(initialUrl)) {
    const err = new Error('模型下载源不在白名单内（仅允许 https://hf-mirror.com 与 https://huggingface.co）');
    err.code = 'DISALLOWED_URL';
    throw err;
  }
  let currentUrl = initialUrl;
  for (let hops = 0; hops <= maxRedirects; hops += 1) {
    const res = await fetchFn(currentUrl, {
      method: 'GET',
      redirect: 'manual',
      signal,
      headers: {
        'User-Agent': 'AgentSoul-Reranker-Downloader/2.6.2',
      },
    });
    if (res && res.status >= 300 && res.status < 400) {
      const loc = res.headers && typeof res.headers.get === 'function' ? res.headers.get('location') : null;
      if (!loc) {
        const err = new Error(`重定向响应缺少 Location 头（HTTP ${res.status}）`);
        err.code = 'INVALID_REDIRECT';
        throw err;
      }
      let nextUrl;
      try {
        nextUrl = new URL(loc, currentUrl).toString();
      } catch {
        const err = new Error('重定向目标 URL 非法');
        err.code = 'INVALID_REDIRECT';
        throw err;
      }
      if (!isAllowedRedirectUrl(nextUrl)) {
        const err = new Error('重定向目标超出模型白名单域名范围（已拦截潜在 SSRF）');
        err.code = 'DISALLOWED_REDIRECT';
        throw err;
      }
      currentUrl = nextUrl;
      continue;
    }
    return { response: res, finalUrl: currentUrl };
  }
  const err = new Error(`重定向次数超过上限（${maxRedirects} 次）`);
  err.code = 'TOO_MANY_REDIRECTS';
  throw err;
}

export function createRerankerManager({
  dataDir,
  fetchFn = globalThis.fetch,
  hardwareDetector = detectHardwareProfile,
  downloadTimeoutMs = DEFAULT_DOWNLOAD_TIMEOUT_MS,
  maxSingleFileBytes = MAX_SINGLE_MODEL_FILE_BYTES,
} = {}) {
  const resolvedDataDir = path.resolve(String(dataDir || '.'));
  let activeController = null;
  let activePromise = null;

  const progress = {
    state: 'idle', // 'idle' | 'downloading' | 'ready' | 'error' | 'cancelled'
    activeTier: null,
    useMirror: true,
    currentFile: null,
    filesCompleted: 0,
    filesTotal: 0,
    bytesDownloaded: 0,
    bytesTotal: 0,
    pct: 0,
    startedAt: null,
    finishedAt: null,
    error: null,
  };

  function snapshotProgress() {
    return {
      state: progress.state,
      activeTier: progress.activeTier,
      useMirror: progress.useMirror,
      currentFile: progress.currentFile,
      filesCompleted: progress.filesCompleted,
      filesTotal: progress.filesTotal,
      bytesDownloaded: progress.bytesDownloaded,
      bytesTotal: progress.bytesTotal,
      pct: progress.pct,
      startedAt: progress.startedAt,
      finishedAt: progress.finishedAt,
      error: progress.error,
    };
  }

  function updatePct() {
    if (progress.bytesTotal > 0) {
      progress.pct = Math.max(0, Math.min(100, Math.round((progress.bytesDownloaded / progress.bytesTotal) * 100)));
    } else if (progress.filesTotal > 0) {
      progress.pct = Math.max(0, Math.min(100, Math.round((progress.filesCompleted / progress.filesTotal) * 100)));
    } else {
      progress.pct = 0;
    }
  }

  async function downloadOneFile(url, destFile, { signal, onChunkBytes }) {
    fs.mkdirSync(path.dirname(destFile), { recursive: true });
    const tmpFile = `${destFile}.tmp-${process.pid}-${crypto.randomBytes(4).toString('hex')}`;
    const { response } = await fetchWithAllowedRedirects(url, { fetchFn, signal });
    if (!response || !response.ok) {
      const code = response ? response.status : 0;
      const err = new Error(`模型文件下载失败（HTTP ${code}）`);
      err.code = 'DOWNLOAD_HTTP_ERROR';
      err.httpStatus = code;
      throw err;
    }

    const clHeader = response.headers && typeof response.headers.get === 'function'
      ? response.headers.get('content-length')
      : null;
    const contentLength = clHeader ? Number(clHeader) : 0;
    if (Number.isFinite(contentLength) && contentLength > maxSingleFileBytes) {
      const err = new Error('单个模型文件超过体积上限');
      err.code = 'FILE_TOO_LARGE';
      throw err;
    }

    let written = 0;
    const hasher = crypto.createHash('sha256');
    const outStream = fs.createWriteStream(tmpFile);

    try {
      if (response.body && typeof response.body.getReader === 'function') {
        const reader = response.body.getReader();
        try {
          while (true) {
            if (signal && signal.aborted) {
              const abortErr = new Error('下载已取消');
              abortErr.name = 'AbortError';
              throw abortErr;
            }
            const { done, value } = await reader.read();
            if (done) break;
            const buf = Buffer.isBuffer(value) ? value : Buffer.from(value);
            written += buf.length;
            if (written > maxSingleFileBytes) {
              const err = new Error('下载字节数超过体积上限');
              err.code = 'FILE_TOO_LARGE';
              throw err;
            }
            hasher.update(buf);
            if (!outStream.write(buf)) {
              await new Promise((resolve, reject) => {
                outStream.once('drain', resolve);
                outStream.once('error', reject);
              });
            }
            onChunkBytes(buf.length, Number.isFinite(contentLength) && contentLength > 0 ? contentLength : 0);
          }
        } finally {
          try { reader.releaseLock(); } catch {}
        }
        await new Promise((resolve, reject) => {
          outStream.once('finish', resolve);
          outStream.once('error', reject);
          outStream.end();
        });
      } else if (response.body && typeof response.body[Symbol.asyncIterator] === 'function') {
        const nodeReadable = Readable.from(async function* () {
          for await (const chunk of response.body) {
            if (signal && signal.aborted) {
              const abortErr = new Error('下载已取消');
              abortErr.name = 'AbortError';
              throw abortErr;
            }
            const buf = Buffer.isBuffer(chunk) ? chunk : Buffer.from(chunk);
            written += buf.length;
            if (written > maxSingleFileBytes) {
              const err = new Error('下载字节数超过体积上限');
              err.code = 'FILE_TOO_LARGE';
              throw err;
            }
            hasher.update(buf);
            onChunkBytes(buf.length, Number.isFinite(contentLength) && contentLength > 0 ? contentLength : 0);
            yield buf;
          }
        }());
        await pipeline(nodeReadable, outStream);
      } else if (typeof response.arrayBuffer === 'function') {
        const ab = await response.arrayBuffer();
        const buf = Buffer.from(ab);
        written = buf.length;
        if (written > maxSingleFileBytes) {
          const err = new Error('下载字节数超过体积上限');
          err.code = 'FILE_TOO_LARGE';
          throw err;
        }
        hasher.update(buf);
        await new Promise((resolve, reject) => {
          outStream.once('finish', resolve);
          outStream.once('error', reject);
          outStream.end(buf);
        });
        onChunkBytes(buf.length, buf.length);
      } else {
        throw new Error('响应体不支持流式读取');
      }

      if (written <= 0) {
        const err = new Error('下载的模型文件为空');
        err.code = 'EMPTY_FILE';
        throw err;
      }

      fs.renameSync(tmpFile, destFile);
      return { bytes: written, sha256: hasher.digest('hex') };
    } catch (err) {
      try { outStream.destroy(); } catch {}
      try { if (fs.existsSync(tmpFile)) fs.unlinkSync(tmpFile); } catch {}
      throw err;
    }
  }

  function startInstall({ tier, useMirror = true } = {}) {
    if (!DOWNLOADABLE_TIERS.includes(tier)) {
      return {
        ok: false,
        code: 'INVALID_TIER',
        error: `仅支持按需安装 ${DOWNLOADABLE_TIERS.join(' / ')} 档位`,
        download: snapshotProgress(),
      };
    }
    if (activePromise) {
      return {
        ok: false,
        busy: true,
        code: 'DOWNLOAD_IN_PROGRESS',
        error: `当前正在下载 ${progress.activeTier}，请等待完成或先取消后再切换`,
        download: snapshotProgress(),
      };
    }
    if (typeof fetchFn !== 'function') {
      return {
        ok: false,
        code: 'FETCH_UNAVAILABLE',
        error: '当前运行环境缺少 fetch 能力',
        download: snapshotProgress(),
      };
    }

    const spec = RERANKER_TIERS[tier];
    const targetDir = rerankerTierDir(resolvedDataDir, tier);
    const controller = new AbortController();
    activeController = controller;

    let timeoutTimer = null;
    if (Number.isFinite(downloadTimeoutMs) && downloadTimeoutMs > 0) {
      timeoutTimer = setTimeout(() => {
        try { controller.abort(new Error('模型下载超时')); } catch {}
      }, downloadTimeoutMs);
      if (typeof timeoutTimer.unref === 'function') timeoutTimer.unref();
    }

    const estimatedTotal = spec.files.reduce((sum, f) => sum + (f.approxBytes || 0), 0);
    progress.state = 'downloading';
    progress.activeTier = tier;
    progress.useMirror = Boolean(useMirror);
    progress.currentFile = spec.files[0] ? spec.files[0].name : null;
    progress.filesCompleted = 0;
    progress.filesTotal = spec.files.length;
    progress.bytesDownloaded = 0;
    progress.bytesTotal = estimatedTotal;
    progress.pct = 0;
    progress.startedAt = new Date().toISOString();
    progress.finishedAt = null;
    progress.error = null;

    const task = (async () => {
      const fileRecords = [];
      let knownTotalAdjustment = 0;
      let exactBytesSum = 0;
      let allContentLengthsKnown = true;

      try {
        fs.mkdirSync(targetDir, { recursive: true });
        for (let i = 0; i < spec.files.length; i += 1) {
          const f = spec.files[i];
          if (controller.signal.aborted) {
            const abortErr = new Error('下载已取消');
            abortErr.name = 'AbortError';
            throw abortErr;
          }
          progress.currentFile = f.name;
          const fileUrl = buildModelFileUrl(tier, f.remotePath, { useMirror: Boolean(useMirror) });
          const destFile = path.join(targetDir, f.name);
          if (!isWithinDir(targetDir, destFile)) {
            throw new Error('目标文件路径越界');
          }

          let reportedLengthForFile = false;
          const res = await downloadOneFile(fileUrl, destFile, {
            signal: controller.signal,
            onChunkBytes: (deltaBytes, fileContentLength) => {
              progress.bytesDownloaded += deltaBytes;
              if (!reportedLengthForFile) {
                reportedLengthForFile = true;
                if (fileContentLength > 0) {
                  knownTotalAdjustment += (fileContentLength - (f.approxBytes || 0));
                  exactBytesSum += fileContentLength;
                  progress.bytesTotal = Math.max(progress.bytesDownloaded, estimatedTotal + knownTotalAdjustment);
                } else {
                  allContentLengthsKnown = false;
                }
              }
              if (progress.bytesDownloaded > progress.bytesTotal) {
                progress.bytesTotal = progress.bytesDownloaded;
              }
              updatePct();
            },
          });

          fileRecords.push({
            name: f.name,
            remotePath: f.remotePath,
            bytes: res.bytes,
            sha256: res.sha256,
          });
          progress.filesCompleted = i + 1;
          if (!reportedLengthForFile) {
            exactBytesSum += res.bytes;
          }
          updatePct();
        }

        if (allContentLengthsKnown && exactBytesSum > 0) {
          progress.bytesTotal = exactBytesSum;
        } else {
          progress.bytesTotal = progress.bytesDownloaded;
        }
        progress.pct = 100;
        progress.currentFile = null;

        atomicWriteJson(path.join(targetDir, 'manifest.json'), {
          schemaVersion: 1,
          tier,
          modelId: spec.modelId,
          onnxRepo: spec.onnxRepo,
          useMirror: Boolean(useMirror),
          installedAt: new Date().toISOString(),
          totalBytes: fileRecords.reduce((s, r) => s + r.bytes, 0),
          files: fileRecords,
        });

        progress.state = 'ready';
        progress.finishedAt = new Date().toISOString();
        progress.error = null;
        return { ok: true, tier, download: snapshotProgress() };
      } catch (err) {
        cleanupTmpFiles(targetDir);
        const aborted = Boolean(controller.signal.aborted || (err && err.name === 'AbortError'));
        if (aborted) {
          progress.state = 'cancelled';
          progress.error = null;
        } else {
          progress.state = 'error';
          progress.error = sanitizeErrorMessage(err);
        }
        progress.currentFile = null;
        progress.finishedAt = new Date().toISOString();
        return {
          ok: false,
          cancelled: aborted,
          code: aborted ? 'DOWNLOAD_CANCELLED' : ((err && err.code) || 'DOWNLOAD_FAILED'),
          error: aborted ? '已取消精排模型下载' : progress.error,
          download: snapshotProgress(),
        };
      } finally {
        if (timeoutTimer) clearTimeout(timeoutTimer);
        if (activeController === controller) activeController = null;
        if (activePromise === task) activePromise = null;
      }
    })();

    activePromise = task;
    return {
      ok: true,
      accepted: true,
      tier,
      useMirror: Boolean(useMirror),
      download: snapshotProgress(),
      promise: task,
    };
  }

  function cancelDownload() {
    if (!activeController) {
      return {
        ok: true,
        cancelled: false,
        reason: 'no-active-download',
        download: snapshotProgress(),
      };
    }
    const tier = progress.activeTier;
    try { activeController.abort(new Error('用户取消下载')); } catch {}
    progress.state = 'cancelled';
    progress.currentFile = null;
    progress.finishedAt = new Date().toISOString();
    progress.error = null;
    if (tier && DOWNLOADABLE_TIERS.includes(tier)) {
      try { cleanupTmpFiles(rerankerTierDir(resolvedDataDir, tier)); } catch {}
    }
    return {
      ok: true,
      cancelled: true,
      tier,
      download: snapshotProgress(),
    };
  }

  async function uninstall(tier) {
    if (!DOWNLOADABLE_TIERS.includes(tier)) {
      return {
        ok: false,
        code: 'INVALID_TIER',
        error: `仅支持卸载 ${DOWNLOADABLE_TIERS.join(' / ')} 档位`,
      };
    }
    if (activeController && progress.activeTier === tier) {
      cancelDownload();
      if (activePromise) {
        try { await activePromise; } catch {}
      }
    }
    const targetDir = rerankerTierDir(resolvedDataDir, tier);
    const existed = fs.existsSync(targetDir);
    if (existed) {
      fs.rmSync(targetDir, { recursive: true, force: true });
    }
    if (progress.activeTier === tier && progress.state !== 'downloading') {
      progress.state = 'idle';
      progress.activeTier = null;
      progress.bytesDownloaded = 0;
      progress.bytesTotal = 0;
      progress.pct = 0;
      progress.filesCompleted = 0;
      progress.filesTotal = 0;
      progress.currentFile = null;
      progress.error = null;
    }
    const installedTiers = DOWNLOADABLE_TIERS.filter((t) => inspectTierInstallation(resolvedDataDir, t).installed);
    return {
      ok: true,
      tier,
      removed: existed,
      installedTiers,
      download: snapshotProgress(),
    };
  }

  async function getStatus({ forceRefreshHardware = false } = {}) {
    const hardware = await hardwareDetector({ forceRefresh: Boolean(forceRefreshHardware) });
    const recommendation = recommendRerankerTier(hardware);
    const tiers = ALL_TIERS.map((t) => {
      const spec = RERANKER_TIERS[t];
      const inst = inspectTierInstallation(resolvedDataDir, t);
      return {
        tier: spec.tier,
        modelId: spec.modelId,
        displayName: spec.displayName,
        shortName: spec.shortName,
        approxSizeMb: spec.approxSizeMb,
        latencyHint: spec.latencyHint,
        recommendedFor: spec.recommendedFor,
        strengths: spec.strengths,
        recommended: recommendation.recommendedTier === spec.tier,
        installed: inst.installed,
        installedBytes: inst.installedBytes,
        missingFiles: inst.missingFiles,
        installedAt: inst.manifest ? inst.manifest.installedAt : null,
      };
    });
    const installedTiers = DOWNLOADABLE_TIERS.filter((t) => {
      const hit = tiers.find((x) => x.tier === t);
      return Boolean(hit && hit.installed);
    });
    const activeInstalledTier = installedTiers.includes('v2-m3')
      ? 'v2-m3'
      : (installedTiers.includes('base') ? 'base' : 'off');

    return {
      ok: true,
      hardware,
      recommendation,
      tiers,
      installedTiers,
      activeInstalledTier,
      download: snapshotProgress(),
      mirrorDefault: true,
    };
  }

  return {
    dataDir: resolvedDataDir,
    getStatus,
    startInstall,
    cancelDownload,
    uninstall,
    getProgress: snapshotProgress,
    inspectTier: (tier) => inspectTierInstallation(resolvedDataDir, tier),
    waitForActiveDownload: () => activePromise,
  };
}

const _managersByDataDir = new Map();

export function getDefaultRerankerManager(dataDir, opts = {}) {
  const key = path.resolve(String(dataDir || '.'));
  if (!opts.fresh && _managersByDataDir.has(key)) {
    return _managersByDataDir.get(key);
  }
  const mgr = createRerankerManager({ dataDir: key, ...opts });
  if (!opts.fresh) _managersByDataDir.set(key, mgr);
  return mgr;
}

// ── ONNX Runtime Cross-Encoder 推理封装（GPU 自动回落 CPU + Sigmoid 校准） ───

export function sigmoid(x) {
  const n = Number(x);
  if (!Number.isFinite(n)) return 0.5;
  if (n >= 0) {
    const z = Math.exp(-n);
    return 1 / (1 + z);
  }
  const z = Math.exp(n);
  return z / (1 + z);
}

/**
 * 轻量纯 JS tokenizer.json 编码器（兼容 HuggingFace WordPiece / Unigram / BPE JSON 词汇表），
 * 零强制外部依赖，确保本机只需 onnxruntime-node 即可直接跑 Cross-Encoder。
 */
function loadSimpleTokenizer(tokenizerJsonPath) {
  const raw = JSON.parse(fs.readFileSync(tokenizerJsonPath, 'utf8'));
  const vocab = new Map();
  const model = raw && raw.model ? raw.model : {};
  if (model.vocab && typeof model.vocab === 'object') {
    if (Array.isArray(model.vocab)) {
      for (let i = 0; i < model.vocab.length; i += 1) {
        const entry = model.vocab[i];
        const tok = Array.isArray(entry) ? entry[0] : String(entry);
        if (tok && !vocab.has(tok)) vocab.set(tok, i);
      }
    } else {
      for (const [tok, id] of Object.entries(model.vocab)) {
        if (Number.isInteger(id)) vocab.set(tok, id);
      }
    }
  }
  if (Array.isArray(raw && raw.added_tokens)) {
    for (const at of raw.added_tokens) {
      if (at && typeof at.content === 'string' && Number.isInteger(at.id)) {
        vocab.set(at.content, at.id);
      }
    }
  }

  const pickId = (candidates, fallback) => {
    for (const c of candidates) {
      if (vocab.has(c)) return vocab.get(c);
    }
    return fallback;
  };
  const clsId = pickId(['<s>', '[CLS]'], 0);
  const sepId = pickId(['</s>', '[SEP]'], 2);
  const unkId = pickId(['<unk>', '[UNK]'], 3);
  const padId = pickId(['<pad>', '[PAD]'], 1);
  const isSentencePiece = vocab.has('<s>') && vocab.has('</s>');

  function tokenizePiece(text) {
    const s = String(text || '').trim();
    if (!s) return [];
    const tokens = [];
    // 按空白、标点与单汉字拆粒度，优先命中整词与 ▁/## 前缀
    const segments = s.match(/[\u4e00-\u9fff]|[A-Za-z0-9]+|[^\s]/g) || [];
    for (const seg of segments) {
      const lower = seg.toLowerCase();
      if (isSentencePiece && vocab.has('\u2581' + seg)) {
        tokens.push(vocab.get('\u2581' + seg));
      } else if (vocab.has(seg)) {
        tokens.push(vocab.get(seg));
      } else if (vocab.has(lower)) {
        tokens.push(vocab.get(lower));
      } else if (isSentencePiece && vocab.has('\u2581' + lower)) {
        tokens.push(vocab.get('\u2581' + lower));
      } else {
        // 字符级贪心切分回退
        let matchedAny = false;
        for (let i = 0; i < lower.length; i += 1) {
          const ch = lower[i];
          const id = vocab.get(i === 0 ? ch : ('##' + ch)) ?? vocab.get(ch);
          if (id !== undefined) {
            tokens.push(id);
            matchedAny = true;
          }
        }
        if (!matchedAny) tokens.push(unkId);
      }
    }
    return tokens;
  }

  function encodePair(query, passage, maxLength = 512) {
    const qIds = tokenizePiece(query);
    const pIds = tokenizePiece(passage);
    const overhead = isSentencePiece ? 4 : 3;
    const budget = Math.max(8, maxLength - overhead);
    const qMax = Math.min(qIds.length, Math.max(4, Math.floor(budget * 0.35)));
    const pMax = Math.max(0, budget - qMax);
    const qSlice = qIds.slice(0, qMax);
    const pSlice = pIds.slice(0, pMax);

    const inputIds = isSentencePiece
      ? [clsId, ...qSlice, sepId, sepId, ...pSlice, sepId]
      : [clsId, ...qSlice, sepId, ...pSlice, sepId];
    const tokenTypeIds = isSentencePiece
      ? new Array(inputIds.length).fill(0)
      : [
          ...new Array(qSlice.length + 2).fill(0),
          ...new Array(pSlice.length + 1).fill(1),
        ];
    const attentionMask = new Array(inputIds.length).fill(1);
    return { inputIds, attentionMask, tokenTypeIds, padId };
  }

  return { encodePair, padId, clsId, sepId };
}

function extractCandidateText(item) {
  if (typeof item === 'string') return item;
  if (!item || typeof item !== 'object') return '';
  return String(item.text ?? item.snippet ?? item.content ?? item.summary ?? '');
}

async function defaultOrtLoader() {
  try {
    const mod = await import('onnxruntime-node');
    return mod && (mod.default || mod);
  } catch {
    return null;
  }
}

export function createOnnxReranker({
  dataDir,
  preferredTier = null,
  ortLoader = defaultOrtLoader,
  tokenizerLoader = null,
  platform = process.platform,
} = {}) {
  const resolvedDataDir = path.resolve(String(dataDir || '.'));
  let cachedSession = null;
  let cachedTier = null;
  let cachedProvider = null;
  let cachedFallbackFrom = null;
  let cachedTokenizer = null;

  function resolveAvailableTier(overrideTier = null) {
    const want = overrideTier || preferredTier;
    if (want === 'off') return null;
    if (want && DOWNLOADABLE_TIERS.includes(want)) {
      return inspectTierInstallation(resolvedDataDir, want).installed ? want : null;
    }
    for (const candidateTier of ['v2-m3', 'base']) {
      if (inspectTierInstallation(resolvedDataDir, candidateTier).installed) {
        return candidateTier;
      }
    }
    return null;
  }

  async function ensureSession(tier) {
    if (cachedSession && cachedTier === tier) {
      return {
        session: cachedSession,
        tokenizer: cachedTokenizer,
        provider: cachedProvider,
        fallbackFrom: cachedFallbackFrom,
        ort: cachedSession.__ort,
      };
    }

    const ort = await ortLoader();
    if (!ort || !ort.InferenceSession || typeof ort.InferenceSession.create !== 'function') {
      return { session: null, reason: 'onnxruntime-unavailable' };
    }

    const dir = rerankerTierDir(resolvedDataDir, tier);
    const modelPath = path.join(dir, 'model_quantized.onnx');
    const tokenizerPath = path.join(dir, 'tokenizer.json');
    if (!fs.existsSync(modelPath) || !fs.existsSync(tokenizerPath)) {
      return { session: null, reason: 'model-not-installed' };
    }

    const tokenizer = typeof tokenizerLoader === 'function'
      ? await tokenizerLoader(tokenizerPath, tier)
      : loadSimpleTokenizer(tokenizerPath);

    // Windows 优先尝试 DirectML GPU，失败无缝回落 CPU；Linux 优先 CUDA，失败回落 CPU
    const gpuProvider = platform === 'win32' ? 'dml' : (platform === 'linux' ? 'cuda' : null);
    let session = null;
    let activeProvider = 'cpu';
    let fallbackFrom = null;

    if (gpuProvider) {
      try {
        session = await ort.InferenceSession.create(modelPath, {
          executionProviders: [gpuProvider],
        });
        activeProvider = gpuProvider;
      } catch {
        fallbackFrom = gpuProvider;
        session = await ort.InferenceSession.create(modelPath, {
          executionProviders: ['cpu'],
        });
        activeProvider = 'cpu';
      }
    } else {
      session = await ort.InferenceSession.create(modelPath, {
        executionProviders: ['cpu'],
      });
      activeProvider = 'cpu';
    }

    session.__ort = ort;
    cachedSession = session;
    cachedTier = tier;
    cachedProvider = activeProvider;
    cachedFallbackFrom = fallbackFrom;
    cachedTokenizer = tokenizer;
    return { session, tokenizer, provider: activeProvider, fallbackFrom, ort };
  }

  async function runBatchInference(ort, session, tokenizer, query, texts, maxLength) {
    const encoded = texts.map((t) => tokenizer.encodePair(query, t, maxLength));
    const batchSize = encoded.length;
    const seqLen = Math.max(1, ...encoded.map((e) => e.inputIds.length));
    const padId = Number.isInteger(tokenizer.padId) ? tokenizer.padId : 0;

    const inputIds = new BigInt64Array(batchSize * seqLen);
    const attentionMask = new BigInt64Array(batchSize * seqLen);
    const tokenTypeIds = new BigInt64Array(batchSize * seqLen);

    for (let b = 0; b < batchSize; b += 1) {
      const row = encoded[b];
      for (let s = 0; s < seqLen; s += 1) {
        const idx = b * seqLen + s;
        if (s < row.inputIds.length) {
          inputIds[idx] = BigInt(row.inputIds[s]);
          attentionMask[idx] = BigInt(row.attentionMask[s]);
          tokenTypeIds[idx] = BigInt(row.tokenTypeIds ? row.tokenTypeIds[s] : 0);
        } else {
          inputIds[idx] = BigInt(padId);
          attentionMask[idx] = 0n;
          tokenTypeIds[idx] = 0n;
        }
      }
    }

    const inputNames = Array.isArray(session.inputNames) ? session.inputNames : ['input_ids', 'attention_mask'];
    const feeds = {};
    const makeTensor = (arr) => new ort.Tensor('int64', arr, [batchSize, seqLen]);
    if (inputNames.includes('input_ids')) feeds.input_ids = makeTensor(inputIds);
    if (inputNames.includes('attention_mask')) feeds.attention_mask = makeTensor(attentionMask);
    if (inputNames.includes('token_type_ids')) feeds.token_type_ids = makeTensor(tokenTypeIds);

    const output = await session.run(feeds);
    const outKey = (Array.isArray(session.outputNames) && session.outputNames[0]) || Object.keys(output || {})[0];
    const outTensor = output && outKey ? output[outKey] : null;
    const data = outTensor && outTensor.data ? outTensor.data : [];
    const stride = batchSize > 0 && data.length >= batchSize ? Math.floor(data.length / batchSize) : 1;

    const scores = [];
    for (let b = 0; b < batchSize; b += 1) {
      const logit = Number(data[b * stride]);
      scores.push({
        logit: Number.isFinite(logit) ? logit : 0,
        score: sigmoid(logit),
      });
    }
    return scores;
  }

  async function rerank(query, candidates, opts = {}) {
    const t0 = Date.now();
    const list = Array.isArray(candidates) ? candidates : [];
    if (!list.length || !String(query || '').trim()) {
      return {
        ok: true,
        reranked: false,
        reason: list.length ? 'empty-query' : 'empty-candidates',
        tier: null,
        modelId: null,
        provider: null,
        fallbackFrom: null,
        items: list.slice(),
        ms: Date.now() - t0,
      };
    }

    const tier = resolveAvailableTier(opts.tier || null);
    if (!tier) {
      return {
        ok: true,
        reranked: false,
        reason: 'model-not-installed',
        tier: opts.tier || preferredTier || null,
        modelId: null,
        provider: null,
        fallbackFrom: null,
        items: list.slice(),
        ms: Date.now() - t0,
      };
    }

    const spec = RERANKER_TIERS[tier];
    const topK = Number.isInteger(opts.topK) && opts.topK > 0 ? Math.min(opts.topK, list.length) : list.length;

    let loaded;
    try {
      loaded = await ensureSession(tier);
    } catch (err) {
      return {
        ok: true,
        reranked: false,
        reason: 'session-init-failed',
        error: sanitizeErrorMessage(err),
        tier,
        modelId: spec.modelId,
        provider: null,
        fallbackFrom: null,
        items: list.slice(),
        ms: Date.now() - t0,
      };
    }

    if (!loaded || !loaded.session) {
      return {
        ok: true,
        reranked: false,
        reason: (loaded && loaded.reason) || 'onnxruntime-unavailable',
        tier,
        modelId: spec.modelId,
        provider: null,
        fallbackFrom: null,
        items: list.slice(),
        ms: Date.now() - t0,
      };
    }

    const texts = list.map(extractCandidateText);
    let scoreList;
    let activeProvider = loaded.provider;
    let fallbackFrom = loaded.fallbackFrom;

    try {
      scoreList = await runBatchInference(loaded.ort, loaded.session, loaded.tokenizer, String(query), texts, spec.maxSeqLength || 512);
    } catch (gpuRunErr) {
      // GPU 运行期 OOM / DirectML 设备忙：自动重建 CPU session 无缝回落一次
      if (activeProvider !== 'cpu') {
        try {
          const dir = rerankerTierDir(resolvedDataDir, tier);
          const modelPath = path.join(dir, 'model_quantized.onnx');
          const cpuSession = await loaded.ort.InferenceSession.create(modelPath, {
            executionProviders: ['cpu'],
          });
          cpuSession.__ort = loaded.ort;
          cachedSession = cpuSession;
          cachedProvider = 'cpu';
          cachedFallbackFrom = activeProvider;
          fallbackFrom = activeProvider;
          activeProvider = 'cpu';
          scoreList = await runBatchInference(loaded.ort, cpuSession, loaded.tokenizer, String(query), texts, spec.maxSeqLength || 512);
        } catch (cpuErr) {
          return {
            ok: true,
            reranked: false,
            reason: 'inference-failed',
            error: sanitizeErrorMessage(cpuErr),
            tier,
            modelId: spec.modelId,
            provider: 'cpu',
            fallbackFrom: activeProvider,
            items: list.slice(),
            ms: Date.now() - t0,
          };
        }
      } else {
        return {
          ok: true,
          reranked: false,
          reason: 'inference-failed',
          error: sanitizeErrorMessage(gpuRunErr),
          tier,
          modelId: spec.modelId,
          provider: activeProvider,
          fallbackFrom,
          items: list.slice(),
          ms: Date.now() - t0,
        };
      }
    }

    const decorated = list.map((item, idx) => {
      const sc = scoreList[idx] || { logit: 0, score: 0.5 };
      if (item && typeof item === 'object') {
        return {
          ...item,
          rerankScore: Number(sc.score.toFixed(6)),
          rerankLogit: Number(sc.logit.toFixed(6)),
          originalRank: idx + 1,
        };
      }
      return {
        text: String(item),
        rerankScore: Number(sc.score.toFixed(6)),
        rerankLogit: Number(sc.logit.toFixed(6)),
        originalRank: idx + 1,
      };
    });

    decorated.sort((a, b) => (b.rerankScore - a.rerankScore) || (a.originalRank - b.originalRank));

    return {
      ok: true,
      reranked: true,
      reason: 'ok',
      tier,
      modelId: spec.modelId,
      provider: activeProvider,
      fallbackFrom,
      items: decorated.slice(0, topK),
      ms: Date.now() - t0,
    };
  }

  async function dispose() {
    if (cachedSession && typeof cachedSession.release === 'function') {
      try { await cachedSession.release(); } catch {}
    }
    cachedSession = null;
    cachedTier = null;
    cachedProvider = null;
    cachedFallbackFrom = null;
    cachedTokenizer = null;
  }

  return {
    rerank,
    dispose,
    resolveAvailableTier,
  };
}

export async function rerankCandidates(query, candidates, opts = {}) {
  const reranker = createOnnxReranker({
    dataDir: opts.dataDir || '.',
    preferredTier: opts.preferredTier || opts.tier || null,
    ortLoader: opts.ortLoader || defaultOrtLoader,
    tokenizerLoader: opts.tokenizerLoader || null,
    platform: opts.platform || process.platform,
  });
  try {
    return await reranker.rerank(query, candidates, opts);
  } finally {
    await reranker.dispose();
  }
}
