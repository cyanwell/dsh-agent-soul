// HTTP 服务 —— 静态壳 + JSON API + SSE 流

import { createRequire } from 'node:module';
const require$ = createRequire(import.meta.url);
import fs from 'node:fs';
import dns from 'node:dns';
import net from 'node:net';
import { execFile } from 'node:child_process';
import { accept as wsAccept } from '../control/ws.mjs';
import path from 'node:path';
import http from 'node:http';
import crypto from 'node:crypto';
import { fileURLToPath, pathToFileURL } from 'node:url';
import { Worker } from 'node:worker_threads';
import { FRAME } from '../session/frame.mjs';
import {
  isPlaceholderTitle,
  deriveHeuristicTitle,
  sanitizeTitleCandidate,
  scheduleLlmTitleRefinement,
} from '../session/auto-title.mjs';
import { loadConfig, appRoot, resolvePath, DEFAULTS, statusDirOf, wakerDeliveredFileOf, secretStorePath, describeApiKeyRef, devPathOr, diaryDirOf } from '../config.mjs';
// ★ 2026-11-10（G2a）：写面的判据不在这张路由表里 —— 只有一份，在 security/write-manifest.mjs。
import { readonlyEnabled, classifyHttp, rejection } from '../security/write-manifest.mjs';
// ★ 2026-11-10：事件接入的只读口（不新开路由，并进现有的 GET /api/events）。
import { eventsIngressPayload } from '../adapters/events-http.mjs';
// ★ 2026-11-11：出站的只读视图（发了几条 / 最近发了什么）。与 events 同一个形状：只读、脱敏。
import { outboxView, currentOutbox } from '../adapters/outbox.mjs';
// ★ 2026-11-11：QQ 只读面的接线视图（/api/qq）。只读工具自己定义在 adapters/qq/ 里，
//   这里只取它的 view() —— 面板不该自己再算一遍「接线了没有」。
import { qqView } from '../adapters/qq/tools.mjs';
// ★ 2026-11-10（概览状态面板）：四块只读状态的聚合 —— 控制通道 / MCP Hub / DSH 心跳 / 模型。
//   单独一个模块，是因为它要能被**隔离验**（mock control / hub / heartbeat / llm），
//   而 createServer 里那坨代码没法单测。判据只写在这一处，页面只负责画。
import { createRuntimeStatusCollector, buildControlView } from './runtime-status.mjs';
// ★ 2026-11-11：概览页的迷你趋势（进程内环形缓冲）。只采样、不落盘 —— 重启清零是真话。
import { recordOverview, getSeries } from './series.mjs';

const HERE = path.dirname(fileURLToPath(import.meta.url));
const HEALTH_APP_VERSION = (() => {
  try { return JSON.parse(fs.readFileSync(path.join(HERE, '..', '..', 'package.json'), 'utf8')).version || null; }
  catch { return null; }
})();

// /api/session 认的四个动作（白名单，见路由处的理由）。
const SESSION_ACTIONS = ['resolve', 'followup', 'steer', 'create'];

// 器官模块（纯函数 / 无副作用，直接引即可）
import { Diary } from './diary.mjs';
import { watermarkOf } from '../organs/context.mjs';
import { diagnose as diag } from '../organs/diagnose.mjs';
import { SoulIndex } from '../organs/soul-scan.mjs';
import { createAuth, needsAuth, isHeaderOnlyAuthPath } from './auth.mjs';
import { AttachmentStore, ATTACHMENT_ID_RE, MAX_STAGE_BYTES, sanitizeAttachmentRef } from '../session/attachment-store.mjs';
import { configureGlobalGrantedReadPathRegistry, MAX_TURN_GRANTED_READ_PATHS } from '../security/granted-read-paths.mjs';
import { hostAllowed, originAllowed, rejectHost, rejectUpgrade } from './host-guard.mjs';
import { shouldRedirectToSetup } from './setup.mjs';
import { isAvatarsPath, handleAvatarsApi } from './avatars.mjs';
import { isThemesPath, handleThemesApi } from './themes.mjs';
import { isThemeStorePath, handleThemeStoreApi } from './theme-store-http.mjs';
import { isGithubCollabPath, handleGithubCollabApi, probeDevGhStatus } from './github-collab-http.mjs';
import { handleToolOutputsHttp, normalizeFramesForUi } from './tool-outputs-http.mjs';
import { getHarnessesOverview } from '../adapters/harnesses.mjs';
import { generateOnboardingPrompt } from '../adapters/onboarding-prompts.mjs';
import { createPairingRegistry } from '../federation/pairing.mjs';
import { createCoordinationEngine } from '../federation/coordination.mjs';
import { createVerificationEngine } from '../federation/verification.mjs';
import { isFederationPath, isWave7HarnessPath, isWave7FederationPath, handleWave7CoordinationApi, handleFederationApi } from '../federation/http.mjs';
// ★ 退化卡的读数由器官定义（degradationCard），server 只负责把它摆到面板上 ——
//   判据和显示分家，就会各漂各的（「两把尺子」这个坑本项目付过一次代价）。
import { degradationCard, DEFAULT as DEGRADATION_DEFAULT } from '../organs/degradation.mjs';
// ★ 状态台（三水位 + 六层）的数据聚合。与 /api/overview 共用同一个 measureCacheBytes —— 不另写一份。
import { gatherStatus, measureCacheBytes as measureCacheBytesOf } from './status-data.mjs';
// ★ 2026-11-10（三项死读数修复之一/之二）：器官卡的读数**必须**与状态台同一实现 ——
//   两个页面各算各的，正是「0 / 3」和「1 条台账」这类死读数活下来的方式。
import { huanqiCard, readHuanqi } from '../organs/huanqi-read.mjs';
import { wakerCard, readWakerLedger } from '../organs/waker-read.mjs';
import { isWakerPath, handleWakerApi } from '../adapters/waker-http.mjs';
// ★ 2026-11-10（E/F 切片）：回执与哨兵结果的**只读**出口 —— 读法与状态台同一实现。
import { readCleanupState } from '../organs/cleanup.mjs';
import { readEchoSentinel } from '../organs/echo-sentinel.mjs';
import { echoAuthorityView } from '../adapters/echo-authority-view.mjs';
import { handleLedgerHttp } from './ledger-http.mjs';
import { isEchoQueryPath, handleEchoQueryHttp } from './echo-query-http.mjs';
import { isHuanqiRoutePath, handleHuanqiRoutes } from './routes/huanqi-routes.mjs';
import { isSystemV3RoutePath, handleSystemV3Routes } from './routes/system-v3-routes.mjs';
import { createEchoWorkspaceRoute } from './routes/echo-workspace.mjs';
import { makeOneChatRoutes } from './routes/onechat-routes.mjs';
import { localRecallRequest } from '../memory/echo-local-turn.mjs';
import { OWNER_VIEWER } from '../security/audience-policy.mjs';
import { isComposerAssistRoutePath, handleComposerAssistRoutes } from './routes/composer-assist-routes.mjs';
import { handleRerankerHttp } from './reranker-http.mjs';
import { isArtifactsPath, handleArtifactsHttp, redactArtifactText } from './artifacts-http.mjs';
import { isCodingApiPath, handleCodingApi, createCodingController, CODING_WRITE_ROUTES } from '../harness/coding-http.mjs';
import { isDevAccountPath as isDevAccountApiPath, handleDevAccountApi, createDevAccountService, DEV_ACCOUNT_WRITE_ROUTES } from './dev-account-http.mjs';
import { isDevHubPath, handleDevHubApi } from './dev-hub-http.mjs';
import { buildChatStatusPayload } from '../chat/admin-http.mjs';
import { setRemoteAcpEnabled } from '../chat/mobile.mjs';
import { isPluginMarketplacePath, handlePluginMarketplaceApi } from './plugin-marketplace-http.mjs';
import { isPresenceApiPath, handlePresenceApi } from '../presence/http.mjs';
import { createChannelLeaseManager, createPersistentPresenceEventStore } from '../presence/lease.mjs';
import { createPresenceCoordinationBridge } from '../presence/coordination-bridge.mjs';
import { createWebhookVerifier } from '../presence/envelope.mjs';
import { isLive2dPetApiPath, handleLive2dPetApi, createLive2dPetController } from './live2d-pet-http.mjs';
import { createTeamHub } from '../team/team-hub.mjs';
import { isTeamPath, handleTeamHttp, disposeTeamSse } from '../team/team-http.mjs';
import { createCognitiveHub } from '../cognitive/cognitive-hub.mjs';
import { isCognitivePath, handleCognitiveHttp } from '../cognitive/cognitive-http.mjs';
import { handleHarnessCompactApi } from '../organs/huanqi-native-compact.mjs';
import { isAurabotQqConnectPath, handleAurabotQqConnectApi } from '../aurabot/qq-connect.mjs';
import { executeInternalAurabotTurn } from '../aurabot/adapter/native-runtime.mjs';
import {
  listSelectableModels,
  normalizeReasoningEffort,
  resolveProviderPreset,
  normalizeModelOverrideEntry,
  extractUpstreamModelProfile,
} from '../llm/providers.mjs';
import { resolveEffectiveContextWindow, computeEffectiveContextBudget, extractContextWindowFromModelEntry } from '../llm/context-window.mjs';
import { compactNativeSession } from '../agent/context-manager.mjs';
import { estimateTokens, frameTokens } from '../agent/context-budget.mjs';
import { safeErrorText } from '../llm/client.mjs';
import { inspectTieredStorageHealth, runDatabaseMaintenance } from '../db/tiered-storage.mjs';
import { exportSoulArk, verifySoulArk, importSoulArk } from '../organs/soul-ark.mjs';
import { createUpdateChecker } from './update-checker.mjs';
import {
  createUpdateRouter,
  UPDATE_PREFS_FILENAME,
  loadUpdatePrefs,
  saveUpdatePrefsAtomic,
} from '../update/dual-channel-updater.mjs';
import { createCompanionRouter } from '../companion/index.mjs';
import { handleHarnessApi } from '../harness/http.mjs';
import { handleVmHttp } from '../vm/http.mjs';
import { openDatabase, openExternalReadonly } from '../db/engine.mjs';
import { resolveMetaDbPath } from '../db/meta-path.mjs';
import { createEventLoopGuard } from '../util/event-loop-guard.mjs';
// ★★ 2026-11-12：session 能力的出口。上一轮宿主已经举手（caps 里有 session、notWired 为空），
//   而这边 createSessionDispatch 写好了却**一处调用都没有** —— 门开了、门外没路。
//   这里给它一条具体的路，判据分两半：
//     GET  /api/session → 观测面（谁能接、最近一次成败、计数），**不含任何正文**
//     POST /api/session → 派活（resolve / followup / steer / create），要 token
//   ★ create 在这个口上开着，但宿主侧本来就回 unsupported —— 不在这一层假装能造会话。
import { createSessionDispatch } from '../organs/session-dispatch.mjs';

export const RESTART_EXIT_CODE = 75;
const TOOL_OUTPUT_HTTP_MAX_BYTES = 256 * 1024;
const SENSITIVE_ARG_KEY_RE = /(?:api[_-]?key|token|secret|password|passwd|authorization|cookie|private[_-]?key|credential)/i;

function sanitizeToolArgsForHttp(value, depth = 0) {
  if (depth > 8) return '[depth-limited]';
  if (value === null || value === undefined) return value;
  if (typeof value === 'string') return redactArtifactText(value);
  if (typeof value === 'number' || typeof value === 'boolean') return value;
  if (Array.isArray(value)) return value.slice(0, 200).map((item) => sanitizeToolArgsForHttp(item, depth + 1));
  if (typeof value === 'object') {
    const out = {};
    for (const [k, v] of Object.entries(value)) {
      if (SENSITIVE_ARG_KEY_RE.test(k)) {
        out[k] = '<REDACTED>';
      } else {
        out[k] = sanitizeToolArgsForHttp(v, depth + 1);
      }
    }
    return out;
  }
  return redactArtifactText(String(value));
}

function sliceUtf8ByMaxBytes(text, maxBytes) {
  const s = String(text ?? '');
  const totalBytes = Buffer.byteLength(s, 'utf8');
  if (totalBytes <= maxBytes) {
    return { text: s, totalBytes, returnedBytes: totalBytes, truncated: false };
  }
  const buf = Buffer.from(s, 'utf8');
  let end = maxBytes;
  // 回退半截 UTF-8 多字节序列，保证输出一定是合法 UTF-8
  while (end > 0 && (buf[end] & 0xc0) === 0x80) end -= 1;
  const sliced = buf.subarray(0, end).toString('utf8');
  return {
    text: sliced,
    totalBytes,
    returnedBytes: Buffer.byteLength(sliced, 'utf8'),
    truncated: true,
  };
}

function json(res, code, obj, extraHeaders = null) {
  const body = JSON.stringify(obj);
  const headers = { 'Content-Type': 'application/json; charset=utf-8', 'Content-Length': Buffer.byteLength(body), ...(extraHeaders || {}) };
  res.writeHead(code, headers);
  if (res.__isHead) res.end();
  else res.end(body);
}

function sendBody(res, code, headers, body, isHead) {
  res.writeHead(code, headers);
  if (isHead) return res.end();
  return res.end(body);
}

const STATIC_ASSET_MIME = Object.freeze({
  '.jpg': 'image/jpeg',
  '.jpeg': 'image/jpeg',
  '.png': 'image/png',
  '.webp': 'image/webp',
  '.gif': 'image/gif',
  '.svg': 'image/svg+xml; charset=utf-8',
  '.ico': 'image/x-icon',
  '.css': 'text/css; charset=utf-8',
  '.js': 'application/javascript; charset=utf-8',
  '.woff2': 'font/woff2',
});

/**
 * 三态布尔：true / false / 其它（缺失、非布尔）→ null。
 * ★ 2026-11-15：aligned 曾经写成 `stats.aligned === true` —— 缺失被压成 false。
 *   false 在契约里是「查过了、没对齐」，缺失是「不知道」；把不知道说成没对齐就是死读数。
 */
function triStateFlag(value) {
  if (value === true) return true;
  if (value === false) return false;
  return null;
}

/** Additive, redacted ECHO status for the unauthenticated liveness endpoint. */
export function echoHealthSummary(store, unavailableReason = 'Store unavailable') {
  const unknown = { available: false, aligned: null, ok: null, searchable: null, counts: null, problemKinds: [], reason: String(unavailableReason) };
  try {
    if (!store || typeof store.echoStats !== 'function') return unknown;
    const stats = store.echoStats();
    if (!stats || stats.available !== true) {
      return Object.assign({}, unknown, { reason: 'ECHO index unavailable' });
    }
    const problems = Array.isArray(stats.problems) ? stats.problems : [];
    return {
      available: true,
      aligned: triStateFlag(stats.aligned),
      ok: stats.ok === true,
      searchable: stats.searchable === true,
      counts: {
        words: Number.isFinite(stats.words) ? stats.words : null,
        summaries: Number.isFinite(stats.summaries) ? stats.summaries : null,
        problems: problems.length
      },
      problemKinds: Array.from(new Set(problems.map((p) => p && p.kind).filter(Boolean))).sort()
    };
  } catch (_) {
    return Object.assign({}, unknown, { reason: 'ECHO stats read failed' });
  }
}

const MAX_OVERFLOW_DRAIN_BYTES = 32 * 1024 * 1024;
const OVERFLOW_DRAIN_TIMEOUT_MS = 1500;

function send413(req, res, payload) {
  if (req && !req.complete) {
    res.once('finish', () => {
      try { req.socket?.destroy(); } catch { /* ignore */ }
    });
  }
  return json(res, 413, payload, { Connection: 'close' });
}

function readBody(req, opts = {}) {
  const maxBytes = typeof opts === 'number'
    ? opts
    : (opts && Number.isFinite(Number(opts.maxBytes)) ? Number(opts.maxBytes) : 8 * 1024 * 1024);
  return new Promise((resolve, reject) => {
    const chunks = [];
    let totalBytes = 0;
    let settled = false;
    let tooLarge = false;
    let overflowErr = null;
    let drainTimer = null;

    const clearDrainTimer = () => {
      if (drainTimer) {
        clearTimeout(drainTimer);
        drainTimer = null;
      }
    };
    const fail = (err) => {
      if (settled) return;
      settled = true;
      clearDrainTimer();
      chunks.length = 0;
      reject(err);
    };
    const makeOverflowError = (bytes) => {
      const err = new Error('请求体过大');
      err.statusCode = 413;
      err.code = 'PAYLOAD_TOO_LARGE';
      err.bytes = bytes;
      err.limit = maxBytes;
      return err;
    };
    const markTooLarge = (bytes, immediate = false) => {
      if (!tooLarge) {
        tooLarge = true;
        chunks.length = 0;
        overflowErr = makeOverflowError(bytes);
      }
      if (immediate) return fail(overflowErr);
      if (!drainTimer) {
        drainTimer = setTimeout(() => fail(overflowErr), OVERFLOW_DRAIN_TIMEOUT_MS);
        drainTimer.unref?.();
      }
    };

    const clRaw = req.headers && req.headers['content-length'];
    const cl = clRaw !== undefined ? Number(clRaw) : NaN;
    if (Number.isFinite(cl) && cl > maxBytes) {
      markTooLarge(cl, cl > maxBytes + MAX_OVERFLOW_DRAIN_BYTES);
    }
    req.on('data', (c) => {
      if (settled) return;
      const buf = Buffer.isBuffer(c) ? c : Buffer.from(String(c), 'utf8');
      totalBytes += buf.length;
      if (tooLarge) {
        if (totalBytes > maxBytes + MAX_OVERFLOW_DRAIN_BYTES) {
          fail(overflowErr);
        }
        return;
      }
      if (totalBytes > maxBytes) {
        markTooLarge(totalBytes, totalBytes > maxBytes + MAX_OVERFLOW_DRAIN_BYTES);
        return;
      }
      chunks.push(buf);
    });
    req.on('end', () => {
      clearDrainTimer();
      if (settled) return;
      if (tooLarge) return fail(overflowErr);
      settled = true;
      if (totalBytes === 0) return resolve({});
      const raw = Buffer.concat(chunks, totalBytes).toString('utf8');
      chunks.length = 0;
      if (!raw) return resolve({});
      try {
        resolve(JSON.parse(raw));
      } catch {
        const err = new Error('JSON 解析失败');
        err.statusCode = 400;
        err.code = 'INVALID_JSON';
        reject(err);
      }
    });
    req.on('aborted', () => {
      if (tooLarge) return fail(overflowErr);
      const err = new Error('请求体传输被中断');
      err.statusCode = 400;
      err.code = 'REQUEST_ABORTED';
      fail(err);
    });
    req.on('error', (err) => fail(tooLarge ? overflowErr : err));
  });
}

function readRawBody(req, { maxBytes = MAX_STAGE_BYTES } = {}) {
  return new Promise((resolve, reject) => {
    const chunks = [];
    let totalBytes = 0;
    let settled = false;
    let tooLarge = false;
    let overflowErr = null;
    let drainTimer = null;

    const clearDrainTimer = () => {
      if (drainTimer) {
        clearTimeout(drainTimer);
        drainTimer = null;
      }
    };
    const fail = (err) => {
      if (settled) return;
      settled = true;
      clearDrainTimer();
      chunks.length = 0;
      reject(err);
    };
    const makeOverflowError = (bytes) => {
      const err = new Error(`上传体积超过上限（最大 ${maxBytes} 字节）`);
      err.statusCode = 413;
      err.code = 'ATTACHMENT_TOO_LARGE';
      err.bytes = bytes;
      err.limit = maxBytes;
      return err;
    };
    const markTooLarge = (bytes, immediate = false) => {
      if (!tooLarge) {
        tooLarge = true;
        chunks.length = 0;
        overflowErr = makeOverflowError(bytes);
      }
      if (immediate) return fail(overflowErr);
      if (!drainTimer) {
        drainTimer = setTimeout(() => fail(overflowErr), OVERFLOW_DRAIN_TIMEOUT_MS);
        drainTimer.unref?.();
      }
    };

    const clRaw = req.headers && req.headers['content-length'];
    const cl = clRaw !== undefined ? Number(clRaw) : NaN;
    if (Number.isFinite(cl) && cl > maxBytes) {
      markTooLarge(cl, cl > maxBytes + MAX_OVERFLOW_DRAIN_BYTES);
    }
    req.on('data', (c) => {
      if (settled) return;
      const buf = Buffer.isBuffer(c) ? c : Buffer.from(c);
      totalBytes += buf.length;
      if (tooLarge) {
        if (totalBytes > maxBytes + MAX_OVERFLOW_DRAIN_BYTES) {
          fail(overflowErr);
        }
        return;
      }
      if (totalBytes > maxBytes) {
        markTooLarge(totalBytes, totalBytes > maxBytes + MAX_OVERFLOW_DRAIN_BYTES);
        return;
      }
      chunks.push(buf);
    });
    req.on('end', () => {
      clearDrainTimer();
      if (settled) return;
      if (tooLarge) return fail(overflowErr);
      settled = true;
      resolve(totalBytes > 0 ? Buffer.concat(chunks, totalBytes) : Buffer.alloc(0));
    });
    req.on('error', (err) => fail(tooLarge ? overflowErr : err));
    req.on('aborted', () => {
      if (tooLarge) return fail(overflowErr);
      const err = new Error('请求被客户端中止');
      err.statusCode = 400;
      err.code = 'REQUEST_ABORTED';
      fail(err);
    });
  });
}

// ── 图片直传校验（POST /api/turn）：魔数核对 + 张数/单张/总量硬顶，非法一律显式 400 ──
const IMG_MAX_COUNT = 6;
const IMG_MAX_SINGLE_BYTES = 4 * 1024 * 1024;
const IMG_MAX_TOTAL_BYTES = 12 * 1024 * 1024;
const ALLOWED_IMAGE_MIMES = new Set(['image/png', 'image/jpeg', 'image/gif', 'image/webp']);

function matchesImageMagicBytes(buf, mime) {
  if (!Buffer.isBuffer(buf) || buf.length < 3) return false;
  if (mime === 'image/png') {
    return buf.length >= 8
      && buf[0] === 0x89 && buf[1] === 0x50 && buf[2] === 0x4e && buf[3] === 0x47
      && buf[4] === 0x0d && buf[5] === 0x0a && buf[6] === 0x1a && buf[7] === 0x0a;
  }
  if (mime === 'image/jpeg') {
    return buf[0] === 0xff && buf[1] === 0xd8 && buf[2] === 0xff;
  }
  if (mime === 'image/gif') {
    if (buf.length < 6) return false;
    const hdr = buf.subarray(0, 6).toString('ascii');
    return hdr === 'GIF87a' || hdr === 'GIF89a';
  }
  if (mime === 'image/webp') {
    return buf.length >= 12
      && buf.subarray(0, 4).toString('ascii') === 'RIFF'
      && buf.subarray(8, 12).toString('ascii') === 'WEBP';
  }
  return false;
}

export function parseImages(raw) {
  if (raw === undefined || raw === null) return { ok: true, images: [] };
  if (!Array.isArray(raw)) return { ok: false, error: 'images 必须是数组' };
  if (raw.length === 0) return { ok: true, images: [] };
  if (raw.length > IMG_MAX_COUNT) {
    return { ok: false, error: '单次最多附带 ' + IMG_MAX_COUNT + ' 张图片（收到 ' + raw.length + ' 张）' };
  }
  const out = [];
  let totalDecodedBytes = 0;
  for (let i = 0; i < raw.length; i++) {
    const item = raw[i];
    const tag = '第 ' + (i + 1) + ' 张图片';
    if (!item || typeof item !== 'object' || Array.isArray(item)) {
      return { ok: false, error: tag + '格式无效（必须是对象）' };
    }
    let mt = String(item.mediaType || item.media_type || item.mimeType || '').trim().toLowerCase();
    let data = String(item.data || '').trim();
    if (!data) return { ok: false, error: tag + '缺少 base64 data' };
    if (data.startsWith('data:')) {
      const m = /^data:([^;,\s]+);base64,([\s\S]+)$/i.exec(data);
      if (!m) return { ok: false, error: tag + ' data URI 格式无效（仅支持 base64）' };
      if (!mt) mt = String(m[1] || '').trim().toLowerCase();
      data = m[2];
    }
    if (!mt) mt = 'image/png';
    if (mt === 'image/jpg') mt = 'image/jpeg';
    if (!ALLOWED_IMAGE_MIMES.has(mt)) {
      return { ok: false, error: tag + '不支持的媒体类型：' + mt + '（仅支持 png/jpeg/gif/webp）' };
    }
    data = data.replace(/\s+/g, '');
    if (!data || data.length % 4 === 1 || !/^[A-Za-z0-9+/]+={0,2}$/.test(data)) {
      return { ok: false, error: tag + ' base64 编码无效' };
    }
    const approxBytes = Math.floor((data.length * 3) / 4);
    if (approxBytes > IMG_MAX_SINGLE_BYTES + 4) {
      return { ok: false, error: tag + '超过单张 4MB 解码上限' };
    }
    const buf = Buffer.from(data, 'base64');
    if (buf.length === 0) return { ok: false, error: tag + '解码内容为空' };
    if (buf.length > IMG_MAX_SINGLE_BYTES) {
      return { ok: false, error: tag + '超过单张 4MB 解码上限' };
    }
    totalDecodedBytes += buf.length;
    if (totalDecodedBytes > IMG_MAX_TOTAL_BYTES) {
      return { ok: false, error: '附带图片总解码体积超过 12MB 上限' };
    }
    if (!matchesImageMagicBytes(buf, mt)) {
      return { ok: false, error: tag + '魔数校验失败：二进制文件头与声明类型 ' + mt + ' 不匹配' };
    }
    out.push({ mediaType: mt, data });
  }
  return { ok: true, images: out };
}

// ── 自定义供应商校验 & 端点探测反 SSRF 护栏 ──
const PROVIDER_ID_RE = /^[a-z0-9][a-z0-9_-]{0,47}$/;
const FORBIDDEN_PROVIDER_KEYS = new Set(['__proto__', 'constructor', 'prototype']);
const MAX_PROVIDER_MODELS = 200;
const MAX_MODEL_ID_LEN = 160;
const FORBIDDEN_PROBE_HOSTNAMES = new Set([
  'metadata.google.internal',
  'metadata.goog',
  'metadata.azure.internal',
  'instance-data',
]);

function isValidProviderId(id) {
  return typeof id === 'string' && PROVIDER_ID_RE.test(id) && !FORBIDDEN_PROVIDER_KEYS.has(id);
}

function normalizeProviderModels(raw) {
  if (!Array.isArray(raw)) return { ok: false, error: 'models 必须是数组' };
  if (raw.length > MAX_PROVIDER_MODELS) {
    return { ok: false, error: 'models 数量超过上限（最多 ' + MAX_PROVIDER_MODELS + ' 项）' };
  }
  const models = [];
  const entries = [];
  const modelOverrides = {};
  const seen = new Set();
  for (const m of raw) {
    const parsed = normalizeModelOverrideEntry(m, { maxIdLen: MAX_MODEL_ID_LEN });
    if (!parsed) continue;
    if (parsed.error) return { ok: false, error: parsed.error };
    const id = parsed.id;
    if (!seen.has(id)) {
      seen.add(id);
      models.push(id);
      if (parsed.hasCustomOverride) {
        const cleanObj = { id };
        if (parsed.label) cleanObj.label = parsed.label;
        if (parsed.inputModalities) cleanObj.inputModalities = parsed.inputModalities;
        if (parsed.contextWindow != null) cleanObj.contextWindow = parsed.contextWindow;
        if (parsed.maxTokens != null) cleanObj.maxTokens = parsed.maxTokens;
        if (parsed.supportsReasoning !== undefined) cleanObj.supportsReasoning = parsed.supportsReasoning;
        if (parsed.reasoningEfforts !== undefined) cleanObj.reasoningEfforts = parsed.reasoningEfforts;
        if (parsed.defaultReasoningEffort) cleanObj.defaultReasoningEffort = parsed.defaultReasoningEffort;
        if (parsed.disableThinkingCompat !== undefined) cleanObj.disableThinkingCompat = parsed.disableThinkingCompat;
        entries.push(cleanObj);
        modelOverrides[id] = cleanObj;
      } else {
        entries.push(id);
      }
    } else if (parsed.hasCustomOverride) {
      const idx = models.indexOf(id);
      const prevObj = modelOverrides[id] || { id };
      const merged = { ...prevObj, ...parsed };
      delete merged.hasCustomOverride;
      modelOverrides[id] = merged;
      if (idx >= 0) entries[idx] = merged;
    }
  }
  return { ok: true, models, entries, modelOverrides };
}

function extractMappedIpv4(ip) {
  const s = String(ip || '').trim().toLowerCase();
  const dotted = /^::ffff:(\d{1,3}\.\d{1,3}\.\d{1,3}\.\d{1,3})$/.exec(s);
  if (dotted && net.isIPv4(dotted[1])) return dotted[1];
  const hex = /^::ffff:([0-9a-f]{1,4}):([0-9a-f]{1,4})$/.exec(s);
  if (hex) {
    const hi = parseInt(hex[1], 16);
    const lo = parseInt(hex[2], 16);
    return [(hi >> 8) & 255, hi & 255, (lo >> 8) & 255, lo & 255].join('.');
  }
  return null;
}

function checkProbeIpForbidden(rawIp, { port = 80, selfPort = 0 } = {}) {
  const ip = String(rawIp || '').trim().toLowerCase().replace(/^\[|\]$/g, '');
  if (!ip) return '目标主机为空';
  const mappedV4 = extractMappedIpv4(ip);
  const v4 = net.isIPv4(ip) ? ip : mappedV4;
  if (v4) {
    const parts = v4.split('.').map(Number);
    const [a, b] = parts;
    if (a === 0) return '禁止探测未指定地址（0.0.0.0/8）';
    if (a === 169 && b === 254) return '禁止探测链路本地/云元数据地址（169.254.0.0/16）';
    if (a === 100 && b >= 64 && b <= 127) return '禁止探测 CGNAT/云元数据地址（100.64.0.0/10）';
    if (a >= 224) return '禁止探测多播或保留网段';
    if (a === 127 && selfPort > 0 && port === selfPort) {
      return '禁止回环探测 AgentSoul 自身监听端口';
    }
    return null;
  }
  if (net.isIPv6(ip)) {
    const bare = ip.split('%')[0];
    if (bare === '::' || /^(?:0+:){7}0+$/.test(bare)) return '禁止探测未指定 IPv6 地址（::）';
    if (/^fe[89ab][0-9a-f]:/i.test(bare)) return '禁止探测 IPv6 链路本地地址（fe80::/10）';
    if (/^ff[0-9a-f]{2}:/i.test(bare)) return '禁止探测 IPv6 多播地址';
    if ((bare === '::1' || /^(?:0+:){7}0*1$/.test(bare)) && selfPort > 0 && port === selfPort) {
      return '禁止回环探测 AgentSoul 自身监听端口';
    }
    return null;
  }
  return null;
}

async function validateProbeBaseUrl(rawBaseUrl, { selfPort = 0 } = {}) {
  const raw = String(rawBaseUrl || '').trim();
  if (!raw) return { ok: false, error: 'Base URL 不能为空' };
  let u;
  try {
    u = new URL(raw);
  } catch {
    return { ok: false, error: 'Base URL 格式无效' };
  }
  if (u.protocol !== 'http:' && u.protocol !== 'https:') {
    return { ok: false, error: 'Base URL 只支持 http:// 或 https://' };
  }
  if (u.username || u.password) {
    return { ok: false, error: 'Base URL 不允许内嵌用户名或密码' };
  }
  if (u.search || u.hash) {
    return { ok: false, error: 'Base URL 不允许包含查询参数或锚点' };
  }
  const host = u.hostname.replace(/^\[|\]$/g, '').toLowerCase();
  if (!host) return { ok: false, error: 'Base URL 缺少主机名' };
  if (FORBIDDEN_PROBE_HOSTNAMES.has(host)) {
    return { ok: false, error: '禁止探测云元数据域名：' + host };
  }
  const effectivePort = u.port ? Number(u.port) : (u.protocol === 'https:' ? 443 : 80);
  if (!Number.isInteger(effectivePort) || effectivePort < 1 || effectivePort > 65535) {
    return { ok: false, error: 'Base URL 端口无效' };
  }
  if (host === 'localhost' || host.endsWith('.localhost')) {
    if (selfPort > 0 && effectivePort === selfPort) {
      return { ok: false, error: '禁止回环探测 AgentSoul 自身监听端口' };
    }
  } else if (net.isIP(host)) {
    const blocked = checkProbeIpForbidden(host, { port: effectivePort, selfPort });
    if (blocked) return { ok: false, error: blocked };
  } else {
    try {
      const addrs = await dns.promises.lookup(host, { all: true });
      for (const a of (Array.isArray(addrs) ? addrs : [])) {
        const blocked = checkProbeIpForbidden(a && a.address, { port: effectivePort, selfPort });
        if (blocked) return { ok: false, error: '域名解析命中受限地址：' + blocked };
      }
    } catch { /* DNS 解析失败交由后续 fetch 如实报网络不可达，不做 SSRF 放行 */ }
  }
  const cleanBaseUrl = (u.origin + u.pathname).replace(/\/+$/, '');
  return { ok: true, url: u, origin: u.origin, cleanBaseUrl };
}

function validateCustomProviderBaseUrl(rawBaseUrl) {
  const raw = String(rawBaseUrl || '').trim();
  if (!raw) return { ok: false, error: 'Base URL 不能为空' };
  let u;
  try {
    u = new URL(raw);
  } catch {
    return { ok: false, error: 'Base URL 格式无效' };
  }
  if (u.protocol !== 'http:' && u.protocol !== 'https:') {
    return { ok: false, error: 'Base URL 必须 http:// 或 https:// 开头' };
  }
  if (u.username || u.password) {
    return { ok: false, error: 'Base URL 不允许内嵌用户名或密码' };
  }
  if (u.search || u.hash) {
    return { ok: false, error: 'Base URL 不允许包含查询参数或锚点' };
  }
  return { ok: true, cleanBaseUrl: (u.origin + u.pathname).replace(/\/+$/, '') };
}

// ═══════════════════════════════════════════════════════════════════════
// 配置层 —— 参数可视化（GET /api/config）与设置面板（POST /api/config）
//
// ★ 三条不许妥协的规矩：
//   ① apiKey 绝不回显 —— 只回 hasKey。响应里任何地方都不出现它的值、长度、前缀。
//   ② 校验不过就不写盘 —— 先攒齐所有错误一次性返回，不做「边校验边写」。
//   ③ 写完必须读回来 —— 响应里的值来自磁盘重新解析，不是来自我们刚拼的那个对象。
//      「我以为我写进去了」和「它确实在磁盘上」是两件事。
// ═══════════════════════════════════════════════════════════════════════

/** config.json 的位置：跟着 appRoot()（开发目录 / exe 解压目录各自一份） */
function configFile() { return path.join(appRoot(), 'config.json'); }

/**
 * 调 SecretStore.exe 存 / 删一把秘密（1.0.2）。
 *
 * ★ 秘密**只走 stdin**：命令行会被别的进程读走（进程列表、审计日志），
 *   所以宁可多一层管道，也不让 key 出现在 argv 里。
 * ★ 失败只回状态和一句原因 —— 原因里绝不带秘密本体。
 */
/** 把供应商 ID 规范化为合法 DPAPI 槽位名（严格匹配 /^[a-z][a-z0-9_-]*$/）。 */
function normalizeDpapiProviderId(raw) {
  let s = String(raw == null ? '' : raw)
    .trim()
    .toLowerCase()
    .replace(/[^a-z0-9_-]+/g, '-')
    .replace(/-+/g, '-')
    .replace(/^-+|-+$/g, '');
  if (!s) return '';
  if (!/^[a-z]/.test(s)) s = 'p-' + s;
  s = s.slice(0, 64);
  return /^[a-z][a-z0-9_-]*$/.test(s) ? s : '';
}

function runSecretStore(argv, stdinText) {
  const exe = secretStorePath(appRoot());
  if (!fs.existsSync(exe)) return { ok: false, error: '秘密组件不存在：' + exe };
  return new Promise((resolve) => {
    try {
      const cp = require$('node:child_process').spawn(exe, argv.concat(['--root', appRoot()]), {
        windowsHide: true,
        stdio: ['pipe', 'pipe', 'pipe'],
      });
      let out = '', err = '';
      cp.stdout.on('data', (d) => { out += d; });
      cp.stderr.on('data', (d) => { err += d; });
      cp.on('error', (e) => resolve({ ok: false, error: String(e && e.message) }));
      cp.on('close', (code) => {
        if (code === 0) resolve({ ok: true, out: out });
        else resolve({ ok: false, error: (err || out || ('exit ' + code)).trim().split('\n')[0].slice(0, 200) });
      });
      if (stdinText != null) cp.stdin.end(stdinText); else cp.stdin.end();
    } catch (e) {
      resolve({ ok: false, error: String((e && e.message) || e) });
    }
  });
}

/** 环境变量覆盖 —— 与 config.mjs 里 loadConfig() 的那五处一一对应 */
const CONFIG_ENV = {
  'llm.apiKey': 'AGENT_SOUL_KEY',
  'llm.baseUrl': 'AGENT_SOUL_BASE_URL',
  'llm.model': 'AGENT_SOUL_MODEL',
  // ★ host / port / dataDir / workspace 在 config.json 里是**顶层**键，不是 server.*
  'port': 'AGENT_SOUL_PORT',
  'dataDir': 'AGENT_SOUL_DATA',
};

/**
 * 为什么这一组改了要重启。
 * ★ 不写「全部需要重启」这种糊话 —— 每条都说清是哪个对象在启动时把值拷走了。
 */
const CFG_RESTART_WHY = {
  llm: '模型配置组支持通过 LlmClient.reconfigure() 原地热重载，修改后即时生效，无需重启。',
  context: '配置只在进程启动时 load 一次 —— 文件改了，进程里那份对象不会跟着变。',
  persona: '人格层在启动时把文件读进内存，预算也是那一刻的快照。',
  events: '调度器的 tick 间隔与两条规则在启动时定下。',
  organs: 'organs.huanqi.enabled 支持实时热生效；但 stallThreshold、containmentMin、autoPatrolMinutes 与思考退化（organs.degradation.*）五项均为启动/构造期拍快照，当前无 reconfigure() 回调，修改后需重启才生效。',
  autonomy: '自主循环支持通过 Autonomy.reconfigure() 原地热重载（含开关启停、阈值、勿扰时段与每日预算），修改后即时生效，无需重启。',
  soul: '书房索引第一次用到时建好并常驻，不会自己重建。',
  server: '监听地址在 server.listen() 那一刻定死；SessionStore 也只在启动时拿一次数据目录。',
  integrations: 'DSH/MCP Hub/heartbeat地址在Core启动时装配进集成客户端；POST只写磁盘，运行中的实例不会热更新。',
  harness: 'harness.maxSteps、loopRepeatLimit、parallelReadOnlyTools 每轮动态读取配置（可热生效）；harness.bridgeSoulTools 在启动注册阶段一次性拍快照，修改后需重启生效。',
  hmm: 'hmm.enabled 动态读取配置（可热生效）；hmm.milestoneDeltaThreshold 在启动构建 tracker 时拍快照，当前无 reconfigure() 回调，修改后需重启生效。',
  update: 'update.channel 与双轨更新偏好 update-prefs.json 保持单一真相源双向同步，修改后即时生效。',
  composer: '输入框意图预测与提示词增强配置全部支持热生效，保存后即时生效，无需重启。',
};

/** 精确字段级热生效判定 —— 消除整组误报热生效，确保 GET /api/config 与 POST /api/config 口径 100% 一致。 */
const HOT_RELOAD_GROUPS = new Set(['llm', 'context', 'huanqi', 'autonomy', 'update', 'composer']);
const HOT_RELOAD_FIELD_ALLOW = new Set([
  'organs.huanqi.enabled',
  'harness.maxSteps',
  'harness.loopRepeatLimit',
  'harness.parallelReadOnlyTools',
  'hmm.enabled',
]);
const HOT_RELOAD_FIELD_DENY = new Set([
  'organs.huanqi.autoPatrolMinutes',
  'organs.huanqi.stallThreshold',
  'organs.huanqi.containmentMin',
  'organs.degradation.lowOutputTokens',
  'organs.degradation.sameTurnGrowthMin',
  'organs.degradation.watchAt',
  'organs.degradation.interveneAt',
  'organs.degradation.breakZeroStreak',
  'hmm.milestoneDeltaThreshold',
  'harness.bridgeSoulTools',
]);
function isFieldHotReloadable(fd) {
  if (!fd || !fd.key) return false;
  if (HOT_RELOAD_FIELD_DENY.has(fd.key)) return false;
  if (HOT_RELOAD_FIELD_ALLOW.has(fd.key)) return true;
  if (HOT_RELOAD_GROUPS.has(fd.group)) return true;
  return fd.restart === false;
}

/**
 * 字段表 —— 参数页和设置页都由它渲染。
 *
 * ★ 这是「界面」和「程序」的唯一对账表：一个字段在这里没登记，
 *   页面上就看不见它，POST 也改不动它（未知键会被拒）。宁可漏也不许悄悄多。
 * ★ wired:false = 配置里有、程序里没接线。★ 这种必须说出来，不能装作它有效。
 */
const CFG_GROUPS = [
  {
    id: 'llm', name: '模型接入',
    note: '一轮对话发去哪里、用哪个模型、回答多长多热。',
    fields: [
      // ★ 1.0.2：协议是新的第一栏 —— 它决定端点路径、鉴权头、默认地址三件事。
      //   这里只收两个值；客户端遇到别的值会**报错**，不会猜一个继续跑。
      { key: 'llm.protocol', label: '协议', type: 'string', restart: true,
        pattern: /^(openai|anthropic|gemini)$/i, patternMessage: '只能是 openai、anthropic 或 gemini',
        note: 'openai = POST <地址>/chat/completions；anthropic = POST <地址>/v1/messages；gemini = Google Gemini generateContent。' },
      { key: 'llm.provider', label: '供应商', type: 'string', restart: true, allowNull: true,
        note: '预设供应商 id（如 deepseek-official、openai、anthropic、gemini、openrouter、siliconflow、zhipu、dashscope、moonshot、ollama）或 config.llm.providers 里的自定义键。' },
      { key: 'llm.baseUrl', label: '接口地址', type: 'string', restart: true, allowNull: true,
        pattern: /^https?:\/\/[^\s]+$/i, patternMessage: '要是一个 http(s):// 开头的地址',
        note: '模型请求发往哪里。**留空 = 用该协议的官方默认地址**（openai → https://api.deepseek.com，anthropic → https://api.deepseek.com/anthropic）。不带 /chat/completions，也不带 /v1/messages。' },
      { key: 'llm.authStyle', label: '鉴权头风格', type: 'string', restart: true, allowNull: true,
        pattern: /^(|auto|x-api-key|bearer|both)$/i, patternMessage: '只能留空（按协议默认）或填 x-api-key / bearer / both',
        note: 'Anthropic 协议默认发 x-api-key（避免严格网关 401）；OpenAI 默认 bearer；特殊中转才需要 both。' },
      { key: 'llm.apiKey', label: 'API Key', type: 'secret', restart: true,
        note: '调用模型的凭据。★ 只显示「有没有配」，不回显内容，连长度都不给。★ 若下面配了 dpapi 引用，在这里提交会直接写进 DPAPI，config.json 里一个字都不落。' },
      { key: 'llm.apiKeyRef', label: '秘密引用', type: 'string', restart: true, allowNull: true,
        pattern: /^(env:[A-Za-z_][A-Za-z0-9_]*|dpapi:[a-z][a-z0-9_-]*)$/, patternMessage: '写成 env:变量名（字母/数字/下划线）或 dpapi:<providerId>（小写字母开头，只含小写字母、数字、- _）',
        note: 'apiKey 从哪来：env:NAME（环境变量）或 dpapi:<providerId>（安装根 runtime\\SecretStore.exe 解 DPAPI 密文）。留空 = 用上面那栏的明文 key（老配置兼容）。' },
      { key: 'llm.model', label: '模型名', type: 'string', restart: true,
        note: '请求体里的 model 字段。名字由供应商定，写错会在第一次对话时报 HTTP 400。' },
      { key: 'llm.contextWindow', label: '上下文窗口（手动覆盖）', type: 'int', min: 2048, max: 10485760, allowNull: true, unit: 'tokens', restart: false,
        note: '当前模型的有效上下文窗口（tokens）。留空 = 优先自动拉取上游上下文窗口，获取不到时按内置预设或默认 1M；填写正整数则强覆盖当前激活模型窗口。' },
      { key: 'llm.maxTokens', label: '回复上限', type: 'int', min: 1, max: 1048576, unit: 'tokens', restart: true,
        note: '单次回复最多多少 token。调太小会在半句话上截断。' },
      { key: 'llm.temperature', label: '温度', type: 'float', min: 0, max: 2, step: 0.1, restart: true,
        note: '越高越发散；0 附近最稳，超过 1.5 容易跑偏。' },
    ],
  },
  {
    id: 'context', name: '上下文与换气压缩',
    note: '组装对话上下文的预算、三档水位线、换气压缩触发阈值与尾部保留帧数（支持热生效）。',
    fields: [
      { key: 'context.maxFrames', label: '回看帧数', type: 'int', min: 1, max: 10000, unit: 'frames', restart: false,
        note: '每轮带多少条历史帧进去。索引不参与上下文组装，只做检索。' },
      { key: 'context.maxTokens', label: '历史预算上限（可选）', type: 'int', min: 2000, max: 10485760, allowNull: true, unit: 'tokens', restart: false,
        note: '留空 = 自动按「有效模型窗口 × 预算比例 − 回复上限 − 安全余量」计算；填正整数则作为历史上下文预算硬上限。' },
      { key: 'context.budgetRatio', label: '窗口预算比例', type: 'float', min: 0.4, max: 0.95, step: 0.05, restart: false,
        note: '自动按模型有效窗口计算上下文预算的比例（默认 0.90）。' },
      { key: 'context.keepTailFrames', label: '尾部强制保留帧数', type: 'int', min: 2, max: 120, unit: 'frames', restart: false,
        note: '换气压缩时强制完整保留最近 N 帧原文（统一默认 12）。' },
      { key: 'context.compactWatermarkRatio', label: '自动压缩触发水位', type: 'float', min: 0.30, max: 0.95, step: 0.02, restart: false,
        note: '上下文使用占比达到该阈值时触发自动检查点换气压缩（默认 0.72 = 72%）。' },
      { key: 'context.compactRatio', label: '单次压缩裁切比例', type: 'float', min: 0.20, max: 0.85, step: 0.05, restart: false,
        note: '每次检查点换气压缩折叠旧历史的占比（默认 0.50 = 50%）。' },
      { key: 'context.checkpoint.modelFill', label: '检查点模型提炼', type: 'bool', restart: false,
        note: '触发检查点压缩时同步调用模型提炼时间-事件轴与线索状态（25s 硬超时自动退回规则版）。' },
      { key: 'context.checkpoint.keepRelational', label: '保留陪伴/情绪事件', type: 'bool', restart: false,
        note: '开启后在检查点时间轴保留互动与情绪类事件；关闭则仅保留时间与门牌。提示：检查点会随对话发送给所用模型服务。' },
      { key: 'context.watermark.warn', label: '温和水位线 (Warn)', type: 'float', min: 0.15, max: 0.85, step: 0.05, restart: false,
        note: '上下文进入温和提醒档的占比阈值（默认 0.45 = 45%）。' },
      { key: 'context.watermark.alert', label: '警示水位线 (Alert)', type: 'float', min: 0.25, max: 0.92, step: 0.05, restart: false,
        note: '上下文进入琥珀警示档的占比阈值（默认 0.60 = 60%）。' },
      { key: 'context.watermark.emergency', label: '临界水位线 (Emergency)', type: 'float', min: 0.40, max: 0.98, step: 0.05, restart: false,
        note: '上下文进入红线临界档的占比阈值（默认 0.80 = 80%）。' },
      { key: 'context.windowTokens', label: '兜底窗口分母', type: 'int', min: 1024, max: 10485760, unit: 'tokens', restart: false,
        note: '水位百分比的兜底分母（运行期优先用当前模型的真实有效窗口）。' },
    ],
  },
  {
    id: 'persona', name: '人格层',
    note: '装哪些文件、上限多大、超了裁谁。',
    fields: [
      { key: 'persona.budget', label: '预算', type: 'int', min: 1000, max: 2000000, unit: 'bytes', restart: true,
        note: '字节上限。超了按 core 永不裁 → work → context 的顺序，从最可换的开始裁。' },
      { key: 'persona.files', label: '装载清单', type: 'files', restart: true,
        note: '每项的 path 必须真实存在；tier 决定超预算时先裁谁。' },
    ],
  },
  {
    id: 'events', name: '事件层',
    note: '每隔一会儿看一眼表，以及「静默」这条规则。',
    fields: [
      { key: 'events.intervalMs', label: '心跳间隔', type: 'int', min: 5000, max: 3600000, unit: 'ms', restart: true,
        note: '调度器多久 tick 一次。调小更灵敏，也更费 CPU。' },
      { key: 'events.silenceMs', label: '静默阈值', type: 'int', min: 60000, max: 86400000, unit: 'ms', restart: true,
        note: '会话静默多久记一条事件。实际检查间隔是它的一半。' },
      { key: 'events.session', label: '挂在哪个会话', type: 'string', allowNull: true, restart: true,
        note: '事件写进哪个会话；留空 = 不指定。' },
      { key: 'events.reply.tailFrames', label: '回复读取尾帧数', type: 'int', min: 50, max: 20000, unit: 'frames', restart: true,
        note: '事件回复读取器从 bridge 每次只拉最近 N 帧（默认 1000），避免拉取 8000 帧导致整文件解压卡顿。' },
    ],
  },
  {
    id: 'organs', name: '器官 · 换气与退化守门',
    note: '换气总开关支持实时热生效；空转/复读/巡航阈值与思考退化五项为启动快照（修改后需重启生效）。',
    fields: [
      { key: 'organs.huanqi.enabled', label: '启用换气器官总开关', type: 'bool', restart: false,
        note: '总控换气空转检测、流式复读过程守卫与后台自动巡航（默认开启，热生效）。' },
      { key: 'organs.huanqi.stallThreshold', label: '连续空转阈值', type: 'int', min: 1, max: 50, unit: 'times', restart: true,
        note: '连续几次没产出就中断这一回合。启动时构造快照，修改后需重启生效。' },
      { key: 'organs.huanqi.containmentMin', label: '复读包含度阈值', type: 'float', min: 0.50, max: 0.99, step: 0.02, restart: true,
        note: '推理复读判定包含度下限（默认 0.85），越低越敏感。启动时构造快照，修改后需重启生效。' },
      { key: 'organs.huanqi.autoPatrolMinutes', label: '后台换气巡航周期', type: 'int', min: 5, max: 1440, unit: 'minutes', restart: true,
        note: '后台自动扫描活跃会话并按红线干预的周期（默认 30 分钟）。启动时建立定时器，修改后需重启生效。' },
      { key: 'organs.degradation.lowOutputTokens', label: '低产出阈值', type: 'int', min: 0, max: 100000, unit: 'tokens', restart: true,
        note: '一轮的 outputTokens ≤ 它就算「低产出」。启动时拍快照，修改后需重启生效。' },
      { key: 'organs.degradation.sameTurnGrowthMin', label: '同轮膨胀阈值', type: 'int', min: 0, max: 10000000, unit: 'tokens', restart: true,
        note: '同一轮里上下文净增长 ≥ 它、且该轮累计产出为 0，才判「在往里塞东西」。启动时拍快照，修改后需重启生效。' },
      { key: 'organs.degradation.watchAt', label: '观察档分数', type: 'int', min: 1, max: 100, unit: '分', restart: true,
        note: '证据权重加起来到几分进 watch（黄）。启动时拍快照，修改后需重启生效。' },
      { key: 'organs.degradation.interveneAt', label: '干预档分数', type: 'int', min: 1, max: 100, unit: '分', restart: true,
        note: '到几分进 intervene（红），必须严格大于观察档分数。启动时拍快照，修改后需重启生效。' },
      { key: 'organs.degradation.breakZeroStreak', label: '连续零产出熔断次数', type: 'int', min: 1, max: 20, unit: 'times', restart: true,
        note: '连续多少轮零有效产出触发退化熔断（默认 3）。启动时拍快照，修改后需重启生效。' },
    ],
  },
  {
    id: 'huanqi', name: '换气过程守卫',
    note: '流式推理过程中的复读环实时掐断守卫（支持热生效）。',
    fields: [
      { key: 'huanqi.processGuard', label: '启用流式复读实时熔断', type: 'bool', restart: false,
        note: '模型在 reasoning 流中陷入死循环复读时即时掐断并自动隔离（默认开启）。' },
    ],
  },
  {
    id: 'autonomy', name: '自主',
    note: '人不在了，它自己动。★ 默认关着 —— 打开是一个明确的决定（支持热生效）。',
    fields: [
      { key: 'autonomy.enabled', label: '总开关', type: 'bool', restart: false,
        note: '关着时连手动触发也不许绕过 —— 这是老版立下的规矩，不因这次改界面而松。' },
      { key: 'autonomy.idleThresholdMinutes', label: '静默多久算人不在', type: 'int', min: 1, max: 1440, unit: 'minutes', restart: false,
        note: '宿主按 session 上报的最后活动距今多久算「人不在」。★ 拿不到宿主上报 = UNKNOWN = 不动（不再拿本机会话文件的 mtime 顶）。' },
      { key: 'autonomy.warmupMinutes', label: '启动预热观察期', type: 'int', min: 0, max: 120, unit: 'minutes', restart: false,
        note: '进程刚启动后额外等待多少分钟再允许首次自主行动（默认 5 分钟）。' },
      { key: 'autonomy.maxRunsPerDay', label: '每日预算', type: 'int', min: 0, max: 1000, unit: 'runs', restart: false,
        note: '一天最多自己动几次。这是上限，不是目标。' },
      { key: 'autonomy.quietHours', label: '安静时段', type: 'hours', allowNull: true, restart: false,
        note: '这两个整点之间不动，例如 [2, 7]；留空 = 不设。' },
      // ★★ 2026-11-10 D 切片：字段名从 session 改成 targetSession，语义也换了 ——
      //   旧值**不自动迁移**（旧语义是「没有就新建 autonomy 容器」，那从来不是谁指定的目标）。
      // ★★★ 2026-11-11 语义修正（开发者：「自主默认下发 lead，lead 会话 id 会随交接变化，
      //   所以默认动态匹配」）：D 切片把「留空」读成了「不下发」，那是**把能力收窄**了。
      { key: 'autonomy.targetSession', label: '自主下发给哪个会话', type: 'string', allowNull: true, restart: false,
        note: '★ 留空 = 跟随《墨》当前 lead（动态）；显式填写 = 固定覆盖（不请求心跳）；无法解析（心跳不可用 / 没主导 / 缺 id / 歧义）= 不下发。'
          + '绝不新建 autonomy 容器。填的话要填宿主回执里会回的那个会话 id（DSH 的 agent.id，通常带 session- 前缀，要逐字一致）。' },
      { key: 'autonomy.pushToHost', label: '推给宿主', type: 'bool', restart: false,
        note: '关 = 连宿主都不投（现在也没有「自己跑」这条退路）。这是一个明确决定，不是故障。' },
      { key: 'autonomy.hostMutationPolicy', label: '跨宿主安全边界', type: 'string', restart: false,
        pattern: /^read-only-proposal$/, patternMessage: '安全红线已锁定为 read-only-proposal（禁止无人值守修改或重启外部宿主）',
        note: '硬安全边界：仅允许只读诊断与生成人工审批补丁提案，禁止无人值守自动改动外部宿主代码或重启外部宿主。' },
    ],
  },
  {
    id: 'aurabot', name: '内置 Aurabot Native',
    note: '完整内置的 QQ / OneBot 社交子系统。关闭不影响核心记忆、换气与多宿主服务。',
    fields: [
      { key: 'aurabot.enabled', label: '启用内置 Aurabot', type: 'bool', restart: true,
        note: '默认开启（true）；设为 false 可关闭内置 Aurabot，且自动解除事件层投递拦截。' },
      { key: 'aurabot.runtime', label: '运行模式', type: 'string', restart: true,
        pattern: /^(rust|native|bridge)$/i, patternMessage: '只能是 rust、native 或 bridge',
        note: 'rust = Pure-Rust 微内核内置引擎（唯一推荐运行时）。' },
      { key: 'aurabot.engine', label: 'AuraBot 引擎实现', type: 'string', restart: true,
        pattern: /^(auto|rust)$/i, patternMessage: '只能是 auto 或 rust',
        note: 'rust / auto = 统一使用 Rust 微内核内置 Pure-Rust AuraBot 引擎。' },
    ],
  },
  {
    id: 'soul', name: '书房',
    note: '扫哪儿、多久重扫一次。',
    fields: [
      { key: 'soul.root', label: '书房根目录', type: 'path', pathKind: 'dir', allowNull: true, restart: true,
        note: '扫它来算「书房 N 文件」。★ 留空 = 不配书房，器官卡就显示「未配置」—— 不替用户指一个别人的目录。' },
      { key: 'soul.ttl', label: '索引缓存窗口', type: 'int', min: 0, max: 600000, unit: 'ms', restart: true,
        note: '这么多毫秒内不重扫。调小更实时，代价是每次都要全量 walk。' },
    ],
  },
  {
    id: 'server', name: '服务',
    note: '监听在哪、库放在哪。★ 这一组改错会让下次启动起不来。',
    // ★★ 这四个键在 config.json 里是**顶层**的（host / port / dataDir / workspace），
    //    不是 server.* —— loadConfig() 读的就是顶层。第一版我按分组名加了 server. 前缀，
    //    结果 GET 全部显示「未设置」；POST 更糟：会往一个 loadConfig 根本不看的嵌套键里写，
    //    界面报「已写入、读回一致」，程序毫无变化。页面上显示的名字必须是文件里的名字。
    fields: [
      { key: 'host', label: '监听地址', type: 'string', restart: true,
        pattern: /^\S+$/, patternMessage: '不能有空格',
        note: '127.0.0.1 = 只有本机能连；0.0.0.0 = 局域网可达（自己判断该不该）。' },
      { key: 'port', label: '端口', type: 'int', min: 1, max: 65535, unit: 'port', restart: true,
        note: 'GUI 与 MCP 共用这一个端口。★ 环境变量 AGENT_SOUL_PORT 会盖过这里。' },
      { key: 'dataDir', label: '数据目录', type: 'path', pathKind: 'dir', restart: true,
        note: '会话与状态文件放哪。换了等于换一个库 —— 旧数据不会跟过去。' },
      { key: 'workspace', label: '工作区', type: 'path', pathKind: 'dir', allowNull: true, restart: true,
        note: '工具读写的工作区。留空 = 程序根目录。' },
    ],
  },
  {
    id: 'integrations', name: '集成（DSH 侧只读）',
    note: '概览页要读的两条 DSH 接口。★ 面板这一侧按显式配置显示（不配 = UNCONFIGURED，不猜端口）；'
      + '★ 自主/清理的**动态目标**另有一条自动发现的路（读最新 DSH 启动日志拿 origin，见 docs/DSH地址自动发现.md）。',
    fields: [
      { key: 'integrations.dshBaseUrl', label: 'DSH 地址', type: 'string', restart: true, allowNull: true,
        pattern: /^https?:\/\/[^\s]+$/i, patternMessage: '要是一个 http(s):// 开头的地址（只填 origin，不带路径）',
        note: '宿主 DSH 的 webServer origin，例如 http://127.0.0.1:<端口>。MCP Hub 与心跳都从这里派生（各加一条固定路径）。★ 留空 = 不配：概览上写 UNCONFIGURED，不去试任何端口。' },
      { key: 'integrations.mcpHubUrl', label: 'MCP Hub 覆盖', type: 'string', restart: true, allowNull: true,
        pattern: /^https?:\/\/[^\s]+$/i, patternMessage: '要是一个 http(s):// 开头的地址',
        note: '只想单独指 MCP Hub 时填 origin（会拼上 /mcp-hub/servers）。留空 = 用上面的 DSH 地址。' },
      { key: 'integrations.heartbeatUrl', label: '心跳覆盖', type: 'string', restart: true, allowNull: true,
        pattern: /^https?:\/\/[^\s]+$/i, patternMessage: '要是一个 http(s):// 开头的地址',
        note: '只想单独指心跳时填整条 URL（例如 …/heartbeat/auto）。留空 = <DSH 地址>/heartbeat/auto。' },
      { key: 'integrations.dshLogDir', label: 'DSH 启动日志目录', type: 'path', pathKind: 'dir', restart: true, allowNull: true,
        note: '心跳地址**自动发现**用：读这里最新的 server-*.out.log，只取 http://127.0.0.1:<port> 这个 origin（查询串/token 当场丢弃）。留空 = <DSH_HOME>/guard/logs（本机 = <DshHome>/home/guard/logs）。' },
      { key: 'integrations.dshOriginFile', label: '心跳 origin 文件', type: 'path', pathKind: 'file', restart: true, allowNull: true,
        note: '心跳插件启动时写下的 dsh-origin.txt（内容就是它自己的 origin）。留空 = 开发机默认路径（文件存在才用，分发版不用）。' },
      { key: 'integrations.timeoutMs', label: '只读超时', type: 'int', min: 200, max: 15000, unit: 'ms', restart: true,
        note: '单次请求最多等多久。超时就按 read-fail 处理（面板写读不到），不拖住整页。' },
      { key: 'integrations.staleMs', label: '过期窗', type: 'int', min: 1000, max: 600000, unit: 'ms', restart: true,
        note: '上次读到的值最多还能顶多久；过了这个窗口就退回 unavailable / unreachable —— 不拿旧数冒充实况。' },
    ],
  },
  {
    id: 'harness', name: '原生 Harness 引擎',
    note: '内置完全体 AgentLoop 的默认步数上限、死循环守卫、只读并发与灵魂全工具桥接。',
    fields: [
      { key: 'harness.maxSteps', label: '单回合步数上限', type: 'int', min: 0, max: 500, unit: 'steps', restart: false,
        note: '默认 120 步；填 0 进入无限续航模式（内置 500 步防失控兜底）。对话页支持单回合实时切换。' },
      { key: 'harness.loopRepeatLimit', label: '死循环提醒阈值', type: 'int', min: 0, max: 50, unit: 'times', restart: false,
        note: '连续多次以完全相同的工具与参数调用且无新进展时先提醒换策略，再持续 2 次安全熔断；0 表示关闭。' },
      { key: 'harness.parallelReadOnlyTools', label: '只读工具并发批处理', type: 'bool', restart: false,
        note: '同轮多个纯只读工具调用并行执行并严格按原顺序落帧，含写工具时自动保持串行。' },
      { key: 'harness.bridgeSoulTools', label: '桥接全部灵魂工具', type: 'bool', restart: true,
        note: '启动注册阶段将全部 AgentSoul v4 MCP 工具、多会话编排工具与热重载插件工具接入内置 Harness（需重启生效）。' },
    ],
  },
  {
    id: 'update', name: '双轨自更新',
    note: '控制版本更新通道（稳定版 ASstable / 预览版 v4main），修改后即时生效。',
    fields: [
      { key: 'update.channel', label: '更新通道', type: 'string', restart: false,
        pattern: /^(stable|preview)$/i, patternMessage: '只能是 stable 或 preview',
        note: 'stable = ASstable 稳定正式版；preview = v4main 预览版。' },
    ],
  },
  {
    id: 'ledger', name: '《墨》主动记忆账本',
    note: 'SQLite mo_ledger 权威主动记忆账本开关与只读策略。',
    fields: [
      { key: 'ledger.readonly', label: '账本只读模式', type: 'bool', restart: true,
        note: '设为 true 时仅允许只读查询，禁止追加《墨》记录。' },
      { key: 'ledger.enabled', label: '启用 SQLite《墨》主动记忆', type: 'bool', restart: true,
        note: '开启后启用 SQLite mo_ledger 权威主动记忆账本（默认 true）。' },
      { key: 'ledger.backend', label: '账本后端', type: 'string', restart: true, wired: false,
        fixedValue: 'sqlite',
        note: '账本写入 SQLite 的 mo_ledger。旧档案仍可读取，不可切回 JSONL 写入。' },
    ],
  },
  {
    id: 'echoLive', name: 'ECHO 实时增量与索引同步',
    note: '控制 ECHO 增量派生、自动索引同步周期与图记忆主动脉冲阈值。',
    fields: [
      { key: 'echoLive.enabled', label: '启用 ECHO 实时增量', type: 'bool', restart: true,
        note: '从原始会话日志增量派生 echo_words / echo_summaries（默认关闭，需配置源目录）。' },
      { key: 'echoLive.intervalSec', label: 'ECHO 增量同步周期', type: 'int', min: 30, max: 3600, unit: 'seconds', restart: true,
        note: '默认 120 秒一轮。' },
      { key: 'index.autoSync', label: '自动索引同步', type: 'bool', restart: true,
        note: '是否定期增量刷新 ECHO 索引库（默认开启）。' },
      { key: 'index.intervalMin', label: '索引同步间隔', type: 'int', min: 1, max: 1440, unit: 'minutes', restart: true,
        note: '自动索引同步的间隔分钟数（默认 10 分钟）。' },
    ],
  },
  {
    id: 'hmm', name: 'HMM 主动记忆脉冲',
    note: 'hmm.enabled 动态热生效；milestoneDeltaThreshold 为启动快照（修改后需重启生效）。',
    fields: [
      { key: 'hmm.enabled', label: '启用 HMM 主动脉冲', type: 'bool', restart: false,
        note: '开启后在对话与灵境中计算图记忆关联脉冲（默认开启，热生效）。' },
      { key: 'hmm.milestoneDeltaThreshold', label: '里程碑跃迁阈值', type: 'float', min: 0.05, max: 0.90, step: 0.02, restart: true,
        note: '主题概率变化超过该阈值时记为认知里程碑并可触发主动提示（默认 0.22）。启动时构建 tracker 拍快照，修改后需重启生效。' },
    ],
  },
  {
    id: 'composer', name: '输入框智能辅助 (Beta)',
    note: '控制对话输入框的意图预测与提示词一键增强开关、模型选择与空闲延迟（全部支持热生效）。',
    fields: [
      { key: 'composer.intentPredict.enabled', label: '启用输入框意图预测 (Beta)', type: 'bool', restart: false,
        note: '输入框为空且停止操作一小段时间后，结合会话上下文预测下一句续写建议并灰字提示（按 Tab 采纳）。默认开启。' },
      { key: 'composer.intentPredict.provider', label: '意图预测供应商', type: 'string', allowNull: true, restart: false,
        note: '留空 = 跟随当前生效供应商；可指定独立轻量模型供应商。' },
      { key: 'composer.intentPredict.model', label: '意图预测模型', type: 'string', allowNull: true, restart: false,
        note: '留空 = 跟随当前生效模型；支持 modelId 或 provider/modelId 格式。' },
      { key: 'composer.intentPredict.idleDelayMs', label: '意图预测空闲延迟', type: 'int', min: 200, max: 5000, unit: 'ms', restart: false,
        note: '输入框为空且空闲多少毫秒后发起预测请求（默认 650ms，范围 200..5000）。' },
      { key: 'composer.promptEnhance.enabled', label: '启用输入框提示词增强 (Beta)', type: 'bool', restart: false,
        note: '开启后可用模型增强草稿。关闭时仍可用本机万我智库整理草稿，Alt+Shift+E 跟随此开关。' },
      { key: 'composer.promptEnhance.provider', label: '提示词增强供应商', type: 'string', allowNull: true, restart: false,
        note: '留空 = 跟随当前生效供应商；可指定独立模型供应商。' },
      { key: 'composer.promptEnhance.model', label: '提示词增强模型', type: 'string', allowNull: true, restart: false,
        note: '留空 = 跟随当前生效模型；支持 modelId 或 provider/modelId 格式。' },
    ],
  },
];

const CFG_FIELD_INDEX = (() => {
  const m = new Map();
  for (const g of CFG_GROUPS) for (const fd of g.fields) m.set(fd.key, Object.assign({ group: g.id }, fd));
  return m;
})();

const sha256hex = (s) => crypto.createHash('sha256').update(s, 'utf8').digest('hex');

function getIn(obj, key) {
  let o = obj;
  for (const k of String(key).split('.')) {
    if (o === null || typeof o !== 'object') return undefined;
    o = o[k];
  }
  return o;
}

function setIn(obj, key, val) {
  const ks = String(key).split('.');
  let o = obj;
  for (let i = 0; i < ks.length - 1; i++) {
    if (!o[ks[i]] || typeof o[ks[i]] !== 'object') o[ks[i]] = {};
    o = o[ks[i]];
  }
  o[ks[ks.length - 1]] = val;
  return obj;
}

/** 路径比较要归一化 —— 同一个目录写成 D:/x 和 D:\\x，不该算「改过」 */
function normPathValue(p) {
  if (typeof p !== 'string' || !p) return '';
  try { return path.resolve(resolvePath(p)).replace(/\\/g, '/').toLowerCase(); } catch { return p; }
}

function sameValue(a, b, type) {
  if (type === 'path') return normPathValue(a) === normPathValue(b);
  const A = a === undefined ? null : a;
  const B = b === undefined ? null : b;
  return JSON.stringify(A) === JSON.stringify(B);
}

function fmtDuration(ms) {
  const n = Number(ms);
  if (!Number.isFinite(n)) return String(ms);
  if (n < 1000) return n + ' ms';
  if (n < 60000) return (n / 1000).toFixed(n % 1000 ? 1 : 0) + ' 秒';
  if (n < 3600000) return (n / 60000).toFixed(n % 60000 ? 1 : 0) + ' 分钟';
  return (n / 3600000).toFixed(n % 3600000 ? 1 : 0) + ' 小时';
}

/** 人类可读的值。服务端统一算好，两个页面就不会各写一套格式。 */
function displayOf(fd, v) {
  if (v === undefined || v === null) return '未设置';
  if (fd.type === 'bool') return v ? '开' : '关';
  if (fd.type === 'int' || fd.type === 'float') {
    const n = Number(v);
    if (fd.unit === 'ms') return n.toLocaleString('en-US') + ' ms · ' + fmtDuration(n);
    if (fd.unit === 'bytes') return n.toLocaleString('en-US') + ' B';
    return n.toLocaleString('en-US');
  }
  if (fd.type === 'hours') {
    return Array.isArray(v) && v.length === 2 ? v[0] + ' – ' + v[1] + ' 点' : String(v);
  }
  if (fd.type === 'strings') return Array.isArray(v) && v.length ? v.join('、') : '（空）';
  if (fd.type === 'files') return Array.isArray(v) ? v.length + ' 个文件' : String(v);
  return String(v);
}

/**
 * 敏感字段的唯一判据（1.0.4 · 独立验收 F-1）。
 *   secret    —— 秘密本体（llm.apiKey 等），只允许说「已配置 / 未配置」；
 *   apiKeyRef —— 秘密引用那一栏，只允许给白名单描述（合法引用 / unknown / invalid / (空)）。
 * ★ 判据只写在这一处。以前它散在两个 if 里，于是新增一个展示点就又漏一次。
 */
function isSensitiveField(fd) {
  return Boolean(fd) && (fd.type === 'secret' || fd.key === 'llm.apiKeyRef');
}

/**
 * **展示**敏感值的唯一出口（1.0.4 · F-1）。
 * @param {object} fd  字段描述（可以是 {}, 缺失的登记项就当普通字段）
 * @param {*} v        磁盘上 / 生效里的原值
 * @returns {string}   敏感字段永远只可能是：'已配置' / '未配置' / '(空)' / 合法引用原文 / 'unknown' / 'invalid'
 *
 * ★ 为什么必须是「展示函数」这一层，而不是某一个响应字段：
 *   1.0.3 只堵了 GET 的 value/fileValue/keyRef/refError，POST /api/config 的
 *   changed / restartRequired 还在用 displayOf(fd, prev) 原样拼旧值 —— 于是
 *   「用户把误填的 Key 改成合法引用」这个**修复动作本身**，把旧原值回显了两次，
 *   再被 settings.html 渲染成「…：<旧原值> → dpapi:…」。那正是 P2-1 要堵的东西。
 *   把判据放在这里，任何人以后再新增一个展示点，只要用 safeDisplayOf 就自动是安全的。
 */
function safeDisplayOf(fd, v) {
  const f = fd || {};
  if (f.type === 'secret') return (v === undefined || v === null || v === '') ? '未配置' : '已配置';
  if (f.key === 'llm.apiKeyRef') return describeApiKeyRef(v).display;
  return displayOf(f, v);
}

/** 读磁盘上的 config.json（不抛 —— 坏了也把错误带回去给页面看） */
function readConfigFile() {
  const file = configFile();
  if (!fs.existsSync(file)) {
    return { file, exists: false, data: {}, text: '', bytes: 0, sha256: null, mtime: null, error: null };
  }
  try {
    const text = fs.readFileSync(file, 'utf8');
    const data = JSON.parse(text);
    const st = fs.statSync(file);
    return {
      file, exists: true, data, text,
      bytes: Buffer.byteLength(text),
      sha256: sha256hex(text).slice(0, 16),
      mtime: st.mtime.toISOString(),
      error: null,
    };
  } catch (e) {
    return { file, exists: true, data: null, text: '', bytes: 0, sha256: null, mtime: null,
      error: 'config.json 读不出来：' + String((e && e.message) || e) };
  }
}

/** 生效配置（含环境变量覆盖与路径解析）—— 与程序启动时用的是同一个函数 */
function loadEffective() {
  try { return { cfg: loadConfig(configFile()), error: null }; }
  catch (e) { return { cfg: null, error: String((e && e.message) || e) }; }
}

function describeField(fd, fileData, eff) {
  const hotReload = isFieldHotReloadable(fd);
  const needsRestart = !hotReload;
  const out = {
    key: fd.key, label: fd.label, type: fd.type, note: fd.note, description: fd.note,
    restart: needsRestart,
    hotReload,
    restartWhy: CFG_RESTART_WHY[fd.group] || '',
    wired: fd.wired !== false,
    envVar: CONFIG_ENV[fd.key] || null,
    // 给设置页用的控件元信息 —— 服务端说清约束，前端就不用自己记一套范围
    min: fd.min == null ? null : fd.min,
    max: fd.max == null ? null : fd.max,
    step: fd.step == null ? null : fd.step,
    unit: fd.unit || null,
    allowNull: fd.allowNull === true,
    pathKind: fd.pathKind || null,
  };

  // ★ 凭据：只给布尔值。value / fileValue / source / changed 一律不写进响应。
  //   ★ 1.0.3（独立验收 P2-1）：**响应里没有 value 字段**（连 null 都没有）。
  if (fd.type === 'secret') {
    const raw = eff ? getIn(eff, fd.key) : undefined;
    out.hasKey = typeof raw === 'string' && raw.length > 0;
    // ★ 1.0.2：告诉界面「这把 key 从哪来的」以及「引用为什么没解出来」。
    // ★ 1.0.3：keyRef 是用户可以手改的 config.json 里的**不可信输入** ——
    //   只回白名单内的合法引用；其余只给 'invalid' / 'unknown'，绝不原样回显。
    const refDesc = describeApiKeyRef(eff && eff.llm && eff.llm.apiKeyRef);
    out.keySource = (eff && eff.llm && eff.llm.apiKeySource) || 'none';
    out.keyRef = refDesc.display;
    out.keyRefKind = refDesc.kind;
    out.keyRefValid = refDesc.valid;
    out.refError = (eff && eff.llm && eff.llm.apiKeyRefError) || null;
    out.display = out.hasKey ? '已配置' : '未配置';
    out.defaultDisplay = '未配置';
    out.fileValue = null;
    return out;
  }

  const value = fd.fixedValue ?? (eff ? getIn(eff, fd.key) : undefined);
  // On the legacy wire, restart means non-hot-reloadable. Read-only
  // descriptions cannot be applied, regardless of a Core restart.
  if(fd.wired===false)Object.assign(out,{readOnly:true,restart:true,hotReload:false,
    restartWhy:'只读信息。重启也不会切换实际写入位置。'});
  const fileValue = fileData ? getIn(fileData, fd.key) : undefined;
  const def = getIn(DEFAULTS, fd.key);
  const envVar = CONFIG_ENV[fd.key];
  const envSet = Boolean(envVar && process.env[envVar] !== undefined && process.env[envVar] !== '');

  out.value = value === undefined ? null : value;
  out.fileValue = fileValue === undefined ? null : fileValue;
  out.hasFileValue = fileValue !== undefined;
  out.defaultValue = def === undefined ? null : def;
  out.source = fd.wired===false ? 'fixed' : envSet ? 'env' : (fileValue !== undefined ? 'file' : 'default');
  out.changed = fileValue !== undefined && !sameValue(fileValue, def, fd.type);
  // ★ 1.0.4（F-1）：一律走 safeDisplayOf —— 这里虽然只剩 apiKeyRef 一种敏感字段
  //   （secret 在上面已经 return 了），但口径必须和 POST 回执、页面元信息是同一个。
  out.display = safeDisplayOf(fd, value);
  out.defaultDisplay = safeDisplayOf(fd, def);

  // ★ 1.0.3（独立验收 P2-1 的第三个出口）：llm.apiKeyRef 本身也是一栏**普通字符串**，
  //   旧实现把 config.json 里的原值直接放进 value / fileValue 回显 —— secret 字段的
  //   防护被从旁边绕过去了。这里把它降级成「白名单描述」：
  //   合法引用原样（dpapi:deepseek-official 与 1.0.2 完全兼容），其余只有 invalid / unknown。
  //   value 与 fileValue 用同一个安全值 —— 界面上的输入框不会替用户"记住"原始内容。
  if (fd.key === 'llm.apiKeyRef') {
    const rawRef = fileValue !== undefined ? fileValue : value;
    const rd = describeApiKeyRef(rawRef);
    const safe = rd.kind === 'empty' ? null : rd.display;
    out.value = safe;
    out.fileValue = safe;
    out.display = rd.kind === 'empty' ? '(空)' : rd.display;
    out.defaultDisplay = '(空)';
    out.refKind = rd.kind;
    out.refValid = rd.valid;
    return out;
  }

  if (fd.type === 'path' && typeof value === 'string') {
    const abs = path.resolve(resolvePath(value));
    out.resolved = abs;
    try { out.pathType = fs.statSync(abs).isDirectory() ? 'dir' : 'file'; out.exists = true; }
    catch { out.pathType = null; out.exists = false; }
  }
  if (fd.type === 'files' && Array.isArray(value)) {
    out.items = value.map((it) => {
      const p = it && typeof it === 'object' ? String(it.path || '') : String(it || '');
      const abs = p ? path.resolve(resolvePath(p)) : '';
      let ok = false;
      try { ok = fs.statSync(abs).isFile(); } catch { ok = false; }
      return { path: p, name: (it && it.name) || path.basename(abs || p), tier: (it && it.tier) || 'context', exists: ok };
    });
  }
  return out;
}

/** 一次完整的「当前状态」快照 —— GET 与 POST 的成功响应共用它 */
function buildConfigView() {
  const f = readConfigFile();
  const eff = loadEffective();
  const groups = [];
  for (const g of CFG_GROUPS) {
    const fields = g.fields.map((fd) => describeField(Object.assign({ group: g.id }, fd), f.data, eff.cfg));
    groups.push({ id: g.id, name: g.name, note: g.note, restartWhy: CFG_RESTART_WHY[g.id] || '', fields });
  }
  const all = [];
  for (const g of groups) for (const x of g.fields) all.push(x);
  return {
    ok: !f.error && !eff.error,
    at: new Date().toISOString(),
    file: f.file,
    exists: f.exists,
    sha256: f.sha256,
    bytes: f.bytes,
    mtime: f.mtime,
    fileError: f.error,
    configError: eff.error,
    groups,
    stats: {
      total: all.length,
      changed: all.filter((x) => x.changed).length,
      env: all.filter((x) => x.source === 'env').length,
      restart: all.filter((x) => x.restart && !x.readOnly && x.wired !== false).length,
      unwired: all.filter((x) => x.wired === false).length,
    },
  };
}

/** 单个字段的校验。返回错误句子数组（空 = 通过）。 */
function validateField(fd, v) {
  const errs = [];
  if (v === null) {
    if (!fd.allowNull) errs.push(fd.label + ' 不能为空');
    return errs;
  }
  switch (fd.type) {
    case 'bool':
      if (typeof v !== 'boolean') errs.push(fd.label + ' 只能是开或关');
      break;
    case 'int':
      if (typeof v !== 'number' || !Number.isInteger(v)) errs.push(fd.label + ' 必须是整数');
      else if (fd.min != null && v < fd.min) errs.push(fd.label + ' 不能小于 ' + fd.min);
      else if (fd.max != null && v > fd.max) errs.push(fd.label + ' 不能大于 ' + fd.max);
      break;
    case 'float':
      if (typeof v !== 'number' || !Number.isFinite(v)) errs.push(fd.label + ' 必须是数字');
      else if (fd.min != null && v < fd.min) errs.push(fd.label + ' 不能小于 ' + fd.min);
      else if (fd.max != null && v > fd.max) errs.push(fd.label + ' 不能大于 ' + fd.max);
      break;
    case 'string': {
      if (typeof v !== 'string') { errs.push(fd.label + ' 必须是文本'); break; }
      const s = v.trim();
      if (!s && !fd.allowNull) errs.push(fd.label + ' 不能是空白');
      else if (s.length > 2000) errs.push(fd.label + ' 太长（最多 2000 字符）');
      else if (s && fd.pattern && !fd.pattern.test(s)) errs.push(fd.patternMessage || (fd.label + ' 格式不对'));
      break;
    }
    case 'path': {
      if (typeof v !== 'string' || !v.trim()) { errs.push(fd.label + ' 不能是空路径'); break; }
      const abs = path.resolve(resolvePath(v.trim()));
      let st = null;
      try { st = fs.statSync(abs); } catch { st = null; }
      if (!st) errs.push(fd.label + ' 指向的路径不存在：' + abs);
      else if (fd.pathKind === 'dir' && !st.isDirectory()) errs.push(fd.label + ' 不是目录：' + abs);
      else if (fd.pathKind === 'file' && !st.isFile()) errs.push(fd.label + ' 不是文件：' + abs);
      break;
    }
    case 'strings': {
      if (!Array.isArray(v)) { errs.push(fd.label + ' 要是字符串数组'); break; }
      if (v.some((x) => typeof x !== 'string' || !x.trim())) errs.push(fd.label + ' 里有空项');
      if (v.length > 200) errs.push(fd.label + ' 最多 200 项');
      break;
    }
    case 'hours': {
      if (!Array.isArray(v) || v.length !== 2) { errs.push(fd.label + ' 要两个整点，例如 [2, 7]'); break; }
      if (!v.every((h) => typeof h === 'number' && Number.isInteger(h) && h >= 0 && h <= 23)) {
        errs.push(fd.label + ' 的小时要在 0..23 之间');
      }
      break;
    }
    case 'files': {
      if (!Array.isArray(v)) { errs.push(fd.label + ' 要是数组'); break; }
      v.forEach((it, i) => {
        const at = '第 ' + (i + 1) + ' 项';
        if (!it || typeof it !== 'object') { errs.push(at + ' 格式不对'); return; }
        if (typeof it.path !== 'string' || !it.path.trim()) { errs.push(at + ' path 不能为空'); return; }
        if (['core', 'work', 'context'].indexOf(it.tier) < 0) { errs.push(at + ' 的 tier 只能是 core / work / context'); }
        const abs = path.resolve(resolvePath(it.path.trim()));
        let ok = false;
        try { ok = fs.statSync(abs).isFile(); } catch { ok = false; }
        if (!ok) errs.push(at + ' 的文件不存在：' + abs);
      });
      break;
    }
    default:
      break;
  }
  return errs;
}

/** 把提交上来的值收拾成要落盘的形状 */
function normalizeField(fd, v) {
  if (v === null) return null;
  switch (fd.type) {
    case 'int': return Math.trunc(Number(v));
    case 'float': return Number(v);
    case 'bool': return Boolean(v);
    case 'string': return String(v).trim();
    case 'path': return String(v).trim();
    case 'strings': return v.map((x) => String(x).trim()).filter(Boolean);
    case 'hours': return [Number(v[0]), Number(v[1])];
    case 'files': return v.map((it) => {
      const abs = path.resolve(resolvePath(String(it.path).trim()));
      return {
        path: String(it.path).trim(),
        tier: it.tier,
        name: (it.name && String(it.name).trim()) || path.basename(abs),
      };
    });
    default: return v;
  }
}

/**
 * 原子写：同目录先写 .tmp，落盘后再 rename 覆盖。
 *
 * ★ 为什么非要这么写：rename 是原子的 —— 要么旧文件还在，要么新文件整份在位，
 *   不存在「写到一半程序被关掉，config.json 变成半截 JSON」这种状态。
 *   config.json 坏了，下次启动直接起不来，所以这一步不能省。
 * ★ Windows 上如果编辑器正开着这个文件，rename 会 EBUSY —— 所以重试几次再说失败。
 */
const _configWriteLocks = new Map();

/**
 * 按目标文件路径串行化的内存 Promise 互斥队列，杜绝同一进程内并发读-改-写造成 Lost Update。
 */
export async function withConfigWriteLock(file, fn) {
  const key = path.resolve(String(file || 'config.json')).toLowerCase();
  const prev = _configWriteLocks.get(key) || Promise.resolve();
  let release;
  const next = new Promise((r) => { release = r; });
  const chained = prev.then(() => next);
  _configWriteLocks.set(key, chained);
  await prev;
  try {
    return await fn();
  } finally {
    release();
    if (_configWriteLocks.get(key) === chained) _configWriteLocks.delete(key);
  }
}

async function writeFileAtomic(file, text) {
  const dir = path.dirname(file);
  fs.mkdirSync(dir, { recursive: true });
  const tmp = file + '.' + process.pid + '.' + crypto.randomBytes(6).toString('hex') + '.tmp';
  let fd = null;
  try {
    fd = fs.openSync(tmp, 'w');
    fs.writeFileSync(fd, text, 'utf8');
    try { fs.fsyncSync(fd); } catch { /* 有些文件系统不支持 fsync，不影响 rename 的原子性 */ }
    fs.closeSync(fd);
    fd = null;
  } catch (e) {
    if (fd !== null) { try { fs.closeSync(fd); } catch { /* ignore */ } }
    try { if (fs.existsSync(tmp)) fs.unlinkSync(tmp); } catch { /* ignore */ }
    throw e;
  }

  let lastErr = null;
  for (let i = 0; i < 4; i++) {
    try { fs.renameSync(tmp, file); return; }
    catch (e) { lastErr = e; await new Promise((r) => setTimeout(r, 60 * (i + 1))); }
  }
  try { if (fs.existsSync(tmp)) fs.unlinkSync(tmp); } catch { /* ignore */ }
  throw new Error('rename 失败（文件可能正被别的程序占着）：' + String((lastErr && lastErr.message) || lastErr));
}

// ★ degradation 是**第七个平级器官**（和 autonomy / ledger / persona 一样），
//   不挂在 control 底下：hub 认识「谁连上来了、谁会什么」，器官认识「这意味着什么」。
// ★ 2026-11-10：多收一个 llm —— /api/guard 的模糊层要用**同一个** LlmClient 实例。
//   不新建第二套宿主：配置、协议、key 来源、运行统计都跟对话主链路共用一份。
/** Inject page credentials only when the HTML lacks an actual token assignment. */
export function injectPage(html, pageInject = '') {
  if (typeof html !== 'string' || /window\.__SOUL_TOKEN\s*=(?!=)/.test(html)) return html
  return html.indexOf('</head>') >= 0 ? html.replace('</head>', pageInject + '</head>') : pageInject + html
}

function createDefaultGitStatusProvider(repoRoot) {
  const cwd = String(repoRoot || '').trim();
  return () => new Promise((resolve) => {
    if (!cwd || !fs.existsSync(cwd)) {
      resolve({
        available: false,
        branch: 'unknown',
        headShort: '',
        ahead: 0,
        behind: 0,
        stagedCount: 0,
        unstagedCount: 0,
        untrackedCount: 0,
        clean: true,
      });
      return;
    }
    execFile(
      'git',
      ['status', '--porcelain=v2', '--branch'],
      { cwd, timeout: 1500, windowsHide: true, maxBuffer: 512 * 1024 },
      (err, stdout) => {
        if (err) {
          resolve({
            available: false,
            branch: 'unknown',
            headShort: '',
            ahead: 0,
            behind: 0,
            stagedCount: 0,
            unstagedCount: 0,
            untrackedCount: 0,
            clean: true,
          });
          return;
        }
        let branch = 'HEAD';
        let headShort = '';
        let ahead = 0;
        let behind = 0;
        let stagedCount = 0;
        let unstagedCount = 0;
        let untrackedCount = 0;
        for (const line of String(stdout || '').split(/\r?\n/)) {
          if (!line) continue;
          if (line.startsWith('# branch.oid ')) {
            const oid = line.slice('# branch.oid '.length).trim();
            headShort = oid === '(initial)' ? 'initial' : oid.slice(0, 7);
          } else if (line.startsWith('# branch.head ')) {
            branch = line.slice('# branch.head '.length).trim() || 'HEAD';
          } else if (line.startsWith('# branch.ab ')) {
            const m = /^\+(\d+)\s+-(\d+)/.exec(line.slice('# branch.ab '.length).trim());
            if (m) {
              ahead = Number(m[1]) || 0;
              behind = Number(m[2]) || 0;
            }
          } else if (line.startsWith('1 ') || line.startsWith('2 ')) {
            const xy = line.slice(2, 4);
            if (xy[0] && xy[0] !== '.') stagedCount += 1;
            if (xy[1] && xy[1] !== '.') unstagedCount += 1;
          } else if (line.startsWith('u ')) {
            unstagedCount += 1;
          } else if (line.startsWith('? ')) {
            untrackedCount += 1;
          }
        }
        resolve({
          available: true,
          branch,
          headShort,
          ahead,
          behind,
          stagedCount,
          unstagedCount,
          untrackedCount,
          clean: (stagedCount + unstagedCount + untrackedCount) === 0,
        });
      },
    );
  });
}

const RUST_AURABOT_SLOW_ROUTES = new Set([
  'snowluma/start',
  'snowluma/attach',
  'snowluma/stop',
  'tts/test',
]);

/**
 * 解析 Rust AuraBot 透传代理超时（P1-1b）：
 * - 对 SnowLuma 启动/附着/停止与 TTS 试音等 Windows 冷启动慢操作放宽至 15000ms；
 * - 常规状态与配置查询放宽至 8000ms，消除 5s 假 502。
 */
export function resolveRustAurabotProxyTimeoutMs(routePath) {
  const clean = String(routePath || '').split('?')[0].replace(/^\/+|\/+$/g, '').toLowerCase();
  if (RUST_AURABOT_SLOW_ROUTES.has(clean)) return 15000;
  return 8000;
}

export function createServer({ store, echoStore = null, loop, tools, config, bus, sched, persona, autonomy, ledger, control, degradation, eventsIngress = null, getEventsIngress = null, sessionDispatch: sessionDispatchIn = null, llm = null, cleanup = null, echoSentinel = null, echoLive = null, managerProofHandler = null, kernel = null, indexAutoSync = null, aurabotStatus = null, onAurabotDiskChanged = null, pluginHost = null, federationMesh = null, harnessRuntime = null, dshTurbo = null, ledgerService = null, hmmTracker = null, hmmDispatcher = null, echoKernel: echoKernelIn, teamHub: teamHubIn = null, cognitiveHub: cognitiveHubIn = null, qqConnectDeps = null, secretStoreRunner = null, onRestartCore = null, updateChecker: updateCheckerIn = null, dualUpdateRouter: dualUpdateRouterIn = null, companionRouter: companionRouterIn = null, codingController = null, devAccountService = null, devAccountSecretStore: devAccountSecretStoreIn = null, devAccountEmailActivator = null, ghProbeDeps = null, pairingRegistry: pairingRegistryIn = null, coordinationEngine: coordinationEngineIn = null, verificationEngine: verificationEngineIn = null, verificationStore: verificationStoreIn = null, mcpEvidenceProvider = null, echoEvidenceProvider = null, wave7DraftRunner = null, wave7ExecutionRunner = null, wave7VerificationProbes = null, wave7VerificationRunner = null, resolveWave7HostContext = null, presenceLeaseManager = null, presenceBridge = null, presenceEventStore = null, presenceWebhookVerifier = null, coreOutbox = null, live2dPetController = null, mobileChat = null, getMobileChat = null, attachmentStore: attachmentStoreIn = null, delegationWorker: delegationWorkerIn = null, companionBus: companionBusIn = null, grantedReadPaths: grantedReadPathsIn = null }) {
  // Resolve once per server. An explicit binding (including null) wins over
  // legacy globals. Production core-entry already passes these dependencies.
  const memoryKernel=echoKernelIn===undefined?(loop?.__echoKernel??globalThis.__echoKernel??null):echoKernelIn;
  const pulseDispatcher=hmmDispatcher??(echoKernelIn===undefined?globalThis.__hmmActiveDispatcher:null);
  const localLedger=ledgerService??(echoKernelIn===undefined?globalThis.__ledgerService:null);
  const healthToolsSnapshot = [...(tools?.tools?.keys?.() || [])];
  const execSecretStore = typeof secretStoreRunner === 'function' ? secretStoreRunner : runSecretStore;
  const attachmentDataDir = (config && config.dataDir) || (store && store.dataDir) || '.';
  const attachmentStore = attachmentStoreIn || new AttachmentStore({ dataDir: attachmentDataDir });
  const grantedReadPaths = grantedReadPathsIn || configureGlobalGrantedReadPathRegistry({
    sensitiveDirs: attachmentDataDir && attachmentDataDir !== '.' ? [attachmentDataDir] : [],
  });
  let cachedDelegationWorker = delegationWorkerIn || null;
  async function resolveServerDelegationWorker() {
    if (cachedDelegationWorker) return cachedDelegationWorker;
    try {
      const [dwMod, swMod] = await Promise.all([
        import('../companion/delegation-worker.mjs'),
        import('../companion/session-watcher.mjs'),
      ]);
      const watcher = swMod && typeof swMod.getGlobalSessionWatcher === 'function'
        ? swMod.getGlobalSessionWatcher()
        : null;
      if (dwMod && typeof dwMod.configureGlobalDelegationWorker === 'function') {
        cachedDelegationWorker = dwMod.configureGlobalDelegationWorker({
          config,
          store,
          harnessRuntime,
          watcher,
          grantedReadPaths,
        });
      } else if (dwMod && typeof dwMod.getGlobalDelegationWorker === 'function') {
        cachedDelegationWorker = dwMod.getGlobalDelegationWorker();
      }
      return cachedDelegationWorker;
    } catch {
      return null;
    }
  }
  let attachedSessionWatcher = null;
  let sessionWatcherMod = null;
  let serverClosedBeforeWatcherReady = false;
  const isNodeTestEnv = Boolean(
    process.env.NODE_TEST_CONTEXT
    || (Array.isArray(process.execArgv) && process.execArgv.some((a) => a === '--test' || String(a).startsWith('--test-')))
  );
  const updateChecker = updateCheckerIn || createUpdateChecker({
    dataDir: (config && config.dataDir) || undefined,
    updateChannel: (config && config.update && config.update.channel) || undefined,
    getUpdateChannel: () => (config && config.update && config.update.channel) || undefined,
  });
  const currentEventsIngress = () => (typeof getEventsIngress === 'function' ? getEventsIngress() : eventsIngress);
  const currentMobileChat = () => (typeof getMobileChat === 'function' ? getMobileChat() : mobileChat);
  const ownedTeamHub = !teamHubIn ? createTeamHub({
    dataDir: (config && config.dataDir) || null,
    pluginHost,
    controlHub: control,
    harnessRuntime,
    store,
    bus,
    readonly: readonlyEnabled(),
  }) : null;
  const teamHub = teamHubIn || ownedTeamHub;
  const ownedCognitiveHub = !cognitiveHubIn ? createCognitiveHub({
    dataDir: (config && config.dataDir) || null,
    config,
    pluginHost,
    hmmTracker,
    hmmDispatcher,
    readonly: readonlyEnabled(),
    bus,
  }) : null;
  const cognitiveHub = cognitiveHubIn || ownedCognitiveHub;
  const extractMetaPath = (info) => (
    typeof info === 'string'
      ? (info.trim() || null)
      : (info && typeof info.path === 'string' ? (info.path.trim() || null) : null)
  );
  // ★ overview 缓存：首次采集要 3.2 秒（1006 个会话建索引），开页面等这么久不可接受。
  //   30 秒内的重复请求直接回缓存；?fresh=1 强制重算；并发请求共享单飞行 ovInflight。
  let ovCache = null, ovAt = 0, ovInflight = null;
  const OV_TTL = 30000;
  // ★ v4.3.1：轻量事件循环延迟监测与繁忙期协作让出守卫（零 JS 定时轮询，server.close 时自动关闭）
  const eventLoopGuard = createEventLoopGuard({ resolution: 20, busyThresholdMs: 50, windowMs: 15000 });
  // ★ v4.3.1：静态文件异步有界热缓存（上限 64 文件 / 16 MiB，2s stat 防抖 + mtime:size 精确校验），
  //   消除每次页面/JS/CSS/背景图请求在主线程执行同步 fs.readFileSync 阻塞 /api/health。
  const STATIC_CACHE_MAX_ITEMS = 64;
  const STATIC_CACHE_MAX_BYTES = 16 * 1024 * 1024;
  const STATIC_CACHE_MAX_ITEM_BYTES = 4 * 1024 * 1024;
  const STATIC_STAT_TTL_MS = 2000;
  const staticFileCache = new Map();
  let staticFileCacheBytes = 0;
  const readStaticFileCached = async (filePath, { asUtf8 = false } = {}) => {
    const now = Date.now();
    const hit = staticFileCache.get(filePath);
    if (hit && (now - hit.checkedAt) < STATIC_STAT_TTL_MS) {
      // LRU refresh
      staticFileCache.delete(filePath);
      staticFileCache.set(filePath, hit);
      if (asUtf8) {
        if (hit.utf8 === null) hit.utf8 = hit.buf.toString('utf8');
        return hit.utf8;
      }
      return hit.buf;
    }
    let st;
    try {
      st = await fs.promises.stat(filePath);
      if (!st.isFile()) {
        if (hit) { staticFileCache.delete(filePath); staticFileCacheBytes = Math.max(0, staticFileCacheBytes - hit.bytes); }
        return null;
      }
    } catch {
      if (hit) { staticFileCache.delete(filePath); staticFileCacheBytes = Math.max(0, staticFileCacheBytes - hit.bytes); }
      return null;
    }
    const stamp = st.size + ':' + st.mtimeMs;
    if (hit && hit.stamp === stamp) {
      hit.checkedAt = now;
      staticFileCache.delete(filePath);
      staticFileCache.set(filePath, hit);
      if (asUtf8) {
        if (hit.utf8 === null) hit.utf8 = hit.buf.toString('utf8');
        return hit.utf8;
      }
      return hit.buf;
    }
    let buf;
    try {
      buf = await fs.promises.readFile(filePath);
    } catch {
      return null;
    }
    if (hit) {
      staticFileCache.delete(filePath);
      staticFileCacheBytes = Math.max(0, staticFileCacheBytes - hit.bytes);
    }
    if (buf.length <= STATIC_CACHE_MAX_ITEM_BYTES) {
      const entry = { buf, utf8: asUtf8 ? buf.toString('utf8') : null, bytes: buf.length, stamp, checkedAt: now };
      staticFileCache.set(filePath, entry);
      staticFileCacheBytes += entry.bytes;
      while (staticFileCache.size > STATIC_CACHE_MAX_ITEMS || staticFileCacheBytes > STATIC_CACHE_MAX_BYTES) {
        const oldestKey = staticFileCache.keys().next().value;
        if (oldestKey === undefined || oldestKey === filePath) break;
        const oldest = staticFileCache.get(oldestKey);
        staticFileCache.delete(oldestKey);
        staticFileCacheBytes = Math.max(0, staticFileCacheBytes - (oldest ? oldest.bytes : 0));
      }
      return asUtf8 ? entry.utf8 : entry.buf;
    }
    return asUtf8 ? buf.toString('utf8') : buf;
  };
  // ★ v4.3.1：per-server 会话列表缓存 + 单飞行合并，防并发轮询穿透与多实例测试串扰
  let sessCache = null, sessCacheAt = 0, sessInflight = null;
  // ★ v4.3.1：/api/vitals sync-state.json 异步微缓存（2s 防抖 + mtime 校验 + 单飞行防冷态竞态）
  let vitalsSyncCache = { checkedAt: 0, stamp: null, value: null };
  let vitalsSyncInflight = null;
  // ★ v4.3.1：/api/health 次级子系统与预序列化响应微缓存（250ms 零拷贝 Buffer，?fresh=1 绕过），
  //   避免桌面端/守护进程/面板并发高频轮询时重复构造对象、排序与 JSON.stringify。
  let healthSubsysCache = { at: 0, plugins: null, federation: null };
  let healthBodyCache = { at: 0, sessions: -1, buf: null };
  const sampleHealthSubsystems = (fresh = false) => {
    const now = Date.now();
    if (!fresh && healthSubsysCache.at > 0 && (now - healthSubsysCache.at) < 1000) {
      return healthSubsysCache;
    }
    const plugins = pluginHost && typeof pluginHost.view === 'function'
      ? (() => { try { return pluginHost.view().summary; } catch { return null; } })()
      : null;
    const federation = federationMesh && typeof federationMesh.listPeers === 'function'
      ? (() => { try { const ps = federationMesh.listPeers(); return { peers: ps.length, online: ps.filter((x) => x.status === 'online').length }; } catch { return null; } })()
      : null;
    healthSubsysCache = { at: now, plugins, federation };
    return healthSubsysCache;
  };
  const llmUsability = (llmClient) => {
    try {
      if (!llmClient || typeof llmClient.stats !== 'function') return { llmUsable: null, llmLastError: null };
      const s = llmClient.stats() || {};
      const okAt = s.lastOkAt ? Date.parse(s.lastOkAt) : 0;
      const errAt = s.lastErrorAt ? Date.parse(s.lastErrorAt) : 0;
      const usable = Boolean(s.ready) && (!errAt || okAt > errAt);
      return {
        llmUsable: usable,
        llmLastError: (usable ? null : (s.lastError || null)),
        llmLastErrorAt: (usable ? null : (s.lastErrorAt || null)),
        llmCalls: s.calls ?? null,
        llmFailures: s.failures ?? null,
      };
    } catch { return { llmUsable: null, llmLastError: null }; }
  };
  const PAGE_OF = Object.freeze({
    '/shell': 'shell.html',
    '/shell.html': 'shell.html',
    '/settings': 'settings.html',
    '/settings.html': 'settings.html',
    '/organs': 'organs.html',
    '/organs.html': 'organs.html',
    '/context': 'context.html',
    '/context.html': 'context.html',
    '/diary': 'diary.html',
    '/diary.html': 'diary.html',
    '/yantai': 'yantai.html',
    '/yantai.html': 'yantai.html',
    '/aurabot': 'aurabot.html',
    '/aurabot.html': 'aurabot.html',
    '/echo': 'echo.html',
    '/echo.html': 'echo.html',
    '/waker': 'waker.html',
    '/waker.html': 'waker.html',
    '/vital': 'vital.html',
    '/vital.html': 'vital.html',
    '/lumen': 'vital.html',
    '/lumen-classic': 'lumen.html',
    '/lumen-classic.html': 'lumen.html',
    '/lumen.html': 'lumen.html',
    '/galaxy': 'galaxy.html',
    '/galaxy.html': 'galaxy.html',
    '/galaxy-lab': 'galaxy-lab.html',
    '/galaxy-lab.html': 'galaxy-lab.html',
    '/sphere': 'sphere.html',
    '/sphere.html': 'sphere.html',
    '/events': 'events.html',
    '/events.html': 'events.html',
    '/plugins': 'plugins.html',
    '/plugins.html': 'plugins.html',
    '/setup': 'setup.html',
    '/setup.html': 'setup.html',
    '/pairing': 'pairing.html',
    '/pairing.html': 'pairing.html',
    '/ask': 'ask.html',
    '/ask.html': 'ask.html',
    '/status': 'status.html',
    '/status.html': 'status.html',
    '/themes': 'themes.html',
    '/themes.html': 'themes.html',
    '/phone': 'phone.html',
    '/phone.html': 'phone.html',
  });
  // ★ 2026-11-10（概览状态面板）：四块只读状态 —— 控制通道 / MCP Hub / DSH 心跳 / 模型。
  //   在 createServer 里只建一次，是为了让「上次读到的值」能跨请求活下来：
  //   DSH 重启的那几十秒里，面板不该从「有数」瞬间变「全空」—— 那会让人以为是自己这边坏了。
  // ★ 2026-11-13：把 autumn 传进去 —— DSH 心跳不通时，这一格改用本进程判定。
  //   （开发者：「心跳插件集成到 v4 之后就禁用 DSH 侧的心跳插件」）
  const collectRuntimeStatus = createRuntimeStatusCollector({ config, control, loop, autonomy });
  // ★ 2026-11-12：会话调度器**只建一次** —— 它自己带计数（counts / noHost / lastOutcome），
  //   每个请求新建的话，观测面永远是刚开机的样子。
  //   control 不存在时也建得起来：view() 如实报 hostCount:0，调用回 NO_CONTROL。
  // ★ 用 index.mjs 传进来的那个（与事件层共用，读数是同一份）；没传才自己建一个。
  const sessionDispatch = sessionDispatchIn || createSessionDispatch({
    hub: control,
    // 日志只留「动作 + 成没成」，正文不进日志（与 view() 同一口径）。
    log: (m) => { try { if (bus && typeof bus.emit === 'function') bus.emit('log', m); } catch { /* 日志炸了不许把请求带下去 */ } },
  });
  /**
   * /api/guard 的模糊层参数。
   * ★ 三件事都收口在这里，路由里不写第二次：
   *   ① llm —— 传进去的是**同一个实例**（index.mjs 建的那个），不另建；
   *   ② llmConfigured —— 「没配」和「调用失败」必须能分开，所以由 client.ready() 显式给出；
   *   ③ 上限 —— 环境变量可调，但 guard 里还有硬顶（clampInt），这里给的是意图不是权力。
   */
  function guardLlmOpts(client) {
    const ms = Number(process.env.AGENT_SOUL_GUARD_LLM_TIMEOUT_MS);
    const chars = Number(process.env.AGENT_SOUL_GUARD_MAX_CHARS);
    return {
      llm: client || null,
      llmConfigured: Boolean(client && (typeof client.ready === 'function' ? client.ready() : typeof client.chat === 'function')),
      timeoutMs: Number.isFinite(ms) && ms > 0 ? ms : undefined,
      maxChars: Number.isFinite(chars) && chars > 0 ? chars : undefined,
    };
  }
  let soulIdx = null;   // 书房索引（懒建，常驻）
  // ★ 磁盘占用单独缓存 5 分钟 —— 1006 个会话 × 2 次 stat 是 3 秒的大头，
  //   而磁盘大小不会每 30 秒变一次。overview 的 30 秒缓存挡不住首次，这一层能。
  let diskCache = null, diskAt = 0;
  const DISK_TTL = 300000;
  // ★ 2026-11-09 修 cacheMB：_index.cache / _index.fp 在 **dataDir** 下，不在 store.root 下
  //   （store.root = dataDir/sessions）。以前拼成 store.root/_index.cache → 多一层目录
  //   → stat 失败被 sizeOf 吞成 0 → 读数恒为 0，而「0 MB」和「文件不存在」长得一样，读数就废了。
  //   路径的唯一来源 = store 自己算好的 cacheFile / fpFile（store.mjs:84 写的就是这两个字段，
  //   saveIndexCache 也写它们）；store 没给才退回 config.dataDir。**绝不从 store.root 推**。
  // ★ 2026-11-09 晚：算式搬进 status-data.mjs —— **同一个读数只能有一份实现**。
  //   状态台的 ECHO 层也要这个数，两处各写一遍迟早漂（这个项目在「两把尺子」上付过代价）。
  //   搬走的是算式，不是语义：一个都 stat 不到 → null（未知），不是 0（真的 0 字节）。
  const measureCacheBytes = () => measureCacheBytesOf(store, config);
  // ★ 同一个进程、同一个端口，既服务 UI 也服务 MCP。
  //   理由：开发者 2026-11-07 说清了形态 ——「双击桌面图标 → 程序界面出来了，MCP 服务器也起来了」。
  //   两个进程 = 要起两次 = 用户会忘。**一个进程两个职责**才对。
  let mcpHandler = null;
  (async () => { try { const m = await import('../adapters/mcp-http.mjs'); mcpHandler = m.createMcpHttpHandler(); } catch { /* 没挂上也不影响 UI */ } })();

  // ★★ 2026-11-11：最小鉴权。判据与路径清单在 web/auth.mjs ——
  //   只读不设卡，写/执行要 token。token 只在 <dataDir>/token.txt，不进 config。
  const auth = createAuth({ dataDir: config.dataDir, log: (m) => { if (!config.quiet) console.log('  [鉴权] ' + m); } });
  if (pluginHost && typeof pluginHost.setAuthVerifier === 'function') {
    pluginHost.setAuthVerifier(({ req, url }) => auth.ok(req, url), { enforceWriteAuth: true });
  }

  const LOOPBACK_REMOTE_ADDRS = new Set(['127.0.0.1', '::1', '::ffff:127.0.0.1', '::ffff:7f00:1']);
  const isLoopbackReq = (req) => LOOPBACK_REMOTE_ADDRS.has(String((req && req.socket && req.socket.remoteAddress) || ''));
  const isAuthorized = (req, urlObj) => auth.ok(req, urlObj);
  const codingRepoRoot = (config && (config.repoRoot || config.workspace)) || appRoot();
  const ownedCodingCtrl = !codingController ? createCodingController({
    dataDir: (config && config.dataDir) || null,
    repoRoot: codingRepoRoot,
    gitProvider: createDefaultGitStatusProvider(codingRepoRoot),
    isReadonly: () => readonlyEnabled(),
  }) : null;
  const codingCtrl = codingController || ownedCodingCtrl;
  const createDpapiDevAccountSecretStore = () => {
    const hasNativeSecretStore = typeof secretStoreRunner === 'function' || fs.existsSync(secretStorePath(appRoot()));
    if (!hasNativeSecretStore) return undefined;
    const toSlot = (key) => {
      const slug = normalizeDpapiProviderId(String(key || 'session'));
      return ('dev-' + (slug || 'session')).slice(0, 64);
    };
    return {
      backend: 'dpapi-secret-store',
      async get(key) {
        const res = await execSecretStore(['get', '--provider', toSlot(key)]);
        if (!res || !res.ok) return null;
        const val = String(res.out || '').trim();
        return val || null;
      },
      async set(key, value) {
        const res = await execSecretStore(['set', '--provider', toSlot(key)], String(value ?? ''));
        if (!res || !res.ok) {
          throw new Error((res && res.error) || 'DPAPI SecretStore 写入失败');
        }
      },
      async delete(key) {
        await execSecretStore(['delete', '--provider', toSlot(key)]).catch(() => null);
      },
    };
  };
  const resolvedDevAccountSecretStore = devAccountSecretStoreIn || createDpapiDevAccountSecretStore();
  const devAccountSvc = devAccountService || createDevAccountService({
    cloudBaseUrl: (config && config.devAccount && config.devAccount.cloudBaseUrl) || undefined,
    emailActivationPath: (config && config.devAccount && config.devAccount.emailActivationPath) || '/api/dev/apply',
    ...(resolvedDevAccountSecretStore ? { secretStore: resolvedDevAccountSecretStore } : {}),
    ...(typeof devAccountEmailActivator === 'function' ? { startEmailActivation: devAccountEmailActivator } : {}),
  });
  const officialBaseUrl = String(
    config?.pluginMarketplace?.cloudBaseUrl || config?.devAccount?.cloudBaseUrl || 'https://agentsoul.ink',
  ).replace(/\/+$/, '');
  const hasLocalPlugin = (pluginId) => {
    if (!pluginHost) return false;
    try {
      if (typeof pluginHost.get === 'function') return Boolean(pluginHost.get(pluginId));
      if (pluginHost._plugins instanceof Map) return pluginHost._plugins.has(pluginId);
      if (typeof pluginHost.list === 'function') {
        const items = pluginHost.list();
        return Array.isArray(items) && items.some((p) => String((p && p.id) || '') === pluginId);
      }
    } catch { /* ignore */ }
    return false;
  };
  const marketplaceDeps = {
    cloudBaseUrl: officialBaseUrl,
    isLoopbackReq,
    auth,
    checkAuth: isAuthorized,
    requireAuth: isAuthorized,
    isReadonly: () => readonlyEnabled(),
    fetchImpl: globalThis.fetch,
    getCatalogEntry: async (pluginId) => {
      const response = await globalThis.fetch(`${officialBaseUrl}/api/plugins/catalog?q=${encodeURIComponent(pluginId)}`, {
        headers: { Accept: 'application/json' },
      });
      if (!response.ok) return null;
      const payload = await response.json();
      const entries = Array.isArray(payload?.items) ? payload.items : [];
      return entries.find((entry) => String(entry?.id || '') === pluginId) || null;
    },
    pluginHostActions: {
      install: async ({ pluginId }) => {
        if (!pluginHost || typeof pluginHost.enable !== 'function') {
          return { ok: false, status: 501, code: 'PLUGIN_ACTION_UNAVAILABLE', error: '插件宿主未启用，无法执行安装' };
        }
        if (!hasLocalPlugin(pluginId)) {
          return { ok: false, status: 501, code: 'PLUGIN_DOWNLOAD_NOT_IMPLEMENTED', error: '本机未找到该插件包，远程受控下载解包暂未启用' };
        }
        const r = await pluginHost.enable(pluginId);
        if (!r || r.ok === false) {
          return { ok: false, status: 422, code: (r && r.code) || 'PLUGIN_ENABLE_FAILED', error: (r && r.error) || '插件启用失败', detail: r || null };
        }
        return r;
      },
      uninstall: async ({ pluginId }) => {
        if (!pluginHost || typeof pluginHost.disable !== 'function') {
          return { ok: false, status: 501, code: 'PLUGIN_ACTION_UNAVAILABLE', error: '插件宿主未启用，无法执行卸载' };
        }
        if (!hasLocalPlugin(pluginId)) {
          return { ok: false, status: 404, code: 'PLUGIN_NOT_FOUND', error: '本机未安装该插件：' + pluginId };
        }
        const r = await pluginHost.disable(pluginId);
        if (!r || r.ok === false) {
          return { ok: false, status: 422, code: (r && r.code) || 'PLUGIN_DISABLE_FAILED', error: (r && r.error) || '插件卸载失败', detail: r || null };
        }
        return r;
      },
      reload: async ({ pluginId }) => {
        if (!pluginHost || typeof pluginHost.reload !== 'function') {
          return { ok: false, status: 501, code: 'PLUGIN_ACTION_UNAVAILABLE', error: '插件宿主未启用，无法执行热重载' };
        }
        if (!hasLocalPlugin(pluginId)) {
          return { ok: false, status: 404, code: 'PLUGIN_NOT_FOUND', error: '本机未安装该插件：' + pluginId };
        }
        const r = await pluginHost.reload(pluginId, { reason: 'marketplace' });
        if (!r || r.ok === false) {
          return { ok: false, status: 422, code: (r && r.code) || 'PLUGIN_RELOAD_FAILED', error: (r && r.error) || '插件热重载失败', detail: r || null };
        }
        return r;
      },
    },
  };
  // —— v4.0 Wave 7：原生 Ed25519 配对、跨宿主协调与闭环验收引擎薄挂载 ——
  const wave7CoreInstanceId = String(
    (control && control.coreInstanceId)
    || (pairingRegistryIn && typeof pairingRegistryIn.getCoreInstanceId === 'function' ? pairingRegistryIn.getCoreInstanceId() : '')
    || (config && config.coreInstanceId)
    || ''
  ).trim() || undefined;
  const pairingRegistry = pairingRegistryIn || createPairingRegistry({
    dataDir: (config && config.dataDir) || null,
    coreInstanceId: wave7CoreInstanceId,
    readonly: () => readonlyEnabled(),
    onRevoke: (ev) => {
      try {
        if (control && typeof control.revokeTrustedKey === 'function' && ev && ev.keyId) {
          control.revokeTrustedKey(ev.keyId);
        }
        if (control && typeof control.revokeHostInstance === 'function' && ev && ev.hostInstanceId) {
          control.revokeHostInstance(ev.hostInstanceId, 'key_revoked');
        }
      } catch {}
    },
    onRotate: (ev) => {
      try {
        if (control && typeof control.revokeTrustedKey === 'function' && ev && ev.previousKeyId) {
          control.revokeTrustedKey(ev.previousKeyId);
        }
      } catch {}
    },
    log: (m) => { if (!config?.quiet) console.log('  ' + m); },
  });
  const resolvedWave7CoreId = (typeof pairingRegistry.getCoreInstanceId === 'function'
    ? pairingRegistry.getCoreInstanceId()
    : wave7CoreInstanceId) || 'core-local';
  const coordinationEngine = coordinationEngineIn
    || (federationMesh && typeof federationMesh.getCoordination === 'function' ? federationMesh.getCoordination() : null)
    || createCoordinationEngine({
      pairingRegistry,
      dataDir: (config && config.dataDir) || null,
      coreInstanceId: resolvedWave7CoreId,
      readonly: () => readonlyEnabled(),
      // P1-6：绝不注入假/no-op 成功执行器；未配置时交由协调引擎原生 fail-closed（DRAFT_RUNNER_UNAVAILABLE / EXECUTOR_UNAVAILABLE）
      draftRunner: typeof wave7DraftRunner === 'function' ? wave7DraftRunner : null,
      executionRunner: typeof wave7ExecutionRunner === 'function' ? wave7ExecutionRunner : null,
      log: (m) => { if (!config?.quiet) console.log('  ' + m); },
    });
  const verificationEngine = verificationEngineIn || createVerificationEngine({
    pairingRegistry,
    coordination: coordinationEngine,
    readonly: () => readonlyEnabled(),
    // P1-6：绝不注入假绿探针或代写执行器；未配置时交由验收引擎原生标为 not_probed / fail-closed
    defaultProbes: typeof wave7VerificationProbes === 'function' ? wave7VerificationProbes : null,
    defaultExecutionRunner: typeof wave7VerificationRunner === 'function' ? wave7VerificationRunner : null,
    log: (m) => { if (!config?.quiet) console.log('  ' + m); },
  });
  const resolveExactLoopbackHostOrigin = (req, expectedPort) => {
    const rawHost = req && req.headers && req.headers.host;
    const hostStr = String(Array.isArray(rawHost) ? rawHost[0] : (rawHost || '')).trim();
    if (!hostStr || /[\r\n\0\s/\\?#@]/.test(hostStr)) return null;
    let parsedHost;
    try { parsedHost = new URL('http://' + hostStr); } catch { return null; }
    if (parsedHost.username || parsedHost.password || parsedHost.search || parsedHost.hash) return null;
    if (parsedHost.pathname && parsedHost.pathname !== '/') return null;
    const h = parsedHost.hostname.toLowerCase();
    if (h !== '127.0.0.1' && h !== 'localhost' && h !== '::1' && h !== '[::1]') return null;
    const hPort = parsedHost.port ? Number(parsedHost.port) : 80;
    if (!Number.isInteger(hPort) || hPort !== Number(expectedPort)) return null;
    return {
      hostname: h,
      port: hPort,
      rawHost: hostStr,
      origin: `http://${hostStr}`,
    };
  };
  const isStrictWave7Origin = (req, expectedPort, { requireOrigin = true } = {}) => {
    const expected = resolveExactLoopbackHostOrigin(req, expectedPort);
    if (!expected) return false;
    const rawOrigin = req && req.headers && req.headers.origin;
    if (rawOrigin === undefined || rawOrigin === null || rawOrigin === '') {
      return !requireOrigin;
    }
    const originStr = String(Array.isArray(rawOrigin) ? rawOrigin[0] : rawOrigin).trim();
    if (!originStr) return !requireOrigin;
    // P1-1 严格精确匹配 http://<req.headers.host>（拒绝尾斜杠、协议/大小写或任意 URL 归一化变体）
    if (originStr !== `http://${expected.rawHost}`) return false;
    let parsed;
    try { parsed = new URL(originStr); } catch { return false; }
    if (parsed.protocol !== 'http:') return false;
    if (parsed.username || parsed.password || parsed.search || parsed.hash) return false;
    if (parsed.pathname && parsed.pathname !== '/') return false;
    const oHost = parsed.hostname.toLowerCase();
    const oPort = parsed.port ? Number(parsed.port) : 80;
    return oHost === expected.hostname && oPort === expected.port;
  };
  const pairingOverviewStore = {
    list() {
      if (!pairingRegistry || typeof pairingRegistry.listHosts !== 'function') return [];
      return pairingRegistry.listHosts({ includeLegacy: true }).map((h) => ({
        ...h,
        coreInstanceId: resolvedWave7CoreId,
        keyFingerprint: h.fingerprint || null,
        proofOfPossession: Boolean(h.trusted && h.status === 'active'),
        verifiedAt: h.pairedAt || h.updatedAt || null,
        confirmedAt: h.pairedAt || null,
        revoked: h.status === 'revoked',
      }));
    },
    resolveKey({ keyId, hostInstanceId }) {
      if (!pairingRegistry || typeof pairingRegistry.getActiveKey !== 'function') return null;
      const active = pairingRegistry.getActiveKey(hostInstanceId, keyId);
      if (!active) return null;
      return {
        keyId: active.keyId,
        hostInstanceId: active.hostInstanceId,
        platformId: active.platformId,
        publicKeyPem: active.publicKeyPem,
        revoked: false,
      };
    },
  };
  if (control && !control.pairingStore) {
    control.pairingStore = pairingOverviewStore;
  }
  // —— v4.0 Wave 8：灵犀（Presence）原生事件与外联中心薄挂载 ——
  const presenceLeaseMgr = presenceLeaseManager || createChannelLeaseManager({
    dataDir: (config && config.dataDir) || null,
    persist: Boolean(config && config.dataDir),
  });
  // —— v4.1 最高级调试台实时只读探针（在 presenceLeaseMgr 初始化之后绑定真实引用） ——
  const getDevProbeSnapshot = async () => {
    let hostCount = null;
    try {
      const snapshot = typeof control?.snapshot === 'function' ? control.snapshot() : null;
      hostCount = Array.isArray(snapshot) ? snapshot.length : null;
    } catch {}
    let leaseItems = [];
    let leaseCount = 0;
    try {
      const rawLeases = typeof presenceLeaseMgr?.listLeases === 'function'
        ? presenceLeaseMgr.listLeases()
        : (typeof presenceLeaseMgr?.list === 'function' ? presenceLeaseMgr.list() : null);
      if (Array.isArray(rawLeases)) {
        leaseCount = rawLeases.length;
        leaseItems = rawLeases.slice(0, 32).map((l) => ({
          channelId: String((l && (l.channelId || l.channel)) || ''),
          state: String((l && l.state) || 'unknown'),
          leaseEpoch: Number((l && l.leaseEpoch) || 0),
          transportConnected: Boolean(l && l.transportConnected),
          lastHeartbeatAtMs: Number.isFinite(Number(l && l.lastHeartbeatAtMs)) ? Number(l.lastHeartbeatAtMs) : null,
        }));
      }
    } catch {}
    let busSubscribers = null;
    let busDropped = null;
    if (bus) {
      try {
        if (typeof bus.stats === 'function') {
          const st = bus.stats() || {};
          busSubscribers = Number.isFinite(Number(st.subscribers)) ? Number(st.subscribers) : 0;
          busDropped = Number.isFinite(Number(st.dropped)) ? Number(st.dropped) : 0;
        } else if (typeof bus.eventNames === 'function' && typeof bus.listenerCount === 'function') {
          busSubscribers = bus.eventNames().reduce((acc, ev) => acc + Number(bus.listenerCount(ev) || 0), 0);
          busDropped = Number.isFinite(Number(bus.dropped)) ? Number(bus.dropped) : 0;
        } else if (bus._listeners instanceof Map) {
          let sum = 0;
          for (const set of bus._listeners.values()) sum += (set && typeof set.size === 'number') ? set.size : (Array.isArray(set) ? set.length : 0);
          busSubscribers = sum;
          busDropped = 0;
        } else {
          busSubscribers = 0;
          busDropped = 0;
        }
      } catch {}
    }
    let prefixAvailable = false;
    let prefixHits = 0;
    let prefixMisses = 0;
    let prefixRatio = null;
    let prefixSessions = 0;
    try {
      const snaps = loop && loop.__sessionEngineSnapshots instanceof Map ? loop.__sessionEngineSnapshots : null;
      if (snaps) {
        prefixAvailable = true;
        prefixSessions = snaps.size;
        let ratioSum = 0;
        let ratioCount = 0;
        for (const snap of snaps.values()) {
          const u = snap && snap.usage;
          if (!u) continue;
          const r = Number(u.cacheHitRatio);
          if (Number.isFinite(r)) {
            ratioSum += r;
            ratioCount += 1;
            if (r > 0) prefixHits += 1;
            else prefixMisses += 1;
          }
        }
        prefixRatio = ratioCount > 0 ? Number((ratioSum / ratioCount).toFixed(4)) : null;
      }
    } catch {}
    let echoAvailable = Boolean(echoStore || memoryKernel);
    let echoQueryCount = null;
    let echoCandidates = null;
    let echoElapsedMs = null;
    try {
      const ek = memoryKernel;
      if (ek && typeof ek.getStatus === 'function') {
        const st = ek.getStatus() || {};
        echoAvailable = true;
        echoQueryCount = Number.isFinite(st.queryCount) ? st.queryCount
            : (Number.isFinite(st.recentTracesCount) ? st.recentTracesCount : null);
        const latest = st.latestTrace || null;
        if (latest) {
          echoCandidates = Number.isFinite(Number(latest.candidateCount ?? latest.candidates ?? latest.hitCount ?? latest.returnedCount ?? NaN))
              ? Number(latest.candidateCount ?? latest.candidates ?? latest.hitCount ?? latest.returnedCount)
            : (Array.isArray(latest.hits) ? latest.hits.length : null);
          echoElapsedMs = Number.isFinite(Number(latest.elapsedMs ?? latest.ms))
            ? Number(latest.elapsedMs ?? latest.ms)
            : null;
        }
      }
    } catch {}
    return {
      eventBus: { available: Boolean(bus), subscribers: busSubscribers, dropped: busDropped },
      leases: { available: Boolean(presenceLeaseMgr), count: leaseCount, items: leaseItems },
      hostControl: { available: Boolean(control), hosts: hostCount },
      prefixCache: { available: prefixAvailable, sessions: prefixSessions, hits: prefixHits, misses: prefixMisses, ratio: prefixRatio },
      echo: { available: echoAvailable, queryCount: echoQueryCount, candidates: echoCandidates, elapsedMs: echoElapsedMs },
    };
  };
  const resolvedPresenceEventStore = presenceEventStore
    || ((config && config.dataDir)
      ? createPersistentPresenceEventStore({ dataDir: config.dataDir })
      : null);
  const resolvedPresenceBridge = presenceBridge || createPresenceCoordinationBridge({
    dataDir: (config && config.dataDir) || null,
    coreOutbox: coreOutbox || null,
    getCoreOutbox: () => coreOutbox || currentOutbox() || null,
    waker: ledger || null,
    federation: coordinationEngine || federationMesh || null,
    cognitive: cognitiveHub || null,
    persist: Boolean(config && config.dataDir),
  });
  const resolvedPresenceWebhookVerifier = presenceWebhookVerifier || createWebhookVerifier({
    dataDir: (config && config.dataDir) || null,
  });

  // —— v4.0 Wave 10：Live2D 与桌宠浮窗统一 HTTP 控制器薄挂载 ——
  const ownedLive2dPetController = !live2dPetController
    ? createLive2dPetController({
        configPath: (config && config.dataDir) ? path.join(config.dataDir, 'live2d-pet-config.json') : null,
      })
    : null;
  const live2dPetCtrl = live2dPetController || ownedLive2dPetController;
  const HARNESS_ONBOARDING_PROMPT_RE = /^\/api\/harnesses\/([^/]+)\/onboarding-prompt$/;
  const invalidateSessionListCache = () => {
    sessCache = null;
    sessCacheAt = 0;
    sessInflight = null;
    globalThis.__sessCache = null;
    globalThis.__sessCacheAt = 0;
  };
  const reloadLlmFromConfigDisk = async (cfgPath) => {
    try {
      const fresh = loadConfig(cfgPath);
      if (!fresh || !fresh.llm) return false;
      // 注入测试用 secretStoreRunner 时，同步用 runner 解密未落盘的 dpapi 槽位，保持与生产 SecretStore.exe 同语义
      if (typeof secretStoreRunner === 'function') {
        if (!fresh.llm.apiKey && typeof fresh.llm.apiKeyRef === 'string' && fresh.llm.apiKeyRef.startsWith('dpapi:')) {
          const topSlot = fresh.llm.apiKeyRef.slice(6).trim();
          if (topSlot) {
            const topGot = await execSecretStore(['get', '--provider', topSlot]);
            if (topGot && topGot.ok && typeof topGot.out === 'string' && topGot.out.trim()) {
              fresh.llm.apiKey = topGot.out.replace(/\r?\n$/, '');
              fresh.llm.apiKeySource = fresh.llm.apiKeyRef;
              delete fresh.llm.apiKeyRefError;
            }
          }
        }
        if (fresh.llm.providers && typeof fresh.llm.providers === 'object') {
          for (const [pid, pSpec] of Object.entries(fresh.llm.providers)) {
            if (!pSpec || typeof pSpec !== 'object') continue;
            if (!pSpec.apiKey && typeof pSpec.apiKeyRef === 'string' && pSpec.apiKeyRef.startsWith('dpapi:')) {
              const slot = pSpec.apiKeyRef.slice(6).trim();
              if (!slot) continue;
              const got = await execSecretStore(['get', '--provider', slot]);
              if (got && got.ok && typeof got.out === 'string' && got.out.trim()) {
                pSpec.apiKey = got.out.replace(/\r?\n$/, '');
                pSpec.apiKeySource = pSpec.apiKeyRef;
                delete pSpec.apiKeyRefError;
              }
            } else if (!pSpec.apiKey && !pSpec.apiKeyRef && pid === fresh.llm.provider && fresh.llm.apiKey) {
              pSpec.apiKey = fresh.llm.apiKey;
              pSpec.apiKeySource = fresh.llm.apiKeySource;
            }
          }
        }
      }
      if (llm && typeof llm.reconfigure === 'function') {
        llm.reconfigure(fresh.llm);
      }
      if (config && typeof config === 'object') {
        config.llm = fresh.llm;
      }
      return Boolean(llm && typeof llm.reconfigure === 'function');
    } catch {
      return false;
    }
  };

// ★★★ 2026-11-22（补 /aurabot 的 token 洞，顺带把注入收成一处）：
//
//   事实：token 注入原来**只写在首页那个分支里**（`if (p === '/' || p === '/index.html')`）。
//   其它 HTML 出口 —— PAGE_OF 那条通用分支（1005 行）、`/sphere`、`/aurabot` 兜底 ——
//   **全是裸 readFileSync 就发出去**。
//
//   症状：/aurabot 页的 `window.__SOUL_TOKEN` 永远是 undefined →
//   `api()` 永远不带 X-Soul-Token → 它的接口只要一加鉴权，页面当场废。
//   更坏的是：**这个洞一直被"接口不鉴权"掩盖着**，看起来一切正常。
//
//   ★ 判据：**注入不是某个页面的特权，是所有 HTML 出口的共同义务。**
//     写成每一处各贴一遍，就一定会漏 —— 而漏掉的那处不会报错，只会静默地不带 token。
const buildPageInject = () => {
  const ver = HEALTH_APP_VERSION || '';
  return '<script>window.__SOUL_TOKEN=' + JSON.stringify(auth.token)
    + ';window.__SOUL_VERSION=' + JSON.stringify(ver) + ';</script>';
};

// P0-06 / P1 #3：严禁向任何非回环 LAN 页面响应注入 window.__SOUL_TOKEN，与插件页面分支共享同一回环硬门禁
const injectPageForReq = (html, reqObj) => {
  if (!reqObj || !isLoopbackReq(reqObj)) return html;
  return injectPage(html, buildPageInject());
};

// Wave 8 / Wave 10：严格请求头鉴权器，彻底拒绝 URL query ?token= 传递凭据
const FORBIDDEN_QUERY_AUTH_KEYS = new Set(['token', 'access_token', 'auth_token', 'soul_token', 'api_key', 'apikey']);
const hasForbiddenQueryToken = (urlObj) => {
  if (!urlObj || !urlObj.searchParams) return false;
  for (const key of urlObj.searchParams.keys()) {
    if (FORBIDDEN_QUERY_AUTH_KEYS.has(String(key || '').trim().toLowerCase())) return true;
  }
  return false;
};
const isHeaderAuthorized = (reqObj) => {
  const h = (reqObj && reqObj.headers) || {};
  if (!h['x-soul-token'] && !h['authorization']) return false;
  return auth.ok(reqObj, new URL('http://127.0.0.1/')) === true;
};
const headerOnlyAuth = Object.freeze({
  ok: (reqObj) => isHeaderAuthorized(reqObj),
});

if (pluginHost && typeof pluginHost.setHtmlInjector === 'function') {
  pluginHost.setHtmlInjector((html, ctx) => {
    if (!ctx || !ctx.req || !isLoopbackReq(ctx.req)) return html;
    return injectPageForReq(html, ctx.req);
  });
}

  // —— v4.3.2 Wave 11：Companion 独立隔离路由器（companion.sqlite 与 meta.sqlite 完全分库）——
  // Read-only instances use ephemeral companion state and do not create a side database.
  const companionDbPath = !readonlyEnabled() && config && config.dataDir
    ? path.join(config.dataDir, 'companion.sqlite')
    : null;
  const ownedCompanionRouter = !companionRouterIn ? createCompanionRouter({
    dbPath: companionDbPath,
    getConfig: () => config,
    authenticateRequest(reqObj) {
      if (!isLoopbackReq(reqObj)) return null;
      if (!isHeaderAuthorized(reqObj)) return null;
      const rawUser = reqObj?.headers?.['x-companion-user'] || reqObj?.headers?.['x-soul-user'];
      const uid = String(Array.isArray(rawUser) ? rawUser[0] : (rawUser || '')).trim();
      if (!uid) return null;
      return { userId: uid, verified: true };
    },
  }) : null;
  const companionRouter = companionRouterIn || ownedCompanionRouter;

  // —— v4.3.2 Wave 11：双轨更新检测与偏好持久化路由器 (/api/update/prefs, /api/update/check, /api/update/dismiss) ——
  const dualUpdateRouter = dualUpdateRouterIn || createUpdateRouter({
    dataDir: (config && config.dataDir) || undefined,
    isLoopbackReq,
    checkAuth: (reqObj, urlObj) => auth.ok(reqObj, urlObj),
    currentVersion: HEALTH_APP_VERSION || undefined,
    config,
    onChannelChange: (nextChannel) => {
      if (config && typeof config === 'object') {
        if (!config.update || typeof config.update !== 'object') config.update = {};
        config.update.channel = nextChannel;
      }
    },
  });


  const oneChat = makeOneChatRoutes({
    store, harnessRuntime, config, loop, auth, isLoopbackReq, json, readBody,
    readonly: readonlyEnabled, invalidate: invalidateSessionListCache, kernel:()=>memoryKernel,
    workspace: path.join(appRoot(), 'workspace'),
  });
  const echoWorkspace=createEchoWorkspaceRoute({
    auth,isLoopbackReq,readBody,json,
    workspace:oneChat.workspace,
    ports:()=>({kernel:memoryKernel,hasSource:!!echoStore,ledger:localLedger,
      hmm:hmmTracker,dispatcher:pulseDispatcher,context:oneChat.summary})
  });
  const server = http.createServer(async (req, res) => {
    const isHead = req.method === 'HEAD';
    const isGetOrHead = req.method === 'GET' || isHead;
    if (isHead) res.__isHead = true;
    const actualPort = (server.address() && server.address().port) || config.port;
    const allowedHosts = Array.isArray(config.web && config.web.allowedHosts) ? config.web.allowedHosts : [];
    if (!hostAllowed(req.headers && req.headers.host, { port: actualPort, includeLan: config.host === '0.0.0.0', extra: allowedHosts })) {
      rejectHost(res);
      return;
    }

    // ★ v4.3.1 /api/health 最高优先级快车道：紧跟 hostAllowed，跳过 mcpHandler / 50+ 路由与磁盘 I/O，
    //   确保桌面端心跳与活跃度探测在长程繁忙/重活扫描期间稳定保持极低 P99 延迟、零误判离线。
    const rawReqUrl = String(req.url || '');
    const qIdxFast = rawReqUrl.indexOf('?');
    const fastPath = qIdxFast >= 0 ? rawReqUrl.slice(0, qIdxFast) : rawReqUrl;
    if (fastPath === '/api/health' && isGetOrHead) {
      const p = fastPath;
      if (p === '/api/health') {
        const healthT0 = performance.now();
        // A HEAD representation has the same headers as GET, without a body.
        // Use the in-memory snapshot for both paths, including content length.
        const wantFresh = qIdxFast >= 0 && /(?:^|&)fresh=1(?:&|$)/.test(rawReqUrl.slice(qIdxFast + 1));
        const kStat = kernel && typeof kernel.status === 'function' ? kernel.status() : null;
        const fastSessions = (kStat && kStat.ready && Number.isFinite(kStat.sessions) && kStat.sessions > 0)
          ? kStat.sessions
          : (Array.isArray(store.listCache) ? store.listCache.length : 0);
        const nowH = Date.now();
        if (!wantFresh && healthBodyCache.buf && healthBodyCache.sessions === fastSessions && (nowH - healthBodyCache.at) < 250) {
          const hMs = Math.round((performance.now() - healthT0) * 100) / 100;
          res.writeHead(200, {
            'Content-Type': 'application/json; charset=utf-8',
            'Content-Length': healthBodyCache.buf.length,
            'Cache-Control': 'no-store',
            'X-Core-Health-Ms': String(hMs),
          });
          return res.end(isHead ? undefined : healthBodyCache.buf);
        }
        const subsys = sampleHealthSubsystems(wantFresh);
        const refDesc = describeApiKeyRef(config.llm.apiKeyRef);
        const healthPayload = {
          ok: true,
          service: 'agent-soul-core',
          version: HEALTH_APP_VERSION,
          pid: process.pid,
          port: config.port,
          kernel: kStat,
          aurabot: typeof aurabotStatus === 'function' ? aurabotStatus() : null,
          plugins: subsys.plugins,
          federation: subsys.federation,
          dshTurbo: dshTurbo && typeof dshTurbo.isAvailable === 'function' ? { kernelReady: dshTurbo.isAvailable() } : null,
          llmReady: loop.llm.ready(),
          ...llmUsability(loop.llm),
          model: config.llm.model,
          protocol: loop.llm.protocol,
          provider: config.llm.provider,
          providerName: config.llm.providerName,
          baseUrl: loop.llm.baseUrl,
          keySource: config.llm.apiKeySource,
          apiKeyRef: refDesc.kind === 'empty' ? null : refDesc.display,
          apiKeyRefKind: refDesc.kind,
          apiKeyRefValid: refDesc.valid,
          tools: healthToolsSnapshot,
          harness: {
            maxSteps: (config && config.harness && config.harness.maxSteps !== undefined) ? config.harness.maxSteps : 120,
            parallelReadOnlyTools: !(config && config.harness && config.harness.parallelReadOnlyTools === false),
            bridgeSoulTools: !(config && config.harness && config.harness.bridgeSoulTools === false),
          },
          sessions: fastSessions,
          control: (() => {
            try {
              const snap = typeof control?.snapshot === 'function' ? control.snapshot() : null;
              const hosts = Array.isArray(snap) ? snap : (snap && Array.isArray(snap.hosts) ? snap.hosts : []);
              if (!Array.isArray(hosts)) return { ok: false, reason: '控制通道快照形状不认识（不是数组）' };
              const withState = hosts.filter((h) => h && h.state && typeof h.state === 'object');
              const latest = withState.sort((a, b) => {
                const ta = Number(a.state.atMs) || 0;
                const tb = Number(b.state.atMs) || 0;
                return tb - ta;
              })[0] || null;
              return {
                ok: true,
                hostCount: hosts.length,
                hosts: hosts.map((h) => ({
                  id: h.id || null,
                  host: h.host || null,
                  caps: Array.isArray(h.caps) ? h.caps.slice() : [],
                  stubs: Array.isArray(h.stubs) ? h.stubs.slice() : [],
                  version: (h.meta && h.meta.version) || null,
                  calls: Number.isFinite(h.calls) ? h.calls : null,
                  failures: Number.isFinite(h.failures) ? h.failures : null,
                  lastError: h.lastError || null,
                  connectedAt: h.connectedAt || null,
                  lastSessionId: (h.state && h.state.sessionId) || null,
                })),
                lastState: latest ? {
                  hostId: latest.id || null,
                  sessionId: latest.state.sessionId || null,
                  turnId: latest.state.turnId || null,
                  via: latest.state.stateVia || null,
                  fallback: latest.state.fallback === true,
                } : null,
              };
            } catch (e) { return { ok: false, reason: String((e && e.message) || e).slice(0, 160) }; }
          })(),
          echoIndex: echoHealthSummary(null, 'not sampled by liveness probe'),
          eventLoop: eventLoopGuard.snapshot(wantFresh),
          dataDirTail: String(config.dataDir || '').split(/[\\/]/).filter(Boolean).slice(-2).join('/'),
        };
        const healthBuf = Buffer.from(JSON.stringify(healthPayload), 'utf8');
        healthBodyCache = { at: nowH, sessions: fastSessions, buf: healthBuf };
        const hMs = Math.round((performance.now() - healthT0) * 100) / 100;
        res.writeHead(200, {
          'Content-Type': 'application/json; charset=utf-8',
          'Content-Length': healthBuf.length,
          'Cache-Control': 'no-store',
          'X-Core-Health-Ms': String(hMs),
        });
        return res.end(isHead ? undefined : healthBuf);
      }
    }

    // MCP over HTTP 先试（它认 /mcp，其余交回下面）
    if (mcpHandler) {
      try { if (await mcpHandler(req, res)) return; } catch { /* 落到 UI 路由 */ }
    }
    let url;
    try { url = new URL(req.url, 'http://localhost'); }
    catch { return json(res, 400, { ok: false, error: '非法请求路径' }); }
    const p = url.pathname;

    // ★★ 2026-11-11（批二收尾）：**写/执行的接口先过锁**，再进任何路由。
    //   位置很关键：在 readBody 之前 —— 否则 POST /api/turn 的帧已经 append 了，
    //   「拒绝」只是没写进响应，副作用已经发生（这个道理 readOnly 闸那一段已经写过了）。
    //   ★ 只读的 /api/health、/api/vitals、/api/questions 不设卡：界面要靠它们活着。
    const wave7WriteNeedsAuth = isWave7HarnessPath(p) && req.method !== 'GET' && req.method !== 'HEAD';
    const isPresenceMountPath = p.startsWith('/api/presence/') && isPresenceApiPath(p);
    const isLive2dMountPath = isLive2dPetApiPath(p);
    // Wave 8 / Wave 10：server 侧先显式拒绝 URL query ?token= 认证凭据（防凭据落日志/历史）
    if (isPresenceMountPath && hasForbiddenQueryToken(url)) {
      return json(res, 400, {
        ok: false,
        code: 'QUERY_TOKEN_FORBIDDEN',
        error: '禁止在 URL 查询参数中传递认证凭据，请使用请求头',
      }, { 'Cache-Control': 'no-store' });
    }
    if (isLive2dMountPath && hasForbiddenQueryToken(url)) {
      return json(res, 401, {
        ok: false,
        code: 'QUERY_TOKEN_FORBIDDEN',
        error: '禁止通过 URL 查询参数传递认证凭据，请使用认证请求头',
      }, { 'Cache-Control': 'no-store' });
    }
    const live2dWriteNeedsAuth = isLive2dMountPath && req.method !== 'GET' && req.method !== 'HEAD';
    if (live2dWriteNeedsAuth && !isHeaderAuthorized(req)) {
      return json(res, 401, {
        ok: false,
        code: 'AUTH_REQUIRED',
        error: 'missing-or-bad-token',
        hint: '该写接口需要通过请求头提供有效宿主鉴权 token（禁止 URL query token）',
      }, { 'Cache-Control': 'no-store' });
    }
    if (isHeaderOnlyAuthPath(p)) {
      if (!auth.okHeaderOnly(req)) {
        const label = p.startsWith('/api/attachments') ? '/api/attachments' : p;
        return json(res, 401, {
          ok: false,
          error: 'missing-or-bad-token',
          code: 'HEADER_TOKEN_REQUIRED',
          hint: `${label} 仅接受 X-Soul-Token 或 Authorization: Bearer 请求头鉴权（严禁 URL ?token= 传参）`,
        });
      }
    } else if ((needsAuth(p, req.method, req) || wave7WriteNeedsAuth) && !auth.ok(req, url)) {
      return json(res, 401, {
        ok: false, code: 'UNAUTHORIZED', error: 'missing-or-bad-token',
        hint: '页面会内联注入；脚本请读 <dataDir>/token.txt 放到 X-Soul-Token 头里',
      });
    }

    // ═══════════════════════════════════════════════════════════════════
    // ★★ 2026-11-10 · G2a 显式只读闸（AGENT_SOUL_READONLY=1）
    //
    //   位置是三件事一起决定的，不是随手放的：
    //     ① 在 **mcpHandler 之后** —— /mcp 的 POST 必须交给 MCP 那一份 manifest
    //        逐个 tools/call 判（MCP 的粒度是「工具 × action」，HTTP 这一层判不了）；
    //     ② 在 **readBody() 之前** —— 否则 POST /api/config 的 body 已经被读进来、
    //        POST /api/turn 的帧已经 append 了，"拒绝"只是没写进响应，副作用已经发生；
    //     ③ 在**整条路由链之前** —— manifest 之外的东西（现在没有、以后会有的 POST）
    //        一律默认拒绝。写面清单是白名单，不是黑名单。
    //
    //   ★ 拒绝的形状（reason=UNAVAILABLE / code=SOUL_READONLY / service=online）由
    //     manifest 的 rejection() 统一生成 —— 两条腿同一份，上游只写一次解析。
    //   ★ 没有 AGENT_SOUL_READONLY=1 时，这一段整段不执行，生产默认行为一个字都不变。
    // ═══════════════════════════════════════════════════════════════════
    if (readonlyEnabled()) {
      const v = classifyHttp(req.method, p);
      if (v.verdict !== 'read' && v.verdict !== 'control' && v.verdict !== 'delegate') {
        return json(res, 403, rejection('http', v, { method: req.method, path: p }));
      }
    }

    if (p === '/api/manager-proof' && managerProofHandler) {
      if (!req.headers || !req.headers['x-soul-token']) return json(res, 401, { ok: false, error: 'missing-token-header' });
      try { if (await managerProofHandler(req, res, { auth })) return; }
      catch { return json(res, 500, { ok: false, error: 'manager-proof-unavailable' }); }
    }

    try {
      // —— v4.2.1：桌面端手机配对与远程 ACP 可观测控制面 (/api/pairing/status, POST /api/pairing/acp) ——
      if (p === '/api/pairing/status') {
        if (!isGetOrHead) return json(res, 405, { ok: false, code: 'METHOD_NOT_ALLOWED', error: '仅支持 GET' }, { 'Cache-Control': 'no-store' });
        if (!isLoopbackReq(req)) return json(res, 403, { ok: false, code: 'LOOPBACK_ONLY', error: '只接受本机回环操作' }, { 'Cache-Control': 'no-store' });
        return json(res, 200, buildChatStatusPayload({ mobileChat: currentMobileChat(), config }), { 'Cache-Control': 'no-store' });
      }
      if (p === '/api/pairing/acp') {
        if (req.method !== 'POST') return json(res, 405, { ok: false, code: 'METHOD_NOT_ALLOWED', error: '仅支持 POST' }, { 'Cache-Control': 'no-store' });
        if (!isLoopbackReq(req)) return json(res, 403, { ok: false, code: 'LOOPBACK_ONLY', error: '只接受本机回环操作' }, { 'Cache-Control': 'no-store' });
        if (hasForbiddenQueryToken(url)) {
          return json(res, 401, {
            ok: false,
            code: 'QUERY_TOKEN_FORBIDDEN',
            error: '禁止通过 URL 查询参数传递认证凭据，请使用 X-Soul-Token 请求头',
          }, { 'Cache-Control': 'no-store' });
        }
        if (!isHeaderAuthorized(req)) {
          return json(res, 401, {
            ok: false,
            code: 'UNAUTHORIZED',
            error: 'missing-or-bad-token',
            hint: '请通过 X-Soul-Token 请求头提供有效宿主鉴权令牌',
          }, { 'Cache-Control': 'no-store' });
        }
        if (readonlyEnabled()) {
          return json(res, 403, rejection('http', classifyHttp(req.method, p), { method: req.method, path: p }), { 'Cache-Control': 'no-store' });
        }
        let body;
        try { body = await readBody(req, 4096); }
        catch (e) {
          const stCode = e && e.statusCode === 413 ? 413 : 400;
          return json(res, stCode, { ok: false, code: stCode === 413 ? 'BODY_TOO_LARGE' : 'BAD_JSON', error: String((e && e.message) || '请求体不是合法 JSON') }, { 'Cache-Control': 'no-store' });
        }
        if (!body || typeof body !== 'object' || typeof body.enabled !== 'boolean') {
          return json(res, 400, { ok: false, code: 'INVALID_ENABLED', error: 'enabled 字段必填且必须是布尔值' }, { 'Cache-Control': 'no-store' });
        }
        try {
          const result = setRemoteAcpEnabled({ mobileChat: currentMobileChat(), config, enabled: body.enabled });
          return json(res, 200, {
            ok: true,
            persisted: Boolean(result && result.persisted),
            remoteAcp: result.remoteAcp,
          }, { 'Cache-Control': 'no-store' });
        } catch (e) {
          return json(res, 500, {
            ok: false,
            code: (e && e.code) || 'PERSIST_FAILED',
            error: String((e && e.message) || '保存远程 ACP 开关失败'),
          }, { 'Cache-Control': 'no-store' });
        }
      }

      // —— v4.0 Wave 6.5：Codex 风格 Coding 控制面 (/api/coding/*) ——
      if (isCodingApiPath(p)) {
        const handled = await handleCodingApi(req, res, url, {
          controller: codingCtrl,
          auth,
          checkAuth: isAuthorized,
          requireAuth: isAuthorized,
          isLoopbackReq,
          isReadonly: () => readonlyEnabled(),
          readonly: readonlyEnabled(),
          repoRoot: codingRepoRoot,
          workspaceRoot: codingRepoRoot,
          writeRoutes: CODING_WRITE_ROUTES,
        });
        if (handled) return;
      }

      // —— v4.0 Wave 6.5：统一开发者账号本地代理 (/api/dev-account/*) ——
      if (isDevAccountApiPath(p)) {
        const handled = await handleDevAccountApi(req, res, url, {
          service: devAccountSvc,
          auth,
          checkAuth: isAuthorized,
          requireAuth: isAuthorized,
          isLoopbackReq,
          isReadonly: () => readonlyEnabled(),
          readonly: readonlyEnabled(),
          repoRoot: codingRepoRoot,
          workspaceRoot: codingRepoRoot,
          writeRoutes: DEV_ACCOUNT_WRITE_ROUTES,
        });
        if (handled) return;
      }

      // Developer hub and marketplace share the Core's loopback token verifier.
      // Their own handlers enforce loopback, readonly mode, privacy, and contracts.
      if (isDevHubPath(p)) {
        const handled = await handleDevHubApi(req, res, url, {
          auth,
          checkAuth: isAuthorized,
          requireAuth: isAuthorized,
          isLoopbackReq,
          isReadonly: () => readonlyEnabled(),
          devAccountService: devAccountSvc,
          postMessage: (message) => devAccountSvc.postHubMessage(message),
          getDebugState: async () => {
            const status = await devAccountSvc.getStatus().catch(() => null);
            return {
              enabled: Boolean(status?.highestDebugEnabled),
              debugPermission: Boolean(status?.debugPermission),
              developerModeEnabled: Boolean(status?.developerModeEnabled),
            };
          },
          getProbeSnapshot: getDevProbeSnapshot,
          getDiagnosticReport: async () => ({
            version: config?.version || 'local',
            generatedAt: new Date().toISOString(),
            probes: await getDevProbeSnapshot(),
          }),
          ghStatus: ({ fresh = false } = {}) => probeDevGhStatus(
            { repoRoot: codingRepoRoot, ...(ghProbeDeps && typeof ghProbeDeps === 'object' ? ghProbeDeps : {}) },
            { fresh },
          ),
          cloudBaseUrl: officialBaseUrl,
          fetchImpl: globalThis.fetch,
        });
        if (handled) return;
      }

      if (isPluginMarketplacePath(p)) {
        const handled = await handlePluginMarketplaceApi(req, res, url, marketplaceDeps);
        if (handled) return;
      }

      // —— v4.0 Wave 7：多宿主自接入提示词、Ed25519 配对、闭环验收与跨宿主协调作业路由 ——
      const onboardingPromptMatch = HARNESS_ONBOARDING_PROMPT_RE.exec(p);
      if (onboardingPromptMatch) {
        if (!isGetOrHead) {
          return json(res, 405, { ok: false, code: 'METHOD_NOT_ALLOWED', error: '仅支持 GET' }, { 'Cache-Control': 'no-store' });
        }
        const rawHarnessId = decodeURIComponent(onboardingPromptMatch[1]);
        const safeListenHost = (config && config.host && config.host !== '0.0.0.0' && config.host !== '::')
          ? config.host
          : '127.0.0.1';
        try {
          const bundle = generateOnboardingPrompt(rawHarnessId, {
            host: safeListenHost,
            port: actualPort,
            mcpPath: '/mcp',
          });
          return json(res, 200, { ok: true, ...bundle }, { 'Cache-Control': 'no-store' });
        } catch (err) {
          if (err && err.code === 'UNKNOWN_HARNESS') {
            return json(res, 404, { ok: false, code: 'UNKNOWN_HARNESS', error: err.message }, { 'Cache-Control': 'no-store' });
          }
          if (err && err.code === 'UNTRUSTED_ENDPOINT') {
            return json(res, 400, { ok: false, code: 'UNTRUSTED_ENDPOINT', error: err.message }, { 'Cache-Control': 'no-store' });
          }
          return json(res, 500, { ok: false, code: 'ONBOARDING_PROMPT_ERROR', error: String((err && err.message) || err) }, { 'Cache-Control': 'no-store' });
        }
      }

      // Native clients omit Origin. An explicit browser Origin must match
      // the exact loopback host and port. URL tokens never qualify.
      const verifiedEchoCaller = () => {
        if (!isLoopbackReq(req) || !auth.okHeaderOnly(req) || readonlyEnabled() ||
            !isStrictWave7Origin(req, actualPort, { requireOrigin: false }) ||
            req.headers?.['x-host-instance-id'] || url.searchParams.has('requesterInstanceId')) return false;
        try {
          return typeof resolveWave7HostContext !== 'function' ||
            !resolveWave7HostContext(req, url)?.authenticatedHostInstanceId;
        } catch { return false; }
      };
      const isWave7CoordRoute = isWave7HarnessPath(p) || isWave7FederationPath(p);
      if (isWave7CoordRoute || isFederationPath(p)) {
        // Wave 7 敏感读/写路由全量强制本机 loopback；传统联邦写路由同步强制 loopback
        if ((isWave7CoordRoute || !isGetOrHead) && !isLoopbackReq(req)) {
          return json(res, 403, { ok: false, code: 'FORBIDDEN_NON_LOOPBACK', error: 'Wave 7 接口仅允许本机 loopback 访问' }, { 'Cache-Control': 'no-store' });
        }
        // Wave 7 写路由强制非空 Origin 且严格精确匹配 http://<req.headers.host>（scheme + 精确回环主机名 + 精确监听端口）；
        // 敏感读路由若携带 Origin 同样必须精确同源匹配
        const wave7OriginOk = isStrictWave7Origin(req, actualPort, { requireOrigin: !isGetOrHead });
        if (isWave7CoordRoute && !wave7OriginOk) {
          return json(res, 403, { ok: false, code: 'FORBIDDEN_ORIGIN', error: 'Wave 7 写请求必须携带与当前本机 Host 完全一致的 Origin（协议+主机名+端口）' }, { 'Cache-Control': 'no-store' });
        }
        // 严禁信任客户端自报的 x-host-instance-id 头或 requesterInstanceId 查询参数作为已认证宿主身份
        const callerClaimedHeader = String((req.headers && req.headers['x-host-instance-id']) || '').trim();
        const callerClaimedQuery = String(url.searchParams.get('requesterInstanceId') || '').trim();
        const hasCallerClaimedPeer = Boolean(callerClaimedHeader || callerClaimedQuery);
        let verifiedServerInstanceId = undefined;
        if (typeof resolveWave7HostContext === 'function') {
          try {
            const resolvedCtx = resolveWave7HostContext(req, url);
            if (resolvedCtx && typeof resolvedCtx.authenticatedHostInstanceId === 'string' && resolvedCtx.authenticatedHostInstanceId.trim()) {
              verifiedServerInstanceId = resolvedCtx.authenticatedHostInstanceId.trim();
            }
          } catch {}
        }
        if (isWave7CoordRoute && hasCallerClaimedPeer && !verifiedServerInstanceId) {
          return json(res, 403, {
            ok: false,
            code: 'UNVERIFIED_HOST_IDENTITY',
            error: '拒绝未经服务端认证上下文核验的宿主身份头或查询参数',
          }, { 'Cache-Control': 'no-store' });
        }
        const isTrustedLocalUi = Boolean(
          isLoopbackReq(req)
          && auth.ok(req, url)
          && !hasCallerClaimedPeer
          && wave7OriginOk
        );
        const wave7AuthContext = {
          authenticatedHostInstanceId: verifiedServerInstanceId,
          isTrustedLocal: isTrustedLocalUi,
          trustedLocalUi: isTrustedLocalUi,
        };
        const exactHostOrigin = resolveExactLoopbackHostOrigin(req, actualPort);
        const wave7AllowedOrigins = exactHostOrigin ? [exactHostOrigin.origin] : [];
        if (isWave7CoordRoute) {
          const handled = await handleWave7CoordinationApi(req, res, p, {
            pairing: pairingRegistry,
            coordination: coordinationEngine,
            verification: verificationEngine,
            auth,
            requireAuth: true,
            readonly: readonlyEnabled(),
            authContext: wave7AuthContext,
            allowedOrigins: wave7AllowedOrigins,
          });
          if (handled) return;
        } else if (isFederationPath(p)) {
          const handled = await handleFederationApi(req, res, p, {
            mesh: federationMesh,
            pairing: pairingRegistry,
            coordination: coordinationEngine,
            verification: verificationEngine,
            auth,
            requireAuthForWave7: true,
            readonly: readonlyEnabled(),
            authContext: wave7AuthContext,
            allowedOrigins: wave7AllowedOrigins,
          });
          if (handled) return;
        }
      }

      // —— v4.0 Wave 8：灵犀（Presence）原生事件与外联中心（仅挂载 /api/presence/*，保留既有 /api/aurabot* 契约） ——
      if (isPresenceMountPath) {
        if (!isLoopbackReq(req)) {
          return json(res, 403, { ok: false, code: 'FORBIDDEN_NON_LOOPBACK', error: '灵犀 Presence 接口仅允许本机 loopback 访问' }, { 'Cache-Control': 'no-store' });
        }
        if (req.headers && req.headers.origin && !isStrictWave7Origin(req, actualPort, { requireOrigin: false })) {
          return json(res, 403, { ok: false, code: 'FORBIDDEN_ORIGIN', error: 'Origin 未通过完整本机回环同源校验' }, { 'Cache-Control': 'no-store' });
        }
        const exactHostOrigin = resolveExactLoopbackHostOrigin(req, actualPort);
        const resolveLivePresenceChannelHealth = ({ leases = [], nowMs = Date.now() } = {}) => {
          const health = {};
          const activeByChannel = new Map();
          for (const l of Array.isArray(leases) ? leases : []) {
            if (l && l.channelId && l.state === 'active' && l.active === true) {
              activeByChannel.set(l.channelId, l);
            }
          }
          // 1. 优先采信 Core direct-ws 的实时 OneBot WS 连接态（但绝不覆盖由 rust_connector 持有的活跃租约）
          const ing = currentEventsIngress();
          if (ing && typeof ing.status === 'function') {
            try {
              const st = ing.status();
              const obSnap = st && st.sources && st.sources.onebot;
              const chId = (st && st.directWsLease && st.directWsLease.channelId)
                || (config && config.events && config.events.ingress && config.events.ingress.onebot && config.events.ingress.onebot.channelId)
                || 'qq_onebot';
              const activeHolder = activeByChannel.get(chId);
              if (obSnap && (!activeHolder || activeHolder.runtime === 'core_direct_ws')) {
                health[chId] = {
                  connected: Boolean(obSnap.connected || obSnap.state === 'connected'),
                  checkedAtMs: nowMs,
                  runtime: 'core_direct_ws',
                };
              }
            } catch { /* ignore ingress status snapshot failure */ }
          }
          // 2. 透传租约自身上报的实时 transportConnected（如 rust_connector 心跳上报）
          for (const [cid, lease] of activeByChannel.entries()) {
            if (!health[cid] && typeof lease.transportConnected === 'boolean') {
              health[cid] = {
                connected: lease.transportConnected,
                checkedAtMs: Number(lease.lastHeartbeatAtMs || lease.acquiredAtMs || nowMs),
                runtime: lease.runtime || 'unknown',
              };
            }
          }
          return health;
        };
        const handled = await handlePresenceApi(req, res, p, {
          dataDir: (config && config.dataDir) || null,
          leaseManager: presenceLeaseMgr,
          bridge: resolvedPresenceBridge,
          webhookVerifier: resolvedPresenceWebhookVerifier,
          eventStore: resolvedPresenceEventStore,
          channelHealth: resolveLivePresenceChannelHealth,
          auth: headerOnlyAuth,
          requireAuth: true,
          readonly: readonlyEnabled(),
          allowedOrigins: exactHostOrigin ? [exactHostOrigin.origin] : null,
        });
        if (handled) return;
      }

      // —— v4.0 Wave 10：Live2D 与桌宠浮窗统一 HTTP 控制面 (/api/live2d/*) ——
      if (isLive2dMountPath) {
        if (!isLoopbackReq(req)) {
          return json(res, 403, { ok: false, code: 'LOOPBACK_ONLY', error: 'Live2D 与桌宠接口仅允许本机回环请求' }, { 'Cache-Control': 'no-store' });
        }
        if (req.headers && req.headers.origin && !isStrictWave7Origin(req, actualPort, { requireOrigin: false })) {
          return json(res, 403, { ok: false, code: 'FORBIDDEN_ORIGIN', error: 'Live2D 接口 Origin 未通过完整本机回环同源校验' }, { 'Cache-Control': 'no-store' });
        }
        const exactHostOrigin = resolveExactLoopbackHostOrigin(req, actualPort);
        const handled = await handleLive2dPetApi(req, res, url, {
          controller: live2dPetCtrl,
          dataDir: (config && config.dataDir) || null,
          auth: headerOnlyAuth,
          checkAuth: (r) => isHeaderAuthorized(r),
          isLoopbackReq,
          allowedOrigins: exactHostOrigin ? [exactHostOrigin.origin] : [],
          isReadonly: () => readonlyEnabled(),
          readonly: readonlyEnabled(),
        });
        if (handled) return;
      }

      // —— 静态壳 ——
      // ★★ 2026-11-11（开发者拍板）：**首页是对话页，不是监控台**。
      //   起因：打开旧首页（dashboard）时它要装配 81 个会话的索引 + 读会话元数据，
      //   叠上后台那个每 30 秒一次、每次「跳过 1352 个没变的」会话扫描（实测最长阻塞 3076ms），
      //   WebView2 等不到就 ConnectionAborted —— 用户看到的是「页面加载失败」。
      //   判据：**v4 的正面是它自己那个 LLM 的对话界面；监控台是后台，不该挡在门口。**
      //   所以 / 给对话（shell.html，纯 /api/turn，不碰会话索引），dashboard 挪到 /dashboard。
      if (isGetOrHead && (p === '/' || p === '/index.html')) {
        if (!config.__managedTemp && url.searchParams.get('skipSetup') !== '1' && fs.existsSync(path.join(HERE, 'setup.html')) && shouldRedirectToSetup({ dataDir: config.dataDir, store })) {
          res.writeHead(302, { Location: '/setup' });
          return res.end();
        }
        // ★ v2.5：Web 侧不再强制依赖废弃的星系首页；优先返回轻量对话壳（shell.html），降级诊断面板（dashboard.html）。
        const primary = path.join(HERE, 'shell.html');
        const fallback = path.join(HERE, 'dashboard.html');
        let html = (await readStaticFileCached(primary, { asUtf8: true }))
          ?? (await readStaticFileCached(fallback, { asUtf8: true }));
        if (html == null) return json(res, 404, { error: '页面文件缺失：src/web/shell.html' });
        try {
          const pkgVer = HEALTH_APP_VERSION || '';
          if (pkgVer && html.indexOf('agentsoul-build') >= 0) {
            html = html.replace(/(<meta name='agentsoul-build' content=')[^']*(')/, '$1' + pkgVer + '$2');
          } else if (pkgVer) {
            html = html.replace('</title>', '</title>' + "<meta name='agentsoul-build' content='" + pkgVer + "'>");
          }
        } catch { /* 换不动就原样发 */ }
        html = injectPageForReq(html, req);
        return sendBody(res, 200, { 'Content-Type': 'text/html; charset=utf-8', 'Content-Length': Buffer.byteLength(html) }, html, isHead);
      }
      // ★ v2.5：保留 /dashboard 完整诊断兼容路由（不再跳回废弃星系）。
      if (isGetOrHead && (p === '/dashboard' || p === '/dashboard.html')) {
        const f = path.join(HERE, 'dashboard.html');
        let html = await readStaticFileCached(f, { asUtf8: true });
        if (html == null) return json(res, 404, { error: '页面文件缺失：src/web/dashboard.html' });
        try {
          const cfgForVer = (typeof config === 'object' && config) || {};
          const ver = String((cfgForVer.releaseVersion || cfgForVer.version || '') || '');
          const real = ver || HEALTH_APP_VERSION || '';
          if (real) html = html.replace(/(<meta name='agentsoul-build' content=')[^']*(')/, '$1' + real + '$2');
        } catch { /* ignore */ }
        html = injectPageForReq(html, req);
        return sendBody(res, 200, { 'Content-Type': 'text/html; charset=utf-8', 'Content-Length': Buffer.byteLength(html) }, html, isHead);
      }
      // Self-contained public fixture only. Do not inject app credentials into the report.
      if (isGetOrHead && (p === '/memory-decathlon' || p === '/memory-decathlon.html')) {
        const html = await readStaticFileCached(path.join(HERE, 'memory-decathlon.html'), { asUtf8: true });
        if (html == null) return json(res, 404, { error: '缺少记忆十项全能报告' });
        return sendBody(res, 200, { 'Content-Type': 'text/html; charset=utf-8',
          'Content-Length': Buffer.byteLength(html), 'Referrer-Policy': 'no-referrer',
          'Content-Security-Policy': "default-src 'none'; style-src 'unsafe-inline'; script-src 'unsafe-inline'; base-uri 'none'; form-action 'none'; frame-ancestors 'self'" }, html, isHead);
      }
      if (p === '/api/echo/workspace') return await echoWorkspace(req,res,url);
      if (p === '/api/onechat') return await oneChat.handle(req,res,url);
      if (isGetOrHead && (p === '/onechat' || p === '/onechat/')) {
        if (!isLoopbackReq(req)) return json(res,403,{ok:false,code:'LOOPBACK_ONLY'});
        const page = await readStaticFileCached(path.join(HERE,'onechat.html'),{asUtf8:true});
        if (!page) return json(res,404,{ok:false,code:'ONECHAT_PAGE_UNAVAILABLE'});
        const html = injectPageForReq(page, req);
        return sendBody(res,200,{'Content-Type':'text/html; charset=utf-8','Cache-Control':'no-store',
          'Content-Length':Buffer.byteLength(html)},html,isHead);
      }
      if (isGetOrHead && p === '/chat') {
        const rawShell = await readStaticFileCached(path.join(HERE, 'shell.html'), { asUtf8: true });
        if (rawShell == null) return json(res, 404, { error: '页面文件缺失：src/web/shell.html' });
        const html = injectPageForReq(rawShell, req);
        return sendBody(res, 200, { 'Content-Type': 'text/html; charset=utf-8', 'Content-Length': Buffer.byteLength(html) }, html, isHead);
      }
      // ★ Phase 3 (Wave A3)：保留 /lumen -> vital.html 灵境体征总览主入口，
      //   同时解除 /lumen.html、/galaxy、/galaxy-lab、/sphere 遮蔽与 302 劫持，并在 /lumen-classic 暴露 lumen.html。
      if (isGetOrHead && (p === '/params' || p === '/params.html')) {
        res.writeHead(302, { Location: '/settings' });
        return res.end();
      }
      if (isGetOrHead && (p === '/aurabot-legacy' || p === '/aurabot-legacy/')) {
        res.writeHead(302, { Location: '/aurabot' });
        return res.end();
      }
      if (isGetOrHead && (p === '/committee' || p === '/committee/' || p === '/committee.html')) {
        if (pluginHost && typeof pluginHost.dispatchRoute === 'function') {
          if (await pluginHost.dispatchRoute(req, res, '/committee')) return;
        }
        const committeeCandidates = [
          path.resolve(HERE, '..', '..', 'plugins', 'agent-committee', 'ui', 'committee.html'),
          path.resolve(HERE, '..', '..', '..', '..', 'plugins', 'agent-committee', 'ui', 'committee.html'),
        ];
        let rawCommittee = null;
        for (const cand of committeeCandidates) {
          rawCommittee = await readStaticFileCached(cand, { asUtf8: true });
          if (rawCommittee != null) break;
        }
        if (rawCommittee == null) {
          rawCommittee = '<!doctype html><html lang="zh-CN"><head><meta charset="utf-8"><title>AgentSoul · 智能体委员会</title><link rel="stylesheet" href="/shared/tokens.css"><link rel="stylesheet" href="/shared/base.css"><link rel="stylesheet" href="/shared/components.css"></head><body><main class="as-page"><div class="as-card as-empty"><div>智能体委员会插件尚未启用</div></div></main><script type="module">import("/shared/shell.js").then(({initShell})=>initShell({active:"committee",title:"AgentSoul · 智能体委员会"})).catch(()=>{});</script></body></html>';
        }
        const html = injectPageForReq(rawCommittee, req);
        return sendBody(res, 200, { 'Content-Type': 'text/html; charset=utf-8', 'Content-Length': Buffer.byteLength(html), 'Cache-Control': 'no-store' }, html, isHead);
      }
      if (isGetOrHead && PAGE_OF[p]) {
        const name = PAGE_OF[p];
        const f = path.join(HERE, name);
        const rawPage = await readStaticFileCached(f, { asUtf8: true });
        if (rawPage == null) return json(res, 404, { error: '页面文件缺失：src/web/' + name });
        const html = injectPageForReq(rawPage, req);
        return sendBody(res, 200, { 'Content-Type': 'text/html; charset=utf-8', 'Content-Length': Buffer.byteLength(html) }, html, isHead);
      }

      // ★ 2026-12（设计稿融合）：Powertools 仪表盘 /powertools、共享样式 /onyx.css、概览侧栏组件
      //   /overview-sidebar.* 与 /api/powertools/* 都交给独立模块 —— 路由表只在这里挂一处。
      //   页面照其他页面走 injectPageForReq（严格回环）注入 token；鉴权已在上面的 needsAuth 统一判过。
      if (p === '/powertools' || p === '/powertools.html' || p === '/onyx.css' || p.startsWith('/overview-sidebar.') || p === '/api/powertools' || p.startsWith('/api/powertools/')) {
        const { handlePowertoolsHttp } = await import('../powertools/http.mjs');
        if (await handlePowertoolsHttp(req, res, url, { config, loop, harnessRuntime, store, injectHtml: (h) => injectPageForReq(h, req), tokenOk: () => auth.ok(req, url) })) return;
      }

      if (isGetOrHead && p.startsWith('/vendor/') && p.endsWith('.js') && p.indexOf('..') < 0) {
        const name = p.slice('/vendor/'.length);
        const f = path.join(HERE, 'vendor', name);
        const buf = await readStaticFileCached(f);
        if (!buf) return json(res, 404, { error: '静态文件缺失：src/web/vendor/' + name });
        return sendBody(res, 200, {
          'Content-Type': 'application/javascript; charset=utf-8',
          'Content-Length': buf.length,
          'Cache-Control': 'no-cache',
        }, buf, isHead);
      }

      if (isGetOrHead && p === '/public/update-center.js') {
        const f = path.join(HERE, 'public', 'update-center.js');
        const buf = await readStaticFileCached(f);
        if (!buf) return json(res, 404, { error: '静态文件缺失：src/web/public/update-center.js' });
        return sendBody(res, 200, {
          'Content-Type': 'application/javascript; charset=utf-8',
          'Content-Length': buf.length,
          'Cache-Control': 'no-cache',
          'X-Content-Type-Options': 'nosniff',
        }, buf, isHead);
      }

      if (isGetOrHead && p.startsWith('/shared/') && /\.(css|js)$/i.test(p) && p.indexOf('..') < 0) {
        const rel = p.slice('/shared/'.length);
        const f = path.join(HERE, 'shared', rel);
        const buf = await readStaticFileCached(f);
        if (!buf) return json(res, 404, { error: '静态文件缺失：src/web/shared/' + rel });
        return sendBody(res, 200, {
          'Content-Type': rel.endsWith('.css') ? 'text/css; charset=utf-8' : 'application/javascript; charset=utf-8',
          'Content-Length': buf.length,
          'Cache-Control': 'no-cache',
        }, buf, isHead);
      }

      if (isGetOrHead && p.startsWith('/assets/') && p.indexOf('..') < 0 && !p.includes('\\')) {
        const rel = p.slice('/assets/'.length);
        // 仅允许安全文件名（无路径穿越/控制字符），并校验解析结果严格落在 src/web/assets 内
        if (!rel || !/^[A-Za-z0-9._-]+$/.test(rel)) return json(res, 404, { error: '非法静态资源名：' + rel });
        const ext = path.extname(rel).toLowerCase();
        const mime = STATIC_ASSET_MIME[ext];
        if (!mime) return json(res, 404, { error: '不支持的静态资源类型：' + rel });
        const assetsDir = path.resolve(HERE, 'assets');
        const f = path.resolve(assetsDir, rel);
        if (!f.startsWith(assetsDir + path.sep)) {
          return json(res, 404, { error: '静态文件缺失：src/web/assets/' + rel });
        }
        const buf = await readStaticFileCached(f);
        if (!buf) {
          return json(res, 404, { error: '静态文件缺失：src/web/assets/' + rel });
        }
        return sendBody(res, 200, {
          'Content-Type': mime,
          'Content-Length': buf.length,
          'Cache-Control': 'public, max-age=300',
        }, buf, isHead);
      }

      if (isGetOrHead && p === '/favicon.ico') {
        const buf = (await readStaticFileCached(path.join(HERE, 'favicon.ico')))
          || (await readStaticFileCached(path.join(HERE, 'assets', 'favicon.ico')));
        if (buf) {
          return sendBody(res, 200, { 'Content-Type': 'image/x-icon', 'Content-Length': buf.length, 'Cache-Control': 'public, max-age=3600' }, buf, isHead);
        }
        res.writeHead(204, { 'Content-Length': 0 });
        return res.end();
      }

      if (isGetOrHead && (p === '/aurora.css' || p === '/aurora.js')) {
        const name = p.slice(1);
        const f = path.join(HERE, name);
        const buf = await readStaticFileCached(f);
        if (!buf) return json(res, 404, { error: '静态文件缺失：src/web/' + name });
        return sendBody(res, 200, {
          'Content-Type': name.endsWith('.css') ? 'text/css; charset=utf-8' : 'application/javascript; charset=utf-8',
          'Content-Length': buf.length,
          'Cache-Control': 'no-cache',
        }, buf, isHead);
      }

      // —— 提示音与语音播报：/api/notify/* 与 /notify-client.js、/notify-settings.js ——
      // ★ 整块交给 src/notify/http.mjs（接口约定见 docs/notify-api.md）。鉴权与 Host 白名单在上面已经判过：
      //   写操作的判据在 auth.mjs 的 needsAuth。动态 import：不在这里多挂一行顶层 import。
      //   tokenOk：只读接口不要令牌，但 client=native 要带对令牌才算「原生端在线」（防冒充改路由）。
      if (/^\/(?:api\/(?:notify|tts)(?:\/|$)|notify-(?:client|settings)\.js$)/.test(p)) {
        const { handleNotifyHttp } = await import('../notify/http.mjs');
        await handleNotifyHttp(req, res, url, { config, tokenOk: () => auth.ok(req, url) });
        return;
      }

      // —— 仪表盘 · 数据可视化（全部真实读数，不写死一个） ——
      // —— 活体：我现在在等谁 / 刚判了什么 ——
      // ★ 2026-11-07：这三样以前面板上看不到，所以「宪章 pass 了却没传到」
      //   只能靠翻 JSON 文件才发现。现在摊到台面上。
      if (p === '/api/live' && req.method === 'GET') {
        // Active waker events live in the Core-owned Ledger shared with MCP and /api/waker.
        // The separate delivered file is a legacy transport diagnostic and remains read-only.
        const safeJson = (f) => { try { return JSON.parse(require$('node:fs').readFileSync(f, 'utf8')); } catch { return null; } };
        const led = { events: Array.isArray(ledger && ledger.events) ? ledger.events : [] };
        const st = safeJson(wakerDeliveredFileOf(config)) || {};
        const evs = led.events || [];
        const stage = (x) => String(x.stage || '');
        const pend = evs.filter((x) => stage(x) === 'pending' || stage(x) === 'woken');
        const blocked = evs.filter((x) => stage(x) === 'blocked');
        const recent = evs.slice(-8).reverse().map((x) => ({
          t: x.t, title: String(x.title || '').slice(0, 80), stage: x.stage,
          charter: x.charter, note: String(x.charterNote || '').slice(0, 100),
        }));
        // ★★ 2026-11-11（开发者报的）：界面上永远挂着「投递中 3 / 投递失败 3」，而那三件事早完成了。
        //   查到真因：`lead-waker-已投递.json` 里留着**陈旧记录** ——
        //     · inflight 三条 phase=sent，挂了 **14 小时**（投递是秒级的事，它不可能还在途）；
        //     · fails 十二条，最老那条是 **5 天前**。
        //   v4 之前只是照读这个文件，没做时间判断 —— 于是「历史」被当成「此刻」。
        //   ★ 判据：150 秒判失败，那 10 分钟就是**绝对不可能在途**。超过就折叠，不当作现状。
        //   ★ 但折叠不等于隐瞒：另给 stale 计数，界面上写「另有 N 条更早的记录」。
        const LIVE_WINDOW_MS = 10 * 60 * 1000;
        const fresh = (x) => (Date.now() - Number(x && x.at || 0)) < LIVE_WINDOW_MS;
        const allInflight = Object.values(st.downInflight || {});
        const allFails = st.downFails || [];
        const inflight = allInflight.filter(fresh).map((v) => ({
          phase: v.phase, waitedMs: Date.now() - Number(v.at || 0), text: String(v.text || '').slice(0, 60),
        }));
        const freshFails = allFails.filter(fresh);
        return json(res, 200, {
          now: Date.now(),
          waiting: { pending: pend.length, blocked: blocked.length, total: evs.length },
          inflight,
          fails: freshFails.slice(-3).reverse(),
          stale: { inflight: allInflight.length - inflight.length, fails: allFails.length - freshFails.length },
          recent,
        });
      }

      if (p === '/api/overview' && req.method === 'GET') {
        const fresh = url.searchParams.get('fresh') === '1';
        const wantProf = url.searchParams.get('prof') === '1';
        if (!fresh && ovCache && Date.now() - ovAt < OV_TTL) {
          // ★ 缓存命中也要给最新趋势：采样窗口会随别的请求往前走，
          //   把旧 payload 里的 series 原样返回 = 趋势看上去卡住了。
          return json(res, 200, { ...ovCache, series: getSeries(), cached: true, cacheAgeMs: Date.now() - ovAt });
        }
        if (!fresh && !wantProf && ovInflight) {
          const shared = await ovInflight;
          return json(res, 200, { ...shared, series: getSeries(), cached: true, cacheAgeMs: Math.max(0, Date.now() - ovAt) });
        }
        const computeOverview = async () => {
          const t0 = Date.now();
          const prof = [];
          const mark = (n, t) => prof.push(n + ':' + (Date.now() - t));
          const kr = (kernel && kernel.isReady && kernel.isReady())
            ? await kernel.overview(fresh, 4000).catch(() => null)
            : null;

          let metas = [];
          let indexRows = 0;
          let dataBytes = 0, cacheBytes = 0;
          let searchMs = null, searchHits = 0;

          if (kr && kr.ok) {
            mark('rustKernel', t0);
            indexRows = kr.indexRows || 0;
            dataBytes = kr.dataBytes || 0;
            cacheBytes = kr.cacheBytes != null ? kr.cacheBytes : null;
            searchMs = kr.searchMs != null ? kr.searchMs : null;
            searchHits = kr.searchHits || 0;
            metas = { length: kr.sessions || 0 };
          } else {
            const _t1 = Date.now();
            metas = typeof store.listAsync === 'function'
              ? await store.listAsync({ fresh, eventLoopGuard })
              : (fresh ? store.list({ fresh: true }) : store.list());
            mark('list', _t1);
            const _t2 = Date.now();
            if (!store.ixBuilt) {
              try {
                if (typeof store.buildIndexAsync === 'function') store.buildIndexAsync({ yieldMs: 4 }).catch(() => {});
              } catch { /* 拉不起来也不挡这一页 */ }
            }
            mark('buildIndex', _t2);

            const _t3 = Date.now();
            if (store.ix && typeof store.ix.forEach === 'function') {
              for (const [, arr] of store.ix) indexRows += Array.isArray(arr) ? arr.length : 0;
            }
            mark('indexRows', _t3);

            const _t4 = Date.now();
            if (!diskCache || Date.now() - diskAt > DISK_TTL) {
              try {
                const STAT_BATCH = 8;
                let sliceStart = Date.now();
                for (let base = 0; base < metas.length; base += STAT_BATCH) {
                  const batch = metas.slice(base, base + STAT_BATCH);
                  const sums = await Promise.all(batch.map(async (m) => {
                    const s1 = Number.isFinite(Number(m && m.bytes)) && Number(m.bytes) >= 0
                      ? Number(m.bytes)
                      : await fs.promises.stat(path.join(store.root, m.id, 'frames.jsonl')).then((st) => st.size).catch(() => 0);
                    const s2 = await fs.promises.stat(path.join(store.root, m.id, 'index.jsonl')).then((st) => st.size).catch(() => 0);
                    return s1 + s2;
                  }));
                  for (const n of sums) dataBytes += n;
                  sliceStart = await eventLoopGuard.yieldIfNeeded(sliceStart, 4);
                }
              } catch {}
              cacheBytes = measureCacheBytes();
              diskCache = { dataBytes, cacheBytes }; diskAt = Date.now();
            } else { dataBytes = diskCache.dataBytes; cacheBytes = diskCache.cacheBytes; }

            mark('disk', _t4);
            const _t5 = Date.now();
            try {
              // 仅在索引已就绪时抽样测检索延迟，绝不在 /api/overview 同步触发 buildIndex() 阻塞事件循环
              if (metas.length && store.ixBuilt) {
                const probe = metas[0].id;
                const t1 = Date.now();
                searchHits = store.search(probe, '会话').length;
                searchMs = Date.now() - t1;
              }
            } catch { /* 量不到就 null */ }
            mark('search', _t5);
          }
          const _t6 = Date.now();
          const mem = process.memoryUsage();
          const pr = (() => { try { return persona && persona.render(); } catch { return null; } })();

          const payload = {
            at: new Date().toISOString(),
            tookMs: Date.now() - t0,
            sessions: metas.length,
            indexRows,
            dataMB: Math.round(dataBytes / 1048576 * 10) / 10,
            cacheMB: cacheBytes === null ? null : Math.round(cacheBytes / 1048576 * 10) / 10,
            cacheAvailable: cacheBytes !== null,
            searchMs,
            searchHits,
            memMB: Math.round(mem.rss / 1048576),
            heapMB: Math.round(mem.heapUsed / 1048576),
            uptimeSec: Math.round(process.uptime()),
            node: process.version,
            llmReady: loop.llm.ready(),
            ...llmUsability(loop.llm),
            llmHint: loop.llm.ready() ? null : {
              what: '还差一个 API Key',
              where: [
                '运行一次 AgentSoul-Setup 安装向导，在「API 配置」页填（推荐；key 会用 DPAPI 收起来）',
                '或在本页「设置」里改「API Key」那一项',
                '或在 config.json 里配 llm.apiKeyRef = dpapi:<providerId> / env:<变量名>',
                '或设环境变量 AGENT_SOUL_KEY（优先级最高）',
              ],
              effect: '不填也能用：检索、心跳、审核的规则层都正常。只有需要模型的部分会降级 —— 审核的模糊判断转人工，换气诊断做不了。',
              restart: '填完要重启才生效（key 是启动时读的）',
            },
            model: config.llm.model,
            kernel: kernel && typeof kernel.status === 'function' ? kernel.status() : null,
            plugins: pluginHost && typeof pluginHost.view === 'function' ? (() => { try { return pluginHost.view().summary; } catch { return null; } })() : null,
            federation: federationMesh && typeof federationMesh.listPeers === 'function' ? (() => { try { const ps = federationMesh.listPeers(); return { peers: ps.length, online: ps.filter((x) => x.status === 'online').length }; } catch { return null; } })() : null,
            harness: harnessRuntime && typeof harnessRuntime.view === 'function' ? (() => { try { const hv = harnessRuntime.view(); return { activeTurns: (hv.activeTurns || []).length, subtasks: (hv.subtasks || []).length }; } catch { return null; } })() : null,
            tools: tools.tools.size,
            persona: pr ? { used: pr.used, budget: pr.budget, dropped: pr.dropped } : null,
            events: { rules: sched ? sched.rules.length : 0, ticks: sched ? sched.stats().ticks : 0 },
            control: control ? (() => {
              try {
                const v = buildControlView(control.snapshot());
                return {
                  enabled: true,
                  connected: v.connected,
                  hosts: v.hosts.map((h) => ({
                    id: h.id, host: h.host, caps: h.caps, stubs: h.stubs, connectedAt: h.connectedAt,
                    transport: h.transport, meta: h.meta, state: h.state, capabilities: h.capabilities,
                    lastError: h.lastError, lastErrorAt: h.lastErrorAt,
                    calls: h.calls, failures: h.failures, failureRate: h.failureRate,
                  })),
                };
              } catch (e) { return { enabled: true, error: String(e && e.message || e) }; }
            })() : { enabled: false, connected: 0, hosts: [] },
          };
          mark('rest', _t6);
          if (wantProf) payload.prof = prof;
          payload.series = recordOverview({
            sessions: payload.sessions, indexRows: payload.indexRows,
            dataMB: payload.dataMB, memMB: payload.memMB, searchMs: payload.searchMs,
          });
          ovCache = payload; ovAt = Date.now();
          return payload;
        };

        let payload;
        if (!fresh && !wantProf) {
          ovInflight = computeOverview();
          try { payload = await ovInflight; } finally { ovInflight = null; }
        } else {
          payload = await computeOverview();
        }
        return json(res, 200, { ...payload, cached: false });
      }

      // —— 砚台（把「我现在是什么状态」摊开在一屏里） ——
      if (req.method === 'GET' && p === '/api/yantai') {
        const { gather } = await import('../yantai/panel.mjs');
        try {
          // ★ 水位那一块必须说清一句：**它是安全网，不是考核。**
          //   过线只该触发一个动作 —— 落盘；禁止第二个 —— 缩。
          // ★★ 2026-11-17：墨的权威已搬到 SQLite（过渡期双写）。
          //   这里原来固定传 ledger: null —— 面板于是退回「自己 new 一个 LedgerBase 读文件」。
          //   现在改成：**能拿到库就给库那一本**，拿不到再退回文件（退回时面板自己会造）。
          //   ★ 为什么不直接把 index 的 ledger 传进来：那个是**唤醒台账**（organs/waker.mjs），
          //     不是《墨》。传错的形状会让页面一片空白而不报错（panel.mjs:120 记过这个坑）。
          let ledgerForYantai = ledgerService || null;
          if (!ledgerForYantai) {
            try {
              const { LedgerBase: LedgerCls } = await import('../organs/ledger.mjs');
              if (store && typeof store.listLedger === 'function') {
                const ledgerInfo = config && config.integrations && config.integrations.ledgerFile
                  ? config.integrations.ledgerFile : '';
                ledgerForYantai = new LedgerCls(ledgerInfo, { store });
              }
            } catch { ledgerForYantai = null; }
          }
          const r = await gather({ store, config, persona, ledger: ledgerForYantai, ledgerService, loop: null });
          // ★ motto 是个对象（{ text, src }）—— 直接展开成 JSON 顶层会变成 [object Object]。
          //   摊平成两个字段，界面才好用。
          const { motto, ...rest } = r;
          return json(res, 200, {
            at: new Date().toISOString(),
            motto: motto && motto.text ? motto.text : String(motto || ''),
            mottoSrc: motto && motto.src ? motto.src : '',
            ...rest,
          });
        } catch (e) {
          return json(res, 500, { code: 'GATHER_FAIL', hint: '砚台读数失败：' + (e && e.message) });
        }
      }

      // —— 状态台：三水位 + 六层（2026-11-09） ——
      //
      // ★ 三格水位的口径必须在代码里就分清楚，界面上才可能不混：
      //     ① lead   = DSH 的 contextPressure.pressureTokens ÷ **该会话自己的** contextWindow
      //     ② active = 同上，取 30 分钟 mtime 窗口内的会话（只 stat，不解析全量）
      //     ③ mirror = 本进程对被镜像帧做的**字符估算**（不是水位，是另一把尺子）
      // ★ 读不到一律 null，界面画「无读数」；绝不拿 0 顶 —— 0 和「文件不在」长得一样。
      // ★ 每层都带 provenance：pid / 启动时刻 / 配置快照。本机踩过「进程跑着旧配置」的坑，
      //   图上没有出处，就看不出一个「好」是好几天前的代码说的。
      /* ★★★ 2026-11-14（第 14 代）：/api/status 的 2 秒缓存 + 单飞行。
     *
     * 面板每切一次页面就拉一次它，而它每次要读九个地方（《墨》/projcache/书房/
     * 运行态/能力面/归档/ops/事件账）。gatherStatus 已经改成并行（3.3s → 1s 级），
     * 但**它仍然是一次完整的磁盘扫描**。
     *
     * 两个东西在这里挡：
     *   ① TTL 2s —— 连点刷新、快速切页全部命中缓存，不再重复读盘；
     *   ② 单飞行（inflight 复用）—— 同时来三个请求只跑一次。
     *      这一条更重要：**三个并发 = 三次全量扫描 = 瞬时 I/O 峰值**，
     *      而那正是「切太频繁把 core 搞崩」的形态。
     * ★ 为什么 2 秒够：状态台不是秒表，2 秒内的读数差异对操作者没有意义。
     */
    if (!globalThis.__statusCache) globalThis.__statusCache = { at: 0, payload: null, inflight: null }
    const statusCached = async (args) => {
      const c = globalThis.__statusCache
      const now = Date.now()
      const age = now - c.at
      if (c.payload && age < 5000) return c.payload
      // Stale-While-Revalidate：30 秒内有旧快照时立即返回旧值并后台单飞行刷新，避免前端切页被磁盘扫盘拖慢
      if (c.payload && age < 30000) {
        if (!c.inflight) {
          c.inflight = gatherStatus(args)
            .then((r) => { globalThis.__statusCache = { at: Date.now(), payload: r, inflight: null }; return r })
            .catch(() => { c.inflight = null; return c.payload })
        }
        return c.payload
      }
      if (c.inflight) return c.inflight
      c.inflight = gatherStatus(args)
        .then((r) => { globalThis.__statusCache = { at: Date.now(), payload: r, inflight: null }; return r })
        .catch((e) => { c.inflight = null; throw e })
      return c.inflight
    }

    if (p === '/api/status' && req.method === 'GET') {
        try {
          // ★★ 2026-11-13（第二批）：把 control 传进去 —— 状态台要能读 bridge 推来的 state，
//   从而不必再自己去开 DSH 的 projcache 文件。
const payload = await statusCached({ config, store, persona, tools, autonomy, loop, control, ledger, kernel });
          return json(res, 200, payload);
        } catch (e) {
          return json(res, 500, {
            error: String((e && e.message) || e),
            hint: '状态台聚合失败 —— 这一屏宁可空着，也不填假数',
          });
        }
      }

      // —— Phase 2：会话级外部只读白名单授权与查询（独立直出，免受 companion/bus.mjs 依赖影响；已由外层 HEADER_ONLY_AUTH_PATHS 与 readonlyEnabled 守卫） ——
      if (p === '/api/companion/grant-read-paths') {
        if (isGetOrHead) {
          const sessionId = String(url.searchParams.get('sessionId') || '').trim();
          if (!sessionId) {
            return json(res, 400, {
              ok: false,
              code: 'INVALID_SESSION_ID',
              error: '缺少有效的 sessionId 查询参数',
            }, { 'Cache-Control': 'no-store' });
          }
          return json(res, 200, {
            ok: true,
            sessionId,
            granted: grantedReadPaths.list(sessionId),
          }, { 'Cache-Control': 'no-store' });
        }
        if (req.method === 'POST') {
          if (readonlyEnabled()) {
            return json(res, 403, {
              ok: false,
              status: 'rejected',
              reason: 'UNAVAILABLE',
              code: 'SOUL_READONLY',
              error: '只读模式禁止授予外部只读路径白名单',
            }, { 'Cache-Control': 'no-store' });
          }
          const body = await readBody(req, 64 * 1024);
          const sessionId = typeof body?.sessionId === 'string' ? body.sessionId.trim() : '';
          if (!sessionId) {
            return json(res, 400, {
              ok: false,
              code: 'INVALID_SESSION_ID',
              error: '缺少有效的 sessionId 字段',
            }, { 'Cache-Control': 'no-store' });
          }
          if (!Array.isArray(body?.paths)) {
            return json(res, 400, {
              ok: false,
              code: 'INVALID_PATHS',
              error: 'paths 必须是路径字符串数组',
            }, { 'Cache-Control': 'no-store' });
          }
          const result = grantedReadPaths.grant(sessionId, body.paths);
          return json(res, 200, {
            ok: true,
            sessionId: result.sessionId,
            granted: result.granted,
            rejected: result.rejected,
          }, { 'Cache-Control': 'no-store' });
        }
        return json(res, 405, { ok: false, error: '只支持 GET 或 POST' }, { 'Cache-Control': 'no-store' });
      }

      // —— v4.3.2 Wave 11：Companion 独立隔离路由（presets/selfs/scene*/preferences/assemble）与桌宠陪伴轨 (/api/companion/*) ——
      const isWave11CompanionRoute = p === '/api/companion/presets'
        || p === '/api/companion/selfs'
        || p === '/api/companion/scene'
        || p === '/api/companion/scene/stop'
        || p === '/api/companion/scene/resume'
        || p === '/api/companion/preferences'
        || p === '/api/companion/assemble';
      if (isWave11CompanionRoute && companionRouter && await companionRouter.handle(req, res, url)) {
        return;
      }
      if (p === '/api/companion' || p.startsWith('/api/companion/')) {
        const { handleCompanionHttp } = await import('../companion/http.mjs');
        if (await handleCompanionHttp(req, res, p, {
          config,
          llm,
          store,
          loop,
          control,
          url,
          harnessRuntime,
          grantedReadPaths,
          ...(delegationWorkerIn ? { delegationWorker: delegationWorkerIn } : {}),
          ...(companionBusIn ? { companionBus: companionBusIn } : {}),
        })) return;
        if (companionRouter && companionRouter.isCompanionRoute(p) && await companionRouter.handle(req, res, url)) {
          return;
        }
      }

      // —— v4.3.2 Wave 11：双轨更新检测与偏好 (/api/update/prefs, /api/update/check, /api/update/dismiss) ——
      // 当未显式注入旧版 mock updateChecker 时，/api/update/{prefs,check,dismiss} 统一由双轨更新器接管；
      // 保留既有 /api/update/download-status、/api/update/download、/api/update/apply 100% 完好。
      if (
        dualUpdateRouter
        && (p !== '/api/update/check' || Boolean(dualUpdateRouterIn) || !updateCheckerIn)
        && await dualUpdateRouter(req, res, url)
      ) {
        return;
      }

      // —— v2.5：无痛版本更新检测 / 下载 / 状态 / 应用 (/api/update/*) ——
      if (p === '/api/update/check' && isGetOrHead) {
        const force = url.searchParams.get('force') === '1' || url.searchParams.get('force') === 'true';
        const rawChannel = url.searchParams.get('channel') || url.searchParams.get('updateChannel') || undefined;
        const result = await updateChecker.checkUpdate({
          force,
          ...(rawChannel ? { updateChannel: rawChannel } : {}),
        });
        return json(res, 200, result, { 'Cache-Control': 'no-store' });
      }
      if (p === '/api/update/download-status' && isGetOrHead) {
        return json(res, 200, updateChecker.getDownloadStatus(), { 'Cache-Control': 'no-store' });
      }
      if (p === '/api/update/download' && req.method === 'POST') {
        if (!isLoopbackReq(req)) return json(res, 403, { ok: false, error: '只接受本机操作' });
        const body = await readBody(req);
        const rawChannel = (body && (body.channel || body.updateChannel))
          || url.searchParams.get('channel')
          || url.searchParams.get('updateChannel')
          || undefined;
        const result = await updateChecker.startDownload({
          version: body && body.version ? String(body.version) : undefined,
          assetKind: body && body.assetKind ? String(body.assetKind) : 'auto',
          ...(rawChannel ? { updateChannel: String(rawChannel) } : {}),
        });
        return json(res, result.httpStatus || 200, result.body, { 'Cache-Control': 'no-store' });
      }
      if (p === '/api/update/apply' && req.method === 'POST') {
        if (!isLoopbackReq(req)) return json(res, 403, { ok: false, error: '只接受本机操作' });
        const body = await readBody(req);
        const result = await updateChecker.applyUpdate({
          mode: body && body.mode ? String(body.mode) : '',
          version: body && body.version ? String(body.version) : undefined,
        });
        return json(res, result.httpStatus || 200, result.body, { 'Cache-Control': 'no-store' });
      }

      // —— 日记（一手层的一部分，不是「宿主加的面板」） ——
      if (req.method === 'GET' && p === '/api/diary/list') {
        const d = new Diary(diaryDirOf(config), { maxSnippet: config.diary && config.diary.maxSnippet });
        const r = d.list();
        // ★ state 和 entries 一起给 —— 界面靠 state 区分「没配 / 不存在 / 空的 / 有东西」
        return json(res, 200, { at: new Date().toISOString(), state: r.state, entries: r.entries });
      }
      if (req.method === 'GET' && p === '/api/diary/doc') {
        const u = new URL(req.url, 'http://x');
        const d = new Diary(diaryDirOf(config), { maxSnippet: config.diary && config.diary.maxSnippet });
        const r = d.read(u.searchParams.get('name'));
        if (!r.ok) return json(res, r.code === 'NOT_FOUND' ? 404 : 400, r);
        return json(res, 200, r);
      }

      // —— ECHO 实时增量（阶段 3）：只看状态，不触发 ——
      //   ★ 读数来自回执文件（子进程写的几百字节 JSON），不是同步查库。
      //     查库是 1.6~7.6 秒的同步 SQL —— 那正是阶段 2 花力气挪走的东西。
      if (p === '/api/echo/authority-view' && req.method === 'GET') {
        // Explicit detailed read path: open read-only, serve one snapshot, then close.
        // Liveness health never enters this synchronous path.
        let snapshot = null;
        try { snapshot = typeof echoStore === 'function' ? echoStore() : echoStore; } catch { snapshot = null; }
        if (!snapshot || (typeof snapshot.echoSourceStatus !== 'function' && typeof snapshot.echoSourceStatusAsync !== 'function')) {
          return json(res, 503, { ok: false, code: 'ECHO_STORE_UNAVAILABLE', issue: 'database-not-wired' }, { 'Cache-Control': 'no-store' });
        }
        try {
          if (typeof snapshot.echoSourceStatusAsync === 'function') {
            const rawStatus = await snapshot.echoSourceStatusAsync();
            const asyncStore = { echoSourceStatus: () => rawStatus };
            return json(res, 200, echoAuthorityView({ store: asyncStore, echoLive }), { 'Cache-Control': 'no-store' });
          }
          return json(res, 200, echoAuthorityView({ store: snapshot, echoLive }), { 'Cache-Control': 'no-store' });
        } finally { try { if (typeof snapshot.close === 'function') snapshot.close(); } catch { /* read cleanup */ } }
      }
      if (p === '/api/echo-live' && req.method === 'GET') {
        if (!echoLive) return json(res, 200, { ok: false, enabled: false, reason: '本进程没有接 echoLive 器官' });
        return json(res, 200, Object.assign({ ok: true }, echoLive.view()));
      }

      // —— v1.5.0：《墨》SQLite 主动记忆账本 HTTP 路由 (/api/ledger/*) ——
      if (p.startsWith('/api/ledger/')) {
        const handled = await handleLedgerHttp(req, res, {
          ledgerService,
          getEchoStore: typeof echoStore === 'function' ? echoStore : () => echoStore,
          readonly: readonlyEnabled(),
        });
        if (handled) return;
      }

      // —— 唤醒台账 HTTP 路由 (/api/waker*) —— 与 core-entry 共享同一份 handleWakerApi
      if (isWakerPath(req)) {
        const handled = await handleWakerApi(req, res, {
          ledger,
          config,
          log: (m) => { if (!config || !config.quiet) console.log(m); },
        });
        if (handled) return;
      }

      // —— v1.5.0 / v2.0.0 / v3.0.0 / v4.5.1：真 ECHO 词/摘要/图检索、3D 星图拓扑、织网、候选《墨》、HMM 脉冲、GeneVault 4 重硬门禁与统一神经总线 (/api/echo/*) ——
      if (isEchoQueryPath(p)) {
        const resolveVaultTicketSecret = () => {
          const envSec = typeof process.env.ECHO_RSI_TICKET_SECRET === 'string'
            ? process.env.ECHO_RSI_TICKET_SECRET.trim()
            : '';
          if (envSec.length >= 16) return envSec;
          const dDir = config && config.dataDir ? String(config.dataDir).trim() : '';
          if (!dDir) return null;
          const secFile = path.join(dDir, 'echo-vault-ticket.secret');
          try {
            if (fs.existsSync(secFile)) {
              const disk = String(fs.readFileSync(secFile, 'utf8') || '').trim();
              if (disk.length >= 32) return disk;
            }
          } catch { /* fail-closed below */ }
          if (readonlyEnabled()) return null;
          try {
            fs.mkdirSync(dDir, { recursive: true });
            const generated = crypto.randomBytes(32).toString('hex');
            try {
              fs.writeFileSync(secFile, generated, { mode: 0o600, flag: 'wx' });
              return generated;
            } catch (e) {
              if (e && e.code === 'EEXIST') {
                const raced = String(fs.readFileSync(secFile, 'utf8') || '').trim();
                if (raced.length >= 32) return raced;
              }
            }
          } catch { /* fail-closed */ }
          return null;
        };
        const vaultTicketSecret = p==='/api/echo/evidence-review' ? null : resolveVaultTicketSecret();
        // 统一鉴权口径：与 /api/echo/v31/overview 一致，对观测端点强制要求有效 token
        if ((p === '/api/echo/kernel/status' || p === '/api/echo/darwin/status' || p === '/api/echo/hmm/state') && !auth.ok(req, url)) {
          return json(res, 401, {
            ok: false,
            code: 'AUTH_REQUIRED',
            error: '该接口需要鉴权 token（请通过 x-soul-token 或 Authorization: Bearer 提供）',
          }, { 'Cache-Control': 'no-store' });
        }
        const handled = await handleEchoQueryHttp(req, res, {
          ...(p === '/api/echo/hybrid-search' && verifiedEchoCaller() ? { viewer: OWNER_VIEWER } : {}),
          config,
          hmmTracker,
          hmmDispatcher: pulseDispatcher,
          echoKernel: memoryKernel,
          ledgerService: localLedger,
          auth,
          vaultTicketSecret,
          verifyVaultApproval: ({ req: vaultReq, ticket, digest }) => {
            // 4 重硬门禁：X-Soul-Token（外层+checkVaultAuth）+ 本机环回 + 同源持久化高熵 HMAC-SHA256 验签 + 人工确认/CAS
            if (!isLoopbackReq(vaultReq)) return false;
            if (!vaultTicketSecret || !ticket || typeof ticket.signature !== 'string' || !/^[0-9a-f]{64}$/i.test(ticket.signature)) {
              return false;
            }
            if (typeof digest !== 'string' || !/^[0-9a-f]{64}$/i.test(digest)) return false;
            const expectedSig = crypto.createHmac('sha256', vaultTicketSecret).update(digest, 'utf8').digest();
            const actualSig = Buffer.from(ticket.signature, 'hex');
            return actualSig.length === expectedSig.length && crypto.timingSafeEqual(actualSig, expectedSig);
          },
          readonly: readonlyEnabled(),
        });
        if (handled) return;
      }
      if (p.startsWith('/api/echo/reranker/') && await handleRerankerHttp(req, res, { config, dataDir: config.dataDir, auth, isLoopbackReq, readonly: readonlyEnabled() })) return;

      // —— v2.0.0：极简应急健康页 /health-ui（纯原生桌面端为主，保留 <4KB 应急诊断口） ——
      if (p === '/health-ui' && (req.method === 'GET' || req.method === 'HEAD')) {
        const html = `<!doctype html><html lang="zh-CN"><head><meta charset="utf-8"><title>AgentSoul v4 · Emergency Health</title><style>body{background:#080b12;color:#eef3ff;font:14px/1.6 system-ui;padding:24px;max-width:720px;margin:auto}code{color:#3dd9b3}.card{background:#0f1420;border:1px solid #1e293b;border-radius:12px;padding:16px;margin:12px 0}</style></head><body><h2>AgentSoul v4 · 原生主程序应急健康口</h2><div class="card">桌面富界面已全面迁移至原生 Rust GPU 主程序 <code>AgentSoulNative.exe</code>（支持双主题与分层 Live2D）。<br>本页仅作为极端故障时的超轻量应急诊断与 API 入口。</div><pre id="out" class="card">加载中…</pre><script>fetch('/api/health').then(r=>r.json()).then(d=>{document.getElementById('out').textContent=JSON.stringify(d,null,2)}).catch(e=>{document.getElementById('out').textContent=String(e)})</script></body></html>`;
        const buf = Buffer.from(html, 'utf8');
        res.writeHead(200, { 'Content-Type': 'text/html; charset=utf-8', 'Content-Length': buf.length, 'Cache-Control': 'no-store' });
        return res.end(req.method === 'HEAD' ? undefined : buf);
      }

      // —— v2.0.0：可选模型目录与 5 档思考强度 (/api/models) ——
      if (p === '/api/models' && (req.method === 'GET' || req.method === 'HEAD')) {
        const models = listSelectableModels(config, { includeUnconfigured: true });
        const activeEntry = models.find((m) => m && m.active) || models[0] || null;
        const providers = [...new Set(models.map((m) => m && m.provider).filter(Boolean))];
        const body = JSON.stringify({
          ok: true,
          active: activeEntry
            ? {
                provider: activeEntry.provider,
                model: activeEntry.model,
                protocol: activeEntry.protocol,
                reasoningEffort: normalizeReasoningEffort(config && config.llm && config.llm.reasoningEffort) || 'off',
              }
            : null,
          reasoningLevels: ['off', 'low', 'medium', 'high', 'max'],
          providers,
          models,
        });
        res.writeHead(200, { 'Content-Type': 'application/json; charset=utf-8', 'Content-Length': Buffer.byteLength(body), 'Cache-Control': 'no-store' });
        return res.end(req.method === 'HEAD' ? undefined : body);
      }

      // —— v4.5.0：Soul VM 轻量内置虚拟机控制面 (/api/vms/*，强制回环 + 写面与截屏 X-Soul-Token 401 + SOUL_READONLY 403) ——
      if (p === '/api/vms' || p.startsWith('/api/vms/')) {
        if (!isLoopbackReq(req)) {
          return json(res, 403, { ok: false, code: 'LOOPBACK_ONLY', error: 'Soul VM 控制面仅允许本机回环访问' }, { 'Cache-Control': 'no-store' });
        }
        const isVmScreenCapture = /^\/api\/vms\/[^/]+\/screen\.png$/.test(p);
        const vmIsWrite = (req.method !== 'GET' && req.method !== 'HEAD') || isVmScreenCapture;
        if (vmIsWrite) {
          if (hasForbiddenQueryToken(url)) {
            return json(res, 401, {
              ok: false,
              code: 'QUERY_TOKEN_FORBIDDEN',
              error: '禁止通过 URL 查询参数传递认证凭据，请使用 X-Soul-Token 请求头',
            }, { 'Cache-Control': 'no-store' });
          }
          if (!isHeaderAuthorized(req)) {
            return json(res, 401, {
              ok: false,
              code: 'UNAUTHORIZED',
              error: 'missing-or-bad-token',
              hint: 'Soul VM 写与截屏接口需要通过 X-Soul-Token 或 Authorization: Bearer 请求头提供有效宿主鉴权 token',
            }, { 'Cache-Control': 'no-store' });
          }
          if (readonlyEnabled()) {
            return json(res, 403, rejection('http', classifyHttp(req.method, p), { method: req.method, path: p }), { 'Cache-Control': 'no-store' });
          }
        }
        const vmDataDir = (config && config.dataDir) || process.env.AGENT_SOUL_DATA || path.join(appRoot(), 'data');
        const vmHandled = await handleVmHttp(req, res, {
          pathname: p,
          dataDir: vmDataDir,
          readBody,
          json,
        });
        if (vmHandled) return;
      }

      // —— v4.3.2 Wave 11 / v4.5.0：Harness 重启就绪度、排空控制、工作区巡检与项目执行账本 (/api/harness/{readiness,drain,workspace,projects}) ——
      if (p === '/api/harness/readiness' || p === '/api/harness/drain' || p === '/api/harness/workspace' || p === '/api/harness/projects') {
        if (await handleHarnessApi(req, res, p, { harnessRuntime, pluginHost, workspace: codingRepoRoot, dataDir: (config && config.dataDir) || null, auth })) return;
      }

      // —— v2.0.0：内置 Harness 六槽位/前缀缓存遥测与会话模型/思考强度 (/api/harness/engine & /api/harness/model) ——
      if (p === '/api/harness/engine' && (req.method === 'GET' || req.method === 'HEAD')) {
        const sid = String(url.searchParams.get('sessionId') || '').trim();
        const snap = (harnessRuntime && typeof harnessRuntime.getSessionEngineSnapshot === 'function')
          ? harnessRuntime.getSessionEngineSnapshot(sid)
          : { ok: true, sessionId: sid || null, active: false, cache: null, sixSlotBreakdown: null, subtasks: [] };
        const body = JSON.stringify(snap);
        res.writeHead(200, { 'Content-Type': 'application/json; charset=utf-8', 'Content-Length': Buffer.byteLength(body), 'Cache-Control': 'no-store' });
        return res.end(req.method === 'HEAD' ? undefined : body);
      }
      if (p === '/api/harness/model' && req.method === 'POST') {
        if (readonlyEnabled()) {
          return json(res, 403, { ok: false, reason: 'UNAVAILABLE', code: 'SOUL_READONLY', error: '只读模式禁止修改会话模型配置' });
        }
        const body = await readBody(req);
        const sid = String((body && body.sessionId) || '').trim();
        if (!sid) return json(res, 400, { ok: false, error: '缺 sessionId' });
        const patch = {};
        if (body.provider !== undefined) patch.provider = String(body.provider || '').trim();
        if (body.model !== undefined) patch.model = String(body.model || '').trim();
        if (body.reasoningEffort !== undefined) {
          patch.reasoningEffort = body.reasoningEffort;
        }
        if (harnessRuntime && typeof harnessRuntime.setSessionModelConfig === 'function') {
          const updated = harnessRuntime.setSessionModelConfig(sid, patch);
          return json(res, updated && updated.ok === false ? 400 : 200, updated);
        }
        return json(res, 503, { ok: false, error: 'harnessRuntime 尚未就绪' });
      }

      // —— 一键全局模型同步 & aurabot 跟随宿主模型（打通 核心config.llm ↔ 会话覆盖 ↔ aurabot 三处存储）——
      if ((p === '/api/model/global' || p === '/api/model/follow-host') && req.method === 'POST') {
        if (!auth.ok(req, url)) {
          return json(res, 401, {
            ok: false,
            code: 'AUTH_REQUIRED',
            error: '该接口需要鉴权 token（请通过 x-soul-token 或 Authorization: Bearer 提供）',
          }, { 'Cache-Control': 'no-store' });
        }
        if (readonlyEnabled()) {
          return json(res, 403, { ok: false, reason: 'UNAVAILABLE', code: 'SOUL_READONLY', error: '只读模式禁止修改全局模型配置' });
        }
        try {
          const body = (await readBody(req)) || {};
          const isFollow = p === '/api/model/follow-host' || body.mode === 'follow-host';
          const { syncGlobalModel } = await import('../harness/global-model-sync.mjs');
          const resolveCanonical = (targetPath) => {
            let cur = path.resolve(targetPath);
            const suffix = [];
            while (!fs.existsSync(cur)) {
              const parent = path.dirname(cur);
              if (parent === cur) break;
              suffix.unshift(path.basename(cur));
              cur = parent;
            }
            let base = cur;
            try { base = fs.realpathSync(cur); } catch { base = path.resolve(cur); }
            return suffix.length ? path.join(base, ...suffix) : base;
          };
          const allowedRoots = [
            resolveCanonical(appRoot()),
            config && config.dataDir ? resolveCanonical(config.dataDir) : null,
          ].filter(Boolean);
          const isInsideAllowedRoot = (candidate) => {
            const resolved = resolveCanonical(candidate);
            return allowedRoots.some((root) => resolved === root || resolved.startsWith(root + path.sep));
          };
          let customAbFile = null;
          if (typeof body.aurabotConfigFile === 'string' && body.aurabotConfigFile.trim()) {
            const rawCandidate = path.resolve(body.aurabotConfigFile.trim());
            if (!isInsideAllowedRoot(rawCandidate)) {
              return json(res, 400, { ok: false, code: 'INVALID_CONFIG_PATH', error: 'aurabotConfigFile 必须位于应用目录或 dataDir 内' });
            }
            customAbFile = rawCandidate;
          }
          const abCandidates = [
            customAbFile,
            process.env.AURABOT_CONFIG_FILE ? path.resolve(process.env.AURABOT_CONFIG_FILE) : null,
            config && config.dataDir ? path.join(config.dataDir, 'aurabot', 'config.json') : null,
            path.join(appRoot(), 'data', 'aurabot', 'config.json'),
          ].filter(Boolean);
          const abFile = abCandidates.find((f) => fs.existsSync(f)) || abCandidates[0];
          const result = await syncGlobalModel({
            mode: isFollow ? 'follow-host' : 'fixed',
            model: body.model,
            provider: body.provider,
            reasoningEffort: body.reasoningEffort,
            sessionOverridePolicy: body.sessionOverridePolicy === 'clear' ? 'clear' : (isFollow ? 'clear' : 'unify'),
            mainConfigFile: configFile(),
            aurabotConfigFile: abFile,
            harnessRuntime,
            reloadCoreLlm: async () => {
              if (typeof reloadLlmFromConfigDisk === 'function') {
                await reloadLlmFromConfigDisk(configFile());
              }
            },
          });
          return json(res, result.ok ? 200 : 500, result);
        } catch (e) {
          return json(res, 500, { ok: false, error: String((e && e.message) || e) });
        }
      }

      // —— v2.0.0：四域分层存储健康体检与库维护 (/api/storage/health & /api/storage/maintain) ——
      // ★ 独立 worker_threads + 30s 单飞行缓存 + fast 大库零全表扫通道，严格保证 HTTP 主事件循环 0ms 阻塞
      if (!globalThis.__storageHealthCache) {
        globalThis.__storageHealthCache = { at: 0, key: '', statusCode: 200, payload: null, inflight: null };
      }
      if (p === '/api/storage/health' && (req.method === 'GET' || req.method === 'HEAD')) {
        const metaPath = extractMetaPath(resolveMetaDbPath(config));
        const libraryDir = metaPath ? path.dirname(metaPath) : null;
        const freshHealth = url.searchParams.get('fresh') === '1';
        const cacheKey = `${libraryDir || ''}::${metaPath || ''}`;
        const shc = globalThis.__storageHealthCache;

        if (!freshHealth && shc.payload && shc.key === cacheKey && Date.now() - shc.at < 30000) {
          const body = JSON.stringify(shc.payload);
          res.writeHead(shc.statusCode || 200, { 'Content-Type': 'application/json; charset=utf-8', 'Content-Length': Buffer.byteLength(body), 'Cache-Control': 'no-store' });
          return res.end(req.method === 'HEAD' ? undefined : body);
        }

        const runWorkerHealth = () => new Promise((resolve) => {
          if (!metaPath || !fs.existsSync(metaPath)) {
            return resolve({
              statusCode: 404,
              report: { ok: false, code: 'META_DB_NOT_FOUND', error: 'meta.sqlite not found at: ' + String(metaPath) },
            });
          }
          const workerUrl = pathToFileURL(path.resolve(HERE, '../db/storage-health-worker.mjs'));
          let settled = false;
          let worker = null;
          const finish = (out) => {
            if (settled) return;
            settled = true;
            clearTimeout(timer);
            if (worker) { try { worker.terminate(); } catch { /* ignore */ } }
            resolve(out);
          };
          const timer = setTimeout(() => {
            finish({
              statusCode: 504,
              report: { ok: false, code: 'STORAGE_HEALTH_TIMEOUT', error: '四域存储体检超时（25000ms），主事件循环未受阻塞' },
            });
          }, 25000);
          timer.unref?.();
          try {
            worker = new Worker(workerUrl, {
              workerData: { libraryDir, metaPath },
              execArgv: [],
            });
            worker.on('message', (msg) => {
              if (msg && msg.ok && msg.report) {
                const statusCode = msg.report.ok === false ? 503 : 200;
                finish({ statusCode, report: msg.report });
              } else {
                const statusCode = (msg && msg.code === 'META_DB_NOT_FOUND') ? 404 : 503;
                finish({ statusCode, report: { ok: false, code: (msg && msg.code) || 'STORAGE_HEALTH_ERROR', error: (msg && msg.error) || '四域存储体检失败' } });
              }
            });
            worker.on('error', (err) => {
              finish({
                statusCode: 503,
                report: { ok: false, code: 'STORAGE_HEALTH_WORKER_ERROR', error: String((err && err.message) || err).slice(0, 200) },
              });
            });
            worker.on('exit', (code) => {
              if (!settled) {
                finish({
                  statusCode: 503,
                  report: { ok: false, code: 'STORAGE_HEALTH_WORKER_EXIT', error: `存储体检工作线程异常退出 (${code})` },
                });
              }
            });
          } catch (err) {
            finish({
              statusCode: 503,
              report: { ok: false, code: 'STORAGE_HEALTH_SPAWN_ERROR', error: String((err && err.message) || err).slice(0, 200) },
            });
          }
        });

        let out;
        if (!freshHealth && shc.inflight && shc.key === cacheKey) {
          out = await shc.inflight;
        } else {
          const pReq = runWorkerHealth();
          shc.key = cacheKey;
          shc.inflight = pReq;
          try {
            out = await pReq;
            if (out && out.statusCode === 200 && out.report && out.report.ok !== false) {
              shc.at = Date.now();
              shc.statusCode = out.statusCode;
              shc.payload = out.report;
            }
          } finally {
            if (shc.inflight === pReq) shc.inflight = null;
          }
        }
        const body = JSON.stringify(out.report);
        res.writeHead(out.statusCode, { 'Content-Type': 'application/json; charset=utf-8', 'Content-Length': Buffer.byteLength(body), 'Cache-Control': 'no-store' });
        return res.end(req.method === 'HEAD' ? undefined : body);
      }
      if (p === '/api/storage/maintain' && req.method === 'POST') {
        if (readonlyEnabled()) {
          return json(res, 403, { ok: false, reason: 'UNAVAILABLE', code: 'SOUL_READONLY', error: '只读模式禁止执行库维护写操作' });
        }
        const metaPath = extractMetaPath(resolveMetaDbPath(config));
        if (!metaPath || !fs.existsSync(metaPath)) {
          return json(res, 404, { ok: false, error: '未找到 meta.sqlite' });
        }
        let db = null;
        try {
          db = openDatabase(metaPath, { readOnly: false });
          const resMaint = runDatabaseMaintenance(db, { readonly: false, vacuum: false });
          return json(res, 200, { ok: true, ...resMaint });
        } catch (err) {
          return json(res, 500, { ok: false, error: String((err && err.message) || err).slice(0, 200) });
        } finally {
          if (db) try { db.close(); } catch { /* ignore */ }
        }
      }

      // —— v2.0.0：灵魂方舟 Soul Ark 一键脱敏打包 / 校验 / 恢复 (/api/ark/*) ——
      if (p === '/api/ark/verify' && (req.method === 'GET' || req.method === 'HEAD')) {
        const arkPath = String(url.searchParams.get('path') || '').trim();
        if (!arkPath) return json(res, 400, { ok: false, error: '缺 path 参数' });
        const result = verifySoulArk(arkPath);
        const body = JSON.stringify(result);
        res.writeHead(result.ok ? 200 : 400, { 'Content-Type': 'application/json; charset=utf-8', 'Content-Length': Buffer.byteLength(body), 'Cache-Control': 'no-store' });
        return res.end(req.method === 'HEAD' ? undefined : body);
      }
      if (p === '/api/ark/export' && req.method === 'POST') {
        if (readonlyEnabled()) {
          return json(res, 403, { ok: false, reason: 'UNAVAILABLE', code: 'SOUL_READONLY', error: '只读模式禁止导出落盘灵魂方舟' });
        }
        const body = await readBody(req);
        const outDir = String((body && body.outDir) || path.join(config.dataDir || appRoot(), 'soul-arks')).trim();
        const label = String((body && body.label) || '').trim();
        const metaPath = extractMetaPath(resolveMetaDbPath(config));
        const graphPath = metaPath ? path.join(path.dirname(metaPath), 'echo-graph.db') : null;
        const result = exportSoulArk({
          config,
          metaDb: metaPath && fs.existsSync(metaPath) ? metaPath : null,
          graphDb: graphPath && fs.existsSync(graphPath) ? graphPath : null,
          outDir,
          label,
        });
        return json(res, result.httpStatus || (result.ok ? 200 : 400), result);
      }
      if (p === '/api/ark/import' && req.method === 'POST') {
        if (readonlyEnabled()) {
          return json(res, 403, { ok: false, reason: 'UNAVAILABLE', code: 'SOUL_READONLY', error: '只读模式禁止执行灵魂方舟导入接口' });
        }
        const body = await readBody(req);
        const arkPath = String((body && body.arkPath) || '').trim();
        const targetDir = String((body && body.targetDir) || '').trim();
        const dryRun = Boolean(body && body.dryRun === true);
        if (!arkPath) return json(res, 400, { ok: false, error: '缺 arkPath' });
        const result = importSoulArk({ arkPath, targetDir: targetDir || path.join(config.dataDir || appRoot(), 'soul-ark-restored'), dryRun });
        return json(res, result.ok ? 200 : 400, result);
      }

      // —— 器官状态（六张卡，2 秒单飞行缓存 + 并行 Rust 异步扫描，彻底消除 12000ms 超时） ——
      if (!globalThis.__organsCache) globalThis.__organsCache = { at: 0, payload: null, inflight: null };
      if (p === '/api/organs' && req.method === 'GET') {
        const freshOrgans = url.searchParams.get('fresh') === '1';
        const oc = globalThis.__organsCache;
        if (!freshOrgans && oc.payload && Date.now() - oc.at < 2000) {
          return json(res, 200, oc.payload);
        }
        if (!freshOrgans && oc.inflight) {
          return json(res, 200, await oc.inflight);
        }
        const computeOrgans = async () => {
        const out = [];
        const safe = (f) => { try { return f(); } catch (e) { return { error: String(e && e.message || e) }; } };

        // ① 换气 —— 两条一手源，与状态台共用 organs/huanqi-read.mjs（一处实现）
        // ★★ 2026-11-10（死读数修复之一）：这里原来取 d.streak —— 判定器上**没有**这个字段
        //   （真实字段是 stalled，见 organs/huanqi.mjs:172），而 loop.__huanqiByRound 当时也没人赋值。
        //   两处错叠在一起，结果恒为 0，界面上长期写着「0 / 3」。
        out.push(safe(() => huanqiCard(readHuanqi({ map: loop && loop.__huanqiByRound }))));

        // ② 自主
        out.push(safe(() => {
          if (!autonomy) return { name: '自主', key: 'autonomy', value: '—', note: '未接入', level: 'ok' };
          const c = autonomy.check();
          // ★ 2026-11-10 D 切片：卡上必须能看见**目标**与**真值来源** ——
          //   否则「unknown」看起来像坏了，而它其实是「没有 targetSession / 宿主没上报」。
          // ★ 2026-11-11：目标现在有三种来源（固定 / 跟随 lead / 解析不出），卡上要能分开 ——
          //   「跟随 lead 但还没解析到」跟「没配目标」是两件事，混在一起就没人能判断通不通。
          const tgt = String(autonomy.config.targetSession || '').trim();
          const rt = c.target || null;
          const targetText = tgt
            ? '固定 ' + tgt
            : (rt && rt.ok
              ? '跟随 lead ' + rt.sessionId
              : '跟随 lead（未解析：' + String((rt && rt.why) || '还没读过心跳').slice(0, 80) + '）');
          const ha = c.hostActivity;
          const sub = targetText
            + ' · ' + (ha && ha.ok ? '宿主上报 ' + Math.round(ha.minutes) + ' 分钟前活动' : '拿不到宿主上报（UNKNOWN）')
            + ' · ' + (autonomy.state.runsToday || 0) + '/' + autonomy.config.maxRunsPerDay;
          return { name: '自主', key: 'autonomy', value: c.phase, note: c.reason + '（' + sub + '）', level: c.phase === 'autonomous' ? 'warn' : 'ok' };
        }));

        // ③ 唤醒台账 —— 当前Core所有的v4 soul_waker Ledger，与MCP和HTTP决策共用实例。
        out.push(safe(() => wakerCard(readWakerLedger({ ledger }))));

        // ④ 压缩水位
        out.push(safe(() => {
          const pr = persona ? persona.render() : null;
          const win = (config.context && config.context.windowTokens) || 1048576;
          
          // ★ 2026-11-07 修的真 bug：原来 pct 算的是 pr.used（**字节**）÷ win（**token**）。
          //   两种单位相除，CJK 下大约高估 3 倍 —— 而这个数字是「水位」，
          //   高估它等于让人以为自己快满了，然后开始缩。**那把尺子一错，判断就全错。**
          //   人格层有它自己的预算，用字节比字节；水位的 token 口径在砚台那张卡里，各标各的尺子。
          const pct = pr && pr.budget ? (pr.used / pr.budget * 100).toFixed(1) : '0';
          const wm = watermarkOf(pr ? pr.used : 0, (pr && pr.budget) || win);
          return { name: '人格占比', key: 'watermark', value: pct + '%', note: (pr ? pr.used : 0) + 'B / 预算 ' + (pr ? pr.budget : 0) + 'B（字节 ÷ 字节）' + (pr && pr.dropped && pr.dropped.length ? '（丢 ' + pr.dropped.length + ' 项）' : ''), level: wm ? wm.level : 'ok' };
        }));

        // ⑤⑦ 并行调用 Rust 内核的书房扫描 + 换气诊断（单次限时 1500ms，不串联阻塞）
        const ownSoulRoot = (config.soul && config.soul.root) || devPathOr('soulRoot', null);
        const needKernelSoul = (!soulIdx || !soulIdx.stats().files) && ownSoulRoot && kernel && kernel.isReady && kernel.isReady();
        const needKernelDiag = kernel && kernel.isReady && kernel.isReady();
        const [kernelSoul, kernelDiag] = await Promise.all([
          needKernelSoul ? kernel.soulScan({ root: ownSoulRoot, ttl: (config.soul && config.soul.ttl) || 5000 }, 1500).catch(() => null) : Promise.resolve(null),
          needKernelDiag ? kernel.diagnose({ cached: true, limit: 30 }, 1500).catch(() => null) : Promise.resolve(null),
        ]);
        out.push(safe(() => {
          const own = config.soul && config.soul.root;
          const root = own || devPathOr('soulRoot', null);
          if (!root) return { name: '书房', key: 'soul', value: '—', note: '未配置（config.soul.root，且本机没有默认书房）', level: 'ok' };
          const via = own ? '' : ('自动发现' + ' · ');
          if (kernelSoul && kernelSoul.ok && kernelSoul.data && kernelSoul.data.files) {
            const d = kernelSoul.data;
            return {
              name: '书房', key: 'soul', value: d.files + ' 文件',
              note: via + d.mb + 'MB · Rust 扫描 ' + d.tookMs + 'ms',
              level: 'ok',
            };
          }
          if (!soulIdx) {
            soulIdx = new SoulIndex(root, {
              ttl: (config.soul && config.soul.ttl) || 5000,
              cacheDir: config.dataDir,
            });
            if (typeof soulIdx.loadManifestFromCache === 'function') soulIdx.loadManifestFromCache();
          }
          const st = soulIdx.stats();
          if (!st.files) {
            return { name: '书房', key: 'soul', value: '—', note: via + '清单还没建立（等预热或后台核对）', level: 'warn' };
          }
          return {
            name: '书房', key: 'soul', value: st.files + ' 文件',
            note: via + st.mb + 'MB'
              + (st.manifestFromCache ? ' · 清单来自缓存（后台核对中）' : ' · 清单已核对')
              + (st.contentLoaded ? ' · 内容已就位 ' + st.contentLoadedMs + 'ms' : ' · 内容按需加载'),
            level: 'ok',
          };
        }));

        // ⑥ 思考退化 —— 宿主上报 state 的判据结果（器官在 organs/degradation.mjs）
        out.push(safe(() => {
          const snap = degradation && degradation.snapshot ? degradation.snapshot() : null;
          const th = (config.organs && config.organs.degradation && config.organs.degradation.interveneAt) || DEGRADATION_DEFAULT.interveneAt;
          const card = degradationCard(snap, th);
          // ★ 没有宿主上报过时，note 说明「等数据」，不留一个会让人误读的 0 分
          return card;
        }));

        // ⑦ 换气诊断 —— 已与 ⑤ 并行完成 Rust 内核非阻塞异步扫描
        out.push(safe(() => {
          if (kernelDiag && kernelDiag.ok) {
            if (kernelDiag.pending) {
              return { name: '换气诊断', key: 'diagnose', value: '扫描中…', note: 'Rust 内核正在后台流式扫描最新会话（' + (kernelDiag.session || '') + '）', level: 'ok' };
            }
            const total = kernelDiag.total || 0;
            const by = kernelDiag.byKind || {};
            const parts = Object.entries(by).map(([k, v]) => k + ' ' + v).join(' · ');
            const alive = (kernelDiag.items || []).filter((c) => c.alive !== false).length;
            return {
              name: '换气诊断',
              key: 'diagnose',
              value: total + ' 段',
              note: (total ? (parts + '　★ ' + alive + ' 段要管') : '没发现可疑段') + ' · Rust ' + (kernelDiag.tookMs || 0) + 'ms',
              level: alive > 5 ? 'warn' : 'ok',
            };
          }
          const TTL = 10 * 60 * 1000;
          const c = globalThis.__diagCache;
          if (!c || Date.now() - c.at > TTL) {
            const list = Array.isArray(store.listCache) ? store.listCache : null;
            if (!list) {
              if (typeof store.listAsync === 'function' && !globalThis.__diagListBgRunning) {
                globalThis.__diagListBgRunning = true;
                store.listAsync({ eventLoopGuard }).catch(() => {}).finally(() => {
                  globalThis.__diagListBgRunning = false;
                });
              }
              if (!c) {
                return { name: '换气诊断', key: 'diagnose', value: '扫描中…', note: '会话目录后台索引中', level: 'ok' };
              }
            } else {
              const target = [...list].sort((x, y) => (y.mtime || 0) - (x.mtime || 0))[0];
              if (!target) return { name: '换气诊断', key: 'diagnose', value: '—', note: '没有会话', level: 'ok' };
              // 始终后台异步诊断，杜绝在请求线程同步 store.load() 阻塞事件循环
              if (!globalThis.__diagBgRunning) {
                globalThis.__diagBgRunning = true;
                setImmediate(() => {
                  try {
                    const st = store.load(target.id);
                    const r = diag(st && st.frames ? st.frames : []);
                    globalThis.__diagCache = { at: Date.now(), r, sid: target.id };
                  } catch {}
                  globalThis.__diagBgRunning = false;
                });
              }
              if (!c) {
                const mb = Math.round((target.bytes || 0) / 1048576);
                return {
                  name: '换气诊断',
                  key: 'diagnose',
                  value: '扫描中…',
                  note: mb > 0 ? ('会话后台诊断中（' + mb + 'MB）') : '会话后台诊断中',
                  level: 'ok',
                };
              }
            }
          }
          const cc = globalThis.__diagCache;
          const n = cc && cc.r ? cc.r.candidates.length : 0;
          const by = (cc && cc.r && cc.r.stats && cc.r.stats.byKind) || {};
          const parts = Object.entries(by).map(([k, v]) => k + ' ' + v).join(' · ');
          const alive = (cc && cc.r ? cc.r.candidates : []).filter((c) => c.alive !== false).length;
          return {
            name: '换气诊断',
            key: 'diagnose',
            value: n + ' 段',
            note: n ? (parts + '　★ ' + alive + ' 段要管') : '没发现可疑段',
            level: alive > 5 ? 'warn' : 'ok',
          };
        }));

        return { at: new Date().toISOString(), organs: out };
        };
        oc.inflight = computeOrgans()
          .then((payload) => { globalThis.__organsCache = { at: Date.now(), payload, inflight: null }; return payload; })
          .catch((e) => { oc.inflight = null; throw e; });
        return json(res, 200, await oc.inflight);
      }

      // —— 健康 ——
      // ★★ 2026-11-07 加：**「谁连着」这件事本来就该有个接口**。
      //
      //   原来只有 control.snapshot() 方法，没有任何路由暴露它 ——
      //   于是「桥接插件连上没有」只能靠翻日志猜。
      //   而日志是 `>> gui.log` 重定向的，**stdout 块缓冲**：连接建立了 hello 也打了，
      //   但文件里可能几十分钟不出现（node 写 pipe/file 是 4KB~64KB 才 flush）。
      //   ★ 判据不能建立在「日志里有没有」上，要能当场问出来。
      // ★★ 2026-11-07 加：诊断详情。organs 那张卡只显示汇总，详情走这里。
      //   ★ 为什么要单独一个接口而不是塞进 /api/organs：
      //     卡片要快（460ms 可接受），详情会跑全量 + 可能几十条，
      //     **把「快的那部分」和「慢的那部分」分开**，页面才不会一起卡。
      if (p === '/api/diagnose') {
        const u = new URL(req.url, 'http://x');
        const wantSid = u.searchParams.get('session') || '';
        const wantKind = u.searchParams.get('kind') || '';
        const rawLim = u.searchParams.get('limit');
        const parsedLim = (rawLim === null || rawLim === undefined || String(rawLim).trim() === '') ? NaN : Number(rawLim);
        const lim = Number.isFinite(parsedLim) && parsedLim > 0 ? Math.max(1, Math.min(200, Math.floor(parsedLim))) : 30;
        try {
          if (kernel && kernel.isReady && kernel.isReady()) {
            const kd = await kernel.diagnose({ session: wantSid, kind: wantKind, limit: lim, cached: false }, 8000).catch(() => null);
            if (kd && kd.ok !== undefined) return json(res, 200, kd);
          }
          const list = store.list();
          let target = null;
          if (wantSid) {
            target = list.find((x) => x.id === wantSid) || list.find((x) => x.id.includes(wantSid));
          } else {
            target = [...list].sort((x, y) => (y.mtime || 0) - (x.mtime || 0))[0];
          }
          if (!target) return json(res, 200, { ok: false, error: '没有会话' });
          const st = store.load(target.id);
          if (!st || !Array.isArray(st.frames)) return json(res, 200, { ok: false, error: '读不出帧' });
          const r = diag(st.frames);
          let cands = r.candidates;
          if (wantKind) cands = cands.filter((c) => c.kind === wantKind);
          return json(res, 200, {
            ok: true,
            session: target.id,
            frames: r.frames,
            total: cands.length,
            byKind: r.stats.byKind,
            note: '这些是「值得看一眼的段落」，不是判决。点门牌会去 memq open 看原文 —— 要删要留由人定。',
            items: cands.slice(0, lim),
          });
        } catch (e) {
          return json(res, 500, { ok: false, error: String(e && e.message || e) });
        }
      }

      // ── 定点清理回执（2026-11-10 · E 切片）──────────────────────────────
      //
      // ★ 只读。**这里没有触发清理的路由** —— 清理只能由 agent 经 MCP 的 soul_cleanup 发起，
      //   因为那条路有 manifest 判「这是写面」、有宿主能力筛选、有回执核对。
      //   给 HTTP 再开一个 POST = 第二条入口、第二套判据，正是这个项目反复付代价的形状。
      // ★ 返回「最近一条 + 历史 + 失败原因」：失败也要看得见，否则人只会以为「没跑过」。
      if (p === '/api/cleanup' && req.method === 'GET') {
        const st = readCleanupState({ dataDir: config.dataDir });
        return json(res, 200, {
          at: new Date().toISOString(),
          ...st,
          note: st.ok
            ? '回执来自宿主 pruner/targeted-cleanup 的真实返还；pointer 形如 log:<session>#seq=<n> 可直接回取'
            : '还没有可信回执（文件不存在 / 读不出）—— 这是 UNKNOWN，不是「清理失败」',
        });
      }

      // ── 回声哨兵（2026-11-10 · F 切片）────────────────────────────────
      //
      // ★ 默认只读**已落盘的结果**；?refresh=1 才真的跑一次探测（并等它跑完再回，便于取证）。
      // ★ 没有结果、或结果过期时，顺手起一条后台探测，但**立刻**返回当前读数 + probing:true ——
      //   不让一个读接口被 2 秒的体检拖住，也不拿旧结果冒充现在。
      if (p === '/api/echo-sentinel' && req.method === 'GET') {
        if (!echoSentinel) {
          return json(res, 200, { ok: false, state: 'unknown', why: '哨兵没接（createServer 没收到 echoSentinel）' });
        }
        const u = new URL(req.url, 'http://x');
        const wantRefresh = u.searchParams.get('refresh') === '1';
        let probing = false;
        if (wantRefresh) {
          probing = true;
          await echoSentinel.probe('refresh').catch(() => null);
          probing = false;
        }
        const cur = readEchoSentinel({
          dataDir: config.dataDir,
          ttlMs: echoSentinel.ttlMs,
        });
        if (!wantRefresh && (!cur.ok || cur.stale)) {
          echoSentinel.probeInBackground(cur.ok ? 'stale' : 'first-read');
          probing = true;
        }
        return json(res, 200, {
          at: new Date().toISOString(),
          ok: cur.ok,
          state: cur.state,
          resultAt: cur.at,
          ageMs: cur.ageMs,
          stale: cur.stale,
          why: cur.why,
          file: cur.file,
          ttlMs: echoSentinel.ttlMs,
          doctorPath: echoSentinel.doctorPath || null,
          probing,
          record: cur.record,
        });
      }

      if (p === '/api/llm/providers' && req.method === 'GET') {
        const list = (llm && typeof llm.listProviders === 'function') ? llm.listProviders() : [];
        let winInfo = resolveEffectiveContextWindow({ config, llm });
        if (
          url.searchParams.get('probe') !== '0'
          && winInfo.contextWindowSource !== 'user'
          && winInfo.contextWindowSource !== 'upstream'
          && llm
          && typeof llm.probeUpstreamContextWindow === 'function'
        ) {
          await llm.probeUpstreamContextWindow({ timeoutMs: 1200 }).catch(() => null);
          winInfo = resolveEffectiveContextWindow({ config, llm });
        }
        return json(res, 200, {
          ok: true,
          activeProvider: llm?.provider || config?.llm?.provider || null,
          activeModel: llm?.model || config?.llm?.model || null,
          activeContextWindow: winInfo.contextWindow,
          activeContextWindowSource: winInfo.contextWindowSource,
          activeContextWindowWarning: winInfo.warning,
          providers: list,
        });
      }
      if (p === '/api/llm/models' && req.method === 'GET') {
        const wantProv = url.searchParams.get('provider') || '';
        const list = (llm && typeof llm.listModels === 'function') ? llm.listModels(wantProv) : [];
        return json(res, 200, { ok: true, activeProvider: llm?.provider || null, activeModel: llm?.model || null, models: list });
      }

      if (p === '/api/control') {
        if (!control) return json(res, 200, { enabled: false, hosts: [], note: '控制通道没接（createServer 没收到 control）' });
        const hosts = control.snapshot();
        return json(res, 200, {
          enabled: true,
          // ★ connected 只数「已经 hello 过」的 —— 连上但没自报家门的不能算可用
          connected: hosts.filter((h) => h.host && h.host !== '(未 hello)').length,
          hosts,
        });
      }

      // —— 会话调度（2026-11-12）——
      //   GET  只读观测面：谁能接、最近一次成败、四个动作各调了几次。**没有正文**。
      //   POST 派活：{ action, chatId?, sessionId?, text?, preset?, level? }
      //        回的是**器官的判定**，不是宿主原始帧 —— 判据在 session-dispatch 里，这里不复述。
      //   ★ 动作走白名单，不拿 body.action 直接当键去取函数（原型上的 constructor 也会被点中）。
      if (p === '/api/session') {
        if (req.method === 'GET') return json(res, 200, { ok: true, ...sessionDispatch.view() });
        if (req.method === 'POST') {
          let body = {};
          try { body = (await readBody(req)) || {}; } catch { body = {}; }
          const action = String(body.action || '').trim();
          if (SESSION_ACTIONS.indexOf(action) < 0) {
            return json(res, 400, {
              ok: false, error: 'action 只认 ' + SESSION_ACTIONS.join(' / ') + '（拿到 ' + JSON.stringify(action) + '）',
            });
          }
          const input = {};
          for (const k of ['chatId', 'sessionId', 'text', 'preset', 'level', 'meta']) {
            if (body[k] !== undefined && body[k] !== null) input[k] = body[k];
          }
          const r = await sessionDispatch[action](input);
          return json(res, r && r.ok ? 200 : 400, r);
        }
        return json(res, 405, { ok: false, error: '/api/session 只认 GET / POST' });
      }

      // —— 运行状态（2026-11-10 · 概览状态面板）——
      //
      // 四块，两个侧，**全部只读**：
      //   v4 侧  控制通道（谁连上来了、meta、最近错误）· 模型（调用/失败/耗时/usage）
      //   DSH 侧 MCP Hub（服务与工具）· 心跳倒计时（DSH 插件自己的计时器）
      //
      // ★ 为什么不并进 /api/overview：那一页缓存 30 秒，而倒计时要每秒都新。
      // ★ 这里没有第二条路径能写：没有 POST 分支、没有 connect / reconnect、不碰自主开关。
      //   MCP Hub 的写路由（POST/PATCH/DELETE）一条都没接。
      // ★★★ 2026-11-13：自主状态直读接口 —— 回答「账本到底接手了没」。
  //
  //   为什么要有它：`/api/runtime-status` 里的心跳格是**快照**（tick 之前拍的），
  //   而「lead 解析到没」要等 60 秒 tick 才更新一次。靠界面猜太慢。
  //   ★ 这里直接吐两样：leadTarget 的 last（谁给的答案）+ autonomy 的 check（现在该不该动）
  //     —— 都不写盘，可以放心轮询。
  if (p === '/api/autonomy' && req.method === 'GET') {
    const nowMs = Date.now()
    let lead = null, verdict = null, leadErr = null, verdictErr = null
    try {
      const lt = globalThis.__leadTarget
      if (lt && typeof lt.current === 'function') lead = lt.current(nowMs)
      else leadErr = 'globalThis.__leadTarget 没挂上'
    } catch (e) { leadErr = String((e && e.message) || e).slice(0, 160) }
    try {
      if (autonomy && typeof autonomy.check === 'function') verdict = autonomy.check(nowMs)
      else verdictErr = 'autonomy 没接上'
    } catch (e) { verdictErr = String((e && e.message) || e).slice(0, 160) }
    return json(res, 200, {
      ok: true,
      at: new Date(nowMs).toISOString(),
      // ① lead 是谁给的：dsh:/heartbeat/auto（宿主）还是 ledger:last-lead（账本）
      lead,
      leadErr,
      // ② 现在该不该动（phase / reason / idleMinutes / targetSession）
      verdict,
      verdictErr,
      // ③ 一眼看结论
      leadSource: lead && lead.leadSource ? lead.leadSource : null,
      resolved: Boolean(lead && lead.ok && lead.sessionId),
      phase: verdict && verdict.phase ? verdict.phase : null,
      idleMinutes: verdict && Number.isFinite(verdict.idleMinutes) ? verdict.idleMinutes : null,
      reason: verdict && verdict.reason ? String(verdict.reason).slice(0, 200) : null,
      targetSession: verdict && verdict.targetSession ? verdict.targetSession : (lead && lead.sessionId) || null,
    })
  }
  if (p === '/api/runtime-status' && req.method === 'GET') {
        try {
          return json(res, 200, await collectRuntimeStatus());
        } catch (e) {
          return json(res, 500, {
            error: String((e && e.message) || e),
            hint: '运行状态聚合失败 —— 这一屏宁可空着，也不填假数',
          });
        }
      }

      // ★★ 2026-11-10 身份契约（壳的启动链靠它，见 build/Shell.cs WaitHealthy）：
      //   health 必须自报 **service + pid** —— 只回 ok:true 的应答**证明不了是谁**。
      //
      //   事故形状（data\_bench 里留了现场）：上一个慢 core 占着 7310，
      //   壳起的真 core 因 EADDRINUSE 退出；而壳只认 "ok":true，
      //   于是把那个**不是自己启动的**进程当成 core，导航到它的 404 页面（白屏 "nope"）。
      //
      //   ★ 判据只能落在「这个 pid 是不是我刚起的那个子进程」上：
      //     · pid 对不上 → 端口被别的进程占着，壳必须报错，**不许导航**；
      //     · pid 不在 → 无法证明身份，壳同样不许认（契约是必填，不是可选）。
      //   ★ 这里只加字段，不动任何业务逻辑 —— health 的其余读者
      //     （mcp-proxy 的「像不像 agent-soul」探测、面板 health）只增不减，全部不受影响。
      if (p === '/api/aurabot/status' && req.method === 'GET') {
        const st = typeof aurabotStatus === 'function' ? aurabotStatus() : { builtin: true, state: 'unknown', ready: false };
        return json(res, 200, { ok: true, ...st });
      }
      if (isAurabotQqConnectPath(p)) {
        await handleAurabotQqConnectApi(req, res, p, {
          config,
          configPath: (qqConnectDeps && qqConnectDeps.configPath) || path.join(appRoot(), 'config.json'),
          kernel,
          eventsIngress: currentEventsIngress(),
          ...(qqConnectDeps || {}),
        });
        return;
      }
      if (p === '/api/harness/compact') {
        await handleHarnessCompactApi(req, res, p, {
          store,
          harnessRuntime,
          llm,
          config,
          loop,
          log: (m) => { if (!config.quiet) console.log('  ' + m); },
        });
        return;
      }
      if (p === '/api/harnesses' && isGetOrHead) {
        if (url.searchParams.get('apiVersion') === '2') {
          if (!isLoopbackReq(req)) {
            return json(res, 403, { ok: false, code: 'FORBIDDEN_NON_LOOPBACK', error: 'Wave 7 宿主四态证据接口仅允许本机 loopback 访问' }, { 'Cache-Control': 'no-store' });
          }
          const safeListenHost = (config && config.host && config.host !== '0.0.0.0' && config.host !== '::')
            ? config.host
            : '127.0.0.1';
          return json(res, 200, getHarnessesOverview({
            apiVersion: 2,
            controlHub: control,
            pairingStore: pairingOverviewStore,
            verificationStore: verificationStoreIn || null,
            mcpEvidenceProvider,
            echoEvidenceProvider,
            coreInstanceId: resolvedWave7CoreId,
            config,
            port: actualPort,
            host: safeListenHost,
          }), { 'Cache-Control': 'no-store' });
        }
        return json(res, 200, getHarnessesOverview({ controlHub: control, config, port: actualPort, host: config.host }));
      }
      if (isAvatarsPath(p)) {
        await handleAvatarsApi(req, res, p, { dataDir: config.dataDir });
        return;
      }
      if (isGithubCollabPath(p)) {
        const handled = await handleGithubCollabApi(req, res, url, {
          config,
          dataDir: config.dataDir,
          auth,
          isLoopbackReq,
          readonly: readonlyEnabled(),
          kernel,
        });
        if (handled) return;
      }
      if (isThemeStorePath(p)) {
        const handled = await handleThemeStoreApi(req, res, url, {
          config,
          dataDir: config.dataDir,
          auth,
          isLoopbackReq,
          readonly: readonlyEnabled(),
        });
        if (handled) return;
      }
      if (isThemesPath(p)) {
        if (!isGetOrHead) {
          if (!isLoopbackReq(req)) {
            return json(res, 403, { ok: false, code: 'FORBIDDEN_NON_LOOPBACK', error: '主题写与审核接口仅允许本机 loopback 访问' }, { 'Cache-Control': 'no-store' });
          }
          if (req.headers && req.headers.origin && !originAllowed(req.headers.origin, { port: actualPort, includeLan: config.host === '0.0.0.0', extra: allowedHosts })) {
            return json(res, 403, { ok: false, code: 'FORBIDDEN_ORIGIN', error: '主题写与审核接口 Origin 未通过同源校验' }, { 'Cache-Control': 'no-store' });
          }
        }
        await handleThemesApi(req, res, p, { dataDir: config.dataDir });
        return;
      }
      // (/api/health 已提升至请求入口 hostAllowed 后最高优先级快车道)

      // —— 事件与心跳 ——
      if (p === '/api/events' && req.method === 'GET') {
        const u = new URL(req.url, 'http://x');
        return json(res, 200, {
          bus: bus ? bus.stats() : null,
          scheduler: sched ? sched.stats() : null,
          recent: bus ? bus.recent(20) : [],
          // ★ 2026-11-10：事件接入的状态读口并进这里 —— 形状见 adapters/events-http.mjs。
          //   仍然只读：没有 POST 分支、没有 send 路由；事件列表只给元数据（正文按 raw_ptr 回账取）。
          ingress: eventsIngressPayload(currentEventsIngress(), { limit: u.searchParams.get('limit') }),
        });
      }
      // —— 出站口（只读）——
      // ★ 为什么要有：出站也收进 core 了（src/adapters/outbox.mjs）。没有这条视图，
      //   「发了几条」只能靠翻网关日志 —— 而 v4 里没有网关日志。
      // ★ 为什么只给 20 条 + 前 40 字：这个口会被页面读到，正文不该顺手摊开；
      //   要正文请回网关看，账本才是权威（与 /api/events 只给元数据同一条规矩）。
      if (p === '/api/outbox' && req.method === 'GET') {
        const u = new URL(req.url, 'http://x');
        return json(res, 200, outboxView({ limit: u.searchParams.get('limit') }));
      }
      // —— QQ 只读面（接线视图）——
      // ★ 为什么只给「接线了没有 / 调过几次 / 有哪些工具」：
      //   这个口会被页面读到，而 QQ 那两格东西（accessToken / 会话令牌）不该跟着走；
      //   消息正文同理 —— 要看正文请对工具本身发问，走 MCP 那条带鉴权的路。
      // ★ 不新开路由树：一条 GET，位置与形状都跟 /api/outbox 并排。
      //   多一棵树 = 多一份「谁负责判只读」的判据。
      if (p === '/api/qq' && req.method === 'GET') {
        return json(res, 200, qqView());
      }
      if (p === '/api/persona' && req.method === 'GET') {
        if (!persona) return json(res, 200, { text: '', note: '未配置人格层' });
        const r = persona.render();
        return json(res, 200, { text: r.text, used: r.used, budget: r.budget, dropped: r.dropped, stats: persona.stats() });
      }

      // —— 配置 · 读（/params 用）——
      // ★ 返回的是「生效值」，不是「文件里写的字」：环境变量会盖过文件，
      //   路径也会被 resolvePath 解析。页面上看到的数，就是程序下一次真会用的数。
      if (p === '/api/config' && req.method === 'GET') {
        const view = buildConfigView();
        return json(res, view.ok ? 200 : 500, view);
      }

      // —— 配置 · 写（/settings 用）——
      if (p === '/api/config' && req.method === 'POST') {
        const t0 = Date.now();
        const body = await readBody(req);
        const patch = (body && typeof body === 'object' && body.patch && typeof body.patch === 'object' && !Array.isArray(body.patch))
          ? body.patch
          : (body && typeof body === 'object' && !Array.isArray(body) ? body : {});

        const errors = [];
        const clean = {};
        const pendingSecrets = [];
        let dpapiSecretSaved = false;   // 这一次请求里有没有把 key 写进 DPAPI（影响回执文案）

        // ① 未知键先拦 —— 打错一个字母不该被悄悄忽略
        for (const k of Object.keys(patch)) {
          if (!CFG_FIELD_INDEX.has(k)) errors.push({ field: k, message: '没有这个参数（字段表里没登记）' });
        }

        // ② 逐字段纯校验（零副作用），全部收齐再返回 —— 不做「边校验边写 DPAPI」
        for (const [key, raw] of Object.entries(patch)) {
          const fd = CFG_FIELD_INDEX.get(key);
          if (!fd) continue;
          if (fd.wired===false) {
            errors.push({field:key,message:'此项只读，'+fd.note});
            continue;
          }

          if (fd.type === 'secret') {
            // ★ 凭据单独一条路：null = 明确清除；空串/空白 = 拒。
            //   错误信息里绝不回显提交上来的内容，一个字都不带。
            if (raw === null) {
              pendingSecrets.push({ key, raw: null, value: null });
              continue;
            }
            if (typeof raw !== 'string') { errors.push({ field: key, message: 'API Key 必须是文本' }); continue; }
            const s = raw.trim();
            if (!s) { errors.push({ field: key, message: 'API Key 不能是空白；要清除请提交 null' }); continue; }
            if (/\s/.test(s)) { errors.push({ field: key, message: 'API Key 里不能有空格或换行' }); continue; }
            if (s.length > 512) { errors.push({ field: key, message: 'API Key 太长（超过 512 字符）' }); continue; }
            pendingSecrets.push({ key, raw, value: s });
            continue;
          }

          const errs = validateField(fd, raw);
          if (errs.length) errors.push({ field: key, message: errs.join('；') });
          else clean[key] = normalizeField(fd, raw);
        }

        if (!Object.keys(clean).length && !pendingSecrets.length && !errors.length) {
          errors.push({ field: '(patch)', message: '没有要改的项' });
        }

        // ★ 校验没过就到此为止 —— 一个字都不写盘，也不碰 DPAPI。这条是硬规矩。
        if (errors.length) {
          return json(res, 400, {
            ok: false, written: false, wrote: false,
            tookMs: Date.now() - t0,
            errors,
            note: '校验没过 —— 一个字都没写盘',
            file: configFile(),
          });
        }

        // ③ 用磁盘上的最新内容当底 —— 串行互斥写锁保护读-改-写全链路，杜绝并发覆盖（Lost Update）。
        return await withConfigWriteLock(configFile(), async () => {
        const before = readConfigFile();
        if (before.error) {
          return json(res, 500, {
            ok: false, written: false, tookMs: Date.now() - t0,
            errors: [{ field: 'config.json', message: before.error }],
            note: '现存的 config.json 就读不出来，不敢往里写',
          });
        }

        // 跨字段阈值校验：watchAt 必须严格小于 interveneAt
        const effWatch = clean['organs.degradation.watchAt'] !== undefined
          ? clean['organs.degradation.watchAt']
          : (getIn(before.data || {}, 'organs.degradation.watchAt') ?? getIn(DEFAULTS, 'organs.degradation.watchAt'));
        const effIntervene = clean['organs.degradation.interveneAt'] !== undefined
          ? clean['organs.degradation.interveneAt']
          : (getIn(before.data || {}, 'organs.degradation.interveneAt') ?? getIn(DEFAULTS, 'organs.degradation.interveneAt'));
        if (Number.isFinite(Number(effWatch)) && Number.isFinite(Number(effIntervene)) && Number(effWatch) >= Number(effIntervene)) {
          return json(res, 400, {
            ok: false, written: false, tookMs: Date.now() - t0,
            errors: [{ field: 'organs.degradation.watchAt', message: '观察档分数（' + effWatch + '）必须严格小于干预档分数（' + effIntervene + '）' }],
          });
        }

        // ③-b 全部校验通过后再写 DPAPI 凭据：严格防串味，绝不把新供应商的 Key 覆写进旧供应商的 DPAPI 槽位！
        if (pendingSecrets.length) {
          const secretErrors = [];
          const preRef = (before.data && before.data.llm && typeof before.data.llm.apiKeyRef === 'string')
            ? before.data.llm.apiKeyRef.trim() : '';
          const preRefDesc = describeApiKeyRef(preRef);
          const preDpapiSlot = (preRefDesc.valid && preRefDesc.kind === 'dpapi') ? preRef.slice(6).trim() : '';
          const preProviderDisk = (before.data && before.data.llm && typeof before.data.llm.provider === 'string')
            ? before.data.llm.provider.trim() : '';
          const effectivePreProvider = preProviderDisk || (config && config.llm && config.llm.provider) || DEFAULTS.llm.provider || '';
          const hasExplicitRef = Object.prototype.hasOwnProperty.call(clean, 'llm.apiKeyRef');

          for (const sec of pendingSecrets) {
            let dpapiProvider = '';
            let switchedWithoutExplicitRef = false;
            let explicitEnvRef = false;

            if (hasExplicitRef) {
              // 优先采用本次 patch 提交并已过白名单校验的 llm.apiKeyRef
              const explicitRef = clean['llm.apiKeyRef'] == null ? '' : String(clean['llm.apiKeyRef']).trim();
              const expDesc = describeApiKeyRef(explicitRef);
              if (expDesc.valid && expDesc.kind === 'dpapi') {
                dpapiProvider = explicitRef.slice(6).trim();
              } else if (expDesc.valid && expDesc.kind === 'env') {
                explicitEnvRef = true;
              }
            } else if (preDpapiSlot) {
              // 未显式提交 llm.apiKeyRef 但切换了 llm.provider：自动推导 dpapi:<safeNewProvider> 并同步写入 clean['llm.apiKeyRef']
              const nextProvider = Object.prototype.hasOwnProperty.call(clean, 'llm.provider') && clean['llm.provider'] != null
                ? String(clean['llm.provider']).trim()
                : '';
              const normNext = normalizeDpapiProviderId(nextProvider);
              const normPre = normalizeDpapiProviderId(effectivePreProvider);
              const providerChanged = Boolean(nextProvider && nextProvider !== effectivePreProvider);
              const oldSlotMatchesOldProvider = Boolean(normPre && preDpapiSlot === normPre);
              if (providerChanged) {
                switchedWithoutExplicitRef = true;
                if (!normNext) {
                  if (sec.raw !== null) {
                    secretErrors.push({
                      field: 'llm.apiKeyRef',
                      message: '切换至非 ASCII 供应商名称时必须显式提供合法的 llm.apiKeyRef（如 dpapi:<id>），拒绝覆写旧 DPAPI 槽位',
                    });
                    continue;
                  }
                  dpapiProvider = '';
                } else if (oldSlotMatchesOldProvider || normNext !== preDpapiSlot) {
                  dpapiProvider = normNext;
                } else {
                  dpapiProvider = preDpapiSlot;
                }
              } else {
                dpapiProvider = preDpapiSlot;
              }
            }

            if (sec.raw === null) {
              if (dpapiProvider && !switchedWithoutExplicitRef) {
                const del = await execSecretStore(['delete', '--provider', dpapiProvider]);
                if (!del.ok) { secretErrors.push({ field: sec.key, message: '清不掉 DPAPI 里的秘密：' + del.error }); continue; }
              }
              if (switchedWithoutExplicitRef) {
                clean['llm.apiKeyRef'] = '';
              }
              clean[sec.key] = '';
              continue;
            }

            if (explicitEnvRef) {
              secretErrors.push({
                field: sec.key,
                message: '已指定 env:* 环境变量引用时不可同时提交明文 API Key（请直接设置对应环境变量或改用 dpapi:<providerId>）',
              });
              continue;
            }

            if (dpapiProvider) {
              const st = await execSecretStore(['set', '--provider', dpapiProvider], sec.value);
              if (!st.ok) { secretErrors.push({ field: sec.key, message: '写不进 DPAPI：' + st.error }); continue; }
              clean[sec.key] = '';           // ★ 明文一个字都不落进 config.json
              dpapiSecretSaved = true;
              if (switchedWithoutExplicitRef) {
                clean['llm.apiKeyRef'] = 'dpapi:' + dpapiProvider;
              }
              continue;
            }
            clean[sec.key] = sec.value;
          }

          if (secretErrors.length) {
            return json(res, 400, {
              ok: false, written: false, wrote: false,
              tookMs: Date.now() - t0,
              errors: secretErrors,
              note: '凭据写入失败 —— 一个字都没写盘',
              file: before.file,
            });
          }
        }

        // ★ 必须拷贝。直接改 before.data 会让下面「改前 → 改后」的对照两头都变成新值 ——
        //   第一版就是这么错的：界面显示「90 → 90」，看着像没改过。
        const next = structuredClone((before.data && typeof before.data === 'object') ? before.data : {});
        for (const k of Object.keys(clean)) setIn(next, k, clean[k]);

        // ★ 同步更新 next.llm.providers[activePid]：用户在主设置页改填供应商/Base URL/模型/槽位并点「保存并原子生效」后，
        //   不仅顶层 config.llm 生效，providers 字典里对应条目也同步落盘，避免切卡/刷新后被旧条目弹回。
        // ★ 零串味护栏（v2.6.0）：当本次仅切换 llm.provider 到已存在的 providers[activePid] 而未显式提交
        //   llm.protocol / llm.baseUrl / llm.apiKeyRef 时，绝不把旧供应商残留在顶层的字段覆写进目标供应商！
        const touchedLlmEndpoint = Object.keys(clean).some((k) => (
          k === 'llm.provider' || k === 'llm.protocol' || k === 'llm.baseUrl' || k === 'llm.model' || k === 'llm.apiKeyRef'
        ));
        if (touchedLlmEndpoint && next.llm && typeof next.llm === 'object') {
          const activePid = String(next.llm.provider || '').trim();
          const prevActivePid = (before.data && before.data.llm && typeof before.data.llm.provider === 'string')
            ? before.data.llm.provider.trim()
            : '';
          const providerSwitched = Boolean(
            Object.prototype.hasOwnProperty.call(clean, 'llm.provider') && activePid && activePid !== prevActivePid
          );
          if (activePid && isValidProviderId(activePid)) {
            const pdict = (next.llm.providers && typeof next.llm.providers === 'object' && !Array.isArray(next.llm.providers))
              ? next.llm.providers
              : {};
            const hasExisting = Object.prototype.hasOwnProperty.call(pdict, activePid)
              && pdict[activePid] && typeof pdict[activePid] === 'object';
            const preset = resolveProviderPreset(activePid);
            const isBuiltin = Boolean(preset);
            const explicitProtocol = Object.prototype.hasOwnProperty.call(clean, 'llm.protocol');
            const explicitBaseUrl = Object.prototype.hasOwnProperty.call(clean, 'llm.baseUrl');
            const explicitModel = Object.prototype.hasOwnProperty.call(clean, 'llm.model');
            const explicitApiKeyRef = Object.prototype.hasOwnProperty.call(clean, 'llm.apiKeyRef');
            const explicitApiKey = Object.prototype.hasOwnProperty.call(clean, 'llm.apiKey');

            // ★ 跨供应商切换全局默认时，将目标供应商已存的 protocol / baseUrl / apiKeyRef 自动同步到顶层 next.llm，
            //   彻底避免旧供应商的 baseUrl 或 apiKeyRef 残留在顶层导致串味（对标 DSH 全局模型选用）。
            if (providerSwitched) {
              const targetEntry = hasExisting ? pdict[activePid] : null;
              if (!explicitProtocol) {
                const targetProto = String((targetEntry && targetEntry.protocol) || (preset && preset.protocol) || '').trim().toLowerCase();
                if (targetProto) next.llm.protocol = targetProto;
              }
              if (!explicitBaseUrl) {
                const targetBaseUrl = String((targetEntry && targetEntry.baseUrl) || (preset && preset.baseUrl) || '').trim();
                if (targetBaseUrl) next.llm.baseUrl = targetBaseUrl;
              }
              if (!explicitApiKeyRef) {
                const targetKeyRef = String(
                  (targetEntry && targetEntry.apiKeyRef)
                  || (preset && preset.keyless ? '' : ('dpapi:' + activePid))
                ).trim();
                if (targetKeyRef) next.llm.apiKeyRef = targetKeyRef;
                else delete next.llm.apiKeyRef;
              }
              if (!explicitApiKey && Object.prototype.hasOwnProperty.call(next.llm, 'apiKey')) {
                delete next.llm.apiKey;
              }
            }

            if (hasExisting || !isBuiltin) {
              const prevEntry = hasExisting ? { ...pdict[activePid] } : {
                provider: activePid,
                name: activePid,
                custom: !isBuiltin,
                createdAt: Date.now(),
              };
              if (next.llm.protocol && (explicitProtocol || (!providerSwitched && !prevEntry.protocol))) {
                prevEntry.protocol = String(next.llm.protocol).trim().toLowerCase();
              }
              if (next.llm.baseUrl && (explicitBaseUrl || (!providerSwitched && !prevEntry.baseUrl))) {
                prevEntry.baseUrl = String(next.llm.baseUrl).trim();
              }
              if (next.llm.model && (explicitModel || !providerSwitched || (!prevEntry.defaultModel && !prevEntry.model))) {
                const m = String(next.llm.model).trim();
                if (m && m.toLowerCase() !== '[object object]') {
                  prevEntry.defaultModel = m;
                  prevEntry.model = m;
                  const curModels = Array.isArray(prevEntry.models) ? prevEntry.models : [];
                  const hasModel = curModels.some((item) => (
                    typeof item === 'string' ? item.trim() === m : (item && typeof item === 'object' && String(item.id || '').trim() === m)
                  ));
                  if (!hasModel) prevEntry.models = [m, ...curModels];
                }
              }
              if (
                typeof next.llm.apiKeyRef === 'string' && next.llm.apiKeyRef.trim()
                && (explicitApiKeyRef || (!providerSwitched && !prevEntry.apiKeyRef))
              ) {
                prevEntry.apiKeyRef = next.llm.apiKeyRef.trim();
              }
              pdict[activePid] = prevEntry;
              next.llm.providers = pdict;
            }
          }
        }

        let text;
        try { text = JSON.stringify(next, null, 2) + '\n'; }
        catch (e) {
          return json(res, 500, { ok: false, written: false, tookMs: Date.now() - t0,
            errors: [{ field: 'config.json', message: '序列化失败：' + String((e && e.message) || e) }] });
        }

        // ④ 原子写：.tmp → rename。要么旧文件整份还在，要么新文件整份在位。
        try { await writeFileAtomic(before.file, text); }
        catch (e) {
          return json(res, 500, { ok: false, written: false, tookMs: Date.now() - t0,
            errors: [{ field: 'config.json', message: '写盘失败：' + String((e && e.message) || e) }] });
        }

        // ⑤ 读回来 —— 响应里所有值都来自磁盘重新解析，不是来自刚拼的那个对象
        const back = buildConfigView();
        const backRaw = readConfigFile();
        const changed = [];
        const verify = [];
        for (const k of Object.keys(clean)) {
          const fd = CFG_FIELD_INDEX.get(k);
          const prev = getIn(before.data || {}, k);
          const now = backRaw.data ? getIn(backRaw.data, k) : undefined;
          verify.push({ key: k, match: sameValue(now, clean[k], fd ? fd.type : 'string') });
          // ★★ 1.0.4（独立验收 F-1）：before / after 一律走 safeDisplayOf。
          //   1.0.3 的错就错在这里：secret 走了一条安全分支，而 llm.apiKeyRef 是普通 string，
          //   于是 before: displayOf(fd, prev) 把磁盘上的原始 Key 原样拼进了回执，
          //   再被 restartRequired（同一个对象）带第二遍。
          //   现在敏感字段在这条回执里只可能是「已配置 / 未配置 / 合法引用 / unknown / invalid」。
          // ★ secret 写进 DPAPI 时 config.json 里留的是空串 —— 光看磁盘会说「未配置」，
          //   那是错的（key 在 DPAPI 里）。这一格仍然只是布尔语义，不含秘密本体。
          const afterShown = (fd && fd.type === 'secret' && dpapiSecretSaved && !now)
            ? '已配置' : safeDisplayOf(fd, now);
          const item = {
            key: k,
            label: fd ? fd.label : k,
            before: safeDisplayOf(fd, prev),
            after: afterShown,
            restart: fd ? !isFieldHotReloadable(fd) : true,
            hotReload: fd ? isFieldHotReloadable(fd) : false,
          };
          if (isSensitiveField(fd)) {
            // 给页面一个明确标记：这一项已经脱敏过 —— settings.html 据此再兜一层，
            // 服务端万一回退，页面也只显示「已脱敏」，不会把原值送上屏。
            item.sensitive = true;
            if (fd.type === 'secret' && dpapiSecretSaved) {
              item.note = '这次写进 DPAPI（SecretStore）—— config.json 里只留引用';
            }
            if (fd.key === 'llm.apiKeyRef') {
              const rdNow = describeApiKeyRef(now);
              item.refKind = rdNow.kind;
              item.refValid = rdNow.valid;
            }
          }
          changed.push(item);
        }
        const matchAll = verify.every((x) => x.match);

        // ★ 写成功但读回对不上 —— 必须报出来，不能报成功。
        if (!matchAll) {
          const restartRequired = changed.filter((c) => c.restart);
          return json(res, 500, {
            ok: false, written: true, tookMs: Date.now() - t0,
            errors: [{ field: 'config.json', message: '写盘后读回的值与提交的不一致（可能被别的程序改过）' }],
            verify, changed, restartRequired, file: before.file,
          });
        }

        // ★ P1-4 + v2.5 + 上下文窗口热生效：原子写盘并通过读回核对后，同步热生效 llm.* 及全部 HOT_RELOAD_GROUPS
        const touchedLlmKeys = Object.keys(clean).filter((k) => k.startsWith('llm.'));
        const touchedCtxKeys = Object.keys(clean).filter((k) => k.startsWith('context.'));
        let llmHotReloaded = false;
        let runtimeHotReloaded = false;
        if (touchedLlmKeys.length > 0 || touchedCtxKeys.length > 0) {
          try {
            const fresh = loadConfig(before.file);
            if (touchedLlmKeys.length > 0 && fresh && fresh.llm && llm && typeof llm.reconfigure === 'function') {
              llm.reconfigure(fresh.llm);
              if (config && typeof config === 'object') config.llm = fresh.llm;
              llmHotReloaded = true;
              if (typeof llm.probeUpstreamContextWindow === 'function' && llm.ready() && !fresh.llm.contextWindow) {
                llm.probeUpstreamContextWindow({ timeoutMs: 3000 }).catch(() => null);
              }
              for (const item of changed) {
                if (item.key && item.key.startsWith('llm.')) { item.restart = false; item.hotReload = true; item.hotReloaded = true; }
              }
            }
            if (touchedCtxKeys.length > 0 && fresh && fresh.context && config && typeof config === 'object') {
              config.context = fresh.context;
            }
          } catch {
            // 热重载异常时不伪造热生效标记，保持 restart: true 让运维可见
            for (const item of changed) {
              if (item.key && item.key.startsWith('llm.')) { item.restart = true; item.hotReload = false; item.hotReloaded = false; }
            }
          }
        }
        const hotRuntimeKeys = Object.keys(clean).filter((k) => {
          const fd = CFG_FIELD_INDEX.get(k);
          return fd && isFieldHotReloadable(fd) && fd.group !== 'llm';
        });
        if (hotRuntimeKeys.length > 0 && config && typeof config === 'object') {
          for (const k of hotRuntimeKeys) {
            setIn(config, k, clean[k]);
          }
          const touchedAutonomyKeys = hotRuntimeKeys.filter((k) => k.startsWith('autonomy.'));
          let autonomyHotOk = true;
          if (touchedAutonomyKeys.length > 0 && autonomy && typeof autonomy.reconfigure === 'function') {
            try {
              autonomy.reconfigure(config.autonomy || {});
            } catch {
              autonomyHotOk = false;
            }
          }
          let updatePrefsSyncOk = true;
          if (hotRuntimeKeys.includes('update.channel')) {
            try {
              const nextCh = String(clean['update.channel'] || '').trim().toLowerCase() === 'preview' ? 'preview' : 'stable';
              const prefsPatch = { channel: nextCh, enablePreviewUpdates: nextCh === 'preview' };
              if (dualUpdateRouter && dualUpdateRouter.updater && typeof dualUpdateRouter.updater.updatePrefs === 'function') {
                dualUpdateRouter.updater.updatePrefs(prefsPatch);
              } else if (config.dataDir) {
                const prefsPath = path.join(config.dataDir, UPDATE_PREFS_FILENAME);
                const curPrefs = loadUpdatePrefs(prefsPath);
                saveUpdatePrefsAtomic(prefsPath, { ...curPrefs, ...prefsPatch });
              } else {
                updatePrefsSyncOk = false;
              }
            } catch {
              updatePrefsSyncOk = false;
            }
          }
          runtimeHotReloaded = true;
          for (const item of changed) {
            if (item.key && hotRuntimeKeys.includes(item.key)) {
              if (item.key.startsWith('autonomy.') && !autonomyHotOk) {
                item.restart = true;
                item.hotReload = false;
                item.hotReloaded = false;
                continue;
              }
              if (item.key === 'update.channel' && !updatePrefsSyncOk) {
                item.restart = true;
                item.hotReload = false;
                item.hotReloaded = false;
                continue;
              }
              item.restart = false;
              item.hotReload = true;
              item.hotReloaded = true;
            }
          }
        }

        const anyHotReloaded = llmHotReloaded || runtimeHotReloaded;
        const restartRequired = changed.filter((c) => c.restart);
        const restartNote = restartRequired.length
          ? (llmHotReloaded && !runtimeHotReloaded
              ? '模型配置已实时热生效；其余项已落盘，但进程里还是旧值 —— 重启后生效'
              : (anyHotReloaded
                  ? '支持热重载的参数已实时生效；其余项已落盘，重启后生效'
                  : '这些项已经落盘，但进程里还是旧值 —— 重启后生效'))
          : (llmHotReloaded && !runtimeHotReloaded
              ? '模型配置已实时热生效（无需重启）'
              : (anyHotReloaded
                  ? '全部配置已实时热生效（无需重启）'
                  : '没有需要重启的项'));

        return json(res, 200, {
          ok: true,
          written: true,
          tookMs: Date.now() - t0,
          at: new Date().toISOString(),
          file: back.file,
          exists: back.exists,
          sha256: back.sha256,
          bytes: back.bytes,
          mtime: back.mtime,
          changed,
          restartRequired,
          restartNote,
          readBack: { checked: verify.length, match: matchAll },
          groups: back.groups,
          stats: back.stats,
        });
        });
      }

      // —— 会话列表（?archived=1 时列已归档会话；支持 ?scope=native|external|all，默认全部返回兼容旧客户端） ——
      if (p === '/api/sessions' && req.method === 'GET') {
        if (url.searchParams.get('archived') === '1') {
          const rawArchived = typeof store.listArchived === 'function' ? store.listArchived() : [];
          const archived = typeof store.enrichSessions === 'function'
            ? store.enrichSessions(rawArchived, { archived: true, maxFallbackScan: 30 })
            : rawArchived;
          return json(res, 200, { sessions: archived, archived: true });
        }
        const nowMs = Date.now();
        if (!sessCache || nowMs - sessCacheAt > 3000) {
          if (!sessInflight) {
            sessInflight = (async () => {
              let rawList;
              if (kernel && kernel.isReady && kernel.isReady()) {
                const ks = await kernel.sessions(false, 2500).catch(() => null);
                rawList = (ks && ks.ok && Array.isArray(ks.sessions))
                  ? ks.sessions
                  : (typeof store.listAsync === 'function' ? await store.listAsync({ eventLoopGuard }) : store.list());
              } else {
                rawList = typeof store.listAsync === 'function' ? await store.listAsync({ eventLoopGuard }) : store.list();
              }
              const enriched = typeof store.enrichSessions === 'function'
                ? store.enrichSessions(rawList, { archived: false, maxFallbackScan: 40 })
                : rawList;
              sessCache = enriched;
              sessCacheAt = Date.now();
              globalThis.__sessCache = enriched;
              globalThis.__sessCacheAt = sessCacheAt;
              return enriched;
            })().finally(() => {
              sessInflight = null;
            });
          }
          await sessInflight;
        }
        const allSessions = Array.isArray(sessCache) ? sessCache : [];
        let nativeCount = 0;
        let externalCount = 0;
        for (const item of allSessions) {
          if (item && item.isNative === false) externalCount += 1;
          else nativeCount += 1;
        }
        const scope = String(url.searchParams.get('scope') || 'all').trim().toLowerCase();
        const filteredSessions = scope === 'native'
          ? allSessions.filter((s) => s && s.isNative !== false)
          : (scope === 'external' ? allSessions.filter((s) => s && s.isNative === false) : allSessions);

        const rawLimit = url.searchParams.get('limit');
        const limitNum = rawLimit !== null && rawLimit !== '' ? Number(rawLimit) : NaN;
        if (Number.isInteger(limitNum) && limitNum > 0) {
          const rawOffset = Number(url.searchParams.get('offset'));
          const offsetNum = Number.isInteger(rawOffset) && rawOffset > 0 ? rawOffset : 0;
          return json(res, 200, {
            sessions: filteredSessions.slice(offsetNum, offsetNum + limitNum),
            total: filteredSessions.length,
            nativeCount,
            externalCount,
            offset: offsetNum,
            limit: limitNum,
          });
        }
        return json(res, 200, { sessions: filteredSessions, nativeCount, externalCount });
      }

      // —— 新建会话 ——
      if (p === '/api/sessions' && req.method === 'POST') {
        const body = await readBody(req);
        // ★ 2026-11-10（R1）：cwd 的默认值不再由页面写死开发机路径。
        //   顺序：请求给的 → config.workspace → <安装根>/workspace。分发版永远落在安装根里。
        const rawTitle = body && typeof body.title === 'string' ? body.title.trim() : '';
        const createOpts = {
          source: (body && typeof body.source === 'string' && body.source.trim()) ? body.source.trim() : 'native',
          ...(rawTitle && !isPlaceholderTitle(rawTitle) ? { title: rawTitle, titleLocked: true } : {}),
        };
        const h = store.create(
          (body && body.cwd) || config.workspace || path.join(appRoot(), 'workspace'),
          (body && body.persona) || null,
          createOpts,
        );
        invalidateSessionListCache();
        return json(res, 200, { ok: true, session: h });
      }

      // —— 保存指定供应商的模型清单（POST /api/llm/provider-models）——
      if (p === '/api/llm/provider-models' && req.method === 'POST') {
        if (!isLoopbackReq(req)) return json(res, 403, { ok: false, error: '只接受本机操作' });
        const body = await readBody(req);
        const providerId = String((body && body.provider) || '').trim();
        if (!isValidProviderId(providerId)) {
          return json(res, 400, { ok: false, error: 'provider ID 格式不合法（须为小写字母/数字开头，仅含小写字母、数字、_、-，1~48 位）' });
        }
        const parsedModels = normalizeProviderModels(body && body.models);
        if (!parsedModels.ok) return json(res, 400, { ok: false, error: parsedModels.error });
        const models = parsedModels.models;
        const modelSet = new Set(models);
        const replaceOverrides = Boolean(body && body.replaceOverrides === true);

        return await withConfigWriteLock(configFile(), async () => {
        const before = readConfigFile();
        if (before.error) return json(res, 500, { ok: false, error: before.error });
        const next = structuredClone((before.data && typeof before.data === 'object') ? before.data : {});
        next.llm = (next.llm && typeof next.llm === 'object' && !Array.isArray(next.llm)) ? next.llm : {};
        const prevDict = (next.llm.providers && typeof next.llm.providers === 'object' && !Array.isArray(next.llm.providers))
          ? next.llm.providers
          : {};
        const dict = { ...prevDict };
        const prev = Object.prototype.hasOwnProperty.call(dict, providerId) && dict[providerId] && typeof dict[providerId] === 'object'
          ? dict[providerId]
          : {};

        // ★ P0-2：除非 replaceOverrides === true，先继承 prev.modelOverrides 中仍在 models 列表里的已有覆写
        const mergedOverrides = {};
        if (!replaceOverrides) {
          if (Array.isArray(prev.models)) {
            for (const item of prev.models) {
              if (!item || typeof item !== 'object') continue;
              const norm = normalizeModelOverrideEntry(item, { maxIdLen: MAX_MODEL_ID_LEN });
              if (norm && !norm.error && norm.id && modelSet.has(norm.id) && norm.hasCustomOverride) {
                const cleanObj = { ...norm };
                delete cleanObj.hasCustomOverride;
                mergedOverrides[norm.id] = cleanObj;
              }
            }
          }
          if (prev.modelOverrides && typeof prev.modelOverrides === 'object' && !Array.isArray(prev.modelOverrides)) {
            for (const [mid, ov] of Object.entries(prev.modelOverrides)) {
              if (!ov || typeof ov !== 'object') continue;
              const norm = normalizeModelOverrideEntry({ ...ov, id: ov.id || mid }, { maxIdLen: MAX_MODEL_ID_LEN });
              if (norm && !norm.error && norm.id && modelSet.has(norm.id)) {
                const cleanObj = { ...norm };
                delete cleanObj.hasCustomOverride;
                mergedOverrides[norm.id] = cleanObj;
              }
            }
          }
        }
        // 叠入本次 body.models 数组内携带的对象覆写
        for (const [mid, ov] of Object.entries(parsedModels.modelOverrides || {})) {
          if (!ov || typeof ov !== 'object') continue;
          const cleanObj = { ...ov };
          delete cleanObj.hasCustomOverride;
          mergedOverrides[mid] = cleanObj;
        }
        // 按 key 合并 body.modelOverrides；若显式传 null 则删除该模型覆写（恢复默认）
        if (body && body.modelOverrides && typeof body.modelOverrides === 'object' && !Array.isArray(body.modelOverrides)) {
          for (const [mid, ov] of Object.entries(body.modelOverrides)) {
            const cleanMid = String(mid || '').trim();
            if (!cleanMid) continue;
            if (ov === null) {
              delete mergedOverrides[cleanMid];
              continue;
            }
            if (typeof ov !== 'object' || Array.isArray(ov)) continue;
            const norm = normalizeModelOverrideEntry({ ...ov, id: ov.id || cleanMid }, { maxIdLen: MAX_MODEL_ID_LEN });
            if (norm && !norm.error && norm.id) {
              const cleanObj = { ...norm };
              delete cleanObj.hasCustomOverride;
              mergedOverrides[norm.id] = cleanObj;
            }
          }
        }
        const entries = models.map((mid) => (
          Object.prototype.hasOwnProperty.call(mergedOverrides, mid) ? mergedOverrides[mid] : mid
        ));

        const isCurrentActive = String(next.llm.provider || '').trim() === providerId;
        const requestedDefaultModel = (body && typeof body.defaultModel === 'string' && body.defaultModel.trim())
          ? body.defaultModel.trim()
          : '';
        const resolvedDefaultModel = String(
          requestedDefaultModel || prev.defaultModel || prev.model || (isCurrentActive && next.llm.model ? next.llm.model : '')
        ).trim();
        dict[providerId] = {
          ...prev,
          provider: providerId,
          ...(isCurrentActive && !prev.protocol && next.llm.protocol ? { protocol: next.llm.protocol } : {}),
          ...(isCurrentActive && !prev.baseUrl && next.llm.baseUrl ? { baseUrl: next.llm.baseUrl } : {}),
          ...(isCurrentActive && !prev.apiKeyRef && next.llm.apiKeyRef ? { apiKeyRef: next.llm.apiKeyRef } : {}),
          ...(resolvedDefaultModel ? { defaultModel: resolvedDefaultModel, model: resolvedDefaultModel } : {}),
          models: entries,
          modelOverrides: mergedOverrides,
          ...(prev.createdAt ? {} : { modelsUpdatedAt: Date.now() }),
        };
        next.llm.providers = dict;
        if (body && body.setGlobalDefault === true && resolvedDefaultModel) {
          const preset = resolveProviderPreset(providerId);
          next.llm.provider = providerId;
          next.llm.model = resolvedDefaultModel;
          const targetProto = String(dict[providerId].protocol || (preset && preset.protocol) || '').trim().toLowerCase();
          if (targetProto) next.llm.protocol = targetProto;
          const targetBase = String(dict[providerId].baseUrl || (preset && preset.baseUrl) || '').trim();
          if (targetBase) next.llm.baseUrl = targetBase;
          const targetKeyRef = String(dict[providerId].apiKeyRef || (preset && preset.keyless ? '' : ('dpapi:' + providerId))).trim();
          if (targetKeyRef) next.llm.apiKeyRef = targetKeyRef;
        }

        try {
          await writeFileAtomic(before.file, JSON.stringify(next, null, 2) + '\n');
        } catch (e) {
          return json(res, 500, { ok: false, error: '写入失败：' + safeErrorText(e) });
        }
        const hotReloaded = await reloadLlmFromConfigDisk(before.file);
        return json(res, 200, {
          ok: true,
          provider: providerId,
          models,
          modelOverrides: mergedOverrides,
          count: models.length,
          hotReloaded,
        });
        });
      }

      // —— 探测端点可用模型清单（POST /api/llm/probe-models，反 SSRF + 同源密钥隔离 + Gemini Header 鉴权）——
      if (p === '/api/llm/probe-models' && req.method === 'POST') {
        if (!isLoopbackReq(req)) return json(res, 403, { ok: false, error: '只接受本机操作' });
        const body = await readBody(req);
        const protocol = String((body && body.protocol) || 'openai').trim().toLowerCase();
        if (protocol !== 'openai' && protocol !== 'anthropic' && protocol !== 'gemini') {
          return json(res, 400, { ok: false, error: '协议只能是 openai / anthropic / gemini' });
        }
        const probeCheck = await validateProbeBaseUrl(body && body.baseUrl, { selfPort: Number(actualPort) || Number(config && config.port) || 0 });
        if (!probeCheck.ok) {
          return json(res, 400, { ok: false, error: probeCheck.error });
        }

        // ★ 绝不回退到全局 config.llm.apiKey！仅当显式指定 provider 且目标 origin 与该供应商已配置 baseUrl 的 origin 严格一致时才注入其已存密钥
        let apiKey = String((body && body.apiKey) || '').trim();
        if (!apiKey) {
          const provId = String((body && body.provider) || '').trim();
          if (provId && isValidProviderId(provId)) {
            let savedSpec = null;
            if (llm && llm.providers && typeof llm.providers.get === 'function' && llm.providers.has(provId)) {
              savedSpec = llm.providers.get(provId);
            } else if (config && config.llm && config.llm.providers && typeof config.llm.providers === 'object'
              && Object.prototype.hasOwnProperty.call(config.llm.providers, provId)) {
              savedSpec = config.llm.providers[provId];
            } else if (config && config.llm && String(config.llm.provider || '').trim() === provId) {
              savedSpec = {
                baseUrl: config.llm.baseUrl || (resolveProviderPreset(provId) && resolveProviderPreset(provId).baseUrl) || '',
                apiKey: config.llm.apiKey || '',
              };
            }
            if (savedSpec && typeof savedSpec === 'object' && typeof savedSpec.apiKey === 'string' && savedSpec.apiKey.trim()) {
              const savedBaseRaw = String(savedSpec.baseUrl || (resolveProviderPreset(provId) && resolveProviderPreset(provId).baseUrl) || '').trim();
              if (savedBaseRaw) {
                try {
                  const savedOrigin = new URL(savedBaseRaw).origin;
                  if (savedOrigin === probeCheck.origin) {
                    apiKey = savedSpec.apiKey.trim();
                  }
                } catch { /* 无法确认 origin 严格一致 → 不注入任何密钥 */ }
              }
            }
          }
        }

        const redactProbeErr = (rawErr) => {
          let s = safeErrorText(rawErr);
          if (apiKey && apiKey.length >= 4) s = s.split(apiKey).join('***');
          return s;
        };

        const headers = { Accept: 'application/json' };
        let targetUrl = '';
        if (protocol === 'anthropic') {
          targetUrl = probeCheck.cleanBaseUrl.endsWith('/v1')
            ? (probeCheck.cleanBaseUrl + '/models')
            : (probeCheck.cleanBaseUrl + '/v1/models');
          if (apiKey) {
            headers['x-api-key'] = apiKey;
            headers['anthropic-version'] = '2023-06-01';
          }
        } else if (protocol === 'gemini') {
          // ★ Gemini 密钥一律走 x-goog-api-key 请求头，绝不拼进 ?key= 查询串
          targetUrl = probeCheck.cleanBaseUrl.endsWith('/v1beta')
            ? (probeCheck.cleanBaseUrl + '/models')
            : (probeCheck.cleanBaseUrl + '/v1beta/models');
          if (apiKey) {
            headers['x-goog-api-key'] = apiKey;
          }
        } else {
          targetUrl = probeCheck.cleanBaseUrl + '/models';
          if (apiKey) {
            headers['Authorization'] = 'Bearer ' + apiKey;
          }
        }

        const epUrl = new URL(targetUrl);
        epUrl.username = '';
        epUrl.password = '';
        epUrl.search = '';
        epUrl.hash = '';
        const safeEndpoint = epUrl.toString();

        let resp;
        try {
          resp = await fetch(targetUrl, {
            method: 'GET',
            headers,
            redirect: 'error',
            signal: AbortSignal.timeout(12000),
          });
        } catch (e) {
          return json(res, 200, {
            ok: false,
            error: '连不上：' + redactProbeErr(e),
            endpoint: safeEndpoint,
            hint: '检查 Base URL 是否可达（已禁止自动重定向与受限地址探测）',
          });
        }
        const readRespBounded = async (response, maxBytes = 2 * 1024 * 1024) => {
          if (!response || !response.body || typeof response.body.getReader !== 'function') {
            const txt = await response.text();
            if (Buffer.byteLength(txt, 'utf8') > maxBytes) throw new Error('PROBE_BODY_TOO_LARGE');
            return txt;
          }
          const reader = response.body.getReader();
          const chunks = [];
          let total = 0;
          try {
            while (true) {
              const { done, value } = await reader.read();
              if (done) break;
              if (value) {
                total += value.byteLength;
                if (total > maxBytes) {
                  try { await reader.cancel(); } catch {}
                  throw new Error('PROBE_BODY_TOO_LARGE');
                }
                chunks.push(Buffer.from(value));
              }
            }
          } finally {
            try { reader.releaseLock(); } catch {}
          }
          return Buffer.concat(chunks).toString('utf8');
        };
        if (!resp.ok) {
          const t = await readRespBounded(resp, 256 * 1024).catch((e) =>
            e && e.message === 'PROBE_BODY_TOO_LARGE' ? '[error body truncated >256KB]' : ''
          );
          return json(res, 200, {
            ok: false,
            error: '端点返回 HTTP ' + resp.status,
            detail: redactProbeErr(t),
            endpoint: safeEndpoint,
            hint: resp.status === 401 || resp.status === 403
              ? '鉴权没过 —— Key 可能不对，或这个端点不认这种鉴权头'
              : (resp.status === 404 ? '这个地址下没有 models 端点' : ''),
          });
        }
        let payload;
        try {
          const rawJson = await readRespBounded(resp, 2 * 1024 * 1024);
          payload = JSON.parse(rawJson);
        } catch (e) {
          const msg = e && e.message === 'PROBE_BODY_TOO_LARGE'
            ? '响应体超过 2MB 安全上限'
            : '返回的不是 JSON';
          return json(res, 200, { ok: false, error: msg, endpoint: safeEndpoint });
        }

        const rawList = Array.isArray(payload && payload.data)
          ? payload.data
          : (Array.isArray(payload && payload.models) ? payload.models : (Array.isArray(payload) ? payload : []));
        const ids = [];
        const modelProfiles = [];
        const seenIds = new Set();
        const probeProvId = String((body && (body.provider || body.providerId)) || '').trim();
        const modelWindows = {};
        for (const m of rawList) {
          const prof = extractUpstreamModelProfile(m, probeProvId);
          if (!prof || !prof.id) continue;
          const clean = prof.id;
          if (clean.length <= MAX_MODEL_ID_LEN && !seenIds.has(clean)) {
            seenIds.add(clean);
            ids.push(clean);
            modelProfiles.push(prof);
            const w = (prof.contextWindowSource === 'upstream' && Number(prof.contextWindow) >= 2048)
              ? Number(prof.contextWindow)
              : (typeof m === 'object' ? extractContextWindowFromModelEntry(m) : null);
            if (w) {
              modelWindows[clean] = w;
              if (llm && typeof llm.recordUpstreamContextWindow === 'function') {
                llm.recordUpstreamContextWindow(probeProvId, clean, w, probeCheck.cleanBaseUrl);
              }
            }
            if (ids.length >= 500) break;
          }
        }
        ids.sort();
        modelProfiles.sort((a, b) => a.id.localeCompare(b.id));
        return json(res, 200, {
          ok: true,
          models: ids,
          modelProfiles,
          modelWindows,
          count: ids.length,
          endpoint: safeEndpoint,
        });
      }

      // —— 自定义供应商：增 / 改 / 删（POST /api/llm/custom-providers，DPAPI 存密 + 原子写盘 + 热重载）——
      if (p === '/api/llm/custom-providers' && req.method === 'POST') {
        if (!isLoopbackReq(req)) return json(res, 403, { ok: false, error: '只接受本机操作' });
        const body = await readBody(req);
        const action = String((body && body.action) || 'save').trim().toLowerCase();
        if (action !== 'save' && action !== 'remove') {
          return json(res, 400, { ok: false, error: 'action 仅支持 save 或 remove' });
        }

        return await withConfigWriteLock(configFile(), async () => {
        const before = readConfigFile();
        if (before.error) return json(res, 500, { ok: false, error: before.error });
        const next = structuredClone((before.data && typeof before.data === 'object') ? before.data : {});
        next.llm = (next.llm && typeof next.llm === 'object' && !Array.isArray(next.llm)) ? next.llm : {};
        const prevDict = (next.llm.providers && typeof next.llm.providers === 'object' && !Array.isArray(next.llm.providers))
          ? next.llm.providers
          : {};
        const dict = { ...prevDict };

        if (action === 'remove') {
          const rid = String((body && body.id) || '').trim();
          if (!isValidProviderId(rid)) {
            return json(res, 400, { ok: false, error: 'id 格式不合法' });
          }
          if (resolveProviderPreset(rid)) {
            return json(res, 400, { ok: false, error: '不能删除内置供应商：' + rid });
          }
          if (!Object.prototype.hasOwnProperty.call(dict, rid)) {
            return json(res, 404, { ok: false, error: '没有这个自定义供应商' });
          }
          const existing = dict[rid];
          if (existing && typeof existing.apiKeyRef === 'string' && existing.apiKeyRef.startsWith('dpapi:')) {
            const slot = existing.apiKeyRef.slice(6).trim();
            const hasStore = typeof secretStoreRunner === 'function' || fs.existsSync(secretStorePath(appRoot()));
            if (slot && hasStore) {
              await execSecretStore(['delete', '--provider', slot]).catch(() => null);
            }
          }
          delete dict[rid];
        } else {
          const spec = (body && body.spec && typeof body.spec === 'object' && !Array.isArray(body.spec)) ? body.spec : {};
          const id = String(spec.id || '').trim();
          if (!isValidProviderId(id)) {
            return json(res, 400, { ok: false, error: 'id 必须以小写字母或数字开头，仅含小写字母/数字/_/-，1~48 位，且禁用保留键名' });
          }
          if (resolveProviderPreset(id)) {
            return json(res, 400, { ok: false, error: '不能占用内置供应商 id：' + id });
          }
          const name = String(spec.name || '').trim();
          if (!name || name.length > 80) {
            return json(res, 400, { ok: false, error: '名字不能为空且不超过 80 字符' });
          }
          const protocol = String(spec.protocol || 'openai').trim().toLowerCase();
          if (protocol !== 'openai' && protocol !== 'anthropic' && protocol !== 'gemini') {
            return json(res, 400, { ok: false, error: '协议只能是 openai / anthropic / gemini' });
          }
          const urlCheck = validateCustomProviderBaseUrl(spec.baseUrl);
          if (!urlCheck.ok) {
            return json(res, 400, { ok: false, error: urlCheck.error });
          }
          const modelId = String(spec.model || '').trim();
          if (modelId.length > MAX_MODEL_ID_LEN || /[\r\n\0]/.test(modelId)) {
            return json(res, 400, { ok: false, error: '默认模型名格式不合法' });
          }
          const prev = Object.prototype.hasOwnProperty.call(dict, id) && dict[id] && typeof dict[id] === 'object'
            ? dict[id]
            : null;
          let modelsList = [];
          let modelsEntries = [];
          let modelOverridesMap = {};
          if (spec.models !== undefined) {
            const parsedModels = normalizeProviderModels(spec.models);
            if (!parsedModels.ok) return json(res, 400, { ok: false, error: parsedModels.error });
            modelsList = parsedModels.models;
            modelsEntries = parsedModels.entries;
            modelOverridesMap = { ...(parsedModels.modelOverrides || {}) };
          } else if (prev && Array.isArray(prev.models) && prev.models.length > 0) {
            const parsedPrev = normalizeProviderModels(prev.models);
            if (parsedPrev.ok) {
              modelsList = parsedPrev.models;
              modelsEntries = parsedPrev.entries;
              modelOverridesMap = { ...(parsedPrev.modelOverrides || {}) };
            }
          }

          const allowedModelIds = new Set(modelsList);
          if (modelId) allowedModelIds.add(modelId);
          // ★ P0-2：若 spec.modelOverrides 未显式传入，保留 prev.modelOverrides 中仍在模型列表内的条目
          if (spec.modelOverrides === undefined) {
            if (prev && prev.modelOverrides && typeof prev.modelOverrides === 'object' && !Array.isArray(prev.modelOverrides)) {
              for (const [mid, ov] of Object.entries(prev.modelOverrides)) {
                if (!ov || typeof ov !== 'object') continue;
                const norm = normalizeModelOverrideEntry({ ...ov, id: ov.id || mid }, { maxIdLen: MAX_MODEL_ID_LEN });
                if (norm && !norm.error && norm.id && (allowedModelIds.size === 0 || allowedModelIds.has(norm.id))) {
                  if (!Object.prototype.hasOwnProperty.call(modelOverridesMap, norm.id)) {
                    const cleanObj = { ...norm };
                    delete cleanObj.hasCustomOverride;
                    modelOverridesMap[norm.id] = cleanObj;
                  }
                }
              }
            }
          } else if (spec.modelOverrides && typeof spec.modelOverrides === 'object' && !Array.isArray(spec.modelOverrides)) {
            for (const [mid, ov] of Object.entries(spec.modelOverrides)) {
              const cleanMid = String(mid || '').trim();
              if (!cleanMid) continue;
              if (ov === null) {
                delete modelOverridesMap[cleanMid];
                continue;
              }
              if (typeof ov !== 'object' || Array.isArray(ov)) continue;
              const norm = normalizeModelOverrideEntry({ ...ov, id: ov.id || cleanMid }, { maxIdLen: MAX_MODEL_ID_LEN });
              if (norm && !norm.error && norm.id) {
                const cleanObj = { ...norm };
                delete cleanObj.hasCustomOverride;
                modelOverridesMap[norm.id] = cleanObj;
              }
            }
          }
          if (modelsList.length > 0) {
            modelsEntries = modelsList.map((mid) => (
              Object.prototype.hasOwnProperty.call(modelOverridesMap, mid) ? modelOverridesMap[mid] : mid
            ));
          }
          const keyVal = String(spec.apiKey || '').trim();
          if (keyVal && (/\s/.test(keyVal) || keyVal.length > 512)) {
            return json(res, 400, { ok: false, error: 'API Key 不能包含空白字符且不超过 512 字符' });
          }

          let keyFields = {};
          if (keyVal) {
            const hasSecretStore = typeof secretStoreRunner === 'function' || fs.existsSync(secretStorePath(appRoot()));
            if (hasSecretStore) {
              const dpapiSlot = normalizeDpapiProviderId(id);
              if (!dpapiSlot) {
                return json(res, 400, { ok: false, error: '无法为该供应商推导合法 DPAPI 槽位名' });
              }
              const st = await execSecretStore(['set', '--provider', dpapiSlot], keyVal);
              if (!st || !st.ok) {
                return json(res, 400, { ok: false, error: '写不进 DPAPI：' + safeErrorText(st && st.error) });
              }
              keyFields = { apiKey: '', apiKeyRef: 'dpapi:' + dpapiSlot };
            } else {
              keyFields = { apiKey: keyVal, apiKeyRef: '' };
            }
          } else if (prev) {
            if (prev.apiKeyRef) {
              keyFields = { apiKey: '', apiKeyRef: prev.apiKeyRef };
            } else if (prev.apiKey) {
              keyFields = { apiKey: prev.apiKey };
            }
          }

          const finalModelId = modelId || String((prev && (prev.model || prev.defaultModel)) || '').trim();
          dict[id] = {
            provider: id,
            providerName: name,
            protocol,
            baseUrl: urlCheck.cleanBaseUrl,
            ...(finalModelId ? { model: finalModelId, defaultModel: finalModelId } : {}),
            ...(modelsEntries.length ? { models: modelsEntries } : {}),
            ...(Object.keys(modelOverridesMap).length ? { modelOverrides: modelOverridesMap } : {}),
            ...keyFields,
            enabled: true,
            custom: true,
            createdAt: (prev && Number(prev.createdAt)) || Date.now(),
          };
        }

        next.llm.providers = dict;
        try {
          await writeFileAtomic(before.file, JSON.stringify(next, null, 2) + '\n');
        } catch (e) {
          return json(res, 500, { ok: false, error: '写入失败：' + safeErrorText(e) });
        }
        const hotReloaded = await reloadLlmFromConfigDisk(before.file);
        return json(res, 200, {
          ok: true,
          action,
          providers: Object.keys(dict),
          hotReloaded,
          restartRequired: !hotReloaded,
          restartNote: hotReloaded
            ? '自定义供应商已原子落盘并原地热生效（无需重启）'
            : '自定义供应商已落盘，重启后生效',
        });
        });
      }

      // —— Pure-Rust AuraBot 内部核心回合回调（POST /api/internal/aurabot/turn，仅回环 + x-soul-token）——
      if (p === '/api/internal/aurabot/turn') {
        if (req.method !== 'POST') {
          return json(res, 405, { ok: false, error: '只支持 POST /api/internal/aurabot/turn' });
        }
        if (!isLoopbackReq(req)) {
          return json(res, 403, { ok: false, error: '只接受本机回环调用' });
        }
        const turnBody = await readBody(req, 24 * 1024 * 1024);
        const turnRes = await executeInternalAurabotTurn(turnBody, {
          llm: llm || (loop && loop.llm) || null,
          loop,
          store,
          tools,
          config,
          kernel,
          harnessRuntime,
          log: (m) => { if (!config || !config.quiet) console.log('  ' + m); },
        });
        const statusCode = Number(turnRes && turnRes.httpStatus) || (turnRes && turnRes.ok ? 200 : 500);
        const { httpStatus: _ignoredStatus, ...outPayload } = turnRes || { ok: false, error: 'internal-turn-failed' };
        return json(res, statusCode, outPayload);
      }

      // —— v2.5 Wave 5：Rust 微内核原生 AuraBot 引擎透传代理（/api/aurabot/rust/*）——
      if (p === '/api/aurabot/rust/status' && (req.method === 'GET' || req.method === 'HEAD')) {
        const k = kernel && typeof kernel.aurabotStatus === 'function' ? kernel : null;
        if (!k || !k.isReady()) {
          return json(res, 200, { ok: false, available: false, engine: 'unavailable', error: 'Rust 微内核尚未就绪' });
        }
        const st = await k.aurabotStatus(2500).catch(() => null);
        if (!st) return json(res, 200, { ok: false, available: false, engine: 'unavailable', error: 'Rust AuraBot 探活无响应' });
        return json(res, 200, { ok: true, available: true, ...st });
      }
      if (p.startsWith('/api/aurabot/rust/api/')) {
        if (!isLoopbackReq(req)) return json(res, 403, { ok: false, error: '只接受本机操作' });
        const k = kernel && (typeof kernel.aurabotApiWithStatus === 'function' || typeof kernel.aurabotApi === 'function') ? kernel : null;
        if (!k || !k.isReady()) {
          return json(res, 503, { ok: false, available: false, error: 'Rust 微内核尚未就绪' });
        }
        const subPath = p.slice('/api/aurabot/rust/api/'.length) + (url.search || '');
        const cleanRoute = p.slice('/api/aurabot/rust/api/'.length).replace(/^\/+/, '');
        const method = String(req.method || 'GET').toUpperCase();
        const body = (method === 'POST' || method === 'PUT' || method === 'PATCH') ? await readBody(req) : null;
        const proxyTimeoutMs = resolveRustAurabotProxyTimeoutMs(cleanRoute);
        let statusCode = 200;
        let respBody = null;
        if (typeof k.aurabotApiWithStatus === 'function') {
          const r = await k.aurabotApiWithStatus(method, subPath, body, proxyTimeoutMs).catch(() => null);
          if (!r || !r.statusCode) {
            return json(res, 502, { ok: false, error: (r && r.error) || 'Rust AuraBot 路由请求失败' });
          }
          statusCode = r.statusCode;
          respBody = r.body != null ? r.body : { ok: statusCode >= 200 && statusCode < 300 };
        } else {
          const r = await k.aurabotApi(method, subPath, body, proxyTimeoutMs).catch(() => null);
          if (!r) return json(res, 502, { ok: false, error: 'Rust AuraBot 路由请求失败' });
          statusCode = r.ok === false ? 500 : 200;
          respBody = r;
        }
        const isConfigWrite = (method === 'POST' || method === 'PUT' || method === 'PATCH')
          && (cleanRoute === 'config' || cleanRoute === 'save' || cleanRoute === 'groups/policy' || cleanRoute === 'title-filter' || cleanRoute === 'personas' || cleanRoute === 'reload');
        if (isConfigWrite && statusCode >= 200 && statusCode < 300 && respBody && respBody.ok !== false && typeof onAurabotDiskChanged === 'function') {
          try { onAurabotDiskChanged(cleanRoute); } catch { /* ignore */ }
        }
        return json(res, statusCode, respBody);
      }

      // —— v3.0 换气与虚拟内存领域路由（已从 server.mjs 拆解至 routes/huanqi-routes.mjs） ——
      if (isHuanqiRoutePath(p)) {
        const handled = await handleHuanqiRoutes(req, res, url, {
          config,
          llm,
          store,
          loop,
          tools,
          json,
          readBody,
          isLoopbackReq,
          readonlyEnabled,
          rejection,
        });
        if (handled) return;
      }

      // —— v3.0 架构全景聚合状态路由（routes/system-v3-routes.mjs） ——
      if (isSystemV3RoutePath(p)) {
        const handled = await handleSystemV3Routes(req, res, url, {
          config,
          loop,
          echoKernel: memoryKernel,
          json,
        });
        if (handled) return;
      }

      // —— Wave 9 输入框智能辅助路由（routes/composer-assist-routes.mjs） ——
      if (isComposerAssistRoutePath(p)) {
        const handled = await handleComposerAssistRoutes(req, res, url, {
          config,
          store,
          loop,
          auth,
          isLoopbackReq,
          json,
          readBody,
        });
        if (handled) return;
      }

      // —— v2.2：Artifact 审阅账本 + 行内批注与 Proceed 门禁闭环 (/api/artifacts*) ——
      if (isArtifactsPath(p)) {
        const handled = await handleArtifactsHttp(req, res, url, {
          config,
          store,
          harnessRuntime,
          bus,
          isLoopbackReq,
          readBody,
          readonly: readonlyEnabled(),
        });
        if (handled) return;
      }

      // —— v2.2.5：原生一等「智能体团队内核」（Swarm × Committee 融合 /api/team/*） ——
      if (isTeamPath(p)) {
        const handled = await handleTeamHttp(req, res, url, {
          teamHub,
          auth,
          readonly: readonlyEnabled(),
        });
        if (handled) return;
      }

      // —— v2.2.5：原生一等「认知哨兵内核」（DejaVu 3.0 × HMM 观察窗融合 /api/cognitive/*） ——
      if (isCognitivePath(p)) {
        // 统一鉴权口径：与 /api/echo/v31/overview 一致，对 /api/cognitive/overview 强制要求有效 token
        if (p === '/api/cognitive/overview' && !auth.ok(req, url)) {
          return json(res, 401, {
            ok: false,
            code: 'AUTH_REQUIRED',
            error: '该接口需要鉴权 token（请通过 x-soul-token 或 Authorization: Bearer 提供）',
          }, { 'Cache-Control': 'no-store' });
        }
        const handled = await handleCognitiveHttp(req, res, url, {
          cognitiveHub,
          auth,
          readonly: readonlyEnabled(),
        });
        if (handled) return;
      }

      // —— v2.2：安全的一键重启 Core 控制端点（本机回环 + 鉴权 + 优雅落盘 + 退出码 75 交由守护进程/自拉起） ——
      if (p === '/api/system/restart-core') {
        if (req.method !== 'POST') {
          return json(res, 405, { ok: false, error: '只接受 POST' });
        }
        if (!isLoopbackReq(req)) {
          return json(res, 403, { ok: false, error: '只接受本机回环请求（127.0.0.1 / ::1）' });
        }
        let body = {};
        try { body = (await readBody(req, 64 * 1024)) || {}; } catch { body = {}; }
        const rawReason = String((body && body.reason) || 'api-restart-core').replace(/[\r\n\0]+/g, ' ').trim().slice(0, 120);
        const reason = rawReason || 'api-restart-core';
        const at = new Date().toISOString();

        json(res, 202, {
          ok: true,
          accepted: true,
          action: 'restart-core',
          exitCode: RESTART_EXIT_CODE,
          pid: process.pid,
          reason,
          graceful: true,
          at,
        }, { 'Cache-Control': 'no-store', Connection: 'close' });

        setTimeout(() => {
          Promise.resolve()
            .then(async () => {
              if (typeof onRestartCore === 'function') {
                await onRestartCore({ reason, exitCode: RESTART_EXIT_CODE });
                return;
              }
              try { if (store && typeof store.saveIndexCache === 'function') store.saveIndexCache(); } catch {}
              try { if (store && typeof store.closeAll === 'function') store.closeAll(); } catch {}
              try { server.close(); } catch {}
              process.exit(RESTART_EXIT_CODE);
            })
            .catch(() => {
              if (typeof onRestartCore !== 'function') process.exit(RESTART_EXIT_CODE);
            });
        }, 50).unref?.();
        return;
      }

      // —— v2.4：按需拉取完整原始工具输入与输出（LRU → Domain 5 分卷库 → 老帧兜底，委托绿区模块） ——
      {
        const mToolOut = p.match(/^\/api\/sessions\/([^/]+)\/tool-outputs\/([^/]+)$/);
        if (mToolOut && isGetOrHead) {
          return await handleToolOutputsHttp(req, res, {
            sidRaw: mToolOut[1], callIdRaw: mToolOut[2], url, store, loop,
            isLoopbackReq, json,
            redactArtifactText,
            sliceUtf8ByMaxBytes,
            sanitizeToolArgsForHttp,
            maxHttpBytes: TOOL_OUTPUT_HTTP_MAX_BYTES,
          });
        }
      }
      // —— 会话归档 / 恢复 / 彻底删除（仅本机 + 鉴权 + 活跃回合 409 防护 + 缓存失效）——
      {
        const mArchive = p.match(/^\/api\/sessions\/([^/]+)\/archive$/);
        if (mArchive && req.method === 'POST') {
          if (!isLoopbackReq(req)) return json(res, 403, { ok: false, error: '只接受本机操作' });
          let id = '';
          try { id = decodeURIComponent(mArchive[1]); } catch { return json(res, 400, { ok: false, error: '非法会话 ID 编码' }); }
          if (!/^[\w-]+$/.test(id)) return json(res, 400, { ok: false, error: '非法会话 ID' });
          if (harnessRuntime && harnessRuntime.activeTurns && harnessRuntime.activeTurns.has(id)) {
            return json(res, 409, { ok: false, busy: true, error: '该会话有正在运行的回合，无法归档（请先停止回合）' });
          }
          try {
            const ok = typeof store.archive === 'function' ? store.archive(id) : false;
            if (!ok) return json(res, 404, { ok: false, error: '会话不存在或归档失败' });
            invalidateSessionListCache();
            return json(res, 200, { ok: true, archived: id });
          } catch (e) {
            const code = e && e.code;
            const status = code === 'ARCHIVE_EXISTS' ? 409 : ((code === 'INVALID_SESSION_ID' || code === 'PATH_TRAVERSAL' || code === 'SYMLINK_FORBIDDEN') ? 400 : 500);
            return json(res, status, { ok: false, code: code || 'ARCHIVE_FAILED', error: String((e && e.message) || e) });
          }
        }

        const mRestore = p.match(/^\/api\/sessions\/([^/]+)\/restore$/);
        if (mRestore && req.method === 'POST') {
          if (!isLoopbackReq(req)) return json(res, 403, { ok: false, error: '只接受本机操作' });
          let id = '';
          try { id = decodeURIComponent(mRestore[1]); } catch { return json(res, 400, { ok: false, error: '非法会话 ID 编码' }); }
          if (!/^[\w-]+$/.test(id)) return json(res, 400, { ok: false, error: '非法会话 ID' });
          try {
            const ok = typeof store.restore === 'function' ? store.restore(id) : false;
            if (!ok) return json(res, 404, { ok: false, error: '归档里没有这个会话' });
            invalidateSessionListCache();
            return json(res, 200, { ok: true, restored: id });
          } catch (e) {
            const code = e && e.code;
            const status = code === 'SESSION_EXISTS' ? 409 : ((code === 'INVALID_SESSION_ID' || code === 'PATH_TRAVERSAL' || code === 'SYMLINK_FORBIDDEN') ? 400 : 500);
            return json(res, status, { ok: false, code: code || 'RESTORE_FAILED', error: String((e && e.message) || e) });
          }
        }

        const mPatch = p.match(/^\/api\/sessions\/([^/]+)$/);
        if (mPatch && req.method === 'PATCH') {
          if (!isLoopbackReq(req)) return json(res, 403, { ok: false, error: '只接受本机操作' });
          let id = '';
          try { id = decodeURIComponent(mPatch[1]); } catch { return json(res, 400, { ok: false, error: '非法会话 ID 编码' }); }
          if (!/^[\w-]+$/.test(id)) return json(res, 400, { ok: false, error: '非法会话 ID' });
          const body = (await readBody(req)) || {};
          if (!body || typeof body !== 'object' || Array.isArray(body)) {
            return json(res, 400, { ok: false, error: '请求体必须为 JSON 对象' });
          }

          try {
            const whereBefore = typeof store.locateSession === 'function' ? store.locateSession(id) : 'live';
            if (!whereBefore) return json(res, 404, { ok: false, error: '会话不存在' });

            // 1. 归档/恢复切换（可选）
            if (typeof body.archived === 'boolean') {
              if (body.archived && whereBefore === 'live') {
                if (harnessRuntime && harnessRuntime.activeTurns && harnessRuntime.activeTurns.has(id)) {
                  return json(res, 409, { ok: false, busy: true, error: '该会话有正在运行的回合，无法归档（请先停止回合）' });
                }
                if (typeof store.archive === 'function') store.archive(id);
              } else if (!body.archived && whereBefore === 'archive') {
                if (typeof store.restore === 'function') store.restore(id);
              }
            }

            // 2. 标题与置顶更新（手动重命名后置 titleLocked: true 防止被自动覆盖）
            const patch = {};
            if (Object.prototype.hasOwnProperty.call(body, 'title')) {
              if (body.title === null || String(body.title).trim() === '') {
                patch.title = '';
                patch.titleLocked = false;
                patch.autoTitled = false;
              } else {
                const cleanTitle = sanitizeTitleCandidate(body.title, id, 36) || String(body.title).trim().slice(0, 80);
                if (!cleanTitle) {
                  return json(res, 400, { ok: false, error: '会话标题不能为空' });
                }
                patch.title = cleanTitle;
                patch.titleLocked = true;
                patch.autoTitled = false;
              }
            }
            if (typeof body.pinned === 'boolean') {
              patch.pinned = body.pinned;
            }

            let updatedMeta = null;
            if (Object.keys(patch).length > 0 && typeof store.updateSessionMeta === 'function') {
              updatedMeta = store.updateSessionMeta(id, patch);
            } else if (typeof store.getSessionMeta === 'function') {
              updatedMeta = store.getSessionMeta(id);
            }

            const whereAfter = typeof store.locateSession === 'function' ? store.locateSession(id) : whereBefore;
            const enriched = typeof store.enrichSession === 'function'
              ? store.enrichSession({ id, ...(updatedMeta || {}), archived: whereAfter === 'archive' }, { archived: whereAfter === 'archive', allowFallbackScan: true })
              : { id, ...(updatedMeta || {}), archived: whereAfter === 'archive' };

            invalidateSessionListCache();
            return json(res, 200, { ok: true, session: enriched });
          } catch (e) {
            const code = e && e.code;
            const status = code === 'ARCHIVE_EXISTS' || code === 'SESSION_EXISTS'
              ? 409
              : ((code === 'INVALID_SESSION_ID' || code === 'PATH_TRAVERSAL' || code === 'SYMLINK_FORBIDDEN') ? 400 : 500);
            return json(res, status, { ok: false, code: code || 'PATCH_FAILED', error: String((e && e.message) || e) });
          }
        }

        const mDelete = p.match(/^\/api\/sessions\/([^/]+)(\/confirmed)?$/);
        if (mDelete && req.method === 'DELETE') {
          if (!isLoopbackReq(req)) return json(res, 403, { ok: false, error: '只接受本机操作' });
          let id = '';
          try { id = decodeURIComponent(mDelete[1]); } catch { return json(res, 400, { ok: false, error: '非法会话 ID 编码' }); }
          if (!/^[\w-]+$/.test(id)) return json(res, 400, { ok: false, error: '非法会话 ID' });
          if (harnessRuntime && harnessRuntime.activeTurns && harnessRuntime.activeTurns.has(id)) {
            return json(res, 409, { ok: false, busy: true, error: '该会话有正在运行的回合，无法删除（请先停止回合）' });
          }
          try {
            if (mDelete[2]) {
              const from = url.searchParams.get('from');
              const identity = url.searchParams.get('identity');
              if (!store.removeConfirmed?.(id, from, identity)) {
                invalidateSessionListCache();
                return json(res, 409, { ok: false, code: 'SESSION_CHANGED', error: '会话已变化，请刷新列表再确认' });
              }
              invalidateSessionListCache();
              return json(res, 200, { ok: true, deleted: id, from, identity });
            }
            let where = 'live';
            let ok = typeof store.remove === 'function' ? store.remove(id) : false;
            if (!ok && typeof store.removeArchived === 'function') {
              ok = store.removeArchived(id);
              if (ok) where = 'archive';
            }
            if (!ok) return json(res, 404, { ok: false, error: '会话不存在或删除失败' });
            invalidateSessionListCache();
            return json(res, 200, { ok: true, deleted: id, from: where });
          } catch (e) {
            const code = e && e.code;
            const status = (code === 'INVALID_SESSION_ID' || code === 'PATH_TRAVERSAL' || code === 'SYMLINK_FORBIDDEN') ? 400 : 500;
            return json(res, status, { ok: false, code: code || 'DELETE_FAILED', error: String((e && e.message) || e) });
          }
        }
      }

      // —— 读会话帧（支持 ?tail=200 高速尾读，优先走 Rust 内核或轻量尾读，不把 347MB 整文件载入 V8 堆） ——
      const mFrames = p.match(/^\/api\/session\/([\w-]+)\/frames$/);
      if (mFrames && req.method === 'GET') {
        const decorateHeader = (hdr, framesArr) => {
          const base = (hdr && typeof hdr === 'object') ? { ...hdr } : { id: mFrames[1] };
          const ov = typeof store.getSessionMeta === 'function' ? store.getSessionMeta(mFrames[1]) : {};
          if (ov && typeof ov.title === 'string' && ov.title.trim()) {
            base.title = ov.title.trim();
            base.autoTitled = Boolean(ov.autoTitled);
            base.titleLocked = Boolean(ov.titleLocked);
          } else if (isPlaceholderTitle(base.title, mFrames[1]) && Array.isArray(framesArr)) {
            const firstUser = framesArr.find((f) => f && f.type === 'user' && typeof f.text === 'string' && f.text.trim());
            const derived = firstUser ? deriveHeuristicTitle(firstUser.text, { sessionId: mFrames[1] }) : null;
            if (derived) {
              base.title = derived;
              base.autoTitled = true;
            }
          }
          if (ov && typeof ov.pinned === 'boolean') base.pinned = ov.pinned;
          return base;
        };
        const tailParam = url.searchParams.get('tail') ?? url.searchParams.get('limit');
        const wantTail = (() => {
          if (tailParam === null || tailParam === undefined || String(tailParam).trim() === '') return 0;
          const n = Number(tailParam);
          if (!Number.isFinite(n) || n <= 0) return 200;
          return Math.max(1, Math.min(2000, Math.floor(n)));
        })();
        if (wantTail > 0) {
          if (kernel && kernel.isReady && kernel.isReady() && typeof kernel.readRecentFrames === 'function') {
            const kr = await kernel.readRecentFrames(mFrames[1], { limit: wantTail, tail: true, timeoutMs: 2500 }).catch(() => null);
            if (kr && kr.ok && Array.isArray(kr.frames)) {
              const normFrames = normalizeFramesForUi(kr.frames);
              return json(res, 200, { header: decorateHeader(kr.header, normFrames), frames: normFrames, tail: wantTail, engine: 'rust' });
            }
          }
          const tf = typeof store.tailFrames === 'function' ? store.tailFrames(mFrames[1], wantTail) : null;
          if (!tf) return json(res, 404, { error: '会话不存在' });
          const normFrames = normalizeFramesForUi(tf.frames);
          return json(res, 200, { header: decorateHeader(tf.header, normFrames), frames: normFrames, tail: wantTail, truncated: tf.truncated, engine: 'js-tail' });
        }
        const s = store.load(mFrames[1]);
        if (!s) return json(res, 404, { error: '会话不存在' });
        const normFrames = normalizeFramesForUi(s.frames);
        return json(res, 200, { header: decorateHeader(s.header, normFrames), frames: normFrames });
      }

      // —— 会话全文检索（独立路径 /api/sessions/search 及 /api/search?scope=sessions，直通 Rust 2-gram 引擎） ——
      if ((p === '/api/sessions/search' || p === '/api/search') && req.method === 'GET') {
        const q = url.searchParams.get('q') || '';
        const sid = url.searchParams.get('session');
        if (!q) return json(res, 200, { hits: [] });
        if (kernel && kernel.isReady && kernel.isReady()) {
          const kr = await kernel.search({ q, session: sid, limit: 100 }, 3000).catch(() => null);
          if (kr && kr.ok && Array.isArray(kr.hits)) return json(res, 200, { hits: kr.hits, engine: 'rust', tookMs: kr.tookMs });
        }
        const hits = sid ? store.search(sid, q).map(r => ({ sessionId: sid, ...r })) : store.searchAll(q, 100);
        return json(res, 200, { hits });
      }

      // —— 跑一个回合（SSE）——
      // ★★★ 2026-11-07：宪章审核开了个 HTTP 口。
    //
    //   在这之前 guard 只有 MCP 一个入口（soul_guard），也就是**只有 MCP 宿主能问**。
    //   但「谁该被审」不止 MCP 宿主 —— lead-waker 要审一条 wake 请求、
    //   以后别的插件也要审。让每个插件自己实现一遍 MCP 客户端是浪费，也不现实。
    //
    //   ★ HTTP 是最通用的门：一个 POST 就行，不用协议、不用库。
    //   而且它天然满足「审核是只读判断」—— 这个端点**不改任何状态**。
    // ★ 2026-11-11：轻量状态口（/chat 右侧栏每 5 秒轮一次）。
    //   ★ 与 /api/overview 的分工：overview 是「全貌」，要建索引、要 stat 每个会话；
    //     这里是「此刻的心跳」，只读几个内存值 + 一个状态文件。
    //     分开的理由很实际：页面每 5 秒轮一次 overview，等于每 5 秒把索引震一遍。
    if (p === '/api/vitals' && isGetOrHead) {
      const mem = process.memoryUsage();
      const kStat = kernel && typeof kernel.status === 'function' ? kernel.status() : null;
      let sessions = 0;
      try {
        if (kStat && kStat.ready && Number.isFinite(kStat.sessions) && kStat.sessions > 0) sessions = kStat.sessions;
        else if (Array.isArray(store.listCache)) sessions = store.listCache.length;
        else if (Array.isArray(sessCache)) sessions = sessCache.length;
        else if (typeof store.listAsync === 'function') {
          // 非阻塞预热清单缓存，绝不在 5s 高频心跳路径上同步扫盘
          store.listAsync({ eventLoopGuard }).catch(() => {});
          sessions = 0;
        } else {
          sessions = store.list().length;
        }
      } catch { sessions = 0; }
      let openQ = 0;
      try { const st = globalThis.__questionStore; if (st && st.digestAll) openQ = st.digestAll({ answeredLimit: 0 }).open.length; } catch { openQ = 0; }
      const nowV = Date.now();
      const refreshVitalsSync = () => {
        if (vitalsSyncInflight) return vitalsSyncInflight;
        vitalsSyncInflight = (async () => {
          try {
            const sp = path.join(config.dataDir, 'sync-state.json');
            const st = await fs.promises.stat(sp).catch(() => null);
            if (!st || !st.isFile()) {
              vitalsSyncCache = { checkedAt: Date.now(), stamp: null, value: null };
              return null;
            }
            const stamp = st.size + ':' + st.mtimeMs;
            if (stamp !== vitalsSyncCache.stamp) {
              const raw = await fs.promises.readFile(sp, 'utf8');
              const j = JSON.parse(raw);
              vitalsSyncCache = {
                checkedAt: Date.now(),
                stamp,
                value: { at: j.at || null, files: j.files == null ? null : j.files, frames: j.frames == null ? null : j.frames },
              };
            } else {
              vitalsSyncCache.checkedAt = Date.now();
            }
            return vitalsSyncCache.value;
          } catch {
            vitalsSyncCache = { checkedAt: Date.now(), stamp: null, value: null };
            return null;
          }
        })().finally(() => {
          vitalsSyncInflight = null;
        });
        return vitalsSyncInflight;
      };
      let sync = vitalsSyncCache.value;
      if (vitalsSyncCache.checkedAt === 0) {
        sync = await refreshVitalsSync();
      } else if (nowV - vitalsSyncCache.checkedAt >= 2000) {
        sync = await refreshVitalsSync();
      }
      let pv = null;
      try { pv = typeof globalThis.__vitals === 'function' ? globalThis.__vitals() : null; } catch { pv = null; }
      return json(res, 200, {
        ok: true, at: new Date().toISOString(),
        uptimeSec: Math.round(process.uptime()),
        memMB: Math.round(mem.rss / 1048576), heapMB: Math.round(mem.heapUsed / 1048576),
        kernelRssMB: (kStat && kStat.ready && Number.isFinite(kStat.rssMb)) ? kStat.rssMb : null,
        kernelReady: Boolean(kStat && kStat.ready),
        sessions, openQuestions: openQ, sync,
        eventLoop: eventLoopGuard.snapshot(false),
        persona: pv ? { chars: pv.personaChars, budget: pv.personaBudget } : null,
        context: pv ? (pv.context || null) : null,
      }, { 'Cache-Control': 'no-store' });
    }

    // ★ 2026-11-11：只读回显 —— v4 这一轮到底给模型喂了什么（前 1200 字符 + 长度）。
    //   用途：和 dsh-soul-memory 推的那一段逐项对比，判断「能不能禁掉它」。
    //   ★ 仅本机、只读、不写任何东西；它回显的是**已拼好的提示**，不是额外造一份。
    if (p === '/api/prompt' && req.method === 'GET') {
      const LOOP = ['127.0.0.1', '::1', '::ffff:127.0.0.1', '::ffff:7f00:1'];
      const addr = String((req.socket && req.socket.remoteAddress) || '');
      if (LOOP.indexOf(addr) < 0) return json(res, 403, { ok: false, error: '只接受 127.0.0.1' });
      const sid = url.searchParams.get('session') || (store.list()[0] || {}).id;
      if (!sid) return json(res, 400, { ok: false, error: '没有会话' });
      let text = '';
      try { text = loop.systemPrompt(sid) || ''; } catch (e) { return json(res, 500, { ok: false, error: String((e && e.message) || e) }); }
      // ★ Harness 包尾：时间、记忆召回、提醒等临时注入不在 system 里，单独回显该会话最近一次请求的包尾（不进历史）
      let tail = null;
      try { tail = typeof loop.lastRuntimeTail === 'function' ? loop.lastRuntimeTail(sid) : null; } catch { tail = null; }
      const runtimeTail = tail
        ? { chars: tail.chars, sections: tail.sections, step: tail.step, at: tail.at, head: tail.text.slice(0, 1200), note: '包尾：只随那一次请求发出，不写入历史，下一次请求重新生成' }
        : null;
      return json(res, 200, { ok: true, sessionId: sid, chars: text.length, head: text.slice(0, 1200), runtimeTail });
    }

    // —— 2026-11-11：ask_user 的两个口 ——
    //   ★ 只在**本机**能答（与 /api/shutdown 同一条判据）。理由：问题是「问这个人」的，
    //     不是「问能连上这个端口的人」的 —— 局域网里谁都能答就等于没问。
    if (p === '/api/questions' && req.method === 'GET') {
      const st = globalThis.__questionStore;
      const sid = url.searchParams.get('session');
      if (!st) return json(res, 200, { ok: false, error: '问题存储没接上', open: [], answered: [] });
      // ★ 不带 session = 看**所有会话**的问题。理由：前端只有一个提问口，
      //   而「问题属于哪个会话」是内部账，不该让要看问题的人先去查会话 id。
      const d = sid ? st.digest(sid) : st.digestAll();
      return json(res, 200, { ok: true, at: new Date().toISOString(), sessionId: sid || null, open: d.open, answered: d.answered });
    }
    if (p === '/api/answer' && req.method === 'POST') {
      const LOOPBACK = ['127.0.0.1', '::1', '::ffff:127.0.0.1', '::ffff:7f00:1'];
      const addr = String((req.socket && req.socket.remoteAddress) || '');
      if (LOOPBACK.indexOf(addr) < 0) return json(res, 403, { ok: false, error: '只接受 127.0.0.1 的回答' });
      const st = globalThis.__questionStore;
      if (!st) return json(res, 500, { ok: false, error: '问题存储没接上' });
      let body = {};
      try { body = (await readBody(req)) || {}; } catch { body = {}; }
      const r = st.answer(body.questionId, body.text, body.by || 'panel');
      return json(res, r.ok ? 200 : 400, r);
    }

    if (p === '/api/guard' && req.method === 'POST') {
      // ★ 2026-11-07 修：readBody **已经 JSON.parse 过了**，返回的是对象。
      //   我又 parse 一次 → 抛错 → catch 把 body 变成 {} → 所有请求都说「text 是空的」。
      //   ★ 这是今晚同一个毛病的第 N 次：**用别人的 API 之前先看它返回什么形状**。
      //   （前面还有：whoHas 返回数组不是 id、readBody 在别的路由里返回对象）
      let body = {};
      try { body = (await readBody(req)) || {}; } catch { body = {}; }
      const text = String(body.text || '').trim();
      if (!text) {
        res.writeHead(400, { 'content-type': 'application/json; charset=utf-8' });
        res.end(JSON.stringify({ ok: false, error: '要审什么？text 是空的' }));
        return;
      }
      try {
        const { check, redactText: guardRedact, redactEvidence: guardRedactEvidence, redactBody: guardBody } = await import('../organs/guard.mjs');
        // ★★ 2026-11-10：模糊层接上了。
        //   2026-11-07 那版传 `{}`（createServer 当时拿不到 llm），于是 via 恒为 rule ——
        //   「LLM 在不在」这件事从来没被真正用上过。现在传**同一个 LlmClient 实例**，
        //   规则层照旧不碰模型，只有 needsJudge 的请求才花一次调用。
        // ★ 没配 key 时不传一个「会抛错的东西」进去：llmConfigured=false 让 guard 走
        //   fallback/unconfigured（ask + 证据），而不是 exception —— 这两种原因必须分得开。
        const r = await check(
          { text, from: body.from || '', role: body.role || '', ip: req.socket.remoteAddress },
          guardLlmOpts(llm)
        );
        const ev = r.evidence || {};
        res.writeHead(200, { 'content-type': 'application/json; charset=utf-8' });
        res.end(JSON.stringify({
          ok: true,
          verdict: r.verdict,
          via: r.via,
          // ★ 2026-11-10：三个文本出口在这里**再脱一次**（guard 内部已过一遍）。
          //   这是第二道，不是重复劳动 —— 验收实测过「错误文本带出明文」，而这条路是
          //   evidence.error → reason → 台账 → 人眼，中间没有第二个过滤器。
          reason: guardRedact(r.why, 400),
          why: guardRedact(r.why, 400),          // ★ 兼容：lead-waker 读的是 why（index.js:323）
          lines: Array.isArray(r.lines) ? r.lines.map((x) => guardRedact(x, 40)) : [],
          degraded: r.via === 'fallback',
          llm: {
            configured: ev.llmConfigured === true,
            called: ev.llmCalled === true,
            model: ev.model == null ? null : ev.model,
            protocol: ev.protocol == null ? null : ev.protocol,
          },
          evidence: guardRedactEvidence(ev),
          // ★ 原文回声是**脱敏本**：审核响应会进日志/台账，凭据不跟着走。
          //   ★ 2026-11-10 第二轮（P2）：回声要和 reason/evidence **过同一份结构脱敏**
          //     （redactBody = 不截断的 redactText）。以前只过文本规则，
          //     请求里贴一段 {"key":{…}} 就原样带回去了。
          //   ★ 调用方真要原文，它自己手里有 —— 不该从响应里拿。
          text: guardBody(r.text),
        }));
      } catch (e) {
        // ★ 审不出来 ≠ 审过了。这条和 guard.mjs 里的 catch 是同一条规矩。
        const { redactText } = await import('../organs/guard.mjs').catch(() => ({ redactText: (s) => String(s) }));
        res.writeHead(200, { 'content-type': 'application/json; charset=utf-8' });
        res.end(JSON.stringify({
          ok: false,
          verdict: 'ask',
          via: 'error',
          reason: '审核出错，转人判断：' + redactText(e && e.message, 200),
          why: '审核出错，转人判断：' + redactText(e && e.message, 200),
          lines: [],
          degraded: true,
          evidence: { layer: 'error', kind: 'exception', code: 'GUARD_ERROR', llmConfigured: Boolean(llm), llmCalled: false },
        }));
      }
      return;
    }

    // —— Phase 0：受控多模态附件原始二进制暂存与回取（全方法强制 header-only 鉴权） ——
    if (p === '/api/attachments/stage' && req.method === 'POST') {
      let buf;
      try {
        buf = await readRawBody(req, { maxBytes: MAX_STAGE_BYTES });
      } catch (e) {
        const sc = Number(e && e.statusCode) || 400;
        const code = (e && e.code) || (sc === 413 ? 'ATTACHMENT_TOO_LARGE' : 'BAD_REQUEST');
        const payload = { ok: false, code, error: String((e && e.message) || e) };
        if (sc === 413) return send413(req, res, payload);
        return json(res, sc, payload);
      }

      const claimedMime = String((req.headers && req.headers['content-type']) || '').split(';')[0].trim();
      const rawFilenameHeader = req.headers && req.headers['x-attachment-filename'];
      let filename = '';
      if (rawFilenameHeader) {
        const rawStr = String(Array.isArray(rawFilenameHeader) ? rawFilenameHeader[0] : rawFilenameHeader).trim();
        try { filename = decodeURIComponent(rawStr); } catch { filename = rawStr; }
      }
      const rawSessionHeader = req.headers && req.headers['x-session-id'];
      const sessionId = rawSessionHeader
        ? String(Array.isArray(rawSessionHeader) ? rawSessionHeader[0] : rawSessionHeader).trim()
        : '';

      try {
        const ref = attachmentStore.stageBuffer(buf, { mime: claimedMime, filename, sessionId });
        return json(res, 200, { ok: true, attachment: ref });
      } catch (e) {
        const sc = Number(e && e.statusCode) || 400;
        const code = (e && e.code) || 'ATTACHMENT_STAGE_ERROR';
        const payload = { ok: false, code, error: String((e && e.message) || e) };
        if (sc === 413) return send413(req, res, payload);
        return json(res, sc, payload);
      }
    }

    if (isGetOrHead && p.startsWith('/api/attachments/')) {
      const rawId = p.slice('/api/attachments/'.length);
      if (!ATTACHMENT_ID_RE.test(rawId)) {
        return json(res, 400, { ok: false, code: 'INVALID_ATTACHMENT_ID', error: '非法的附件 ID 格式' });
      }
      const hit = attachmentStore.get(rawId);
      if (!hit) {
        return json(res, 404, { ok: false, code: 'ATTACHMENT_NOT_FOUND', error: '附件不存在或已过期清理' });
      }
      return sendBody(res, 200, {
        'Content-Type': hit.ref.mime,
        'Content-Length': hit.buffer.length,
        'Cache-Control': 'private, no-store',
        'X-Content-Type-Options': 'nosniff',
      }, hit.buffer, isHead);
    }

    if (p === '/api/turn' && req.method === 'POST') {
        let body;
        try {
          body = await readBody(req);
        } catch (e) {
          const sc = Number(e && e.statusCode) || 400;
          const code = (e && e.code) || (sc === 413 ? 'PAYLOAD_TOO_LARGE' : 'INVALID_JSON');
          const payload = {
            ok: false,
            code,
            error: sc === 413
              ? '请求体超过 8MB 上限；若包含大图请改用 POST /api/attachments/stage 原始流上传后再引用 attachment id'
              : String((e && e.message) || '请求体解析失败'),
          };
          if (sc === 413) return send413(req, res, payload);
          return json(res, sc, payload);
        }
        const sessionId = String((body && body.sessionId) || '').trim();
        const continueTurn = Boolean(body && body.continueTurn === true);
        const text = String((body && body.text) || '').trim();
        const parsedImgs = parseImages(body && body.images);
        if (!parsedImgs.ok) {
          return json(res, 400, { ok: false, error: parsedImgs.error });
        }
        const images = parsedImgs.images;
        const turnImages = images.map((im) => ({
          type: 'image',
          mediaType: im.mediaType,
          data: im.data,
        }));
        const hasAttachmentsField = body && body.attachments !== undefined && body.attachments !== null;
        if (hasAttachmentsField && !Array.isArray(body.attachments)) {
          return json(res, 400, { ok: false, code: 'INVALID_ATTACHMENTS', error: 'attachments 必须是数组' });
        }
        const rawAttachments = Array.isArray(body && body.attachments) ? body.attachments : [];
        const MAX_ATTACHMENTS_PER_TURN = 8;
        if (rawAttachments.length > MAX_ATTACHMENTS_PER_TURN) {
          return json(res, 400, {
            ok: false,
            code: 'TOO_MANY_ATTACHMENTS',
            error: `单轮最多附带 ${MAX_ATTACHMENTS_PER_TURN} 个附件`,
          });
        }
        const hasGrantedReadPathsField = body && body.grantedReadPaths !== undefined && body.grantedReadPaths !== null;
        if (hasGrantedReadPathsField && !Array.isArray(body.grantedReadPaths)) {
          return json(res, 400, {
            ok: false,
            code: 'INVALID_GRANTED_READ_PATHS',
            error: 'grantedReadPaths 必须是数组',
          });
        }
        const rawGrantedReadPaths = Array.isArray(body && body.grantedReadPaths) ? body.grantedReadPaths : [];
        if (rawGrantedReadPaths.length > MAX_TURN_GRANTED_READ_PATHS) {
          return json(res, 400, {
            ok: false,
            code: 'TOO_MANY_GRANTED_READ_PATHS',
            error: `单轮最多附带 ${MAX_TURN_GRANTED_READ_PATHS} 条外部只读路径`,
          });
        }
        if (!sessionId || (!continueTurn && !text && images.length === 0 && rawAttachments.length === 0)) {
          return json(res, 400, { error: '缺 sessionId 或 text/images' });
        }

        const rawMaxSteps = body ? body.maxSteps : undefined;
        let hasMaxSteps = false;
        let parsedMaxSteps = undefined;
        if (rawMaxSteps !== undefined && rawMaxSteps !== null && rawMaxSteps !== '') {
          const n = Number(rawMaxSteps);
          if (!Number.isFinite(n) || n < 0) {
            return json(res, 400, { error: 'maxSteps 必须为非负整数（0 表示无限续航）' });
          }
          hasMaxSteps = true;
          parsedMaxSteps = Math.floor(n);
        }

        const rawMaxOutputTokens = body ? body.maxOutputTokens : undefined;
        let parsedMaxOutputTokens = undefined;
        if (rawMaxOutputTokens !== undefined && rawMaxOutputTokens !== null && rawMaxOutputTokens !== '') {
          const n = Number(rawMaxOutputTokens);
          if (!Number.isFinite(n) || n < 32 || n > 32768) {
            return json(res, 400, { error: 'maxOutputTokens 必须为 32~32768 之间的正整数' });
          }
          parsedMaxOutputTokens = Math.floor(n);
        }

        // ★ v4.3.1：优先使用只读首行（<= 4KB）的 readHeader 校验存在与标题，绝不在发消息入口整读数百 MB 大容器
        const s = typeof store.readHeader === 'function' ? store.readHeader(sessionId) : store.load(sessionId);
        if (!s) return json(res, 404, { error: '会话不存在' });

        if (oneChat.isRunning(sessionId) || (harnessRuntime && harnessRuntime.activeTurns && harnessRuntime.activeTurns.has(sessionId))) {
          return json(res, 409, {
            ok: false,
            busy: true,
            error: '该会话已有正在运行的回合（可调用 /api/harness/steer 插话纠偏或 /api/harness/abort 停止）',
          });
        }

        if (rawGrantedReadPaths.length > 0 && grantedReadPaths && typeof grantedReadPaths.grant === 'function') {
          grantedReadPaths.grant(sessionId, rawGrantedReadPaths);
        }

        const stagedRefs = [];
        for (let i = 0; i < rawAttachments.length; i++) {
          const item = rawAttachments[i];
          if (!item || typeof item !== 'object' || Array.isArray(item)) {
            return json(res, 400, { ok: false, code: 'INVALID_ATTACHMENT', error: `第 ${i + 1} 个附件格式无效` });
          }
          const hasInline = typeof item.base64 === 'string' || typeof item.dataUrl === 'string';
          const hasId = typeof item.id === 'string' && item.id.trim() !== '';
          if (hasId && !hasInline) {
            const attId = item.id.trim();
            if (!ATTACHMENT_ID_RE.test(attId)) {
              return json(res, 400, { ok: false, code: 'INVALID_ATTACHMENT_ID', error: `非法的附件 ID: ${attId}` });
            }
            const hit = attachmentStore.get(attId);
            if (!hit || !hit.ref) {
              return json(res, 404, { ok: false, code: 'ATTACHMENT_NOT_FOUND', error: `暂存附件不存在或已过期: ${attId}` });
            }
            const cleanRef = sanitizeAttachmentRef({
              id: hit.ref.id,
              sha256: hit.ref.sha256,
              mime: hit.ref.mime,
              bytes: hit.ref.bytes,
              kind: hit.ref.kind,
              ...(hit.ref.filename ? { filename: hit.ref.filename } : {}),
            });
            if (!cleanRef) {
              return json(res, 400, { ok: false, code: 'INVALID_ATTACHMENT_REF', error: `附件引用校验失败: ${attId}` });
            }
            stagedRefs.push(cleanRef);
          } else if (hasInline) {
            try {
              const staged = attachmentStore.stageInlineImage({
                base64: item.base64,
                dataUrl: item.dataUrl,
                mime: item.mime,
                filename: item.filename,
                sessionId,
              });
              stagedRefs.push(staged);
            } catch (e) {
              const sc = Number(e && e.statusCode) || 400;
              const code = (e && e.code) || 'INLINE_ATTACHMENT_ERROR';
              const message = code === 'INLINE_ATTACHMENT_TOO_LARGE'
                ? '单张内联图片超过 5.5MB，请改用 POST /api/attachments/stage 原始流上传或压缩后再试'
                : String((e && e.message) || e);
              const payload = { ok: false, code, error: message };
              if (sc === 413) return send413(req, res, payload);
              return json(res, sc, payload);
            }
          } else {
            return json(res, 400, {
              ok: false,
              code: 'INVALID_ATTACHMENT',
              error: `第 ${i + 1} 个附件必须提供已暂存 id 或内联 base64/dataUrl`,
            });
          }
        }

        const inputActor = req.headers['x-agentsoul-input'] === 'desktop-composer' ? 'operator' : 'uncertain';
        let appendedUserFrame = null;
        if (text || images.length || stagedRefs.length > 0) {
          const framePayload = { text, inputOrigin: 'chat' };
          if (images.length) framePayload.images = images;
          if (stagedRefs.length) framePayload.attachments = stagedRefs;
          if (continueTurn) framePayload.continueTurn = true;
          appendedUserFrame = store.append(sessionId, FRAME.USER, framePayload, inputActor);
        } else if (continueTurn) {
          appendedUserFrame = store.append(sessionId, FRAME.USER, {
            text: '请继续执行上一步未完成的任务，沿当前进度无缝推进。',
            continueTurn: true,
          }, inputActor);
        }
        if (stagedRefs.length && appendedUserFrame && Number.isFinite(Number(appendedUserFrame.seq))) {
          for (const ref of stagedRefs) {
            try { attachmentStore.bindToFrame(ref.id, { sessionId, seq: appendedUserFrame.seq }); } catch { /* ignore */ }
          }
        }

        const reqProfile = body && typeof body.profile === 'string' && body.profile.trim()
          ? body.profile.trim().toLowerCase()
          : undefined;
        const isCompanionProfile = reqProfile === 'companion';
        const reqToolPolicy = body && typeof body.toolPolicy === 'string' && body.toolPolicy.trim()
          ? body.toolPolicy.trim().toLowerCase()
          : undefined;
        const reqCompanionOptions = body && body.companionOptions && typeof body.companionOptions === 'object' && !Array.isArray(body.companionOptions)
          ? body.companionOptions
          : undefined;

        // ★ Harness 自动起标题：首条有效消息立刻同步落盘启发式可读标题（零阻塞），
        //   同时可选在后台非阻塞调用轻量 LLM 精炼 6-16 字精准标题，静默更新、失败不影响主流程。
        let immediateAutoTitle = null;
        let shouldRefineWithLlm = false;
        if (text && !continueTurn && typeof store.getSessionMeta === 'function' && typeof store.updateSessionMeta === 'function') {
          try {
            const curMeta = store.getSessionMeta(sessionId) || {};
            const existingTitle = curMeta.title || (s.header && s.header.title) || '';
            if (!curMeta.titleLocked && isPlaceholderTitle(existingTitle, sessionId)) {
              const hTitle = deriveHeuristicTitle(text, { sessionId });
              if (hTitle) {
                store.updateSessionMeta(sessionId, {
                  title: hTitle,
                  autoTitled: true,
                  llmTitled: false,
                  titleLocked: false,
                });
                invalidateSessionListCache();
                immediateAutoTitle = hTitle;
                shouldRefineWithLlm = !curMeta.llmTitled;
              }
            }
          } catch { /* 自动起标题失败绝不阻断对话 */ }
        }

        const effectiveMaxSteps = hasMaxSteps
          ? parsedMaxSteps
          : (isCompanionProfile
            ? (reqToolPolicy === 'delegate-only' ? 1 : (reqToolPolicy === 'memory-readonly' ? 2 : 1))
            : ((config && config.harness && config.harness.maxSteps !== undefined) ? Number(config.harness.maxSteps) : 120));

        if (typeof req.setTimeout === 'function') req.setTimeout(0);
        if (typeof res.setTimeout === 'function') res.setTimeout(0);
        if (req.socket && typeof req.socket.setNoDelay === 'function') {
          try { req.socket.setNoDelay(true); } catch { /* ignore */ }
        }
        res.writeHead(200, {
          'Content-Type': 'text/event-stream; charset=utf-8',
          'Cache-Control': 'no-cache',
          'Connection': 'keep-alive',
          'X-Accel-Buffering': 'no',
        });
        let lastSseWriteAt = Date.now();
        const send = (obj) => {
          if (res.writableEnded || res.destroyed) return;
          try {
            res.write('data: ' + JSON.stringify(obj) + '\n\n');
            lastSseWriteAt = Date.now();
          } catch { /* 客户端断了 */ }
        };
        // ★ v4.3.1 SSE 长程心跳保活：15 秒无事件流出时发轻量注释帧，防代理/WebView2 误判断连；结束或断连必清理
        const sseHeartbeatMs = Number(config && config.web && config.web.sseHeartbeatMs) > 0
          ? Number(config.web.sseHeartbeatMs)
          : 15000;
        let sseHeartbeatTimer = setInterval(() => {
          if (res.writableEnded || res.destroyed) {
            if (sseHeartbeatTimer) { clearInterval(sseHeartbeatTimer); sseHeartbeatTimer = null; }
            return;
          }
          if (Date.now() - lastSseWriteAt >= sseHeartbeatMs - 500) {
            try {
              res.write(': keepalive\n\n');
              lastSseWriteAt = Date.now();
            } catch {
              if (sseHeartbeatTimer) { clearInterval(sseHeartbeatTimer); sseHeartbeatTimer = null; }
            }
          }
        }, Math.max(200, Math.min(sseHeartbeatMs, 5000)));
        if (sseHeartbeatTimer.unref) sseHeartbeatTimer.unref();
        const stopSseHeartbeat = () => {
          if (sseHeartbeatTimer) {
            clearInterval(sseHeartbeatTimer);
            sseHeartbeatTimer = null;
          }
        };
        res.once('close', stopSseHeartbeat);
        send({ kind: 'start', sessionId, maxSteps: effectiveMaxSteps, continueTurn, ...(reqProfile ? { profile: reqProfile } : {}) });
        if (immediateAutoTitle) {
          send({ kind: 'session_title', sessionId, title: immediateAutoTitle, autoTitled: true });
        }
        if (shouldRefineWithLlm) {
          scheduleLlmTitleRefinement({
            sessionId,
            userText: text,
            llm,
            timeoutMs: 8000,
            onTitle: (refinedTitle) => {
              try {
                const latest = store.getSessionMeta(sessionId) || {};
                if (latest.titleLocked) return;
                store.updateSessionMeta(sessionId, {
                  title: refinedTitle,
                  autoTitled: true,
                  llmTitled: true,
                  titleLocked: false,
                });
                invalidateSessionListCache();
                send({ kind: 'session_title', sessionId, title: refinedTitle, autoTitled: true, llmRefined: true });
              } catch { /* 静默 */ }
            },
          }).catch(() => {});
        }

        // ★ v2.2：回合期间订阅 bus 的 artifact:event，实时推送关联 Artifact 注册/更新/审阅事件至 SSE 流
        let offArtifactBus = null;
        if (bus && typeof bus.on === 'function') {
          try {
            offArtifactBus = bus.on('artifact:event', (rawEv) => {
              const ev = (rawEv && rawEv.payload && typeof rawEv.payload === 'object') ? rawEv.payload : rawEv;
              if (!ev || !ev.artifact) return;
              const evSid = ev.sessionId || ev.artifact.producerSession || null;
              if (evSid && evSid !== sessionId) return;
              send({
                kind: 'artifact_event',
                type: 'artifact_event',
                sessionId,
                action: String(ev.action || 'registered'),
                artifact: ev.artifact,
                ...(ev.decision ? { decision: ev.decision } : {}),
                ...(ev.reviewStatus ? { reviewStatus: ev.reviewStatus } : {}),
              });
            });
          } catch { offArtifactBus = null; }
        }

        const reqProvider = body && typeof body.provider === 'string' && body.provider.trim() ? body.provider.trim() : undefined;
        const reqModel = body && typeof body.model === 'string' && body.model.trim() ? body.model.trim() : undefined;
        const reqReasoningEffort = body && body.reasoningEffort !== undefined && body.reasoningEffort !== null && String(body.reasoningEffort).trim() !== ''
          ? normalizeReasoningEffort(body.reasoningEffort)
          : undefined;

        let onDelegateToBackend = undefined;
        if (isCompanionProfile) {
          const workerForTurn = await resolveServerDelegationWorker();
          if (workerForTurn && typeof workerForTurn.enqueue === 'function') {
            onDelegateToBackend = (payload = {}) => workerForTurn.enqueue({
              foregroundSid: sessionId,
              ...(payload && typeof payload === 'object' ? payload : {}),
            });
          } else {
            onDelegateToBackend = async (payload = {}) => {
              const lazyWorker = await resolveServerDelegationWorker();
              if (!lazyWorker || typeof lazyWorker.enqueue !== 'function') {
                return { ok: false, code: 'DELEGATION_WORKER_UNAVAILABLE', error: '后台委派工作器尚未就绪' };
              }
              return lazyWorker.enqueue({
                foregroundSid: sessionId,
                ...(payload && typeof payload === 'object' ? payload : {}),
              });
            };
          }
        }

        const companionDelegateMaxSteps = !hasMaxSteps && isCompanionProfile && reqToolPolicy === 'delegate-only'
          ? 1
          : undefined;

        const directRecall = !isCompanionProfile && !continueTurn && verifiedEchoCaller()
          ? localRecallRequest(sessionId, text) : {};
        const nestedTurnOpts = {
          ...directRecall,
          ...(onDelegateToBackend ? { onDelegateToBackend } : {}),
          ...(turnImages.length ? { latestImages: turnImages } : {}),
        };
        const hasNestedTurnOpts = Reflect.ownKeys(nestedTurnOpts).length > 0;

        const sharedExtraTurnOpts = {
          ...directRecall,
          ...(reqProfile ? { profile: reqProfile } : {}),
          ...(parsedMaxOutputTokens !== undefined ? { maxOutputTokens: parsedMaxOutputTokens } : {}),
          ...(reqToolPolicy ? { toolPolicy: reqToolPolicy } : {}),
          ...(reqCompanionOptions ? { companionOptions: reqCompanionOptions } : {}),
          ...(isCompanionProfile ? { persistModelConfig: false } : {}),
          ...(onDelegateToBackend ? { onDelegateToBackend } : {}),
          ...(stagedRefs.length ? { attachments: stagedRefs } : {}),
        };

        let turnOutcome = null;
        try {
          if (harnessRuntime && typeof harnessRuntime.runTurn === 'function') {
            // ★ 仅在响应尚未结束且客户端真断连时中止（切勿监听 req.on('close')，Node HTTP 读完请求体即会触发 req close）
            const onResClose = () => {
              if (!res.writableEnded) {
                try { harnessRuntime.abort(sessionId, 'client_disconnected', { cascade: false }); } catch { /* ignore */ }
              }
            };
            res.on('close', onResClose);
            try {
              turnOutcome = await harnessRuntime.runTurn(sessionId, null, {
                ...sharedExtraTurnOpts,
                ...(hasMaxSteps
                  ? { maxSteps: parsedMaxSteps }
                  : (companionDelegateMaxSteps !== undefined ? { maxSteps: companionDelegateMaxSteps } : {})),
                ...(reqProvider ? { provider: reqProvider } : {}),
                ...(reqModel ? { model: reqModel } : {}),
                ...(reqReasoningEffort ? { reasoningEffort: reqReasoningEffort } : {}),
                ...(hasNestedTurnOpts ? { turnOpts: nestedTurnOpts } : {}),
                onEvent: (e) => send(e),
              });
            } catch (e) {
              send({ kind: 'error', message: String((e && e.message) || e) });
            } finally {
              try { res.off('close', onResClose); } catch { /* ignore */ }
            }
          } else {
            const fallbackAc = new AbortController();
            const onResClose = () => {
              if (!res.writableEnded) {
                try { fallbackAc.abort('client_disconnected'); } catch { /* ignore */ }
              }
            };
            res.on('close', onResClose);
            try {
              turnOutcome = await loop.turn(sessionId, (e) => send(e), {
                ...sharedExtraTurnOpts,
                ...(hasMaxSteps
                  ? { maxSteps: parsedMaxSteps }
                  : (companionDelegateMaxSteps !== undefined ? { maxSteps: companionDelegateMaxSteps } : {})),
                ...(reqProvider ? { provider: reqProvider } : {}),
                ...(reqModel ? { model: reqModel } : {}),
                ...(reqReasoningEffort ? { reasoningEffort: reqReasoningEffort } : {}),
                ...(turnImages.length ? { latestImages: turnImages } : {}),
                signal: fallbackAc.signal,
              });
            } catch (e) {
              send({ kind: 'error', message: String((e && e.message) || e) });
            } finally {
              try { res.off('close', onResClose); } catch { /* ignore */ }
            }
          }
        } finally {
          stopSseHeartbeat();
          if (typeof offArtifactBus === 'function') {
            try { offArtifactBus(); } catch { /* ignore */ }
          }
        }

        // ★ v2.0.0：回合结束后自动做一次无阻塞 HMM 隐式采纳/降噪评估（只读模式跳过写图）
        try {
          const disp = pulseDispatcher;
          const finalText = turnOutcome && typeof turnOutcome.text === 'string' ? turnOutcome.text : '';
          if (disp && typeof disp.evaluateImplicitAdoption === 'function' && finalText) {
            const metaPath = extractMetaPath(resolveMetaDbPath(config));
            const gPath = metaPath ? path.join(path.dirname(metaPath), 'echo-graph.db') : null;
            let gdb = null;
            try {
              if (gPath && fs.existsSync(gPath)) {
                gdb = readonlyEnabled() ? openExternalReadonly(gPath) : openDatabase(gPath, { readOnly: false });
              }
              disp.evaluateImplicitAdoption({ sessionId, assistantText: finalText, graphDb: gdb, readonly: readonlyEnabled() });
            } finally {
              if (gdb) try { gdb.close(); } catch { /* ignore */ }
            }
          }
        } catch { /* 隐式采纳评估失败绝不打断主对话流 */ }

        send({
          kind: 'end',
          sessionId,
          steps: turnOutcome && Number.isFinite(Number(turnOutcome.steps)) ? Number(turnOutcome.steps) : undefined,
          maxSteps: turnOutcome && turnOutcome.maxSteps !== undefined ? turnOutcome.maxSteps : effectiveMaxSteps,
          maxStepsReached: Boolean(turnOutcome && turnOutcome.maxStepsReached),
          canContinue: Boolean(turnOutcome && turnOutcome.canContinue),
          aborted: Boolean(turnOutcome && turnOutcome.aborted),
          loopGuardTriggered: Boolean(turnOutcome && turnOutcome.loopGuardTriggered),
          cacheStats: (harnessRuntime && typeof harnessRuntime.getSessionEngineSnapshot === 'function')
            ? harnessRuntime.getSessionEngineSnapshot(sessionId)?.cache
            : undefined,
        });
        return res.end();
      }

      // —— 插件动态路由内层兜底（独立 createServer 实例同样支持 /api/p/* 路由） ——
      if (pluginHost && typeof pluginHost.dispatchRoute === 'function') {
        if (await pluginHost.dispatchRoute(req, res, p)) return;
      }

      return json(res, 404, { error: '没有这个路由: ' + p });
    } catch (e) {
      const code = (e && Number.isInteger(e.statusCode) && e.statusCode >= 400 && e.statusCode < 600) ? e.statusCode : 500;
      if (!res.headersSent) json(res, code, { ok: false, error: String((e && e.message) || e), ...(e && e.code ? { code: e.code } : {}) });
      else try { res.end(); } catch { /* ignore */ }
    }
  });

  // ★ v4.3.1 HTTP 连接与超时治理：
  //   · keepAliveTimeout=65s / headersTimeout=66s：消除 Node 默认 5s 短连接在高频心跳/桌面端轮询下的 TCP 半关闭竞态；
  //   · requestTimeout=0：避免 5 分钟以上长程 SSE /api/turn 被 Node 默认 300s requestTimeout 强杀。
  server.keepAliveTimeout = 65_000;
  server.headersTimeout = 66_000;
  server.requestTimeout = 0;
  server.maxRequestsPerSocket = 0;
  server.eventLoopGuard = eventLoopGuard;

  /**
   * 预热 —— 启动时把「第一次访问才会算」的慢活先干完。
   *
   * ★ 为什么要有它：首次 /api/overview 要 3.9 秒（建索引 + 2012 次 stat + 书房全扫）。
   *   而那三样在**启动后一秒钟内就不会再变**。
   *   「双击图标 → 界面出来」这个形态里，启动多花几秒是没人看见的；
   *   但打开页面等 4 秒是**每次都看得见**的。
   *   把慢的挪到看不见的地方 —— 这就是预热。
   */
  server.warmup = async () => {
    const t0 = Date.now();
    const steps = [];
    if (kernel && kernel.isReady && kernel.isReady()) {
      const ov = await kernel.overview(false, 3000).catch(() => null);
      if (ov && ov.ok) {
        diskCache = { dataBytes: ov.dataBytes || 0, cacheBytes: ov.cacheBytes != null ? ov.cacheBytes : null };
        diskAt = Date.now();
        steps.push('Rust内核(' + (ov.sessions || 0) + '会话/' + (ov.dataMB || 0) + 'MB/' + (ov.indexRows || 0) + '行)');
      } else {
        steps.push('Rust内核预热中');
      }
      return { ms: Date.now() - t0, steps };
    }
    try {
      const tIx = Date.now();
      if (typeof store.buildIndexAsync === 'function') {
        const r = await store.buildIndexAsync({ yieldMs: 8 });
        steps.push('索引 ' + store.list().length + ' 会话'
          + (r && r.aborted ? '（让给同步建库）' : '')
          + ' ' + (Date.now() - tIx) + 'ms/让出' + ((r && r.yields) || 0) + '次');
      } else {
        store.buildIndex();
        steps.push('索引 ' + store.list().length + ' 会话');
      }
    } catch (e) { steps.push('索引 ✗'); }
    // ★ 2026-11-10：写缓存也走分片版。84–98MB 的同步写要 1.5–4 秒，
    //   而「启动期一直能应答 /api/shutdown」必须贯穿整个 warmup，不只是建库那一段。
    try {
      if (typeof store.saveIndexCacheAsync === 'function') await store.saveIndexCacheAsync({ yieldMs: 8 });
      else store.saveIndexCache();
    } catch { /* 写不了不影响 */ }
    try {
      const metas = store.list();
      const sizeOf = (f) => { try { return fs.statSync(f).size; } catch { return 0; } };
      let dataBytes = 0;
      // ★ 2026-11-10：这个循环是 2×会话数 次 statSync，实测 400 个会话要 1.7 秒 ——
      //   在「启动期要一直能应答关窗请求」的前提下，它也是一段必须让出的阻塞。
      //   分段让出后，这条路径上就不再有超过几十毫秒的连续占用。
      let _k = 0;
      let _lastY = Date.now();
      for (const m of metas) {
        dataBytes += sizeOf(path.join(store.root, m.id, 'frames.jsonl')) + sizeOf(path.join(store.root, m.id, 'index.jsonl'));
        if ((++_k & 15) === 0 && Date.now() - _lastY >= 8) {
          await new Promise((r) => setImmediate(r));
          _lastY = Date.now();
        }
      }
      const cacheBytes = measureCacheBytes();
      diskCache = { dataBytes, cacheBytes }; diskAt = Date.now();
      steps.push('磁盘 ' + Math.round(dataBytes / 1048576) + 'MB');
    } catch { steps.push('磁盘 ✗'); }
    // ★ 没配书房就不扫 —— 发布版不该带着开发机的 1657 个文件。
    //   这里和 /api/organs 用的是同一条判据：config.soul.root 有值才动。
    try {
      const root = config.soul && config.soul.root;
      if (!root) { steps.push('书房 未配置'); }
      else {
        soulIdx = new SoulIndex(root, {
          ttl: (config.soul && config.soul.ttl) || 5000,
          // ★ 2026-11-17（阶段 1）：缓存落在 dataDir 下，跟 _index.cache 做邻居。
          cacheDir: config.dataDir,
        });
        // ★★ 2026-11-17（阶段 1 · 启动 IO）：**启动只读清单缓存，不遍历目录树**。
        //
        //   实测（本机 D: 盘，书房 2,023 个目录 / 3,756 个合格文件）：
        //     遍历目录树 + 逐文件 stat          1,600 ~ 4,300ms（跑几次能差 3 倍，全看磁盘缓存命中率）
        //     读清单缓存（447KB / 3,756 条）      27ms
        //   所以启动这一步从「2~4 秒」变成「27 毫秒」，而且是**真数字**（不是 0、不是占位）。
        //   磁盘有没有变，交给 warmup 之后的后台核对 —— 它不挡任何人。
        const soulT0 = Date.now();
        const manifestHit = (typeof soulIdx.loadManifestFromCache === 'function')
          ? soulIdx.loadManifestFromCache()
          : false;
        if (!manifestHit) {
          // 第一次跑（没有缓存）才真的遍历一次；之后就都是缓存了。
          if (typeof soulIdx.refreshAsync === 'function') {
            await soulIdx.refreshAsync({ force: true, yieldMs: 32 });
          } else {
            soulIdx.refresh(true);
          }
        }
        steps.push('书房 ' + soulIdx.size + ' 文件 ' + (Date.now() - soulT0) + 'ms'
          + (manifestHit ? '(清单缓存)' : '(首次全量遍历，已落缓存)'));
        // 后台核对：磁盘新增/删除/改动会在这里被纠正，并重写清单缓存。
        if (manifestHit && typeof soulIdx.verifyManifestAsync === 'function') {
          soulIdx.verifyManifestAsync({ yieldMs: 32 })
            .then((v) => {
              if (v && v.changed > 0) {
                console.log('  [书房] 后台核对：' + v.before + ' → ' + v.after + '（变了 ' + v.changed + '）');
              }
            })
            .catch(() => { /* 核对失败不影响使用，下次启动再对 */ });
        }
      }
    } catch { steps.push('书房 ✗'); }
    return { ms: Date.now() - t0, steps };
  };

  // ── 控制通道：宿主连上来自报能力，v4 主动推指令 ─────────────────────
  //
  // ★ 这是 2026-11-07 补上的那条腿。在此之前 v4 只有「被宿主调用」（MCP），
  //   没有「主动告诉宿主该动了」。而「触发源是 v4 触发 harness」（开发者的原话）——
  //   没有这条通道，那句话就是空的。
  //
  // ★ 为什么是 WS 而不是让 v4 去轮询宿主：v4 是常驻的，它自己知道「该动了」；
  //   宿主是被拉起的，它不知道 v4 想什么时候动。**方向只能是 v4 → 宿主。**
  //
  // ★ 路径 /control：和 /mcp、UI 同一个端口（一个进程两个职责那套的延续）。
  if (control) {
    server.on('upgrade', (req, socket, head) => {
      // P1-4：/control 控制通道严格仅限本机 loopback TCP 来源，即使服务绑定非回环地址也拒绝外部升级
      if (!isLoopbackReq(req)) {
        try {
          socket.end('HTTP/1.1 403 Forbidden\r\nConnection: close\r\nContent-Length: 0\r\n\r\n');
        } catch {}
        try { setTimeout(() => { try { socket.destroy(); } catch {} }, 100).unref(); } catch {}
        return;
      }
      const actualPort = (server.address() && server.address().port) || config.port;
      const guardOpts = { port: actualPort, includeLan: false, extra: [] };
      if (!hostAllowed(req.headers && req.headers.host, guardOpts) || (req.headers && req.headers.origin && !originAllowed(req.headers.origin, guardOpts))) {
        rejectUpgrade(socket);
        return;
      }
      let p2;
      try { p2 = new URL(req.url, 'http://localhost').pathname; } catch { p2 = ''; }
      if (p2 !== '/control') { try { socket.destroy(); } catch {} return; }
      try {
        const conn = wsAccept(req, socket);
        if (conn) control.attach(conn, { protocolVersion: conn.protocolVersion });
      } catch (e) {
        try { socket.destroy(); } catch {}
      }
    });
  }

  const shouldAutoStartSessionWatcher = !isNodeTestEnv
    && (!config || (config.__managedTemp !== true && config.quiet !== true && config.port !== 0));
  if (shouldAutoStartSessionWatcher) {
    server.once('listening', () => {
      if (serverClosedBeforeWatcherReady) return;
      import('../companion/session-watcher.mjs')
        .then((m) => {
          if (serverClosedBeforeWatcherReady || !m) return;
          sessionWatcherMod = m;
          if (typeof m.configureGlobalSessionWatcher === 'function') {
            attachedSessionWatcher = m.configureGlobalSessionWatcher({ config, llm, store, control });
          }
        })
        .catch(() => {});
    });
  }

  let ownedCleanedUp = false;
  const cleanupOwnedResources = () => {
    try { oneChat.close(); } catch (err) { console.warn('OneChat close:', err?.code || 'unconfirmed'); }
    if (ownedCleanedUp) return;
    ownedCleanedUp = true;
    serverClosedBeforeWatcherReady = true;
    try { eventLoopGuard.stop(); } catch {}
    try { staticFileCache.clear(); staticFileCacheBytes = 0; } catch {}
    try { disposeTeamSse(); } catch {}
    if (attachedSessionWatcher) {
      try { attachedSessionWatcher.dispose?.(); } catch {}
      try { attachedSessionWatcher.stop?.(); } catch {}
      attachedSessionWatcher = null;
    }
    if (sessionWatcherMod && typeof sessionWatcherMod.getGlobalDesktopContextWatcher === 'function') {
      try {
        const dw = sessionWatcherMod.getGlobalDesktopContextWatcher();
        dw?.stop?.();
        dw?.dispose?.();
      } catch {}
    }
    if (cachedDelegationWorker && !delegationWorkerIn) {
      try { cachedDelegationWorker.dispose?.(); } catch {}
      cachedDelegationWorker = null;
    }
    if (ownedTeamHub) { try { ownedTeamHub.dispose()?.catch?.(() => {}); } catch {} }
    if (ownedCognitiveHub) { try { ownedCognitiveHub.dispose(); } catch {} }
    if (ownedLive2dPetController) { try { ownedLive2dPetController.dispose(); } catch {} }
    if (ownedCodingCtrl && typeof ownedCodingCtrl.close === 'function') {
      try { ownedCodingCtrl.close(); } catch {}
    }
    if (ownedCompanionRouter && typeof ownedCompanionRouter.close === 'function') {
      try { ownedCompanionRouter.close(); } catch {}
    }
  };
  server.on('close', cleanupOwnedResources);
  const origServerClose = server.close.bind(server);
  server.close = function closeWithOwnedCleanup(cb) {
    cleanupOwnedResources();
    return origServerClose(cb);
  };

  if (!config?.quiet && llm && typeof llm.probeUpstreamContextWindow === 'function' && llm.ready()) {
    const tProbe = setTimeout(() => { llm.probeUpstreamContextWindow({ timeoutMs: 4000 }).catch(() => null); }, 800);
    if (tProbe.unref) tProbe.unref();
  }
  server.attachmentStore = attachmentStore;
  server.grantedReadPaths = grantedReadPaths;
  return server;
}
