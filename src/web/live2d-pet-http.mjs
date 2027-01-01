// src/web/live2d-pet-http.mjs
// AgentSoul v4 Wave 10-B (R2 Final) — Live2D 与桌宠浮窗统一 HTTP 控制面
// 对齐规范：docs/v4/wave10-live2d-pet-spec.md & Wave 10 R1/R2 Red-Team Audit
//
// 路由清单（强制本机回环 + 同源 Origin 校验 + 拒绝 URL query token + 异步 fail-closed 鉴权 + SOUL_READONLY）：
//   GET  /api/live2d/config                  查询统一配置（agentsoul.live2d-pet.config/v1）与能力描述
//   PUT  /api/live2d/config                  更新统一配置（严禁直接修改 activeModelId/carrier；共享串行锁与乐观锁原子落盘）
//   POST /api/live2d/config                  同 PUT（兼容客户端）
//   GET  /api/live2d/models                  查询统一 AvatarPackageManifest 模型清单（脱敏视图）
//   POST /api/live2d/active                  严格 CAS 切换活动模型（核验资产存在与 SHA-256 摘要 + 校验前后 revision CAS）
//   POST /api/live2d/import                  异步启动 Creative Studio 导入任务（无真实执行器 503；staged 资产真实原子落盘）
//   GET  /api/live2d/import/:jobId           （需鉴权 + 归属核验 403）查询导入任务白名单快照（仅输出 assetFingerprint）
//   POST /api/live2d/import/:jobId/cancel    （需鉴权 + 归属核验 403）取消导入（仅 abort，由协程 finally 唯一清理）
//   GET  /api/live2d/runtime-status          （需鉴权）查询运行时遥测（无真实采样时诚实返回 actualFps: null）

import crypto from 'node:crypto';
import fs from 'node:fs';
import path from 'node:path';
import { readonlyEnabled } from '../security/write-manifest.mjs';

export const LIVE2D_PET_CONFIG_SCHEMA = 'agentsoul.live2d-pet.config/v1';
export const AVATAR_MANIFEST_SCHEMA = 'agentsoul.avatar.manifest/v1';

const MAX_BODY_BYTES = 128 * 1024;
const LOOPBACK_ADDRS = new Set(['127.0.0.1', '::1', '::ffff:127.0.0.1', '::ffff:7f00:1', 'localhost']);
const LOOPBACK_HOSTNAMES = new Set(['127.0.0.1', 'localhost', '::1', '[::1]']);
const FORBIDDEN_KEYS = new Set(['__proto__', 'constructor', 'prototype']);
const SECRET_FIELD_RE = /(?:api[_-]?key|secret|token|password|passwd|private[_-]?key|credential|cookie)/i;
const SAFE_ID_RE = /^[A-Za-z0-9][A-Za-z0-9._-]{0,79}$/;
const SAFE_ASSET_HANDLE_RE = /^[A-Za-z0-9][A-Za-z0-9._:-]{0,79}$/;
const SAFE_SHA256_RE = /^[0-9a-f]{64}$/i;
const SAFE_BOSS_KEY_RE = /^[A-Za-z0-9+_-]{2,40}$/;

export const DEFAULT_MAX_CONCURRENT_IMPORTS = 2;
export const DEFAULT_MAX_IMPORT_JOBS = 64;
export const DEFAULT_TERMINAL_JOB_TTL_MS = 15 * 60 * 1000;
export const DEFAULT_MAX_MODELS = 128;

export const REQUIRED_QA_GATES = Object.freeze([
  'zOrder',
  'alphaSeam',
  'whiteHalo',
  'faceAnchors',
  'uvMesh',
  'headRotation',
  'vramBudget',
  'semanticCompleteness',
]);

export const IMPORT_ERROR_CODES = Object.freeze({
  EXECUTOR_UNAVAILABLE: 'IMPORT_EXECUTOR_UNAVAILABLE',
  QA_BLOCKED: 'IMPORT_QA_BLOCKED',
  MISSING_EVIDENCE: 'IMPORT_MISSING_EVIDENCE',
  CANCELLED: 'IMPORT_CANCELLED',
  MODEL_QUOTA_EXCEEDED: 'IMPORT_MODEL_QUOTA_EXCEEDED',
  COMMIT_FAILED: 'IMPORT_COMMIT_FAILED',
  FAILED: 'IMPORT_FAILED',
});

export const LIVE2D_PET_READ_ROUTES = Object.freeze([
  '/api/live2d/config',
  '/api/live2d/models',
  '/api/live2d/import/:jobId',
  '/api/live2d/runtime-status',
]);

export const LIVE2D_PET_WRITE_ROUTES = Object.freeze({
  'PUT /api/live2d/config': '更新 Live2D 与桌宠统一设置',
  'POST /api/live2d/config': '更新 Live2D 与桌宠统一设置',
  'POST /api/live2d/active': '严格 CAS 切换当前活动 Live2D/桌宠模型',
  'POST /api/live2d/import': '从 Creative Studio 异步导入角色模型并校验 QA Gate',
  'POST /api/live2d/import/:jobId/cancel': '取消进行中的角色模型导入任务',
});

export const LIVE2D_CARRIERS = Object.freeze({
  soulrig_v5: Object.freeze({
    id: 'soulrig_v5',
    label: 'SoulRig v5 (开放原生管线)',
    format: '.soulrig v5',
    renderer: 'native_gl_25d',
    openSource: true,
    licenseRequired: false,
    licenseSummary: '开放格式（内置原生渲染器，无需第三方商业授权）',
    capabilities: Object.freeze({
      nativeRigParams: true,
      alphaCoverageMask: true,
      physicsSpring: true,
      gazeFollow: true,
      ttsLipSync: true,
      emotionMapping: true,
      qaReportEmbedded: true,
    }),
    fallbackCarrier: 'microrig_v4',
  }),
  microrig_v4: Object.freeze({
    id: 'microrig_v4',
    label: 'MicroRig v4 (轻量单纹理流式舞台)',
    format: '.microrig v4',
    renderer: 'microrig_stream',
    openSource: true,
    licenseRequired: false,
    licenseSummary: 'AgentSoul 内置开放容器（约 2.5 MiB 低显存兼容档）',
    capabilities: Object.freeze({
      nativeRigParams: false,
      alphaCoverageMask: true,
      physicsSpring: false,
      gazeFollow: true,
      ttsLipSync: true,
      emotionMapping: true,
      qaReportEmbedded: false,
    }),
    fallbackCarrier: null,
  }),
  webgl2_open_rig: Object.freeze({
    id: 'webgl2_open_rig',
    label: 'Open WebGL2 Rig (隔离开放适配器)',
    format: 'open-rig-webgl2',
    renderer: 'isolated_webgl2',
    openSource: true,
    licenseRequired: false,
    licenseSummary: 'MIT/BSD 兼容隔离 WebGL2 适配器（显式区分浏览器/原生边界）',
    capabilities: Object.freeze({
      nativeRigParams: true,
      alphaCoverageMask: true,
      physicsSpring: true,
      gazeFollow: true,
      ttsLipSync: true,
      emotionMapping: true,
      qaReportEmbedded: false,
    }),
    fallbackCarrier: 'microrig_v4',
  }),
  legacy_live2d: Object.freeze({
    id: 'legacy_live2d',
    label: 'Legacy Live2D (可选外部兼容插件)',
    format: 'moc3/model3.json',
    renderer: 'optional_external_sdk',
    openSource: false,
    licenseRequired: true,
    licenseSummary: '需用户自行确认第三方 SDK 许可与本机外部运行时依赖后方可启用',
    capabilities: Object.freeze({
      nativeRigParams: true,
      alphaCoverageMask: true,
      physicsSpring: true,
      gazeFollow: true,
      ttsLipSync: true,
      emotionMapping: true,
      qaReportEmbedded: false,
    }),
    fallbackCarrier: 'soulrig_v5',
  }),
});

export const VALID_CARRIERS = Object.freeze(Object.keys(LIVE2D_CARRIERS));

export const DECOMPOSER_BACKENDS = Object.freeze({
  nano_banana_3: Object.freeze({
    id: 'nano_banana_3',
    label: 'Nano Banana 3 (云端语义拆层)',
    mode: 'cloud',
    available: true,
    modelVersion: 'nb3-semantic-layer-2026.1',
    privacyNotice: '角色原图将经加密通道发送至云端执行分批语义拆层与遮挡补全；凭据由宿主安全库持有，不落盘、不回传前端。',
  }),
  see_through_local: Object.freeze({
    id: 'see_through_local',
    label: 'See-Through (本地离线语义分割)',
    mode: 'local',
    available: true,
    modelVersion: 'see-through-local-v2.1',
    privacyNotice: '100% 本地推理与 Alpha 净边，角色资产不出本机；低置信度图层会自动进入 QA 复核队列。',
  }),
  local_first: Object.freeze({
    id: 'local_first',
    label: '本地优先（See-Through 优先，失败可回退云端）',
    mode: 'hybrid',
    available: true,
    modelVersion: 'hybrid-local-first-v1',
    privacyNotice: '优先离线拆层保护隐私；仅在 QA 检测到复杂遮挡且用户允许时再触发云端补全。',
  }),
  cloud_first: Object.freeze({
    id: 'cloud_first',
    label: '云端优先（Nano Banana 3 优先，离线自动兜底本地）',
    mode: 'hybrid',
    available: true,
    modelVersion: 'hybrid-cloud-first-v1',
    privacyNotice: '优先调用云端语义拆层以获最佳分层精度；遇限流、超时或断网自动无缝回退至本地 See-Through。',
  }),
});

export const VALID_DECOMPOSER_BACKENDS = Object.freeze(Object.keys(DECOMPOSER_BACKENDS));

export const POWER_TIERS = Object.freeze({
  flagship_60: Object.freeze({
    id: 'flagship_60',
    label: '旗舰 60fps',
    activeFps: 60,
    idleFps: 15,
    recommendedVramMb: 384,
    defaultTextureQuality: 'high',
  }),
  balanced_30: Object.freeze({
    id: 'balanced_30',
    label: '平衡 30fps（推荐）',
    activeFps: 30,
    idleFps: 15,
    recommendedVramMb: 256,
    defaultTextureQuality: 'medium',
  }),
  eco_15: Object.freeze({
    id: 'eco_15',
    label: '节能 15fps',
    activeFps: 15,
    idleFps: 10,
    recommendedVramMb: 128,
    defaultTextureQuality: 'low',
  }),
});

export const VALID_POWER_TIERS = Object.freeze(Object.keys(POWER_TIERS));
export const VALID_TEXTURE_QUALITIES = Object.freeze(['high', 'medium', 'low']);
export const VALID_SILENT_FALLBACKS = Object.freeze(['breath_idle', 'closed_mouth', 'micro_smile']);
export const VALID_FULLSCREEN_POLICIES = Object.freeze(['auto_hide', 'dnd_bubble_only', 'keep_visible']);

export const EMOTION_POOL = Object.freeze([
  'calm',
  'happy',
  'focused',
  'shy',
  'sleepy',
  'alert',
  'surprised',
]);

export const DEFAULT_EMOTION_MAP = Object.freeze({
  calm: Object.freeze({
    ParamAngleX: 0,
    ParamAngleY: 0,
    ParamAngleZ: 0,
    ParamEyeLOpen: 0.92,
    ParamEyeROpen: 0.92,
    ParamMouthForm: 0.15,
    expressionPreset: 'neutral_soft',
    priority: 10,
    fadeMs: 320,
  }),
  happy: Object.freeze({
    ParamAngleX: 4,
    ParamAngleY: 3,
    ParamAngleZ: 3,
    ParamEyeLOpen: 0.78,
    ParamEyeROpen: 0.78,
    ParamMouthForm: 0.85,
    expressionPreset: 'smile_warm',
    priority: 40,
    fadeMs: 220,
  }),
  focused: Object.freeze({
    ParamAngleX: -2,
    ParamAngleY: -2,
    ParamAngleZ: -1,
    ParamEyeLOpen: 0.96,
    ParamEyeROpen: 0.96,
    ParamMouthForm: 0.0,
    expressionPreset: 'focus_steady',
    priority: 30,
    fadeMs: 260,
  }),
  shy: Object.freeze({
    ParamAngleX: -7,
    ParamAngleY: -4,
    ParamAngleZ: -5,
    ParamEyeLOpen: 0.72,
    ParamEyeROpen: 0.72,
    ParamMouthForm: 0.28,
    expressionPreset: 'blush_subtle',
    priority: 45,
    fadeMs: 280,
  }),
  sleepy: Object.freeze({
    ParamAngleX: 2,
    ParamAngleY: -6,
    ParamAngleZ: 4,
    ParamEyeLOpen: 0.35,
    ParamEyeROpen: 0.35,
    ParamMouthForm: -0.05,
    expressionPreset: 'drowsy_calm',
    priority: 20,
    fadeMs: 480,
  }),
  alert: Object.freeze({
    ParamAngleX: 0,
    ParamAngleY: 4,
    ParamAngleZ: 0,
    ParamEyeLOpen: 1.0,
    ParamEyeROpen: 1.0,
    ParamMouthForm: -0.18,
    expressionPreset: 'alert_guard',
    priority: 65,
    fadeMs: 140,
  }),
  surprised: Object.freeze({
    ParamAngleX: 1,
    ParamAngleY: 6,
    ParamAngleZ: 2,
    ParamEyeLOpen: 1.0,
    ParamEyeROpen: 1.0,
    ParamMouthForm: -0.32,
    expressionPreset: 'surprised_wide',
    priority: 70,
    fadeMs: 120,
  }),
});

