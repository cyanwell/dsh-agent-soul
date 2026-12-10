/**
 * 实时语音插件 · ASR（语音转文字）
 *
 * 支持两种协议：
 *   · deepseek        —— POST multipart(file=wav) 到 /v1/tools/asr，返回 { text }
 *   · openai-compatible —— POST multipart 到 /v1/audio/transcriptions，返回 { text }
 *
 * 设计约束：
 *   · 不读任何个人凭据文件，key 只从环境变量来（见 config.resolveAsrApiKey）。
 *   · 超时、超大、空转写都有明确错误码，调用方据此提示用户，不静默吞。
 */

import { resolveAsrApiKey, resolveAsrEndpoint, estimateWavDurationSec } from './config.mjs';

const MIN_WAV_BYTES = 128;

function makeFormData(wavBuf, model) {
  const form = new FormData();
  form.append('file', new Blob([wavBuf], { type: 'audio/wav' }), 'utterance.wav');
  if (model) form.append('model', String(model));
  return form;
}

/**
 * 把 WAV buffer 转成文字。
 * @returns {Promise<{ok:boolean,status:number,text?:string,seconds?:number,elapsedMs?:number,error?:string,detail?:string}>}
 */
export async function transcribeWavBuffer(wavBuf, { cfg, fetchImpl = fetch, ledger = null } = {}) {
  if (!Buffer.isBuffer(wavBuf) || wavBuf.length < MIN_WAV_BYTES) {
    return { ok: false, status: 400, error: 'empty_audio' };
  }
  const maxBytes = Number(cfg?.asr?.maxBytes) || 8 * 1024 * 1024;
  if (wavBuf.length > maxBytes) {
    return { ok: false, status: 413, error: 'audio_too_large' };
  }

  const provider = String(cfg?.asr?.provider || '').toLowerCase();
  if (provider === 'none') {
    return { ok: false, status: 501, error: 'asr_disabled' };
  }

  const endpoint = resolveAsrEndpoint(cfg);
  if (!endpoint) {
    return { ok: false, status: 500, error: 'asr_endpoint_missing' };
  }

  const { key, from } = resolveAsrApiKey(cfg);
  if (!key) {
    return {
      ok: false,
      status: 500,
      error: 'asr_api_key_missing',
      detail: cfg?.asr?.apiKeyEnv
        ? `环境变量 ${cfg.asr.apiKeyEnv} 未设置`
        : '未找到可用的 ASR 凭据环境变量',
    };
  }

  const seconds = estimateWavDurationSec(wavBuf);
  const timeoutMs = Number(cfg?.asr?.timeoutMs) || 30000;
  const model = String(cfg?.asr?.model || '').trim();
  const t0 = Date.now();

  const callOnce = async () => {
    const resp = await fetchImpl(endpoint, {
      method: 'POST',
      headers: { Authorization: `Bearer ${key}` },
      body: makeFormData(wavBuf, model),
      signal: AbortSignal.timeout(timeoutMs),
    });
    const raw = await resp.text();
    if (!resp.ok) {
      throw new Error(`asr_http_${resp.status}: ${raw.slice(0, 180)}`);
    }
    let parsed;
    try {
      parsed = JSON.parse(raw);
    } catch {
      throw new Error(`asr_bad_json: ${raw.slice(0, 120)}`);
    }
    if (parsed && parsed.error) {
      throw new Error(String(parsed.error.message || parsed.error));
    }
    return parsed;
  };

  try {
    let body = await callOnce();
    let text = String(body.text || body.transcript || '').trim();
    let emptyRetries = 0;

    // 短句偶发丢字：静音判定成功但返回空时重试一次（仅在音频够长时）
    if (!text && cfg?.asr?.retryOnEmpty !== false && seconds >= 0.4) {
      emptyRetries = 1;
      body = await callOnce();
      text = String(body.text || body.transcript || '').trim();
    }

    const elapsedMs = Date.now() - t0;

    if (typeof ledger === 'function') {
      const pricePerHour = Number(cfg?.ledger?.pricePerHour) || 0;
      const cost = pricePerHour > 0
        ? Number(((Math.max(1, Math.ceil(seconds)) / 3600) * pricePerHour).toFixed(5))
        : 0;
      try {
        ledger({
          at: new Date().toISOString(),
          provider,
          bytes: wavBuf.length,
          seconds: Math.ceil(seconds),
          cost,
          empty: !text,
          emptyRetries,
          elapsedMs,
          keyFrom: from,
        });
      } catch {
        // 记账失败不影响主链路
      }
    }

    return {
      ok: true,
      status: 200,
      text,
      seconds,
      elapsedMs,
      requestId: body.request_id || null,
    };
  } catch (err) {
    const msg = String(err?.message || err);
    const isTimeout = err?.name === 'TimeoutError' || err?.name === 'AbortError' || /timeout/i.test(msg);
    return {
      ok: false,
      status: isTimeout ? 504 : 502,
      error: isTimeout ? 'asr_timeout' : 'asr_failed',
      detail: msg.slice(0, 240),
      elapsedMs: Date.now() - t0,
    };
  }
}
