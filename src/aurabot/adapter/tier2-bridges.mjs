// src/aurabot/adapter/tier2-bridges.mjs
// Unified Tier 2 bridge registry & Core emotion/ASR/bili adapter hooks for Aurabot.
// Strictly read-only / whitelisted-outbox / honest-degraded — ZERO cookie hacking, ZERO anti-bot bypass.

import { createBiliCompanionClient, extractBvid, parseBiliMediaDescriptor } from '../../companion/bili-builtin.mjs';
import { transcribeCompanionAudio, detectAsrCapabilities } from '../../companion/asr.mjs';
import { createCompanionMood, readUnifiedEmotionState } from '../../companion/mood-lite.mjs';
import { composeUnifiedEmotionState } from '../../companion/scene-state.mjs';

export const LOCAL_SLOT_NAMES = Object.freeze(['image', 'tts', 'asr', 'song', 'video']);

export const LOCAL_SLOT_ENV_KEYS = Object.freeze({
  image: 'AURABOT_LOCAL_IMAGE_URL',
  tts: 'AURABOT_LOCAL_TTS_URL',
  asr: 'AURABOT_LOCAL_ASR_URL',
  song: 'AURABOT_LOCAL_SONG_URL',
  video: 'AURABOT_LOCAL_VIDEO_URL',
});

export const QZONE_ALLOWED_ACTIONS = Object.freeze([
  'send_qzone_msg',
  'comment_qzone',
  'like_qzone',
  'delete_qzone_msg',
]);

function trimUrl(raw) {
  const s = String(raw || '').trim().replace(/\/+$/, '');
  if (!s) return '';
  try {
    const u = new URL(s);
    if (u.protocol !== 'http:' && u.protocol !== 'https:') return '';
    return u.toString().replace(/\/+$/, '');
  } catch {
    return '';
  }
}

export function resolveLocalSlotsHealth({ aurabotConfig = {}, env = process.env } = {}) {
  const localCfg = (aurabotConfig && aurabotConfig.local && typeof aurabotConfig.local === 'object')
    ? aurabotConfig.local
    : {};
  const slots = {};
  for (const name of LOCAL_SLOT_NAMES) {
    const enabled = Boolean(localCfg[name]);
    const envKey = LOCAL_SLOT_ENV_KEYS[name];
    const cfgUrl = localCfg[`${name}Url`] || localCfg[`${name}_url`] || '';
    const endpoint = trimUrl(cfgUrl || (env && env[envKey]) || '');
    slots[name] = {
      slot: name,
      enabled,
      configured: Boolean(endpoint),
      ready: enabled && Boolean(endpoint),
      envKey,
      state: !enabled ? 'disabled' : (endpoint ? 'ready' : 'unconfigured'),
      ...(enabled && !endpoint ? { code: `LOCAL_${name.toUpperCase()}_NOT_CONFIGURED` } : {}),
    };
  }
  return slots;
}

/**
 * Pure read-only Douyin bridge adapter.
 * Strictly delegates to an explicit user-configured HTTP bridge URL.
 * NEVER scrapes, NEVER extracts private cookies, NEVER bypasses anti-bot gates.
 */
export function createDouyinReadOnlyBridge({
  config = {},
  env = process.env,
  fetchImpl = globalThis.fetch,
  timeoutMs = 6000,
} = {}) {
  const douyinCfg = (config && config.douyin && typeof config.douyin === 'object') ? config.douyin : {};
  const enabled = Boolean(douyinCfg.enabled);
  const endpoint = trimUrl(douyinCfg.bridgeUrl || (env && env.AURABOT_DOUYIN_BRIDGE_URL) || '');

  function status() {
    if (!enabled) {
      return { enabled: false, ready: false, state: 'disabled', code: 'DOUYIN_DISABLED', readOnly: true };
    }
    if (!endpoint) {
      return {
        enabled: true,
        ready: false,
        state: 'unconfigured',
        code: 'DOUYIN_BRIDGE_UNCONFIGURED',
        readOnly: true,
        requiresBridge: true,
        message: '未配置只读抖音桥接地址（AURABOT_DOUYIN_BRIDGE_URL）；不进行私有 Cookie 抓取或反爬绕过',
      };
    }
    return {
      enabled: true,
      ready: typeof fetchImpl === 'function',
      state: typeof fetchImpl === 'function' ? 'configured' : 'unavailable',
      readOnly: true,
      endpoint,
    };
  }

  async function fetchFeed({ limit = 5 } = {}) {
    const st = status();
    if (!st.ready) return { ok: false, ...st, items: [] };
    const safeLimit = Math.max(1, Math.min(10, Number(limit) || 5));
    const url = `${endpoint}/feed?limit=${encodeURIComponent(String(safeLimit))}`;
    try {
      const resp = await fetchImpl(url, {
        method: 'GET',
        headers: { accept: 'application/json' },
        signal: AbortSignal.timeout(Math.max(500, Number(timeoutMs) || 6000)),
      });
      if (!resp.ok) {
        return { ok: false, code: 'DOUYIN_BRIDGE_HTTP_ERROR', status: resp.status, items: [] };
      }
      const data = await resp.json();
      const items = Array.isArray(data && data.items) ? data.items.slice(0, safeLimit) : [];
      return { ok: true, readOnly: true, items };
    } catch (err) {
      return {
        ok: false,
        code: 'DOUYIN_BRIDGE_UNREACHABLE',
        error: String((err && err.message) || err).slice(0, 180),
        items: [],
      };
    }
  }

  return { status, fetchFeed };
}

