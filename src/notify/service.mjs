// src/notify/service.mjs —— 提示音服务：把配置、密钥、本机 / 接口合成、缓存、事件中心串成一件事。
//
// ★ 对外只有两类入口：
//   ① HTTP（http.mjs 调这里的方法）—— 设置页、原生端、网页播放器用；
//   ② 挂钩（hooks.mjs 转进来的 attention / turnEnded）—— 内核自己判断「该响了」。
// ★ 「别吵」写在这一层：
//   · 回合结束只在用时够长时提示（人多半还盯着屏幕的短回合不响）：做完按 events.done.minTurnSec，
//     停下待处理按 events.attention.minTurnSec —— 两类各管各的；ask_user 提问不走这里，一律立即提醒；
//   · 联邦投递（别的智能体投进来的消息，runTurn 的 opts.origin === 'federation'）触发的回合，
//     做完默认不响（events.done.includeFederation 打开才响）；那一轮里的 ask_user、停下待处理照样响；
//   · 同一回合里已经响过「需要操作」（比如中途 ask_user），结束时就不再补一声；
//   · 子任务回合、被人手动中止 / 断开的回合不响；
//   · 同类事件的冷却在事件中心里（events.mjs）。
// ★ 事件要用语音播报时，合成最多等 15 秒；超时或失败就用默认提示音顶上（事件里带 fallback:"chime"），
//   合成本身不取消 —— 做完进缓存，下一次直接命中。

import fs from 'node:fs';
import path from 'node:path';
import {
  applyPatch, loadSettings, saveSettings, publicConfig, cleanText, textLength,
  writeJsonAtomic, baseUrlProblem, TEXT_MAX, EVENT_KINDS, ENGINES, API_FORMATS, API_PROVIDERS,
} from './settings.mjs';
import { createKeyStore, BREEZEBLUE_KEY_PROVIDER, BREEZEBLUE_KEY_ENV } from './secret.mjs';
import { createLocalTts } from './tts-local.mjs';
import { createEdgeTts, EDGE_VOICES, EDGE_DEFAULT_VOICE } from './tts-edge.mjs';
import { synthBreezeBlue, BREEZEBLUE_DEFAULT_BASE_URL } from './tts-breezeblue.mjs';
import { synthApi, apiHostOf, API_PROVIDER_PRESETS } from './tts-api.mjs';
import { createAudioCache, cacheIdOf, phraseView, AUDIO_ID_RE } from './cache.mjs';
import { createEventHub } from './events.mjs';
import { chimeWav, chimeUrl, CHIME_KINDS } from './chime.mjs';

const NAME_MAX = 60;
const CTRL_RE = /[\u0000-\u001f\u007f]/;

export function httpError(status, code, message) {
  const e = new Error(message);
  e.status = status;
  e.code = code;
  return e;
}

const msgOf = (e) => String((e && e.message) || e || '未知错误');

export function formatDuration(ms) {
  const s = Math.max(0, Math.round(Number(ms) / 1000) || 0);
  if (s < 60) return s + ' 秒';
  const m = Math.floor(s / 60);
  if (m < 60) return m + ' 分' + (s % 60 ? ' ' + (s % 60) + ' 秒' : '钟');
  const h = Math.floor(m / 60);
  return h + ' 小时' + (m % 60 ? ' ' + (m % 60) + ' 分' : '');
}

const STOP_TEXT = {
  'max-steps': '到了步数上限，停在半路了 —— 要接着做就点「继续」',
  'loop-guard': '同一个工具反复调用没有进展，已经自动停下，等你看一眼',
  'huanqi-break': '连续几步没有产出，已经自动停下，等你看一眼',
  timeout: '这一轮超时，被停下了',
  error: '这一轮出错停下了，去对话页看看原因',
};

/**
 * 回合结果 → 该发哪一类提示（null = 不发）。
 * ★ 被人中止（user_aborted / client_disconnected / parent_aborted / runtime_shutdown）不响：那是人自己按的。
 */
