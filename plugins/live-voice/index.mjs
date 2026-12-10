/**
 * 实时语音插件入口（AgentSoul v4 / HPA 插件契约）
 *
 * 能力清单：
 *   - HTTP 路由：/api/p/live-voice/*（标准命名空间）+ /api/live-voice/*（薄壳别名）+ /api/p/live-voice/ui
 *   - MCP 工具：live_voice_status、live_voice_transcribe、live_voice_speak、live_voice_segments
 *   - 共享服务：liveVoice（供宿主或其他插件按需消费）
 *
 * 边界说明（重要，不要误读）：
 *   · 本插件只负责「音频 ↔ 文本」这一段，以及分句策略。
 *   · 「把转写文本送进对话、拿回回复」由前端调宿主的回合接口（默认 /api/turn）完成，
 *     插件不擅自替宿主起回合，也不依赖任何宿主的私有对象。
 *   · 因此本插件在任何兼容 HPA 的宿主上都能装；装不上只是路由没挂，不会拖垮宿主。
 */

import path from 'node:path';
import { fileURLToPath } from 'node:url';
import fs from 'node:fs';
import {
  loadPluginConfig,
  ensurePluginDataDir,
  resolveAsrApiKey,
  resolveAsrEndpoint,
} from './lib/config.mjs';
import { transcribeWavBuffer } from './lib/asr.mjs';
import { synthesize, splitSentences, probeTts } from './lib/tts.mjs';
import { createLiveVoiceHttpHandler } from './lib/http.mjs';

const HERE = path.dirname(fileURLToPath(import.meta.url));

export const meta = {
  id: 'live-voice',
  name: '实时语音（按住说话 · 流式分句播报）',
  version: '1.0.0',
  description: 'AgentSoul v4 实时语音插件：VAD 断句录音 → ASR 转写 → 宿主回合 → 分句 TTS 播报',
  license: 'MIT',
  ui: {
    nativePanel: 'live-voice',
    webUrl: '/api/p/live-voice/ui',
    navLabel: '实时语音',
  },
};

// 让 activate 注册的清理动作有地方挂（deactivate 时统一释放）
let _disposers = [];

function makeLedgerWriter(cfg, pluginDataDir, log) {
  const fileName = String(cfg?.ledger?.file || '').trim();
  if (!fileName || !pluginDataDir) return null;
  const ledgerPath = path.join(pluginDataDir, fileName);
  return (entry) => {
    try {
      fs.mkdirSync(path.dirname(ledgerPath), { recursive: true });
      fs.appendFileSync(ledgerPath, JSON.stringify(entry) + '\n', 'utf8');
    } catch (e) {
      // 记账失败不影响主链路，只记一次日志
      log('[live-voice] 记账写入失败：' + String(e?.message || e), 'warn');
    }
  };
}