/**
 * Song cover bridge bound strictly to the `local.song` slot.
 */
export function createSongLocalBridge({
  config = {},
  env = process.env,
  fetchImpl = globalThis.fetch,
  timeoutMs = 30000,
} = {}) {
  const songCfg = (config && config.song && typeof config.song === 'object') ? config.song : {};
  const slots = resolveLocalSlotsHealth({ aurabotConfig: config, env });
  const slot = slots.song;
  const endpoint = trimUrl(
    (config && config.local && (config.local.songUrl || config.local.song_url))
    || (env && env.AURABOT_LOCAL_SONG_URL)
    || '',
  );

  function status() {
    if (!songCfg.enabled) {
      return { enabled: false, ready: false, state: 'disabled', code: 'SONG_DISABLED', slot: 'local.song' };
    }
    if (!slot.ready) {
      return {
        enabled: true,
        ready: false,
        state: 'unconfigured',
        code: 'SONG_LOCAL_SLOT_UNCONFIGURED',
        slot: 'local.song',
        message: '未启用或未配置 local.song 本地翻唱服务地址（AURABOT_LOCAL_SONG_URL）',
      };
    }
    return {
      enabled: true,
      ready: typeof fetchImpl === 'function',
      state: typeof fetchImpl === 'function' ? 'ready' : 'unavailable',
      slot: 'local.song',
      endpoint,
    };
  }

  async function requestCover({ query = '', requesterQq = '', isOwner = false } = {}) {
    const st = status();
    if (!st.ready) return { ok: false, ...st };
    if (songCfg.ownerOnly !== false && !isOwner) {
      return { ok: false, code: 'SONG_OWNER_ONLY', error: '当前配置仅允许主人点歌翻唱' };
    }
    const cleanQuery = String(query || '').trim().slice(0, 120);
    if (!cleanQuery) {
      return { ok: false, code: 'SONG_QUERY_EMPTY', error: '请提供歌名' };
    }
    try {
      const resp = await fetchImpl(`${endpoint}/cover`, {
        method: 'POST',
        headers: { 'content-type': 'application/json', accept: 'application/json' },
        body: JSON.stringify({
          query: cleanQuery,
          pitch: Number(songCfg.pitch) || 0,
          maxVoiceSec: Number(songCfg.maxVoiceSec) || 120,
          clipStart: String(songCfg.clipStart || 'auto'),
          vocalVolume: Number.isFinite(Number(songCfg.vocalVolume)) ? Number(songCfg.vocalVolume) : 1.0,
          instVolume: Number.isFinite(Number(songCfg.instVolume)) ? Number(songCfg.instVolume) : 0.8,
          requesterQq: String(requesterQq || ''),
        }),
        signal: AbortSignal.timeout(Math.max(1000, Number(timeoutMs) || 30000)),
      });
      if (!resp.ok) {
        return { ok: false, code: 'SONG_LOCAL_HTTP_ERROR', status: resp.status };
      }
      const data = await resp.json();
      return { ok: data && data.ok !== false, ...data };
    } catch (err) {
      return {
        ok: false,
        code: 'SONG_LOCAL_UNREACHABLE',
        error: String((err && err.message) || err).slice(0, 180),
      };
    }
  }

  return { status, requestCover };
}

/**
 * Qzone social bridge strictly routed through OneBot/SnowLuma whitelisted outbox actions.
 * ZERO private cookies, ZERO anti-bot bypass.
 */
export function createQzoneSocialOutboxBridge({
  config = {},
  outbox = null,
  dryRun = null,
} = {}) {
  const qCfg = (config && config.qzoneSocial && typeof config.qzoneSocial === 'object')
    ? config.qzoneSocial
    : {};
  const enabled = Boolean(qCfg.enabled);
  const isDryRun = () => (dryRun !== null ? Boolean(dryRun) : Boolean(config && config.dryRun));

  function status() {
    if (!enabled) {
      return { enabled: false, ready: false, state: 'disabled', code: 'QZONE_DISABLED' };
    }
    const hasOutbox = Boolean(outbox && typeof outbox.act === 'function');
    if (!hasOutbox) {
      return {
        enabled: true,
        ready: false,
        state: 'disconnected',
        code: 'QZONE_OUTBOX_UNAVAILABLE',
        allowedActions: [...QZONE_ALLOWED_ACTIONS],
      };
    }
    return {
      enabled: true,
      ready: true,
      state: isDryRun() ? 'dry_run' : 'ready',
      allowedActions: [...QZONE_ALLOWED_ACTIONS],
    };
  }

  async function act(action, params = {}) {
    if (!QZONE_ALLOWED_ACTIONS.includes(action)) {
      return { ok: false, code: 'QZONE_ACTION_FORBIDDEN', error: `不允许的 Qzone 动作: ${action}` };
    }
    const st = status();
    if (!st.ready) return { ok: false, ...st };
    if (isDryRun()) {
      return { ok: true, dryRun: true, sent: false, action, params };
    }
    try {
      const res = await outbox.act(action, params);
      return { ok: true, dryRun: false, sent: true, action, result: res };
    } catch (err) {
      return {
        ok: false,
        code: 'QZONE_OUTBOX_ERROR',
        action,
        error: String((err && err.message) || err).slice(0, 180),
      };
    }
  }

  return { status, act };
}