export const DEFAULT_LIVE2D_PET_CONFIG = Object.freeze({
  schema: LIVE2D_PET_CONFIG_SCHEMA,
  revision: 1,
  activeModelId: 'soulrig-default-v5',
  carrier: 'soulrig_v5',
  decomposer: Object.freeze({
    backend: 'local_first',
    strictQaGate: true,
    autoRepairRounds: 2,
    lockedModelVersion: '',
  }),
  interaction: Object.freeze({
    gazeFollow: true,
    mouseInteract: true,
    pixelClickThrough: true,
    fullscreenAutoHide: true,
    fullscreenPolicy: 'auto_hide',
    bossKey: 'Ctrl+Alt+H',
    bubbleEvents: Object.freeze({
      waker: true,
      presence: true,
      tasks: true,
    }),
  }),
  lipSync: Object.freeze({
    ttsLipSync: true,
    amplitudeSensitivity: 1.25,
    smoothingMs: 65,
    silentFallback: 'breath_idle',
    phonemeHintEnabled: true,
  }),
  emotionMap: DEFAULT_EMOTION_MAP,
  power: Object.freeze({
    tier: 'balanced_30',
    idleSleepSec: 45,
    vramBudgetMb: 256,
    textureQuality: 'medium',
  }),
});

const DEFAULT_MODELS = Object.freeze([
  Object.freeze({
    schema: AVATAR_MANIFEST_SCHEMA,
    id: 'soulrig-default-v5',
    name: 'SoulRig 默认舞台角色 (v5)',
    carrier: 'soulrig_v5',
    builtin: true,
    formatVersion: '5.0.0',
    irSchema: 'soulrig.ir.v1',
    entryAsset: 'models/soulrig-default-v5/avatar.soulrig',
    rendererBackend: 'native_gl_25d',
    estimatedVramMb: 118,
    licenseRequired: false,
    licenseAccepted: true,
    capabilities: Object.freeze({
      gazeFollow: true,
      ttsLipSync: true,
      emotionMapping: true,
      alphaHitMask: true,
      physicsSpring: true,
    }),
    fallbackPath: 'microrig-light-v4',
    qaSummary: Object.freeze({
      passed: true,
      publishable: true,
      hardFailures: 0,
      warnings: 0,
      failedGates: Object.freeze([]),
      checkedAt: '2026-12-13T00:00:00Z',
    }),
  }),
  Object.freeze({
    schema: AVATAR_MANIFEST_SCHEMA,
    id: 'microrig-light-v4',
    name: 'MicroRig 轻量流式角色 (v4)',
    carrier: 'microrig_v4',
    builtin: true,
    formatVersion: '4.0.0',
    irSchema: 'microrig.v4',
    entryAsset: 'models/microrig-light-v4/stage.microrig',
    rendererBackend: 'microrig_stream',
    estimatedVramMb: 14,
    licenseRequired: false,
    licenseAccepted: true,
    capabilities: Object.freeze({
      gazeFollow: true,
      ttsLipSync: true,
      emotionMapping: true,
      alphaHitMask: true,
      physicsSpring: false,
    }),
    fallbackPath: null,
    qaSummary: Object.freeze({
      passed: true,
      publishable: true,
      hardFailures: 0,
      warnings: 1,
      failedGates: Object.freeze([]),
      checkedAt: '2026-12-13T00:00:00Z',
    }),
  }),
  Object.freeze({
    schema: AVATAR_MANIFEST_SCHEMA,
    id: 'open-webgl2-rig-demo',
    name: 'Open WebGL2 Rig 兼容体',
    carrier: 'webgl2_open_rig',
    builtin: true,
    formatVersion: '1.2.0',
    irSchema: 'openrig.webgl2.v1',
    entryAsset: 'models/open-webgl2-rig-demo/rig.json',
    rendererBackend: 'isolated_webgl2',
    estimatedVramMb: 92,
    licenseRequired: false,
    licenseAccepted: true,
    capabilities: Object.freeze({
      gazeFollow: true,
      ttsLipSync: true,
      emotionMapping: true,
      alphaHitMask: true,
      physicsSpring: true,
    }),
    fallbackPath: 'microrig-light-v4',
    qaSummary: Object.freeze({
      passed: true,
      publishable: true,
      hardFailures: 0,
      warnings: 0,
      failedGates: Object.freeze([]),
      checkedAt: '2026-12-13T00:00:00Z',
    }),
  }),
  Object.freeze({
    schema: AVATAR_MANIFEST_SCHEMA,
    id: 'legacy-live2d-sample',
    name: '传统 Live2D 外部兼容模型',
    carrier: 'legacy_live2d',
    builtin: true,
    formatVersion: '3.3.0',
    irSchema: 'cubism.moc3',
    entryAsset: 'models/legacy-live2d-sample/model3.json',
    rendererBackend: 'optional_external_sdk',
    estimatedVramMb: 164,
    licenseRequired: true,
    licenseAccepted: false,
    capabilities: Object.freeze({
      gazeFollow: true,
      ttsLipSync: true,
      emotionMapping: true,
      alphaHitMask: true,
      physicsSpring: true,
    }),
    fallbackPath: 'soulrig-default-v5',
    qaSummary: Object.freeze({
      passed: true,
      publishable: true,
      hardFailures: 0,
      warnings: 1,
      failedGates: Object.freeze([]),
      checkedAt: '2026-12-13T00:00:00Z',
    }),
  }),
]);

// ============================================================================
// 基础安全、哈希、路径规范化与脱敏辅助函数
// ============================================================================

function clamp(num, min, max, fallback) {
  const n = Number(num);
  if (!Number.isFinite(n)) return fallback;
  return Math.min(max, Math.max(min, n));
}

function roundNum(num, digits = 3) {
  const f = 10 ** digits;
  return Math.round(num * f) / f;
}

function cloneJson(obj) {
  return JSON.parse(JSON.stringify(obj));
}

function sha256Hex(data) {
  return crypto.createHash('sha256').update(data).digest('hex');
}

function makeAssetFingerprint(assetHandle) {
  return `sha256:${sha256Hex(String(assetHandle || '')).slice(0, 16)}`;
}

export function deriveOwnerScope(req, deps = {}) {
  if (deps && typeof deps.ownerScope === 'string' && deps.ownerScope.trim()) {
    return sha256Hex(deps.ownerScope.trim()).slice(0, 16);
  }
  const h = (req && req.headers) || {};
  const raw = h['x-soul-session'] || h['x-soul-token'] || h['authorization'] || '';
  const authMaterial = Array.isArray(raw) ? String(raw[0] || '').trim() : String(raw || '').trim();
  return sha256Hex(authMaterial || 'loopback-default').slice(0, 16);
}

function normalizeOwnerScope(scope) {
  if (typeof scope === 'string' && scope.trim()) return scope.trim();
  return sha256Hex('loopback-default').slice(0, 16);
}

export function normalizeLive2dPathname(pathname) {
  const raw = String(pathname || '').split('?')[0].replace(/\/{2,}/g, '/');
  if (raw.length > 1 && raw.endsWith('/')) {
    return raw.slice(0, -1);
  }
  return raw || '/';
}

function defaultIsLoopbackReq(req) {
  const addr = String((req && req.socket && req.socket.remoteAddress) || '').trim().toLowerCase();
  return LOOPBACK_ADDRS.has(addr);
}

function isOriginAllowed(req, deps) {
  const rawOrigin = req && req.headers && req.headers.origin;
  if (!rawOrigin) return true;
  const originStr = String(Array.isArray(rawOrigin) ? rawOrigin[0] : rawOrigin).trim();
  if (!originStr) return true;
  if (deps && Array.isArray(deps.allowedOrigins) && deps.allowedOrigins.includes(originStr)) {
    return true;
  }
  let parsed;
  try {
    parsed = new URL(originStr);
  } catch {
    return false;
  }
  if (parsed.protocol !== 'http:' && parsed.protocol !== 'https:') return false;
  const host = String(parsed.hostname || '').toLowerCase();
  if (!LOOPBACK_HOSTNAMES.has(host)) return false;

  const reqHost = req && req.headers && req.headers.host
    ? String(Array.isArray(req.headers.host) ? req.headers.host[0] : req.headers.host).trim().toLowerCase()
    : '';
  if (reqHost && parsed.host.toLowerCase() !== reqHost) {
    return false;
  }
  return true;
}

function hasDangerousKey(obj, depth = 0) {
  if (!obj || typeof obj !== 'object' || depth > 8) return false;
  if (Array.isArray(obj)) return obj.some((item) => hasDangerousKey(item, depth + 1));
  for (const key of Object.keys(obj)) {
    if (FORBIDDEN_KEYS.has(key)) return true;
    if (hasDangerousKey(obj[key], depth + 1)) return true;
  }
  return false;
}

/**
 * 校验是否为受控逻辑资产句柄（绝不允许本地文件系统路径、UNC、盘符、目录遍历或任意 URL）。
 */
export function isValidAssetHandle(value) {
  if (typeof value !== 'string') return false;
  const trimmed = value.trim();
  if (!SAFE_ASSET_HANDLE_RE.test(trimmed)) return false;
  if (trimmed.includes('..') || trimmed.includes('/') || trimmed.includes('\\')) return false;
  if (/^[A-Za-z]:/.test(trimmed)) return false;
  return true;
}

function isSafeRelativeAssetPath(relPath) {
  if (typeof relPath !== 'string') return false;
  const norm = relPath.replace(/\\/g, '/').trim();
  if (!norm || norm.startsWith('/') || /^[A-Za-z]:/.test(norm)) return false;
  const parts = norm.split('/');
  if (parts.some((seg) => !seg || seg === '.' || seg === '..')) return false;
  return true;
}

function resolvePathInsideRoot(rootDir, relPath) {
  if (!rootDir || !isSafeRelativeAssetPath(relPath)) return null;
  const absRoot = path.resolve(rootDir);
  const absTarget = path.resolve(absRoot, relPath);
  const rel = path.relative(absRoot, absTarget);
  if (!rel || rel.startsWith('..') || path.isAbsolute(rel)) return null;
  return absTarget;
}