export function classifyTurn(result, opts) {
  if (!result || typeof result !== 'object' || result.busy) return null;
  if (opts && (opts.parentSessionId || opts.subtaskId || opts.notify === false)) return null;
  if (result.aborted) {
    return /^turn_timeout/.test(String(result.reason || '')) ? { kind: 'attention', reason: 'timeout' } : null;
  }
  if (result.ok === false) return result.error ? { kind: 'attention', reason: 'error' } : null;
  if (result.maxStepsReached) return { kind: 'attention', reason: 'max-steps' };
  if (result.loopGuardTriggered) return { kind: 'attention', reason: 'loop-guard' };
  if (result.huanqiBreak) return { kind: 'attention', reason: 'huanqi-break' };
  if (result.ok === true) return { kind: 'done', reason: '' };
  return null;
}

/** 这一回合是不是联邦投递触发的（federation/session-router.mjs 调 runTurn 时带 origin:'federation'）。 */
export function isFederationTurn(opts) {
  return Boolean(opts && opts.origin === 'federation');
}

function withTimeout(promise, ms, message) {
  let timer = null;
  const t = new Promise((_, reject) => {
    timer = setTimeout(() => reject(httpError(504, 'TTS_TIMEOUT', message)), ms);
    if (timer.unref) timer.unref();
  });
  promise.catch(() => {});   // 超时之后原来那个还在跑，它后来的失败不许变成未处理的 rejection
  return Promise.race([promise, t]).finally(() => clearTimeout(timer));
}

// —— 请求参数校验（错误一律 400 + 中文说明）——
function needText(v) {
  if (typeof v !== 'string') throw httpError(400, 'BAD_TEXT', 'text 要是字符串');
  const t = cleanText(v);
  if (!t) throw httpError(400, 'BAD_TEXT', '要合成的文字是空的');
  const n = textLength(t);
  if (n > TEXT_MAX) throw httpError(400, 'BAD_TEXT', '文字最多 ' + TEXT_MAX + ' 字（现在 ' + n + ' 字）');
  return t;
}
function optEngine(v) {
  if (v === undefined || v === null || v === '') return undefined;
  if (!ENGINES.includes(v)) throw httpError(400, 'BAD_ENGINE', 'engine 只能是 local（本机）、edge（Edge 神经语音）、breezeblue（BreezeBlue）或 api（接口）');
  return v;
}
function optVoice(v) {
  if (v === undefined || v === null) return undefined;
  if (typeof v !== 'string' || v.length > 200 || CTRL_RE.test(v)) throw httpError(400, 'BAD_VOICE', 'voice 要是不超过 200 个字符的单行文字');
  return v.trim();
}
function optRate(v) {
  if (v === undefined || v === null) return undefined;
  if (typeof v !== 'number' || !Number.isInteger(v) || v < -10 || v > 10) throw httpError(400, 'BAD_RATE', 'rate（语速）要是 -10 到 10 之间的整数');
  return v;
}
function optPitch(v) {
  if (v === undefined || v === null) return undefined;
  if (typeof v !== 'number' || !Number.isInteger(v) || v < -50 || v > 50) throw httpError(400, 'BAD_PITCH', 'pitch（音调）要是 -50 到 50 之间的整数（Hz）');
  return v;
}
function optLocalVolume(v) {
  if (v === undefined || v === null) return undefined;
  if (typeof v !== 'number' || !Number.isInteger(v) || v < 0 || v > 100) throw httpError(400, 'BAD_VOLUME', 'volume 要是 0 到 100 之间的整数');
  return v;
}
function optProvider(v) {
  if (v === undefined || v === null || v === '') return undefined;
  if (!API_PROVIDERS.includes(v)) throw httpError(400, 'BAD_PROVIDER', 'provider 只能是 ' + API_PROVIDERS.join('、'));
  return v;
}
function optFormat(v) {
  if (v === undefined || v === null || v === '') return undefined;
  if (!API_FORMATS.includes(v)) throw httpError(400, 'BAD_FORMAT', 'format 只能是 wav、mp3 或 auto');
  return v;
}
function optBaseUrl(v) {
  if (v === undefined || v === null || v === '') return undefined;
  if (typeof v !== 'string' || v.trim().length > 500) throw httpError(400, 'BAD_URL', 'baseUrl 太长或不是字符串');
  const s = v.trim();
  const prob = baseUrlProblem(s);
  if (prob) throw httpError(400, 'BAD_URL', prob);
  return s;
}
function optShortStr(v, field, max = 160) {
  if (v === undefined || v === null) return undefined;
  if (typeof v !== 'string' || v.length > max || CTRL_RE.test(v)) throw httpError(400, 'BAD_FIELD', field + ' 格式不合法');
  return v.trim();
}
function optUnitFloat(v, field) {
  if (v === undefined || v === null) return undefined;
  if (typeof v !== 'number' || !Number.isFinite(v) || v < 0 || v > 1) throw httpError(400, 'BAD_FIELD', field + ' 要是 0 到 1 之间的数字');
  return Math.round(v * 100) / 100;
}
function optName(v) {
  if (v === undefined || v === null) return undefined;
  if (typeof v !== 'string' || CTRL_RE.test(v)) throw httpError(400, 'BAD_NAME', 'name 要是单行文字');
  const s = v.trim();
  if (textLength(s) > NAME_MAX) throw httpError(400, 'BAD_NAME', '名字最多 ' + NAME_MAX + ' 字');
  return s;
}