export async function activate(ctx) {
  _disposers = [];

  const hostConfig = ctx?.config || {};
  const dataDir = ctx?.dataDir || hostConfig.dataDir || '';
  const pluginDataDir = ctx?.pluginDataDir
    || (dataDir ? path.join(dataDir, 'plugins', 'live-voice', 'data') : '');
  ensurePluginDataDir(pluginDataDir);

  const log = (msg, level = 'info') => {
    try { ctx?.log?.(String(msg || ''), level); } catch { /* 宿主没给 log 就算了 */ }
  };

  const cfg = loadPluginConfig(pluginDataDir);
  const ledger = makeLedgerWriter(cfg, pluginDataDir, log);
  const uiHtmlPath = path.join(HERE, 'ui', 'live-voice.html');

  // 1. 注册共享服务
  const service = {
    meta,
    getConfig: () => cfg,
    transcribe: (wavBuf, opts = {}) => transcribeWavBuffer(wavBuf, { cfg, ledger, ...opts }),
    synthesize: (text, opts = {}) => synthesize(text, { cfg, ...opts }),
    splitSentences: (text) => splitSentences(text, {
      maxChars: cfg?.tts?.maxCharsPerSentence,
      gapMs: cfg?.tts?.sentenceGapMs,
    }),
    status: async () => {
      const tts = await probeTts(cfg);
      const { key, from } = resolveAsrApiKey(cfg);
      return {
        ok: true,
        asrReady: Boolean(key),
        asrKeyFrom: from || null,
        asrEndpoint: Boolean(resolveAsrEndpoint(cfg)),
        ttsOnline: Boolean(tts.ok),
        ttsReady: Boolean(tts.ok && tts.ready !== false),
        ttsLatencyMs: tts.latencyMs || 0,
        ttsError: tts.error || null,
      };
    },
  };
  if (typeof ctx?.registerService === 'function') {
    ctx.registerService('liveVoice', service);
  }

  // 2. 注册 HTTP 路由
  const httpHandler = createLiveVoiceHttpHandler({
    getConfig: () => cfg,
    uiHtmlPath,
    ledger,
    log,
  });
  const routeTable = [
    ['GET', '/api/p/live-voice/ui'],
    ['*', '/api/p/live-voice'],
    ['*', '/api/p/live-voice/*'],
    ['*', '/api/live-voice'],
    ['*', '/api/live-voice/*'],
  ];
  for (const [method, route] of routeTable) {
    if (typeof ctx?.registerRoute === 'function') {
      try {
        ctx.registerRoute(method, route, httpHandler);
      } catch (e) {
        log(`[live-voice] 路由注册失败 ${method} ${route}：${String(e?.message || e)}`, 'warn');
      }
    }
  }

  // 3. 注册 MCP 工具
  if (typeof ctx?.registerMcpTool === 'function') {
    ctx.registerMcpTool({
      name: 'live_voice_status',
      description: '实时语音：查看 ASR/TTS 就绪状态、引擎探测延迟与前端 VAD 参数',
      readOnly: true,
      inputSchema: { type: 'object', properties: {} },
      handler: async () => await service.status(),
    });

    ctx.registerMcpTool({
      name: 'live_voice_transcribe',
      description: '实时语音：把一段 WAV（base64）转写成文字。用于调试 ASR 链路。',
      readOnly: false,
      inputSchema: {
        type: 'object',
        properties: {
          wavBase64: { type: 'string', description: '16kHz/16bit/单声道 WAV 的 base64' },
        },
        required: ['wavBase64'],
      },
      handler: async (args = {}) => {
        let buf;
        try {
          buf = Buffer.from(String(args.wavBase64 || ''), 'base64');
        } catch {
          return { ok: false, error: 'bad_base64' };
        }
        return await transcribeWavBuffer(buf, { cfg, ledger });
      },
    });

    ctx.registerMcpTool({
      name: 'live_voice_segments',
      description: '实时语音：把一段文本按标点切成适合逐句播报的短句（不合成音频）',
      readOnly: true,
      inputSchema: {
        type: 'object',
        properties: {
          text: { type: 'string', description: '待切分文本' },
          maxChars: { type: 'number', description: '单句最长字符数（默认取配置）' },
        },
        required: ['text'],
      },
      handler: async (args = {}) => {
        const segs = splitSentences(args.text, {
          maxChars: args.maxChars || cfg?.tts?.maxCharsPerSentence,
          gapMs: cfg?.tts?.sentenceGapMs,
        });
        return { ok: true, count: segs.length, segments: segs };
      },
    });

    ctx.registerMcpTool({
      name: 'live_voice_speak',
      description: '实时语音：把文本合成音频，返回 base64 与 mime（单句；长文本请先用 live_voice_segments 切句）',
      readOnly: false,
      inputSchema: {
        type: 'object',
        properties: {
          text: { type: 'string', description: '要合成的文本（建议单句）' },
        },
        required: ['text'],
      },
      handler: async (args = {}) => {
        const out = await synthesize(args.text, { cfg });
        if (!out.ok) return { ok: false, error: out.error, detail: out.detail };
        return {
          ok: true,
          mime: out.mime,
          bytes: out.audio.length,
          elapsedMs: out.elapsedMs,
          audioBase64: out.audio.toString('base64'),
        };
      },
    });
  }

  // 4. 启动自检：不阻塞激活，只把问题写进日志
  if (typeof ctx?.setTimeout === 'function') {
    ctx.setTimeout(() => {
      service.status().then((s) => {
        if (!s.asrReady) log('[live-voice] ASR 未就绪：未找到可用 API key（设置对应环境变量即可）', 'warn');
        if (!s.ttsOnline) log('[live-voice] TTS 端点不可达：' + (s.ttsError || 'unknown'), 'warn');
      }).catch(() => {});
    }, 1200);
  }

  const dispose = () => {
    for (const fn of _disposers.splice(0)) {
      try { fn(); } catch { /* 忽略释放异常 */ }
    }
  };
  _disposers.push(dispose);
  if (typeof ctx?.onDispose === 'function') ctx.onDispose(dispose);

  log('[live-voice] 插件已激活（路由 /api/p/live-voice/* + /api/live-voice/*，4 个 MCP 工具）');
}

export async function deactivate() {
  for (const fn of _disposers.splice(0)) {
    try { fn(); } catch { /* 忽略 */ }
  }
}