export function sanitizeDisplayText(input, maxLen = 240) {
  let s = String(input == null ? '' : input);
  s = s.replace(/\\\\[^\s"'`<>|;,)]+/g, '<LOCAL_UNC_PATH>');
  s = s.replace(/[A-Za-z]:\\Users\\[^\s"'`<>|;,)]+/gi, '<LOCAL_USER_PATH>');
  s = s.replace(/[A-Za-z]:\/Users\/[^\s"'`<>|;,)]+/gi, '<LOCAL_USER_PATH>');
  s = s.replace(/[A-Za-z]:[\\/][^\s"'`<>|;,)]+/g, '<LOCAL_PATH>');
  s = s.replace(/(?:^|[\s"'`(=:])\/(?:Users|home|var|tmp|etc|opt|mnt|proc|root)\/[^\s"'`<>|;,)]+/g, ' <LOCAL_PATH>');
  s = s.replace(/\bsk-(?:ant-)?[A-Za-z0-9_-]{12,}/g, '<REDACTED_SECRET>');
  s = s.replace(/\bAIza[0-9A-Za-z_-]{20,}/g, '<REDACTED_SECRET>');
  s = s.replace(/\bgh[pousr]_[A-Za-z0-9]{20,}/g, '<REDACTED_SECRET>');
  s = s.replace(/\bBearer\s+[A-Za-z0-9._-]{8,}/gi, 'Bearer <REDACTED_TOKEN>');
  s = s.replace(/[\r\n\t]+/g, ' ').trim();
  if (s.length > maxLen) s = s.slice(0, maxLen) + '…';
  return s;
}

export function sanitizeLive2dPayload(value, depth = 0) {
  if (depth > 10) return null;
  if (value === null || value === undefined) return value;
  if (typeof value === 'string') return sanitizeDisplayText(value, 512);
  if (typeof value === 'number' || typeof value === 'boolean') return value;
  if (Array.isArray(value)) {
    return value.map((item) => sanitizeLive2dPayload(item, depth + 1));
  }
  if (typeof value === 'object') {
    const out = {};
    for (const [k, v] of Object.entries(value)) {
      if (FORBIDDEN_KEYS.has(k)) continue;
      if (SECRET_FIELD_RE.test(k)) continue;
      out[k] = sanitizeLive2dPayload(v, depth + 1);
    }
    return out;
  }
  return undefined;
}

function sendJson(res, statusCode, payload, isHead = false) {
  if (!res || res.writableEnded || res.headersSent) return;
  const safePayload = sanitizeLive2dPayload(payload);
  const body = JSON.stringify(safePayload);
  res.writeHead(statusCode, {
    'Content-Type': 'application/json; charset=utf-8',
    'Content-Length': Buffer.byteLength(body),
    'Cache-Control': 'no-store',
  });
  if (isHead || res.__isHead) res.end();
  else res.end(body);
}

function readJsonBody(req, maxBytes = MAX_BODY_BYTES) {
  return new Promise((resolve, reject) => {
    if (req && req._parsedBody && typeof req._parsedBody === 'object' && !Array.isArray(req._parsedBody)) {
      return resolve(req._parsedBody);
    }
    const chunks = [];
    let total = 0;
    let settled = false;
    req.on('data', (chunk) => {
      if (settled) return;
      const buf = Buffer.isBuffer(chunk) ? chunk : Buffer.from(String(chunk));
      total += buf.length;
      if (total > maxBytes) {
        settled = true;
        const err = new Error('请求体超出大小上限（128KB）');
        err.statusCode = 413;
        reject(err);
        try { req.destroy(); } catch {}
        return;
      }
      chunks.push(buf);
    });
    req.on('end', () => {
      if (settled) return;
      settled = true;
      if (total === 0) return resolve({});
      try {
        const parsed = JSON.parse(Buffer.concat(chunks).toString('utf8'));
        if (!parsed || typeof parsed !== 'object' || Array.isArray(parsed)) {
          const err = new Error('请求体必须为 JSON 对象');
          err.statusCode = 400;
          return reject(err);
        }
        if (hasDangerousKey(parsed)) {
          const err = new Error('请求体包含非法原型键');
          err.statusCode = 400;
          return reject(err);
        }
        resolve(parsed);
      } catch {
        const err = new Error('JSON 解析失败');
        err.statusCode = 400;
        reject(err);
      }
    });
    req.on('error', (err) => {
      if (!settled) {
        settled = true;
        reject(err);
      }
    });
  });
}

function hasExplicitAuthHeader(req) {
  const h = (req && req.headers) || {};
  const tokenHdr = h['x-soul-token'] || h['authorization'] || h['x-soul-session'];
  if (Array.isArray(tokenHdr)) return tokenHdr.some((v) => String(v || '').trim().length > 0);
  return typeof tokenHdr === 'string' && tokenHdr.trim().length > 0;
}

function stripQueryTokenFromUrl(url) {
  const cloned = new URL(url.toString());
  cloned.searchParams.delete('token');
  return cloned;
}

async function evaluateAuthFailClosed(req, url, deps) {
  const hasQueryToken = Boolean(url && url.searchParams && url.searchParams.has('token'));
  if (hasQueryToken && !hasExplicitAuthHeader(req)) {
    return { ok: false, code: 'QUERY_TOKEN_FORBIDDEN', error: '禁止通过 URL 查询参数传递鉴权凭据，请使用认证请求头' };
  }

  const sanitizedUrl = hasQueryToken ? stripQueryTokenFromUrl(url) : url;

  if (deps && typeof deps.checkAuth === 'function') {
    try {
      const verdict = await deps.checkAuth(req, sanitizedUrl);
      if (verdict === true) return { ok: true };
      return { ok: false, code: 'AUTH_REQUIRED', error: '该接口需要有效宿主鉴权凭据（X-Soul-Token / Authorization）' };
    } catch {
      return { ok: false, code: 'AUTH_REQUIRED', error: '鉴权校验失败' };
    }
  }
  if (deps && deps.auth && typeof deps.auth.ok === 'function') {
    try {
      const verdict = await deps.auth.ok(req, sanitizedUrl);
      if (verdict === true) return { ok: true };
      return { ok: false, code: 'AUTH_REQUIRED', error: '该接口需要有效宿主鉴权凭据（X-Soul-Token / Authorization）' };
    } catch {
      return { ok: false, code: 'AUTH_REQUIRED', error: '鉴权校验失败' };
    }
  }
  return { ok: false, code: 'AUTH_REQUIRED', error: '未配置宿主鉴权器（fail-closed）' };
}

function isReadonlyMode(deps) {
  if (deps && typeof deps.isReadonly === 'function') {
    try { return Boolean(deps.isReadonly()); } catch { return true; }
  }
  if (deps && typeof deps.readonly === 'boolean') return deps.readonly;
  return readonlyEnabled();
}

// ============================================================================
// 统一配置归一化（Web & Native 共享 agentsoul.live2d-pet.config/v1）
// ============================================================================

function normalizeEmotionEntry(raw, fallback) {
  const src = raw && typeof raw === 'object' ? raw : {};
  const presetRaw = typeof src.expressionPreset === 'string' && src.expressionPreset.trim()
    ? sanitizeDisplayText(src.expressionPreset.trim(), 48)
    : fallback.expressionPreset;
  return {
    ParamAngleX: roundNum(clamp(src.ParamAngleX, -30, 30, fallback.ParamAngleX), 2),
    ParamAngleY: roundNum(clamp(src.ParamAngleY, -30, 30, fallback.ParamAngleY), 2),
    ParamAngleZ: roundNum(clamp(src.ParamAngleZ, -30, 30, fallback.ParamAngleZ), 2),
    ParamEyeLOpen: roundNum(clamp(src.ParamEyeLOpen, 0, 1.2, fallback.ParamEyeLOpen), 3),
    ParamEyeROpen: roundNum(clamp(src.ParamEyeROpen, 0, 1.2, fallback.ParamEyeROpen), 3),
    ParamMouthForm: roundNum(clamp(src.ParamMouthForm, -1, 1, fallback.ParamMouthForm), 3),
    expressionPreset: presetRaw,
    priority: Math.round(clamp(src.priority, 0, 100, fallback.priority)),
    fadeMs: Math.round(clamp(src.fadeMs, 40, 2000, fallback.fadeMs)),
  };
}

export function normalizeLive2dPetConfig(raw, base = DEFAULT_LIVE2D_PET_CONFIG) {
  const src = raw && typeof raw === 'object' ? raw : {};
  const ref = base && typeof base === 'object' ? base : DEFAULT_LIVE2D_PET_CONFIG;

  const decSrc = src.decomposer && typeof src.decomposer === 'object' ? src.decomposer : {};
  const decRef = ref.decomposer || DEFAULT_LIVE2D_PET_CONFIG.decomposer;

  const intSrc = src.interaction && typeof src.interaction === 'object' ? src.interaction : {};
  const intRef = ref.interaction || DEFAULT_LIVE2D_PET_CONFIG.interaction;
  const bubSrc = intSrc.bubbleEvents && typeof intSrc.bubbleEvents === 'object' ? intSrc.bubbleEvents : {};
  const bubRef = intRef.bubbleEvents || DEFAULT_LIVE2D_PET_CONFIG.interaction.bubbleEvents;

  const lipSrc = src.lipSync && typeof src.lipSync === 'object' ? src.lipSync : {};
  const lipRef = ref.lipSync || DEFAULT_LIVE2D_PET_CONFIG.lipSync;

  const powSrc = src.power && typeof src.power === 'object' ? src.power : {};
  const powRef = ref.power || DEFAULT_LIVE2D_PET_CONFIG.power;

  const emoSrc = src.emotionMap && typeof src.emotionMap === 'object' ? src.emotionMap : {};
  const emoRef = ref.emotionMap || DEFAULT_EMOTION_MAP;
  const emotionMap = {};
  for (const emotion of EMOTION_POOL) {
    emotionMap[emotion] = normalizeEmotionEntry(
      emoSrc[emotion],
      emoRef[emotion] || DEFAULT_EMOTION_MAP[emotion],
    );
  }

  const rawBossKey = typeof intSrc.bossKey === 'string' ? intSrc.bossKey.trim() : intRef.bossKey;
  const bossKey = SAFE_BOSS_KEY_RE.test(rawBossKey) ? rawBossKey : DEFAULT_LIVE2D_PET_CONFIG.interaction.bossKey;

  const activeModelIdCandidate = typeof src.activeModelId === 'string' ? src.activeModelId.trim() : ref.activeModelId;
  const activeModelId = SAFE_ID_RE.test(activeModelIdCandidate)
    ? activeModelIdCandidate
    : DEFAULT_LIVE2D_PET_CONFIG.activeModelId;

  const carrier = VALID_CARRIERS.includes(src.carrier) ? src.carrier : (VALID_CARRIERS.includes(ref.carrier) ? ref.carrier : 'soulrig_v5');
  const backend = VALID_DECOMPOSER_BACKENDS.includes(decSrc.backend)
    ? decSrc.backend
    : (VALID_DECOMPOSER_BACKENDS.includes(decRef.backend) ? decRef.backend : 'local_first');
  const tier = VALID_POWER_TIERS.includes(powSrc.tier)
    ? powSrc.tier
    : (VALID_POWER_TIERS.includes(powRef.tier) ? powRef.tier : 'balanced_30');
  const textureQuality = VALID_TEXTURE_QUALITIES.includes(powSrc.textureQuality)
    ? powSrc.textureQuality
    : (VALID_TEXTURE_QUALITIES.includes(powRef.textureQuality) ? powRef.textureQuality : 'medium');
  const silentFallback = VALID_SILENT_FALLBACKS.includes(lipSrc.silentFallback)
    ? lipSrc.silentFallback
    : (VALID_SILENT_FALLBACKS.includes(lipRef.silentFallback) ? lipRef.silentFallback : 'breath_idle');
  const fullscreenPolicy = VALID_FULLSCREEN_POLICIES.includes(intSrc.fullscreenPolicy)
    ? intSrc.fullscreenPolicy
    : (VALID_FULLSCREEN_POLICIES.includes(intRef.fullscreenPolicy) ? intRef.fullscreenPolicy : 'auto_hide');

  return {
    schema: LIVE2D_PET_CONFIG_SCHEMA,
    revision: Math.max(1, Math.round(Number(src.revision ?? ref.revision ?? 1) || 1)),
    activeModelId,
    carrier,
    decomposer: {
      backend,
      strictQaGate: true,
      autoRepairRounds: Math.round(clamp(decSrc.autoRepairRounds, 0, 2, decRef.autoRepairRounds ?? 2)),
      lockedModelVersion: typeof decSrc.lockedModelVersion === 'string'
        ? sanitizeDisplayText(decSrc.lockedModelVersion.trim(), 64)
        : String(decRef.lockedModelVersion || ''),
    },
    interaction: {
      gazeFollow: intSrc.gazeFollow !== undefined ? Boolean(intSrc.gazeFollow) : Boolean(intRef.gazeFollow),
      mouseInteract: intSrc.mouseInteract !== undefined ? Boolean(intSrc.mouseInteract) : Boolean(intRef.mouseInteract),
      pixelClickThrough: intSrc.pixelClickThrough !== undefined
        ? Boolean(intSrc.pixelClickThrough)
        : Boolean(intRef.pixelClickThrough),
      fullscreenAutoHide: intSrc.fullscreenAutoHide !== undefined
        ? Boolean(intSrc.fullscreenAutoHide)
        : Boolean(intRef.fullscreenAutoHide),
      fullscreenPolicy,
      bossKey,
      bubbleEvents: {
        waker: bubSrc.waker !== undefined ? Boolean(bubSrc.waker) : Boolean(bubRef.waker),
        presence: bubSrc.presence !== undefined ? Boolean(bubSrc.presence) : Boolean(bubRef.presence),
        tasks: bubSrc.tasks !== undefined ? Boolean(bubSrc.tasks) : Boolean(bubRef.tasks),
      },
    },
    lipSync: {
      ttsLipSync: lipSrc.ttsLipSync !== undefined ? Boolean(lipSrc.ttsLipSync) : Boolean(lipRef.ttsLipSync),
      amplitudeSensitivity: roundNum(
        clamp(lipSrc.amplitudeSensitivity, 0.2, 4.0, lipRef.amplitudeSensitivity ?? 1.25),
        2,
      ),
      smoothingMs: Math.round(clamp(lipSrc.smoothingMs, 10, 400, lipRef.smoothingMs ?? 65)),
      silentFallback,
      phonemeHintEnabled: lipSrc.phonemeHintEnabled !== undefined
        ? Boolean(lipSrc.phonemeHintEnabled)
        : Boolean(lipRef.phonemeHintEnabled),
    },
    emotionMap,
    power: {
      tier,
      idleSleepSec: Math.round(clamp(powSrc.idleSleepSec, 5, 600, powRef.idleSleepSec ?? 45)),
      vramBudgetMb: Math.round(clamp(powSrc.vramBudgetMb, 64, 1024, powRef.vramBudgetMb ?? 256)),
      textureQuality,
    },
  };
}

function atomicWriteBytes(filePath, buf) {
  const dir = path.dirname(filePath);
  fs.mkdirSync(dir, { recursive: true });
  const tmpPath = `${filePath}.tmp.${process.pid}.${crypto.randomBytes(4).toString('hex')}`;
  try {
    fs.writeFileSync(tmpPath, buf, { mode: 0o600 });
    fs.renameSync(tmpPath, filePath);
  } catch (err) {
    try { fs.unlinkSync(tmpPath); } catch {}
    throw err;
  }
}

function atomicWriteJson(filePath, data) {
  const serialized = Buffer.from(JSON.stringify(sanitizeLive2dPayload(data), null, 2) + '\n', 'utf8');
  atomicWriteBytes(filePath, serialized);
}

function sanitizeQaSummaryWhitelist(raw) {
  if (!raw || typeof raw !== 'object') return null;
  const failedGates = Array.isArray(raw.failedGates)
    ? raw.failedGates.filter((g) => REQUIRED_QA_GATES.includes(String(g)))
    : [];
  const checkedAtRaw = typeof raw.checkedAt === 'string' ? raw.checkedAt.trim() : '';
  const checkedAt = /^\d{4}-\d{2}-\d{2}T\d{2}:\d{2}:\d{2}(?:\.\d+)?Z$/.test(checkedAtRaw) ? checkedAtRaw : '';
  const digestRaw = typeof raw.assetDigest === 'string' && SAFE_SHA256_RE.test(raw.assetDigest)
    ? raw.assetDigest.toLowerCase()
    : null;
  return {
    passed: Boolean(raw.passed),
    publishable: Boolean(raw.publishable ?? raw.passed),
    hardFailures: Math.max(0, Math.round(Number(raw.hardFailures) || 0)),
    warnings: Math.max(0, Math.round(Number(raw.warnings) || 0)),
    failedGates,
    ...(digestRaw ? { assetDigest: digestRaw } : {}),
    checkedAt,
  };
}

/**
 * 严格校验执行器返回的资产与 QA 证据（P1 #1 & P1 #13）：
 * 要求真实 assetDigest、verifiedBytes > 0、全部 8 项硬门禁通过、publishable === true 且摘要一致。
 */
function validateExecutorImportResult(out, nowMs) {
  if (!out || typeof out !== 'object') {
    return { ok: false, errorCode: IMPORT_ERROR_CODES.MISSING_EVIDENCE, qaSummary: null };
  }

  const assetDigest = typeof out.assetDigest === 'string' && SAFE_SHA256_RE.test(out.assetDigest.trim())
    ? out.assetDigest.trim().toLowerCase()
    : null;
  const verifiedBytes = Number(out.verifiedBytes);
  const hasVerifiedAsset = Boolean(assetDigest && Number.isInteger(verifiedBytes) && verifiedBytes > 0);

  const rawQa = out.qaSummary && typeof out.qaSummary === 'object' ? out.qaSummary : null;
  if (!rawQa || !rawQa.gates || typeof rawQa.gates !== 'object') {
    return {
      ok: false,
      errorCode: IMPORT_ERROR_CODES.MISSING_EVIDENCE,
      qaSummary: {
        passed: false,
        publishable: false,
        hardFailures: REQUIRED_QA_GATES.length,
        warnings: 0,
        failedGates: [...REQUIRED_QA_GATES],
        checkedAt: new Date(nowMs).toISOString(),
      },
    };
  }

  const failedGates = [];
  for (const gateName of REQUIRED_QA_GATES) {
    const gate = rawQa.gates[gateName];
    if (!gate || gate.passed !== true) {
      failedGates.push(gateName);
    }
  }

  const qaDigest = typeof rawQa.assetDigest === 'string' && SAFE_SHA256_RE.test(rawQa.assetDigest.trim())
    ? rawQa.assetDigest.trim().toLowerCase()
    : null;
  const digestMatches = Boolean(assetDigest && qaDigest && assetDigest === qaDigest);
  const hardFailures = Math.max(failedGates.length, Math.max(0, Math.round(Number(rawQa.hardFailures) || 0)));
  const publishable = Boolean(
    hasVerifiedAsset
    && digestMatches
    && rawQa.publishable === true
    && rawQa.passed === true
    && hardFailures === 0
    && failedGates.length === 0,
  );

  const qaSummary = {
    passed: publishable,
    publishable,
    hardFailures,
    warnings: Math.max(0, Math.round(Number(rawQa.warnings) || 0)),
    failedGates,
    ...(assetDigest ? { assetDigest } : {}),
    checkedAt: /^\d{4}-\d{2}-\d{2}T\d{2}:\d{2}:\d{2}(?:\.\d+)?Z$/.test(String(rawQa.checkedAt || ''))
      ? String(rawQa.checkedAt)
      : new Date(nowMs).toISOString(),
  };

  if (!hasVerifiedAsset || !digestMatches) {
    return { ok: false, errorCode: IMPORT_ERROR_CODES.MISSING_EVIDENCE, qaSummary };
  }
  if (!publishable) {
    return { ok: false, errorCode: IMPORT_ERROR_CODES.QA_BLOCKED, qaSummary };
  }
  return {
    ok: true,
    assetDigest,
    verifiedBytes,
    estimatedVramMb: Math.round(clamp(out.estimatedVramMb ?? rawQa.gates?.vramBudget?.estimatedMb, 2, 2048, 124)),
    modelId: typeof out.modelId === 'string' && SAFE_ID_RE.test(out.modelId.trim()) ? out.modelId.trim() : null,
    qaSummary,
  };
}

function sanitizeModelEntry(model) {
  const carrierInfo = LIVE2D_CARRIERS[model.carrier] || LIVE2D_CARRIERS.soulrig_v5;
  const rawEntry = String(model.entryAsset || '').replace(/\\/g, '/');
  const safeEntry = rawEntry.replace(/^[A-Za-z]:\/+/i, '').replace(/^\/+/, '');
  const digestRaw = typeof model.assetDigest === 'string' && SAFE_SHA256_RE.test(model.assetDigest.trim())
    ? model.assetDigest.trim().toLowerCase()
    : null;
  const verifiedBytes = Number.isInteger(Number(model.verifiedBytes)) && Number(model.verifiedBytes) > 0
    ? Number(model.verifiedBytes)
    : null;

  const safeProvenance = (model.provenance && typeof model.provenance === 'object' && !Array.isArray(model.provenance))
    ? {
        license: sanitizeDisplayText(model.provenance.license || '', 128),
        sourceUrl: sanitizeDisplayText(model.provenance.sourceUrl || '', 256),
        author: sanitizeDisplayText(model.provenance.author || '', 128),
        ...(typeof model.provenance.licenseFile === 'string'
          ? { licenseFile: sanitizeDisplayText(model.provenance.licenseFile, 64) }
          : {}),
        redistributionAllowed: Boolean(model.provenance.redistributionAllowed),
        localOnly: Boolean(model.provenance.localOnly),
      }
    : null;
  const desktopBridgeRequired = model.desktopBridgeRequired === true;

  return {
    schema: AVATAR_MANIFEST_SCHEMA,
    id: String(model.id),
    name: sanitizeDisplayText(model.name || model.id, 96),
    carrier: carrierInfo.id,
    builtin: Boolean(model.builtin),
    persistedAsset: Boolean(model.persistedAsset),
    formatVersion: sanitizeDisplayText(model.formatVersion || '5.0.0', 32),
    irSchema: sanitizeDisplayText(model.irSchema || 'soulrig.ir.v1', 48),
    entryAsset: sanitizeDisplayText(safeEntry || `models/${model.id}/avatar.soulrig`, 128),
    ...(digestRaw ? { assetDigest: digestRaw } : {}),
    ...(verifiedBytes !== null ? { verifiedBytes } : {}),
    ...(desktopBridgeRequired ? { desktopBridgeRequired: true } : {}),
    ...(model.activationState === 'staged_bridge_required' ? { activationState: 'staged_bridge_required' } : {}),
    ...(safeProvenance ? { provenance: safeProvenance } : {}),
    rendererBackend: sanitizeDisplayText(model.rendererBackend || carrierInfo.renderer, 48),
    estimatedVramMb: Math.round(clamp(model.estimatedVramMb, 2, 2048, 128)),
    licenseRequired: Boolean(model.licenseRequired ?? carrierInfo.licenseRequired),
    licenseAccepted: Boolean(model.licenseAccepted ?? !carrierInfo.licenseRequired),
    capabilities: {
      gazeFollow: Boolean(model.capabilities?.gazeFollow ?? carrierInfo.capabilities.gazeFollow),
      ttsLipSync: Boolean(model.capabilities?.ttsLipSync ?? carrierInfo.capabilities.ttsLipSync),
      emotionMapping: Boolean(model.capabilities?.emotionMapping ?? carrierInfo.capabilities.emotionMapping),
      alphaHitMask: Boolean(model.capabilities?.alphaHitMask ?? true),
      physicsSpring: Boolean(model.capabilities?.physicsSpring ?? carrierInfo.capabilities.physicsSpring),
    },
    fallbackPath: model.fallbackPath ? String(model.fallbackPath) : null,
    qaSummary: sanitizeQaSummaryWhitelist(model.qaSummary),
  };
}

// ============================================================================
// 路由匹配（规范化尾斜杠）
// ============================================================================

export function isLive2dPetApiPath(pathname) {
  const p = normalizeLive2dPathname(pathname);
  if (
    p === '/api/live2d/config'
    || p === '/api/live2d/models'
    || p === '/api/live2d/active'
    || p === '/api/live2d/import'
    || p === '/api/live2d/runtime-status'
  ) {
    return true;
  }
  if (p.startsWith('/api/live2d/import/')) {
    const rest = p.slice('/api/live2d/import/'.length);
    const segs = rest.split('/');
    if (segs.length === 1 && segs[0].length > 0) return true;
    if (segs.length === 2 && segs[0].length > 0 && segs[1] === 'cancel') return true;
  }
  return false;
}

// ============================================================================
// 核心控制器（资产真实提交 + 严格 CAS + 归属核验 + finally 唯一清理）
// ============================================================================

export function createLive2dPetController(options = {}) {
  const nowFn = typeof options.now === 'function' ? options.now : () => Date.now();
  const configPath = typeof options.configPath === 'string' && options.configPath.trim()
    ? options.configPath.trim()
    : null;
  const resolvedDataDir = typeof options.dataDir === 'string' && options.dataDir.trim()
    ? options.dataDir.trim()
    : (configPath ? path.dirname(configPath) : null);
  const modelsRootDir = resolvedDataDir ? path.join(resolvedDataDir, 'live2d-models') : null;
  const catalogPath = modelsRootDir ? path.join(modelsRootDir, 'catalog.json') : null;

  const persistFn = typeof options.persistConfig === 'function'
    ? options.persistConfig
    : (configPath ? (cfg) => atomicWriteJson(configPath, cfg) : null);
  const validateActivator = typeof options.validateActivator === 'function' ? options.validateActivator : null;
  const verifyModelAsset = typeof options.verifyModelAsset === 'function' ? options.verifyModelAsset : null;
  const importExecutor = typeof options.importExecutor === 'function'
    ? options.importExecutor
    : (typeof options.runImportJob === 'function' ? options.runImportJob : null);
  const rollbackStagedImport = typeof options.rollbackStagedImport === 'function'
    ? options.rollbackStagedImport
    : null;
  const runtimeTelemetryProvider = typeof options.getRuntimeTelemetry === 'function'
    ? options.getRuntimeTelemetry
    : null;

  const maxConcurrentImports = Math.max(1, Math.min(16, Math.round(Number(options.maxConcurrentImports) || DEFAULT_MAX_CONCURRENT_IMPORTS)));
  const maxJobs = Math.max(2, Math.min(512, Math.round(Number(options.maxJobs) || DEFAULT_MAX_IMPORT_JOBS)));
  const terminalJobTtlMs = Math.max(1_000, Math.round(Number(options.terminalJobTtlMs) || DEFAULT_TERMINAL_JOB_TTL_MS));
  const maxModels = Math.max(4, Math.min(1024, Math.round(Number(options.maxModels) || DEFAULT_MAX_MODELS)));

  const models = new Map();
  // 纯内存模式（未提供 dataDir）保存已核验资产字节副本，供激活前真核验 SHA-256
  const inMemoryAssetBytes = new Map();

  const initialModels = Array.isArray(options.models) && options.models.length > 0
    ? options.models
    : DEFAULT_MODELS;
  for (const m of initialModels) {
    if (models.size >= maxModels) break;
    if (m && SAFE_ID_RE.test(String(m.id || ''))) {
      models.set(String(m.id), sanitizeModelEntry(m));
    }
  }

  // 从 <dataDir>/live2d-models/catalog.json 恢复已持久化模型目录
  if (catalogPath && fs.existsSync(catalogPath)) {
    try {
      const diskCatalog = JSON.parse(fs.readFileSync(catalogPath, 'utf8'));
      const entries = Array.isArray(diskCatalog?.models) ? diskCatalog.models : [];
      for (const m of entries) {
        if (models.size >= maxModels) break;
        if (m && SAFE_ID_RE.test(String(m.id || '')) && !models.has(String(m.id))) {
          models.set(String(m.id), sanitizeModelEntry(m));
        }
      }
    } catch {
      // 损坏的 catalog.json 不阻断启动
    }
  }

  let config = normalizeLive2dPetConfig(options.initialConfig || DEFAULT_LIVE2D_PET_CONFIG);
  if (configPath && fs.existsSync(configPath)) {
    try {
      const diskRaw = JSON.parse(fs.readFileSync(configPath, 'utf8'));
      config = normalizeLive2dPetConfig(diskRaw, config);
    } catch {
      // 损坏的磁盘文件不阻断启动，保留默认配置并在下次合法写盘修复
    }
  }

  const jobs = new Map();
  const jobAbortControllers = new Map();
  let activeImportCount = 0;

  // P1 #2：updateConfig 与 activateModel 共享串行提交锁
  let configWriteMutex = Promise.resolve();

  let lastQaSummary = (models.get(config.activeModelId) && sanitizeQaSummaryWhitelist(models.get(config.activeModelId).qaSummary)) || null;
  let lastActivationErrorCode = null;

  function withConfigWriteLock(task) {
    const run = configWriteMutex.then(task, task);
    configWriteMutex = run.then(() => undefined, () => undefined);
    return run;
  }

  function persistCatalogIfEnabled() {
    if (!catalogPath) return;
    const persistedModels = Array.from(models.values())
      .filter((m) => !m.builtin)
      .map((m) => cloneJson(m));
    atomicWriteJson(catalogPath, {
      schema: AVATAR_MANIFEST_SCHEMA,
      updatedAt: new Date(nowFn()).toISOString(),
      models: persistedModels,
    });
  }

  function isTerminalStatus(status) {
    return status === 'completed' || status === 'failed' || status === 'cancelled';
  }

  function decrementActiveImportOnce(job) {
    if (job && job._countedActive) {
      job._countedActive = false;
      activeImportCount = Math.max(0, activeImportCount - 1);
    }
  }

  function pruneImportJobs(nowMs) {
    for (const [id, job] of jobs.entries()) {
      if (isTerminalStatus(job.status) && job._completedAtMs && nowMs - job._completedAtMs >= terminalJobTtlMs) {
        jobs.delete(id);
      }
    }
    while (jobs.size >= maxJobs) {
      let oldestTerminalId = null;
      let oldestTime = Infinity;
      for (const [id, job] of jobs.entries()) {
        if (isTerminalStatus(job.status)) {
          const ts = job._completedAtMs || job._createdAtMs || 0;
          if (ts < oldestTime) {
            oldestTime = ts;
            oldestTerminalId = id;
          }
        }
      }
      if (!oldestTerminalId) break;
      jobs.delete(oldestTerminalId);
    }
  }

  function getConfig() {
    return cloneJson(config);
  }

  function getCapabilitiesBundle() {
    return {
      carriers: cloneJson(LIVE2D_CARRIERS),
      decomposerBackends: cloneJson(DECOMPOSER_BACKENDS),
      powerTiers: cloneJson(POWER_TIERS),
      emotionPool: [...EMOTION_POOL],
      importExecutorAvailable: Boolean(importExecutor),
    };
  }

  function updateConfig(patch) {
    return withConfigWriteLock(() => {
      if (!patch || typeof patch !== 'object' || Array.isArray(patch)) {
        return { ok: false, status: 400, code: 'INVALID_PAYLOAD', error: '配置更新载荷必须为对象' };
      }

      // P1 #2：禁止通过通用配置入口修改 activeModelId 或 carrier
      if (patch.activeModelId !== undefined && String(patch.activeModelId).trim() !== config.activeModelId) {
        return {
          ok: false,
          status: 400,
          code: 'ACTIVE_MODEL_USE_DEDICATED_ENDPOINT',
          error: '禁止通过通用配置接口修改 activeModelId，请使用 POST /api/live2d/active',
        };
      }
      if (patch.carrier !== undefined && String(patch.carrier).trim() !== config.carrier) {
        return {
          ok: false,
          status: 400,
          code: 'ACTIVE_MODEL_USE_DEDICATED_ENDPOINT',
          error: '禁止通过通用配置接口修改 carrier，请使用 POST /api/live2d/active',
        };
      }

      // P1 #13：禁止关闭硬 QA 门禁
      if (patch.decomposer && patch.decomposer.strictQaGate === false) {
        return {
          ok: false,
          status: 400,
          code: 'QA_GATE_CANNOT_BE_DISABLED',
          error: '硬 QA 门禁为发布与导入信任边界，禁止关闭',
        };
      }

      // 显式拒绝请求携带任何明文密钥字段
      const forbiddenSecretKeys = [];
      const scanSecretKeys = (node, prefix = '') => {
        if (!node || typeof node !== 'object') return;
        for (const [k, v] of Object.entries(node)) {
          const full = prefix ? `${prefix}.${k}` : k;
          if (SECRET_FIELD_RE.test(k) && v !== undefined && v !== null && String(v).trim() !== '') {
            forbiddenSecretKeys.push(full);
          } else if (v && typeof v === 'object' && !Array.isArray(v)) {
            scanSecretKeys(v, full);
          }
        }
      };
      scanSecretKeys(patch);
      if (forbiddenSecretKeys.length > 0) {
        return {
          ok: false,
          status: 400,
          code: 'PLAINTEXT_SECRET_FORBIDDEN',
          error: `配置接口严禁提交明文凭据字段（${forbiddenSecretKeys.join(', ')}）；凭据由宿主安全库管理`,
        };
      }

      if (patch.expectedRevision !== undefined && patch.expectedRevision !== null) {
        const expected = Number(patch.expectedRevision);
        if (!Number.isInteger(expected) || expected !== config.revision) {
          return {
            ok: false,
            status: 409,
            code: 'CONFIG_REVISION_CONFLICT',
            error: `配置版本冲突：期望 revision=${expected}，当前 revision=${config.revision}`,
            currentRevision: config.revision,
          };
        }
      }

      if (patch.decomposer?.backend !== undefined && !VALID_DECOMPOSER_BACKENDS.includes(patch.decomposer.backend)) {
        return {
          ok: false,
          status: 400,
          code: 'INVALID_DECOMPOSER',
          error: '不支持的拆层后端类型',
        };
      }
      if (patch.power?.tier !== undefined && !VALID_POWER_TIERS.includes(patch.power.tier)) {
        return { ok: false, status: 400, code: 'INVALID_POWER_TIER', error: '不支持的功耗档位' };
      }

      const latest = cloneJson(config);
      const mergedRaw = {
        ...latest,
        ...patch,
        activeModelId: latest.activeModelId,
        carrier: latest.carrier,
        decomposer: { ...latest.decomposer, ...(patch.decomposer || {}), strictQaGate: true },
        interaction: {
          ...latest.interaction,
          ...(patch.interaction || {}),
          bubbleEvents: {
            ...latest.interaction.bubbleEvents,
            ...((patch.interaction && patch.interaction.bubbleEvents) || {}),
          },
        },
        lipSync: { ...latest.lipSync, ...(patch.lipSync || {}) },
        emotionMap: { ...latest.emotionMap, ...(patch.emotionMap || {}) },
        power: { ...latest.power, ...(patch.power || {}) },
        revision: latest.revision + 1,
      };

      const nextConfig = normalizeLive2dPetConfig(mergedRaw, latest);
      nextConfig.revision = latest.revision + 1;

      try {
        if (persistFn) persistFn(nextConfig);
        config = nextConfig;
        return { ok: true, config: cloneJson(config), persisted: Boolean(persistFn) };
      } catch {
        return {
          ok: false,
          status: 500,
          code: 'PERSIST_FAILED',
          rolledBack: true,
          error: '配置原子落盘失败，未应用变更',
        };
      }
    });
  }

  function listModels() {
    const items = Array.from(models.values()).map((m) => ({
      ...cloneJson(m),
      active: m.id === config.activeModelId,
    }));
    return {
      ok: true,
      schema: AVATAR_MANIFEST_SCHEMA,
      activeModelId: config.activeModelId,
      count: items.length,
      quotaMax: maxModels,
      models: items,
    };
  }

  /**
   * 激活前真实资产完整性核验（P1 #1）：
   * - 非 builtin 模型强制先核验磁盘文件（或纯内存模式对应字节）真实存在且 SHA-256 与登记 assetDigest 严格一致；
   * - 若注入 verifyModelAsset 钩子，仅作为通过物理/摘要核验后的**追加**校验（AND 关系，绝不允许短路绕过磁盘与 SHA-256 核验）。
   */
  async function checkModelAssetIntegrity(target) {
    if (target.builtin !== true) {
      if (!target.assetDigest || !SAFE_SHA256_RE.test(target.assetDigest)) {
        return { ok: false };
      }
      if (!Number.isSafeInteger(target.verifiedBytes) || target.verifiedBytes <= 0) {
        return { ok: false };
      }

      if (resolvedDataDir && target.persistedAsset) {
        const absPath = resolvePathInsideRoot(resolvedDataDir, target.entryAsset);
        if (!absPath) return { ok: false };
        try {
          const stat = fs.statSync(absPath);
          if (!stat.isFile()) return { ok: false };
          const buf = fs.readFileSync(absPath);
          if (buf.byteLength !== target.verifiedBytes) return { ok: false };
          const actualDigest = sha256Hex(buf);
          if (actualDigest !== target.assetDigest) return { ok: false };
        } catch {
          return { ok: false };
        }
      } else {
        // 纯内存无 dataDir 模式：校验登记的内存资产字节摘要与精确长度
        const memBuf = inMemoryAssetBytes.get(target.id);
        if (!memBuf || !Buffer.isBuffer(memBuf)) return { ok: false };
        if (memBuf.byteLength !== target.verifiedBytes) return { ok: false };
        if (sha256Hex(memBuf) !== target.assetDigest) return { ok: false };
      }
    }

    if (verifyModelAsset) {
      try {
        const res = await verifyModelAsset(cloneJson(target));
        if (!(res === true || (res && res.ok === true))) return { ok: false };
      } catch {
        return { ok: false };
      }
    }

    return { ok: true };
  }

  async function activateModel(body = {}) {
    const modelId = String((body && body.modelId) || '').trim();
    if (!SAFE_ID_RE.test(modelId)) {
      return {
        ok: false,
        status: 400,
        code: 'INVALID_MODEL_ID',
        rolledBack: false,
        activeModelId: config.activeModelId,
        error: 'modelId 格式非法',
      };
    }

    // 阶段一（锁内）：锁定基准 baseRevision，并校验模型存在、许可与 QA 硬门禁
    const prep = await withConfigWriteLock(() => {
      const hasExpected = body && body.expectedRevision !== undefined && body.expectedRevision !== null;
      const baseRevision = hasExpected ? Number(body.expectedRevision) : config.revision;
      if (!Number.isInteger(baseRevision) || baseRevision !== config.revision) {
        return {
          ok: false,
          status: 409,
          code: 'CONFIG_REVISION_CONFLICT',
          rolledBack: false,
          activeModelId: config.activeModelId,
          currentRevision: config.revision,
          error: '配置版本冲突，请刷新后重试切换模型',
        };
      }

      const target = models.get(modelId);
      if (!target) {
        lastActivationErrorCode = 'MODEL_NOT_FOUND';
        return {
          ok: false,
          status: 404,
          code: 'MODEL_NOT_FOUND',
          rolledBack: true,
          activeModelId: config.activeModelId,
          error: '目标模型不存在，保持原活动模型不变',
        };
      }

      if (target.licenseRequired && !target.licenseAccepted && body.acceptLicense !== true) {
        lastActivationErrorCode = 'LICENSE_REQUIRED';
        return {
          ok: false,
          status: 422,
          code: 'LICENSE_REQUIRED',
          rolledBack: true,
          activeModelId: config.activeModelId,
          error: '目标模型需要确认第三方许可与本机运行时后才能启用',
        };
      }

      if (target.desktopBridgeRequired === true || target.activationState === 'staged_bridge_required') {
        lastActivationErrorCode = 'DESKTOP_BRIDGE_REQUIRED';
        return {
          ok: false,
          status: 422,
          code: 'DESKTOP_BRIDGE_REQUIRED',
          rolledBack: true,
          activeModelId: config.activeModelId,
          error: '该模型仅完成本地暂存，当前桌面运行时缺少兼容渲染桥接，拒绝激活',
        };
      }

      if (!target.qaSummary || target.qaSummary.passed !== true || target.qaSummary.publishable !== true || target.qaSummary.hardFailures > 0) {
        lastActivationErrorCode = 'QA_GATE_FAILED';
        return {
          ok: false,
          status: 422,
          code: 'QA_GATE_FAILED',
          rolledBack: true,
          activeModelId: config.activeModelId,
          error: '目标模型未通过 QA 硬门禁，拒绝激活',
        };
      }

      return { ok: true, baseRevision, targetSnapshot: cloneJson(target), configSnapshot: cloneJson(config) };
    });

    if (!prep.ok) return prep;

    // 阶段二（锁外异步核验）：核验资产文件存在且 SHA-256 一致 + 执行运行时激活校验器
    const assetCheck = await checkModelAssetIntegrity(prep.targetSnapshot);
    if (!assetCheck.ok) {
      lastActivationErrorCode = 'MODEL_ASSET_MISSING_OR_CORRUPT';
      return {
        ok: false,
        status: 422,
        code: 'MODEL_ASSET_MISSING_OR_CORRUPT',
        rolledBack: true,
        activeModelId: config.activeModelId,
        attemptedModelId: modelId,
        error: '模型资产文件缺失或 SHA-256 摘要校验失败，已拒绝激活',
      };
    }

    try {
      if (validateActivator) {
        const verdict = await validateActivator(prep.targetSnapshot, prep.configSnapshot);
        if (!verdict || verdict.ok === false) {
          throw new Error('ACTIVATOR_REJECTED');
        }
      }
      if (body && body.simulateActivationError === true) {
        throw new Error('ACTIVATOR_SIMULATED_ERROR');
      }
    } catch {
      lastActivationErrorCode = 'ACTIVATION_ROLLED_BACK';
      return {
        ok: false,
        status: 422,
        code: 'ACTIVATION_ROLLED_BACK',
        rolledBack: true,
        activeModelId: config.activeModelId,
        attemptedModelId: modelId,
        error: '运行时模型激活校验失败，已保持当前活动模型不变',
      };
    }

    // 阶段三（重新进入共享提交锁）：严格 CAS 比对 config.revision === baseRevision！
    return withConfigWriteLock(() => {
      if (config.revision !== prep.baseRevision) {
        lastActivationErrorCode = 'CONFIG_REVISION_CONFLICT';
        return {
          ok: false,
          status: 409,
          code: 'CONFIG_REVISION_CONFLICT',
          rolledBack: true,
          activeModelId: config.activeModelId,
          attemptedModelId: modelId,
          expectedRevision: prep.baseRevision,
          currentRevision: config.revision,
          error: '激活校验期间配置已被并发修改，严格 CAS 已拒绝提交以防止覆盖更新',
        };
      }

      const target = models.get(modelId);
      if (!target) {
        lastActivationErrorCode = 'MODEL_NOT_FOUND';
        return {
          ok: false,
          status: 404,
          code: 'MODEL_NOT_FOUND',
          rolledBack: true,
          activeModelId: config.activeModelId,
          error: '目标模型已不存在，无法完成激活提交',
        };
      }

      const prevModelId = config.activeModelId;
      const candidateConfig = normalizeLive2dPetConfig(
        {
          ...cloneJson(config),
          activeModelId: target.id,
          carrier: target.carrier,
          revision: config.revision + 1,
        },
        config,
      );
      candidateConfig.revision = config.revision + 1;

      try {
        if (persistFn) persistFn(candidateConfig);
        if (target.licenseRequired && body.acceptLicense === true) {
          target.licenseAccepted = true;
          persistCatalogIfEnabled();
        }
        config = candidateConfig;
        lastQaSummary = sanitizeQaSummaryWhitelist(target.qaSummary) || lastQaSummary;
        lastActivationErrorCode = null;

        return {
          ok: true,
          rolledBack: false,
          previousModelId: prevModelId,
          activeModelId: config.activeModelId,
          carrier: config.carrier,
          model: cloneJson(target),
          config: cloneJson(config),
        };
      } catch {
        lastActivationErrorCode = 'PERSIST_FAILED';
        return {
          ok: false,
          status: 500,
          code: 'ACTIVATION_ROLLED_BACK',
          rolledBack: true,
          activeModelId: config.activeModelId,
          attemptedModelId: modelId,
          error: '激活落盘失败，已保持原活动模型不变',
        };
      }
    });
  }

  /**
   * 严格白名单任务视图（P1 #5：彻底移除原始 assetHandle，仅输出服务端单向哈希 assetFingerprint）。
   */
  function projectJobSnapshot(job) {
    return {
      jobId: job.jobId,
      status: job.status,
      stage: job.stage,
      progress: job.progress,
      sourceType: job.sourceType,
      assetFingerprint: job.assetFingerprint,
      modelName: job.modelName,
      targetCarrier: job.targetCarrier,
      decomposerBackend: job.decomposerBackend,
      createdAt: job.createdAt,
      updatedAt: job.updatedAt,
      completedAt: job.completedAt,
      cancelled: job.cancelled,
      resultModelId: job.resultModelId,
      qaSummary: sanitizeQaSummaryWhitelist(job.qaSummary),
      errorCode: job.errorCode,
    };
  }

  /**
   * 将通过 QA 校验的 staged 资产真实原子提交落盘到 <dataDir>/live2d-models/<modelId>/（或纯内存核验缓存）。
   */
  async function commitStagedModelAsset(stagedResult, verified, modelId, targetCarrier) {
    const ext = targetCarrier === 'soulrig_v5' ? 'soulrig' : (targetCarrier === 'microrig_v4' ? 'microrig' : 'bin');
    const defaultRelPath = `live2d-models/${modelId}/avatar.${ext}`;
    const destDir = modelsRootDir ? path.join(modelsRootDir, modelId) : null;

    // 1) 若执行器提供 commitStagedAsset(destDir) 回调
    if (typeof stagedResult.commitStagedAsset === 'function') {
      if (destDir) fs.mkdirSync(destDir, { recursive: true });
      const committed = await stagedResult.commitStagedAsset(destDir);
      const relInput = typeof committed === 'string'
        ? committed
        : (committed && typeof committed.relativePath === 'string' ? committed.relativePath : null);

      if (resolvedDataDir) {
        if (!relInput || !isSafeRelativeAssetPath(relInput)) {
          return { ok: false, errorCode: IMPORT_ERROR_CODES.COMMIT_FAILED };
        }
        const normalizedRel = relInput.replace(/\\/g, '/');
        const absFile = resolvePathInsideRoot(resolvedDataDir, normalizedRel);
        if (!absFile) return { ok: false, errorCode: IMPORT_ERROR_CODES.COMMIT_FAILED };
        // 确保落盘路径位于 <dataDir>/live2d-models/<modelId>/ 内部
        const absModelDir = path.resolve(destDir);
        const relToModel = path.relative(absModelDir, absFile);
        if (!relToModel || relToModel.startsWith('..') || path.isAbsolute(relToModel)) {
          return { ok: false, errorCode: IMPORT_ERROR_CODES.COMMIT_FAILED };
        }
        try {
          const diskBytes = fs.readFileSync(absFile);
          if (diskBytes.byteLength !== verified.verifiedBytes || sha256Hex(diskBytes) !== verified.assetDigest) {
            return { ok: false, errorCode: IMPORT_ERROR_CODES.MISSING_EVIDENCE };
          }
          return { ok: true, entryAsset: normalizedRel, persistedAsset: true, bytes: null };
        } catch {
          return { ok: false, errorCode: IMPORT_ERROR_CODES.COMMIT_FAILED };
        }
      }
      // 无 dataDir 时，允许 commitStagedAsset 返回 { bytes } 做真实摘要核验
      const memBytes = committed && (Buffer.isBuffer(committed.bytes) || committed.bytes instanceof Uint8Array)
        ? Buffer.from(committed.bytes)
        : null;
      if (!memBytes || memBytes.byteLength !== verified.verifiedBytes || sha256Hex(memBytes) !== verified.assetDigest) {
        return { ok: false, errorCode: IMPORT_ERROR_CODES.MISSING_EVIDENCE };
      }
      return { ok: true, entryAsset: defaultRelPath, persistedAsset: false, bytes: memBytes };
    }

    // 2) 若执行器提供 stagedBytes 或 stagedFilePath
    let rawBytes = null;
    if (Buffer.isBuffer(stagedResult.stagedBytes) || stagedResult.stagedBytes instanceof Uint8Array) {
      rawBytes = Buffer.from(stagedResult.stagedBytes);
    } else if (typeof stagedResult.stagedFilePath === 'string' && stagedResult.stagedFilePath.trim()) {
      try {
        rawBytes = fs.readFileSync(stagedResult.stagedFilePath.trim());
      } catch {
        return { ok: false, errorCode: IMPORT_ERROR_CODES.MISSING_EVIDENCE };
      }
    }

    if (!rawBytes) {
      return { ok: false, errorCode: IMPORT_ERROR_CODES.MISSING_EVIDENCE };
    }

    if (rawBytes.byteLength !== verified.verifiedBytes || sha256Hex(rawBytes) !== verified.assetDigest) {
      return { ok: false, errorCode: IMPORT_ERROR_CODES.MISSING_EVIDENCE };
    }

    if (resolvedDataDir && destDir) {
      const destFile = resolvePathInsideRoot(resolvedDataDir, defaultRelPath);
      if (!destFile) return { ok: false, errorCode: IMPORT_ERROR_CODES.COMMIT_FAILED };
      atomicWriteBytes(destFile, rawBytes);
      return { ok: true, entryAsset: defaultRelPath, persistedAsset: true, bytes: null };
    }

    return { ok: true, entryAsset: defaultRelPath, persistedAsset: false, bytes: rawBytes };
  }

  function startImport(body = {}, ctx = {}) {
    if (!body || typeof body !== 'object' || Array.isArray(body)) {
      return { ok: false, status: 400, code: 'INVALID_PAYLOAD', error: '导入请求体必须为对象' };
    }

    if (!importExecutor) {
      return {
        ok: false,
        status: 503,
        code: IMPORT_ERROR_CODES.EXECUTOR_UNAVAILABLE,
        error: 'Creative Studio 导入执行器未就绪，已拒绝伪造导入与 QA 结果',
      };
    }

    const rawHandle = body.assetHandle !== undefined ? body.assetHandle : body.sourceRef;
    const assetHandle = rawHandle === undefined || rawHandle === null || String(rawHandle).trim() === ''
      ? 'studio-project-default'
      : String(rawHandle).trim();
    if (!isValidAssetHandle(assetHandle)) {
      return {
        ok: false,
        status: 400,
        code: 'INVALID_ASSET_HANDLE',
        error: '仅接受受校验的逻辑资产句柄（字母数字与 . _ : -），禁止提交本地路径或 URL',
      };
    }

    const nowMs = nowFn();
    pruneImportJobs(nowMs);

    if (activeImportCount >= maxConcurrentImports) {
      return {
        ok: false,
        status: 429,
        code: 'TOO_MANY_CONCURRENT_IMPORTS',
        error: `并发导入任务已达上限（${maxConcurrentImports}），请稍后重试`,
      };
    }

    if (jobs.size >= maxJobs) {
      return {
        ok: false,
        status: 429,
        code: 'TOO_MANY_IMPORT_JOBS',
        error: `导入任务表已满（上限 ${maxJobs}），请等待活跃任务结束`,
      };
    }

    if (models.size >= maxModels) {
      return {
        ok: false,
        status: 429,
        code: IMPORT_ERROR_CODES.MODEL_QUOTA_EXCEEDED,
        error: `模型目录已达配额上限（${maxModels}）`,
      };
    }

    const sourceType = ['creative_studio', 'soulrig_archive', 'psd_package', 'open_rig'].includes(body.sourceType)
      ? body.sourceType
      : 'creative_studio';
    const rawName = typeof body.modelName === 'string' && body.modelName.trim()
      ? sanitizeDisplayText(body.modelName.trim(), 96)
      : 'Imported Studio Avatar';
    const targetCarrier = VALID_CARRIERS.includes(body.targetCarrier) ? body.targetCarrier : 'soulrig_v5';
    const decomposerBackend = VALID_DECOMPOSER_BACKENDS.includes(body.decomposerBackend)
      ? body.decomposerBackend
      : config.decomposer.backend;

    const jobId = `imp-${crypto.randomBytes(6).toString('hex')}`;
    const nowIso = new Date(nowMs).toISOString();
    const ac = new AbortController();
    const ownerScope = normalizeOwnerScope(ctx && ctx.ownerScope);
    const assetFingerprint = makeAssetFingerprint(assetHandle);
    jobAbortControllers.set(jobId, ac);
    activeImportCount += 1;

    const job = {
      jobId,
      status: 'queued',
      stage: 'queued',
      progress: 5,
      sourceType,
      assetFingerprint,
      modelName: rawName,
      targetCarrier,
      decomposerBackend,
      createdAt: nowIso,
      updatedAt: nowIso,
      completedAt: null,
      cancelled: false,
      resultModelId: null,
      qaSummary: null,
      errorCode: null,
      _ownerScope: ownerScope,
      _createdAtMs: nowMs,
      _completedAtMs: null,
      _countedActive: true,
    };
    jobs.set(jobId, job);

    const invokeCleanupSafely = async (stagedResult) => {
      try {
        if (stagedResult && typeof stagedResult.cleanup === 'function') {
          await stagedResult.cleanup();
        } else if (stagedResult && typeof stagedResult.rollback === 'function') {
          await stagedResult.rollback();
        }
        if (rollbackStagedImport) {
          await rollbackStagedImport({ jobId, assetFingerprint, stagedResult });
        }
      } catch {
        // 清理失败不覆盖取消态，不泄露自由异常文本
      }
    };

    Promise.resolve()
      .then(async () => {
        let stagedResult = null;
        try {
          if (job.cancelled || ac.signal.aborted) return;
          job.status = 'running';
          job.stage = 'decomposing';
          job.progress = 30;
          job.updatedAt = new Date(nowFn()).toISOString();

          stagedResult = await importExecutor(
            {
              jobId,
              sourceType,
              assetHandle,
              assetFingerprint,
              modelName: job.modelName,
              targetCarrier,
              decomposerBackend,
            },
            {
              signal: ac.signal,
              onProgress: (stage, progress) => {
                if (job.cancelled || ac.signal.aborted) return;
                const safeStage = ['queued', 'decomposing', 'rigging', 'qa_checking', 'staging'].includes(stage)
                  ? stage
                  : job.stage;
                job.stage = safeStage;
                job.progress = Math.round(clamp(progress, 0, 99, job.progress));
                job.updatedAt = new Date(nowFn()).toISOString();
              },
            },
          );

          // 取消二次复查：已取消则清理暂存且绝不落盘、绝不提交！
          if (job.cancelled || ac.signal.aborted) {
            await invokeCleanupSafely(stagedResult);
            return;
          }

          const finishMs = nowFn();
          const finishIso = new Date(finishMs).toISOString();
          const verified = validateExecutorImportResult(stagedResult, finishMs);
          job.qaSummary = verified.qaSummary;
          if (verified.qaSummary) lastQaSummary = cloneJson(verified.qaSummary);

          // P1-07: Allow bridge-required packs (e.g. langcore with verified provenance) ONLY as staged, non-activatable catalog entries.
          const isStagedBridgeOnly = Boolean(
            stagedResult
            && stagedResult.desktopBridgeRequired === true
            && stagedResult.provenance
            && typeof stagedResult.assetDigest === 'string'
            && SAFE_SHA256_RE.test(stagedResult.assetDigest.trim())
            && Number.isInteger(Number(stagedResult.verifiedBytes))
            && Number(stagedResult.verifiedBytes) > 0
          );

          if (!verified.ok && !isStagedBridgeOnly) {
            await invokeCleanupSafely(stagedResult);
            job.status = 'failed';
            job.stage = verified.errorCode === IMPORT_ERROR_CODES.QA_BLOCKED ? 'qa_blocked' : 'failed';
            job.progress = 100;
            job.updatedAt = finishIso;
            job.completedAt = finishIso;
            job._completedAtMs = finishMs;
            job.errorCode = verified.errorCode;
            return;
          }

          if (models.size >= maxModels) {
            await invokeCleanupSafely(stagedResult);
            job.status = 'failed';
            job.stage = 'failed';
            job.progress = 100;
            job.updatedAt = finishIso;
            job.completedAt = finishIso;
            job._completedAtMs = finishMs;
            job.errorCode = IMPORT_ERROR_CODES.MODEL_QUOTA_EXCEEDED;
            return;
          }

          // 真实落盘前再次复查取消状态
          if (job.cancelled || ac.signal.aborted) {
            await invokeCleanupSafely(stagedResult);
            return;
          }

          const effectiveVerified = verified.ok ? verified : {
            ok: true,
            assetDigest: stagedResult.assetDigest.trim().toLowerCase(),
            verifiedBytes: Number(stagedResult.verifiedBytes),
            estimatedVramMb: Math.round(clamp(stagedResult.estimatedVramMb, 2, 2048, 128)),
            modelId: typeof stagedResult.modelId === 'string' && SAFE_ID_RE.test(stagedResult.modelId.trim()) ? stagedResult.modelId.trim() : null,
            qaSummary: { ...(verified.qaSummary || {}), passed: false, publishable: false },
          };

          const newModelId = effectiveVerified.modelId || `studio-${jobId.slice(4, 12)}`;
          const committed = await commitStagedModelAsset(stagedResult, effectiveVerified, newModelId, job.targetCarrier);
          if (!committed.ok) {
            await invokeCleanupSafely(stagedResult);
            job.status = 'failed';
            job.stage = 'failed';
            job.progress = 100;
            job.updatedAt = finishIso;
            job.completedAt = finishIso;
            job._completedAtMs = finishMs;
            job.errorCode = committed.errorCode || IMPORT_ERROR_CODES.COMMIT_FAILED;
            return;
          }

          // 登记目录前最后一次复查取消状态；若在落盘瞬间被取消，回滚清理已写目录
          if (job.cancelled || ac.signal.aborted) {
            if (modelsRootDir && committed.persistedAsset) {
              try { fs.rmSync(path.join(modelsRootDir, newModelId), { recursive: true, force: true }); } catch {}
            }
            await invokeCleanupSafely(stagedResult);
            return;
          }

          const entry = sanitizeModelEntry({
            id: newModelId,
            name: job.modelName,
            carrier: job.targetCarrier,
            builtin: false,
            persistedAsset: committed.persistedAsset,
            assetDigest: effectiveVerified.assetDigest,
            verifiedBytes: effectiveVerified.verifiedBytes,
            formatVersion: job.targetCarrier === 'soulrig_v5' ? '5.0.0' : '4.0.0',
            irSchema: job.targetCarrier === 'soulrig_v5' ? 'soulrig.ir.v1' : 'microrig.v4',
            entryAsset: committed.entryAsset,
            estimatedVramMb: effectiveVerified.estimatedVramMb,
            qaSummary: isStagedBridgeOnly
              ? { ...(effectiveVerified.qaSummary || {}), passed: false, publishable: false }
              : effectiveVerified.qaSummary,
            desktopBridgeRequired: Boolean(stagedResult && stagedResult.desktopBridgeRequired),
            ...(isStagedBridgeOnly ? { activationState: 'staged_bridge_required' } : {}),
            provenance: stagedResult && stagedResult.provenance ? stagedResult.provenance : null,
          });
          const hadPrevEntry = models.has(entry.id);
          const prevEntry = hadPrevEntry ? models.get(entry.id) : undefined;
          const hadPrevBytes = inMemoryAssetBytes.has(entry.id);
          const prevBytes = hadPrevBytes ? inMemoryAssetBytes.get(entry.id) : undefined;
          models.set(entry.id, entry);
          if (committed.bytes) {
            inMemoryAssetBytes.set(entry.id, committed.bytes);
          }

          try {
            persistCatalogIfEnabled();
            if (stagedResult && typeof stagedResult.finalizeCommit === 'function') {
              await stagedResult.finalizeCommit();
            }
          } catch {
            if (hadPrevEntry) models.set(entry.id, prevEntry);
            else models.delete(entry.id);
            if (hadPrevBytes) inMemoryAssetBytes.set(entry.id, prevBytes);
            else inMemoryAssetBytes.delete(entry.id);
            if (stagedResult && typeof stagedResult.restoreBackup === 'function') {
              const restored = await stagedResult.restoreBackup();
              if (!restored && modelsRootDir && committed.persistedAsset) {
                try { fs.rmSync(path.join(modelsRootDir, newModelId), { recursive: true, force: true }); } catch {}
              }
            } else if (modelsRootDir && committed.persistedAsset) {
              try { fs.rmSync(path.join(modelsRootDir, newModelId), { recursive: true, force: true }); } catch {}
            }
            await invokeCleanupSafely(stagedResult);
            job.status = 'failed';
            job.stage = 'failed';
            job.progress = 100;
            job.updatedAt = finishIso;
            job.completedAt = finishIso;
            job._completedAtMs = finishMs;
            job.errorCode = IMPORT_ERROR_CODES.COMMIT_FAILED;
            return;
          }

          job.resultModelId = entry.id;
          job.status = 'completed';
          job.stage = 'completed';
          job.progress = 100;
          job.updatedAt = finishIso;
          job.completedAt = finishIso;
          job._completedAtMs = finishMs;
          job.errorCode = null;
        } catch {
          if (job.cancelled || ac.signal.aborted) {
            await invokeCleanupSafely(stagedResult);
            return;
          }
          await invokeCleanupSafely(stagedResult);
          const failMs = nowFn();
          const failIso = new Date(failMs).toISOString();
          job.status = 'failed';
          job.stage = 'failed';
          job.progress = 100;
          job.updatedAt = failIso;
          job.completedAt = failIso;
          job._completedAtMs = failMs;
          job.errorCode = IMPORT_ERROR_CODES.FAILED;
        } finally {
          // P1 #4：由执行协程唯一负责删除 AbortController 与扣减活跃计数
          jobAbortControllers.delete(jobId);
          decrementActiveImportOnce(job);
        }
      });

    return {
      ok: true,
      status: 202,
      accepted: true,
      jobId,
      job: projectJobSnapshot(job),
    };
  }

  function getImportJob(jobId, ctx = {}) {
    if (!SAFE_ID_RE.test(String(jobId || ''))) {
      return { ok: false, status: 400, code: 'INVALID_JOB_ID', error: 'jobId 格式非法' };
    }
    pruneImportJobs(nowFn());
    const job = jobs.get(jobId);
    if (!job) {
      return { ok: false, status: 404, code: 'JOB_NOT_FOUND', error: '未找到指定导入任务' };
    }
    const callerScope = normalizeOwnerScope(ctx && ctx.ownerScope);
    if (job._ownerScope && callerScope !== job._ownerScope) {
      return {
        ok: false,
        status: 403,
        code: 'JOB_OWNERSHIP_MISMATCH',
        error: '无权查询其他鉴权主体创建的导入任务',
      };
    }
    return { ok: true, job: projectJobSnapshot(job) };
  }

  function cancelImportJob(jobId, ctx = {}) {
    if (!SAFE_ID_RE.test(String(jobId || ''))) {
      return { ok: false, status: 400, code: 'INVALID_JOB_ID', error: 'jobId 格式非法' };
    }
    const job = jobs.get(jobId);
    if (!job) {
      return { ok: false, status: 404, code: 'JOB_NOT_FOUND', error: '未找到指定导入任务' };
    }
    const callerScope = normalizeOwnerScope(ctx && ctx.ownerScope);
    if (job._ownerScope && callerScope !== job._ownerScope) {
      return {
        ok: false,
        status: 403,
        code: 'JOB_OWNERSHIP_MISMATCH',
        error: '无权取消其他鉴权主体创建的导入任务',
      };
    }
    if (isTerminalStatus(job.status)) {
      return {
        ok: true,
        cancelled: job.status === 'cancelled',
        alreadyFinished: job.status !== 'cancelled',
        job: projectJobSnapshot(job),
      };
    }
    const nowMs = nowFn();
    const nowIso = new Date(nowMs).toISOString();
    job.cancelled = true;
    job.status = 'cancelled';
    job.stage = 'cancelled';
    job.errorCode = IMPORT_ERROR_CODES.CANCELLED;
    job.updatedAt = nowIso;
    job.completedAt = nowIso;
    job._completedAtMs = nowMs;
    // P1 #4：仅触发 ac.abort()，绝不提前 delete(jobId)，由执行协程唯一 finally 清理！
    const ac = jobAbortControllers.get(jobId);
    if (ac) {
      try { ac.abort(); } catch {}
    }
    return {
      ok: true,
      cancelled: true,
      alreadyFinished: false,
      job: projectJobSnapshot(job),
    };
  }

  function getRuntimeStatus() {
    const activeModel = models.get(config.activeModelId) || null;
    const tierSpec = POWER_TIERS[config.power.tier] || POWER_TIERS.balanced_30;
    const external = runtimeTelemetryProvider ? (runtimeTelemetryProvider() || null) : null;
    const hasLiveFps = external && Number.isFinite(Number(external.actualFps));
    const hasLiveVram = external && Number.isFinite(Number(external.estimatedVramMb));

    const actualFps = hasLiveFps ? roundNum(clamp(external.actualFps, 0, 240, 0), 1) : null;
    const estimatedVramMb = hasLiveVram ? Math.round(clamp(external.estimatedVramMb, 0, 4096, 0)) : null;

    const ALLOWED_DEGRADATION_CODES = new Set([
      'VRAM_OVER_BUDGET_TEXTURE_STEP_DOWN',
      'VRAM_OVER_BUDGET_SECONDARY_FX_DISABLED',
      'VRAM_OVER_BUDGET_CACHE_EVICTED',
      'IDLE_SLEEP_ZERO_FPS',
      'FULLSCREEN_AUTO_HIDDEN',
      'BOSS_KEY_HIDDEN',
    ]);
    const degradationCodes = [];
    if (external && Array.isArray(external.degradationCodes)) {
      for (const code of external.degradationCodes) {
        if (ALLOWED_DEGRADATION_CODES.has(code) && !degradationCodes.includes(code)) {
          degradationCodes.push(code);
        }
      }
    }
    if (estimatedVramMb !== null && estimatedVramMb > config.power.vramBudgetMb) {
      if (!degradationCodes.includes('VRAM_OVER_BUDGET_TEXTURE_STEP_DOWN')) {
        degradationCodes.push('VRAM_OVER_BUDGET_TEXTURE_STEP_DOWN');
      }
    }

    return {
      ok: true,
      schema: LIVE2D_PET_CONFIG_SCHEMA,
      telemetrySource: hasLiveFps || hasLiveVram ? 'native_live' : 'unavailable',
      activeModelId: config.activeModelId,
      carrier: config.carrier,
      rendererBackend: activeModel ? activeModel.rendererBackend : 'native_gl_25d',
      actualFps,
      targetFps: tierSpec.activeFps,
      idleFps: tierSpec.idleFps,
      sleeping: Boolean(external && external.sleeping === true),
      estimatedVramMb,
      vramBudgetMb: config.power.vramBudgetMb,
      textureQuality: config.power.textureQuality,
      pixelClickThrough: config.interaction.pixelClickThrough,
      fullscreenAutoHide: config.interaction.fullscreenAutoHide,
      importExecutorAvailable: Boolean(importExecutor),
      lastQaSummary: sanitizeQaSummaryWhitelist(lastQaSummary),
      lastActivationErrorCode,
      degradationCodes,
      activeImports: activeImportCount,
      trackedJobs: jobs.size,
      trackedModels: models.size,
      updatedAt: new Date(nowFn()).toISOString(),
    };
  }

  function _getInternalStatsForTest() {
    return {
      activeImportCount,
      abortControllerCount: jobAbortControllers.size,
      jobsSize: jobs.size,
      modelsSize: models.size,
    };
  }

  function dispose() {
    for (const ac of jobAbortControllers.values()) {
      try { ac.abort(); } catch {}
    }
    jobAbortControllers.clear();
    for (const job of jobs.values()) {
      decrementActiveImportOnce(job);
    }
  }

  return {
    getConfig,
    getCapabilitiesBundle,
    updateConfig,
    listModels,
    activateModel,
    startImport,
    getImportJob,
    cancelImportJob,
    getRuntimeStatus,
    _getInternalStatsForTest,
    dispose,
  };
}

let defaultController = null;

function resolveController(deps) {
  if (deps && deps.controller) return deps.controller;
  if (!defaultController) defaultController = createLive2dPetController();
  return defaultController;
}

function safeDecodeSegment(raw) {
  try {
    return { ok: true, value: decodeURIComponent(raw) };
  } catch {
    return { ok: false, value: '' };
  }
}

// ============================================================================
// HTTP 路由入口（供 Stage 2 挂载到 src/web/server.mjs）
// ============================================================================

export async function handleLive2dPetApi(req, res, urlOrPathname, deps = {}) {
  const url = typeof urlOrPathname === 'string'
    ? new URL((req && req.url) || urlOrPathname, 'http://127.0.0.1')
    : (urlOrPathname || new URL((req && req.url) || '/', 'http://127.0.0.1'));
  const pathname = normalizeLive2dPathname(url && url.pathname);
  if (!isLive2dPetApiPath(pathname)) return false;

  const method = String((req && req.method) || 'GET').toUpperCase();
  const isHead = method === 'HEAD';
  const isRead = method === 'GET' || isHead;

  // 1) 强制本机回环校验
  const isLoopback = (deps && typeof deps.isLoopbackReq === 'function')
    ? deps.isLoopbackReq(req)
    : defaultIsLoopbackReq(req);
  if (!isLoopback) {
    sendJson(
      res,
      403,
      { ok: false, code: 'LOOPBACK_ONLY', error: 'Live2D 与桌宠接口仅允许本机回环请求（127.0.0.1 / ::1）' },
      isHead,
    );
    return true;
  }

  // 2) 独立 Origin 同源校验
  if (!isOriginAllowed(req, deps)) {
    sendJson(
      res,
      403,
      { ok: false, code: 'FORBIDDEN_ORIGIN', error: 'Origin 未通过本机同源校验' },
      isHead,
    );
    return true;
  }

  // 3) 鉴权门禁
  const isSensitiveRead = isRead && (
    pathname === '/api/live2d/runtime-status'
    || pathname.startsWith('/api/live2d/import/')
  );
  const mustAuth = !isRead
    || (deps && deps.requireAuthOnRead === true)
    || (isSensitiveRead && !(deps && deps.requireAuthOnRead === false));

  if (mustAuth) {
    const authRes = await evaluateAuthFailClosed(req, url, deps);
    if (!authRes.ok) {
      sendJson(res, 401, { ok: false, code: authRes.code, error: authRes.error }, isHead);
      return true;
    }
  }

  if (!isRead && isReadonlyMode(deps)) {
    sendJson(res, 403, {
      ok: false,
      status: 'rejected',
      code: 'SOUL_READONLY',
      error: `只读模式下禁止执行写操作：${method} ${pathname}`,
    });
    return true;
  }

  const ctrl = resolveController(deps);
  const ownerScope = deriveOwnerScope(req, deps);

  let body = {};
  if (!isRead && method !== 'DELETE') {
    try {
      body = await readJsonBody(req);
    } catch (err) {
      sendJson(res, err.statusCode || 400, {
        ok: false,
        code: 'INVALID_BODY',
        error: sanitizeDisplayText(err?.message || '请求体无效', 160),
      });
      return true;
    }
  }

  try {
    // 1) GET/PUT/POST /api/live2d/config
    if (pathname === '/api/live2d/config') {
      if (isRead) {
        sendJson(
          res,
          200,
          {
            ok: true,
            schema: LIVE2D_PET_CONFIG_SCHEMA,
            config: ctrl.getConfig(),
            capabilities: ctrl.getCapabilitiesBundle(),
          },
          isHead,
        );
        return true;
      }
      if (method === 'PUT' || method === 'POST') {
        const out = await ctrl.updateConfig(body);
        sendJson(res, out.ok ? 200 : (out.status || 400), out);
        return true;
      }
      sendJson(res, 405, { ok: false, code: 'METHOD_NOT_ALLOWED', error: '仅支持 GET / PUT / POST' });
      return true;
    }

    // 2) GET /api/live2d/models
    if (pathname === '/api/live2d/models') {
      if (!isRead) {
        sendJson(res, 405, { ok: false, code: 'METHOD_NOT_ALLOWED', error: '仅支持 GET' });
        return true;
      }
      sendJson(res, 200, ctrl.listModels(), isHead);
      return true;
    }

    // 3) POST /api/live2d/active
    if (pathname === '/api/live2d/active') {
      if (method !== 'POST') {
        sendJson(res, 405, { ok: false, code: 'METHOD_NOT_ALLOWED', error: '仅支持 POST' });
        return true;
      }
      const out = await ctrl.activateModel(body);
      sendJson(res, out.ok ? 200 : (out.status || 400), out);
      return true;
    }

    // 4) POST /api/live2d/import
    if (pathname === '/api/live2d/import') {
      if (method !== 'POST') {
        sendJson(res, 405, { ok: false, code: 'METHOD_NOT_ALLOWED', error: '仅支持 POST' });
        return true;
      }
      const out = ctrl.startImport(body, { ownerScope });
      sendJson(res, out.ok ? 202 : (out.status || 400), out);
      return true;
    }

    // 5) GET /api/live2d/import/:jobId & POST /api/live2d/import/:jobId/cancel
    if (pathname.startsWith('/api/live2d/import/')) {
      const rest = pathname.slice('/api/live2d/import/'.length);
      const segs = rest.split('/');
      const decoded = safeDecodeSegment(segs[0] || '');
      if (!decoded.ok) {
        sendJson(res, 400, { ok: false, code: 'INVALID_JOB_ID', error: 'jobId 百分号编码非法' }, isHead);
        return true;
      }
      const jobId = decoded.value;
      const sub = segs[1] || '';

      if (segs.length === 1) {
        if (!isRead) {
          sendJson(res, 405, { ok: false, code: 'METHOD_NOT_ALLOWED', error: '仅支持 GET' });
          return true;
        }
        const out = ctrl.getImportJob(jobId, { ownerScope });
        sendJson(res, out.ok ? 200 : (out.status || 404), out, isHead);
        return true;
      }
      if (segs.length === 2 && sub === 'cancel') {
        if (method !== 'POST') {
          sendJson(res, 405, { ok: false, code: 'METHOD_NOT_ALLOWED', error: '仅支持 POST' });
          return true;
        }
        const out = ctrl.cancelImportJob(jobId, { ownerScope });
        sendJson(res, out.ok ? 200 : (out.status || 404), out);
        return true;
      }
      sendJson(res, 404, { ok: false, code: 'NOT_FOUND', error: '未知导入子路由' });
      return true;
    }

    // 6) GET /api/live2d/runtime-status
    if (pathname === '/api/live2d/runtime-status') {
      if (!isRead) {
        sendJson(res, 405, { ok: false, code: 'METHOD_NOT_ALLOWED', error: '仅支持 GET' });
        return true;
      }
      sendJson(res, 200, ctrl.getRuntimeStatus(), isHead);
      return true;
    }

    sendJson(res, 404, { ok: false, code: 'NOT_FOUND', error: '未知 Live2D 路由' });
    return true;
  } catch {
    sendJson(res, 500, {
      ok: false,
      code: 'LIVE2D_INTERNAL_ERROR',
      error: 'Live2D 控制面内部错误',
    });
    return true;
  }
}