/**
 * @param {object} o
 * @param {string} o.dataDir    数据目录（配置 / 缓存 / 状态都在 <dataDir>/notify/ 下）
 * @param {string} o.root       安装根（密钥的 SecretStore --root）
 * @param {object} [o.keyStore] / [o.localTts] / [o.apiFetch]  测试注入用
 */
export function createNotifyService({
  dataDir,
  root,
  readonly = false,
  log = () => {},
  keyStore = null,
  breezeBlueKeyStore = null,
  localTts = null,
  edgeTts = null,
  apiFetch = globalThis.fetch,
  apiTimeoutMs = 20000,
  eventTtsTimeoutMs = 15000,
  now = Date.now,
  heartbeatMs = 15000,
} = {}) {
  const dir = path.join(dataDir, 'notify');
  const settingsFile = path.join(dir, 'settings.json');
  const stateFile = path.join(dir, 'state.json');
  const loaded = loadSettings(settingsFile);
  let settings = loaded.settings;
  let settingsError = loaded.loadError;
  if (settingsError) log(settingsError);

  const keys = keyStore || createKeyStore({ root: root || dataDir });
  const breezeBlueKeys = breezeBlueKeyStore || createKeyStore({
    root: root || dataDir,
    provider: BREEZEBLUE_KEY_PROVIDER,
    envVar: BREEZEBLUE_KEY_ENV,
  });
  const local = localTts || createLocalTts();
  const edge = edgeTts || createEdgeTts();

  function ttsPlan({
    text, engine, voice, rate: rateIn, pitch: pitchIn, volume: volIn,
    provider: providerIn, baseUrl: baseUrlIn, model: modelIn, format: formatIn,
    voiceIdEn: voiceIdEnIn, voiceIdJa: voiceIdJaIn,
    stability: stabilityIn, similarityBoost: simIn, cleanMarkdown: cleanMdIn,
  }) {
    const eng = engine || settings.tts.engine;
    if (eng === 'local') {
      const v = voice !== undefined ? voice : settings.tts.local.voice;
      const rate = rateIn !== undefined ? rateIn : settings.tts.local.rate;
      const volume = volIn !== undefined ? volIn : (settings.tts.local.volume ?? 100);
      return {
        parts: { engine: 'local', voice: v, rate: `${rate}@v${volume}`, model: '', host: '', text },
        synth: async () => {
          if (!local.available()) throw httpError(503, 'TTS_UNAVAILABLE', '本机语音合成只支持 Windows');
          return local.synth({ text, voice: v, rate, volume });
        },
      };
    }

    if (eng === 'edge') {
      const eCfg = settings.tts.edge || { voice: EDGE_DEFAULT_VOICE, rate: 0, pitch: 0 };
      const v = (voice !== undefined && voice !== '') ? voice : (eCfg.voice || EDGE_DEFAULT_VOICE);
      const rate = rateIn !== undefined ? rateIn : (eCfg.rate ?? 0);
      const pitch = pitchIn !== undefined ? pitchIn : (eCfg.pitch ?? 0);
      return {
        parts: { engine: 'edge', voice: v, rate: `${rate}|p${pitch}`, model: 'edge-neural', host: 'speech.platform.bing.com', text },
        synth: async () => edge.synth({ text, voice: v, rate, pitch, timeoutMs: apiTimeoutMs }),
      };
    }

    if (eng === 'breezeblue') {
      const bCfg = settings.tts.breezeblue || {
        baseUrl: BREEZEBLUE_DEFAULT_BASE_URL,
        voiceId: '',
        voiceIdEn: '',
        voiceIdJa: '',
        stability: 0.5,
        similarityBoost: 0.78,
        cleanMarkdown: true,
      };
      const baseUrl = baseUrlIn || bCfg.baseUrl || BREEZEBLUE_DEFAULT_BASE_URL;
      const voiceId = (voice !== undefined && voice !== '') ? voice : bCfg.voiceId;
      const voiceIdEn = voiceIdEnIn !== undefined ? voiceIdEnIn : bCfg.voiceIdEn;
      const voiceIdJa = voiceIdJaIn !== undefined ? voiceIdJaIn : bCfg.voiceIdJa;
      const stability = stabilityIn !== undefined ? stabilityIn : bCfg.stability;
      const similarityBoost = simIn !== undefined ? simIn : bCfg.similarityBoost;
      const cleanMarkdown = cleanMdIn !== undefined ? Boolean(cleanMdIn) : (bCfg.cleanMarkdown !== false);
      const host = apiHostOf(baseUrl);
      const savedHost = apiHostOf(bCfg.baseUrl || BREEZEBLUE_DEFAULT_BASE_URL);
      return {
        parts: {
          engine: 'breezeblue',
          voice: [voiceId, voiceIdEn, voiceIdJa].filter(Boolean).join(','),
          rate: `${stability}|${similarityBoost}`,
          model: cleanMarkdown ? 'bb-clean' : 'bb-raw',
          host,
          text,
        },
        synth: async () => {
          if (!voiceId && !voiceIdEn && !voiceIdJa) {
            throw httpError(400, 'TTS_NOT_CONFIGURED', '请先填写 BreezeBlue 主音色 ID（voiceId）');
          }
          let key = '';
          // 安全隔离：只有请求 host 与已保存配置的 host 一致时才读取已存 DPAPI 密钥，防草稿地址外泄密钥
          if (!baseUrlIn || !savedHost || host === savedHost) {
            try { key = await breezeBlueKeys.get(); } catch (e) { throw httpError(500, 'TTS_KEY', msgOf(e)); }
          }
          return synthBreezeBlue({
            baseUrl,
            voiceId,
            voiceIdEn,
            voiceIdJa,
            stability,
            similarityBoost,
            cleanMarkdown,
            text,
            key,
            timeoutMs: apiTimeoutMs,
            fetchImpl: apiFetch,
          });
        },
      };
    }

    const a = { ...settings.tts.api };
    if (voice === '') throw httpError(400, 'BAD_VOICE', '接口引擎要指定音色：voice 不能是空字符串（不传 voice 才用设置里的音色）');
    const provider = providerIn || a.provider || 'openai';
    const baseUrl = baseUrlIn !== undefined ? baseUrlIn : a.baseUrl;
    const model = modelIn !== undefined ? modelIn : a.model;
    const format = formatIn || a.format || 'wav';
    const v = voice !== undefined ? voice : a.voice;
    const host = apiHostOf(baseUrl);
    const savedHost = apiHostOf(a.baseUrl);
    return {
      parts: { engine: 'api', voice: v, rate: `${provider}:${format}`, model, host, text },
      synth: async () => {
        if (!baseUrl) throw httpError(400, 'TTS_NOT_CONFIGURED', '还没填语音接口地址（设置页「语音合成 → 在线 API」）');
        let key = '';
        if (!baseUrlIn || (savedHost && host === savedHost)) {
          try { key = await keys.get(); } catch (e) { throw httpError(500, 'TTS_KEY', msgOf(e)); }
        }
        return synthApi({ provider, baseUrl, model, voice: v, format, text, key, timeoutMs: apiTimeoutMs, fetchImpl: apiFetch });
      },
    };
  }

  function protectedIds() {
    const ids = new Set();
    for (const kind of EVENT_KINDS) {
      const snd = settings.events[kind].sound;
      if (snd.mode === 'phrase' && snd.phraseId) ids.add(snd.phraseId);
      if (snd.mode === 'tts' && snd.text) {
        try { ids.add(cacheIdOf(ttsPlan({ text: snd.text }).parts)); } catch { /* ignore */ }
      }
    }
    return ids;
  }

  const cache = createAudioCache({
    dir: path.join(dir, 'audio'),
    getLimits: () => settings.cache,
    getProtected: protectedIds,
    now,
    readonly,
    log,
  });

  /** 合成（或命中缓存）。命中时不需要引擎可用 —— 离线也能放已经合成过的。 */
  function synthesize({ pin = false, name, ...planParams } = {}) {
    const plan = ttsPlan(planParams);
    return cache.getOrCreate(plan.parts, plan.synth, { pin, name });
  }

  /**
   * 事件该放的声音。回退时多给一个 fallbackCause（只给日志用、不进事件）：
   *   phrase-missing（常用语音找不到）/ tts-timeout / tts-readonly / tts-failed —— 日志要说得准，别把「语音被删」记成「语音失败」。
   */
  async function resolveAudio(kind, s) {
    const snd = s.events[kind].sound;
    if (snd.mode === 'phrase') {
      if (snd.phraseId && cache.has(snd.phraseId)) return { url: '/api/notify/audio/' + snd.phraseId, mode: 'phrase' };
      return { url: chimeUrl(kind), mode: 'chime', fallback: 'chime', fallbackReason: '常用语音库里找不到这一条（可能被删了）', fallbackCause: 'phrase-missing' };
    }
    if (snd.mode === 'tts' && snd.text) {
      try {
        const secs = Math.round(eventTtsTimeoutMs / 1000);
        const r = await withTimeout(synthesize({ text: snd.text }), eventTtsTimeoutMs,
          '语音合成超过 ' + secs + ' 秒，这次先用默认提示音（合成完会缓存，下次直接用）');
        return { url: '/api/notify/audio/' + r.entry.id, mode: 'tts' };
      } catch (e) {
        const code = e && e.code;
        const cause = code === 'TTS_TIMEOUT' ? 'tts-timeout' : (code === 'READONLY' ? 'tts-readonly' : 'tts-failed');
        return { url: chimeUrl(kind), mode: 'chime', fallback: 'chime', fallbackReason: msgOf(e), fallbackCause: cause };
      }
    }
    return { url: chimeUrl(kind), mode: 'chime' };
  }

  // —— seq 落盘：串行写，只写最新的那个数 ——
  let seqChain = Promise.resolve();
  let pendingSeq = null;
  function loadSeq() {
    try { const j = JSON.parse(fs.readFileSync(stateFile, 'utf8')); return Number(j && j.seq) || 0; } catch { return 0; }
  }
  function saveSeq(n) {
    if (readonly) return;
    pendingSeq = n;
    seqChain = seqChain.then(async () => {
      if (pendingSeq === null) return;
      const v = pendingSeq;
      pendingSeq = null;
      await writeJsonAtomic(stateFile, { seq: v });
    }).catch((e) => log('提示序号写盘失败：' + msgOf(e)));
  }

  const hub = createEventHub({ getSettings: () => settings, resolveAudio, now, heartbeatMs, loadSeq, saveSeq, log });

  let prewarmedOnce = false;
  /** 事件用的播报文字先合成好放进缓存：第一次真响的时候不用等。失败只记一行，不打扰。 */
  function prewarm() {
    if (readonly) return;
    const eng = settings.tts.engine;
    if (eng === 'local' && !local.available()) return;
    if (eng === 'api' && !settings.tts.api.baseUrl) return;
    if (eng === 'breezeblue' && !(settings.tts.breezeblue && settings.tts.breezeblue.voiceId)) return;
    for (const kind of EVENT_KINDS) {
      const snd = settings.events[kind].sound;
      if (snd.mode !== 'tts' || !snd.text) continue;
      synthesize({ text: snd.text }).catch((e) => log('预先合成「' + kind + '」的播报没成功：' + msgOf(e)));
    }
  }
  const ttsInputs = (s) => JSON.stringify([s.events.attention.sound, s.events.done.sound, s.tts]);

  function keyInfo() {
    let src = 'none';
    try { src = keys.source(); } catch { src = 'none'; }
    let bbSrc = 'none';
    try { bbSrc = breezeBlueKeys.source(); } catch { bbSrc = 'none'; }
    return {
      hasKey: src !== 'none',
      keySource: src,
      breezeBlueHasKey: bbSrc !== 'none',
      breezeBlueKeySource: bbSrc,
    };
  }

  // ═══════════════ 对外方法 ═══════════════

  function getConfig() {
    return publicConfig(settings, keyInfo());
  }

  // ★ 配置更新串行：两个几乎同时的 POST 都以同一份旧配置为底，后写的会把先写的那一项冲掉
  let cfgChain = Promise.resolve();
  /** 部分更新。返回 { status, body }：成功时 body 是完整配置（与 GET 同形）。 */
  function updateConfig(patch) {
    const run = cfgChain.then(() => applyConfig(patch));
    cfgChain = run.catch(() => {});
    return run;
  }

  async function applyConfig(patch) {
    const r = applyPatch(settings, patch, { phraseExists: (id) => cache.has(id) });
    if (!r.ok) {
      return { status: 400, body: { ok: false, error: r.errors.map((x) => x.message).join('；'), errors: r.errors } };
    }
    if (readonly) return { status: 403, body: { ok: false, error: '只读模式下不能改提示音设置' } };
    // ★ 先动密钥（最可能失败的一步）：密钥没存进去，这次就整个不改
    if (r.key !== undefined) {
      try {
        if (r.key === '') await keys.clear();
        else await keys.set(r.key);
      } catch (e) {
        return { status: 500, body: { ok: false, error: msgOf(e), errors: [{ field: 'tts.api.key', message: msgOf(e) }] } };
      }
    }
    if (r.breezeBlueKey !== undefined) {
      try {
        if (r.breezeBlueKey === '') await breezeBlueKeys.clear();
        else await breezeBlueKeys.set(r.breezeBlueKey);
      } catch (e) {
        return { status: 500, body: { ok: false, error: msgOf(e), errors: [{ field: 'tts.breezeblue.key', message: msgOf(e) }] } };
      }
    }
    const prev = settings;
    try {
      await saveSettings(settingsFile, r.next);
    } catch (e) {
      return { status: 500, body: { ok: false, error: '提示音配置写盘失败：' + msgOf(e) } };
    }
    settings = r.next;
    settingsError = null;
    if (ttsInputs(prev) !== ttsInputs(settings)) prewarm();
    return { status: 200, body: getConfig() };
  }

  function parseSynthBody(body = {}) {
    return {
      text: needText(body.text),
      engine: optEngine(body.engine),
      voice: optVoice(body.voice !== undefined ? body.voice : body.voiceId),
      rate: optRate(body.rate),
      pitch: optPitch(body.pitch),
      volume: optLocalVolume(body.localVolume !== undefined ? body.localVolume : body.volume),
      provider: optProvider(body.provider),
      baseUrl: optBaseUrl(body.baseUrl),
      model: optShortStr(body.model, 'model', 100),
      format: optFormat(body.format),
      voiceIdEn: optShortStr(body.voiceIdEn, 'voiceIdEn', 160),
      voiceIdJa: optShortStr(body.voiceIdJa, 'voiceIdJa', 160),
      stability: optUnitFloat(body.stability, 'stability'),
      similarityBoost: optUnitFloat(body.similarityBoost, 'similarityBoost'),
      cleanMarkdown: body.cleanMarkdown === undefined ? undefined : Boolean(body.cleanMarkdown),
    };
  }

  /** POST /api/notify/tts & POST /api/tts/speak */
  async function tts(body = {}) {
    const params = parseSynthBody(body);
    const save = body.save === true;
    const name = save ? optName(body.name) : undefined;
    const { entry, cached } = await synthesize({ ...params, pin: save, name });
    return {
      ok: true,
      id: entry.id,
      cached,
      bytes: entry.bytes,
      durationMs: entry.durationMs,
      url: '/api/notify/audio/' + entry.id,
      engine: entry.engine,
      pinned: entry.pinned,
      name: entry.name,
    };
  }

  function listPhrases() {
    return { items: cache.list().map(phraseView) };
  }

  async function addPhrase(body = {}) {
    const params = parseSynthBody(body);
    const name = optName(body.name);
    const { entry, cached } = await synthesize({ ...params, pin: true, name });
    return { ...phraseView(entry), cached };
  }

  function getPhrase(id) {
    const e = cache.get(id);
    if (!e) throw httpError(404, 'NOT_FOUND', '常用语音库里没有这一条：' + id);
    return phraseView(e);
  }

  async function updatePhrase(id, body = {}) {
    if (!cache.get(id)) throw httpError(404, 'NOT_FOUND', '常用语音库里没有这一条：' + id);
    const known = ['name', 'pinned'];
    for (const k of Object.keys(body || {})) if (!known.includes(k)) throw httpError(400, 'BAD_FIELD', '没有这个字段：' + k + '（只能改 name、pinned）');
    const name = optName(body.name);
    if (body.pinned !== undefined && typeof body.pinned !== 'boolean') throw httpError(400, 'BAD_PINNED', 'pinned 只能是 true 或 false');
    if (name === undefined && body.pinned === undefined) throw httpError(400, 'NOTHING', '没有要改的（name 或 pinned）');
    const e = await cache.update(id, { name, pinned: body.pinned });
    return phraseView(e);
  }

  async function removePhrase(id) {
    const ok = await cache.remove(id);
    if (!ok) throw httpError(404, 'NOT_FOUND', '常用语音库里没有这一条：' + id);
    const referencedBy = EVENT_KINDS.filter((k) => settings.events[k].sound.mode === 'phrase' && settings.events[k].sound.phraseId === id);
    return { ok: true, id, referencedBy };
  }

  async function voices(opts) {
    const loc = await local.voices(opts);
    return {
      ...loc,
      edgeAvailable: edge.available(),
      edge: edge.voices(),
      apiPresets: API_PROVIDER_PRESETS.map((p) => ({ ...p })),
      breezeBlueDefaultBaseUrl: BREEZEBLUE_DEFAULT_BASE_URL,
    };
  }

  function chime(kind) {
    if (!CHIME_KINDS.includes(kind)) throw httpError(404, 'NOT_FOUND', '没有这种提示音：' + kind + '（只有 attention、done）');
    return chimeWav(kind);
  }

  /** 读一段缓存的音频。count = 真的拿去播放（HEAD 不算）。 */
  function audio(id, { count = true } = {}) {
    if (!AUDIO_ID_RE.test(String(id || ''))) throw httpError(400, 'BAD_ID', '音频编号格式不对（应为 16 位十六进制）');
    const buf = cache.read(id);
    if (!buf) throw httpError(404, 'NOT_FOUND', '没有这段音频（可能已被淘汰或删除）：' + id);
    if (count) cache.markUsed(id);
    return buf;
  }

  /** verified：请求带对了令牌（只影响 client=native 算不算「原生端在线」，见 events.mjs）。 */
  function stream(req, res, { client = 'web', after = null, verified = false } = {}) {
    const ok = hub.addClient(req, res, { client, after, verified });
    if (ok && !prewarmedOnce) { prewarmedOnce = true; prewarm(); }
    return ok;
  }

  function recent({ after = 0, client = null, verified = false } = {}) {
    return hub.recent(after, client, verified);
  }

  function test(kind) {
    return hub.emit({
      kind,
      title: '测试提示音',
      text: kind === 'done' ? '这是一条「任务完成」的测试' : '这是一条「需要你操作」的测试',
      source: 'test',
      test: true,
    });
  }

  /** 挂钩：需要用户操作（ask_user 登记好问题等）。 */
  function attention({ sessionId = null, title = '', text = '', source = 'attention', reason = '' } = {}) {
    return hub.emit({ kind: 'attention', sessionId, title: title || '需要你来处理', text, source, reason });
  }

  /** 挂钩：Harness 回合结束。 */
  async function turnEnded({ sessionId = null, startedAt, endedAt, opts = null, result = null } = {}) {
    const cls = classifyTurn(result, opts);
    if (!cls) return { emitted: false, why: 'not-notifiable' };
    const ev = settings.events;
    // ★ 别的智能体投进来的消息触发的回合：做完默认不响（不是人交代的活）。停下待处理不在此列，照下面的规矩响
    if (cls.kind === 'done' && isFederationTurn(opts) && !ev.done.includeFederation) return { emitted: false, why: 'federation' };
    const t0 = Number.isFinite(startedAt) ? startedAt : now();
    const durationMs = Number.isFinite(result.durationMs) ? result.durationMs : Math.max(0, (Number(endedAt) || now()) - t0);
    // ★ 两类各管各的最短时长：做完按 done.minTurnSec，停下待处理按 attention.minTurnSec
    const minSec = cls.kind === 'done' ? ev.done.minTurnSec : ev.attention.minTurnSec;
    if (durationMs < minSec * 1000) return { emitted: false, why: 'short-turn' };
    if (hub.attentionSince(sessionId, t0)) return { emitted: false, why: 'attention-already-sent' };
    if (cls.kind === 'done') {
      const steps = Number(result.steps) > 0 ? '，' + Number(result.steps) + ' 步' : '';
      return hub.emit({ kind: 'done', sessionId, title: '任务完成', text: '这一轮做完了（用时 ' + formatDuration(durationMs) + steps + '）', source: 'turn' });
    }
    return hub.emit({ kind: 'attention', sessionId, title: '需要你来处理', text: STOP_TEXT[cls.reason] || STOP_TEXT.error, source: 'turn', reason: cls.reason });
  }

  function status() {
    let keyBackend = 'none';
    try { keyBackend = keys.backend ? keys.backend() : 'none'; } catch { keyBackend = 'none'; }
    const ki = keyInfo();
    return {
      ok: true,
      enabled: settings.enabled,
      playOn: settings.playOn,
      ...hub.view(),
      settingsError,
      readonly,
      tts: {
        engine: settings.tts.engine,
        localAvailable: local.available(),
        edgeAvailable: edge.available(),
        breezeBlueConfigured: Boolean(settings.tts.breezeblue && settings.tts.breezeblue.voiceId),
        breezeBlueHasKey: ki.breezeBlueHasKey,
        breezeBlueKeySource: ki.breezeBlueKeySource,
        apiConfigured: Boolean(settings.tts.api.baseUrl),
        apiProvider: settings.tts.api.provider || 'openai',
        apiFormat: settings.tts.api.format || 'wav',
        hasKey: ki.hasKey,
        keySource: ki.keySource,
        keyBackend,
      },
      cache: { ...cache.stats(), maxEntries: settings.cache.maxEntries, maxMB: settings.cache.maxMB },
    };
  }

  async function dispose() {
    hub.dispose();
    try { await cache.flush(); } catch { /* ignore */ }
    try { await seqChain; } catch { /* ignore */ }
  }

  return {
    getConfig, updateConfig, tts, listPhrases, addPhrase, getPhrase, updatePhrase, removePhrase,
    voices, chime, audio, stream, recent, test, attention, turnEnded, status, dispose,
    // 测试与内部诊断用
    get settings() { return settings; },
    hub, cache, dir,
  };
}