/**
 * Full Tier 2 + unified emotion + ASR fallback registry.
 */
export function createTier2BridgeRegistry({
  dataDir = 'data',
  coreConfig = {},
  aurabotConfig = {},
  outbox = null,
  sceneMachine = null,
  env = process.env,
  fetchImpl = globalThis.fetch,
} = {}) {
  const biliCfg = (aurabotConfig && aurabotConfig.bili && typeof aurabotConfig.bili === 'object')
    ? aurabotConfig.bili
    : {};
  const biliClient = createBiliCompanionClient({ dataDir, fetchImpl });
  const douyin = createDouyinReadOnlyBridge({ config: aurabotConfig, env, fetchImpl });
  const song = createSongLocalBridge({ config: aurabotConfig, env, fetchImpl });
  const qzone = createQzoneSocialOutboxBridge({ config: aurabotConfig, outbox });
  const mood = createCompanionMood({
    dataDir,
    halfLifeHours: aurabotConfig?.mood?.halfLifeHours || 3,
  });

  function getBridgesHealth() {
    const localSlots = resolveLocalSlotsHealth({ aurabotConfig, env });
    const biliReady = Boolean(biliCfg.enabled) && typeof fetchImpl === 'function';
    const asrCaps = detectAsrCapabilities(coreConfig, coreConfig?.companion?.asr || {}, { env });
    return {
      bili: {
        enabled: Boolean(biliCfg.enabled),
        ready: biliReady,
        mode: 'anonymous-readonly-builtin',
        state: !biliCfg.enabled ? 'disabled' : (biliReady ? 'ready' : 'unavailable'),
      },
      douyin: douyin.status(),
      song: song.status(),
      qzone_social: qzone.status(),
      asrFallback: {
        ready: asrCaps.effectiveEngine !== 'none',
        effectiveEngine: asrCaps.effectiveEngine,
      },
      localSlots,
    };
  }

  async function watchBili({ input = '', bvid = '', title = '', author = '' } = {}) {
    if (!biliCfg.enabled) {
      return { ok: false, code: 'BILI_DISABLED', error: 'B 站模块未启用' };
    }
    let resolvedBvid = extractBvid(bvid || input);
    let resolvedTitle = title;
    let resolvedAuthor = author;
    if (!resolvedBvid && input) {
      const desc = parseBiliMediaDescriptor(input, author);
      if (desc.bvid) resolvedBvid = desc.bvid;
      if (!resolvedTitle) resolvedTitle = desc.cleanTitle || input;
      if (!resolvedAuthor) resolvedAuthor = desc.author;
    }
    const brief = await biliClient.fetchVideoBrief({
      bvid: resolvedBvid,
      title: resolvedTitle,
      author: resolvedAuthor,
    });
    if (!brief) {
      return { ok: false, code: 'BILI_NOT_FOUND_OR_DEGRADED', error: '未能获取 B 站视频摘要（可能触发风控或网络不可达）' };
    }
    return { ok: true, brief };
  }

  async function transcribeAudioFallback({ wavBuffer, asrPrefs = {}, engineOverride = '' } = {}) {
    return transcribeCompanionAudio({
      wavBuffer,
      config: coreConfig,
      asrPrefs,
      engineOverride,
      fetchImpl,
      env,
    });
  }

  function getUnifiedEmotion({ scope = null, sceneId = 'default_scene' } = {}) {
    const moodSnapshot = mood.snapshot();
    const sceneOverlay = (sceneMachine && scope && typeof sceneMachine.getUnifiedEmotionOverlay === 'function')
      ? sceneMachine.getUnifiedEmotionOverlay(scope, sceneId)
      : null;
    return composeUnifiedEmotionState({
      moodSnapshot,
      sceneOverlay: sceneOverlay && sceneOverlay.ok ? sceneOverlay : null,
    });
  }

  function nudgeUnifiedEmotion({ delta = 0, reason = '', source = 'aurabot', readonly = false } = {}) {
    return mood.nudge(delta, reason, { source, readonly });
  }

  return {
    getBridgesHealth,
    watchBili,
    douyin,
    song,
    qzone,
    transcribeAudioFallback,
    getUnifiedEmotion,
    nudgeUnifiedEmotion,
    readMoodSnapshot: () => readUnifiedEmotionState({ dataDir, halfLifeHours: aurabotConfig?.mood?.halfLifeHours || 3 }),
  };
}
