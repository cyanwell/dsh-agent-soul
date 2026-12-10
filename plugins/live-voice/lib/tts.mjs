/**
 * 实时语音插件 · TTS（文字转语音）
 *
 * 两种后端：
 *   · local-gsv —— 本机 gsv.cpp 服务（HTTP /synthesize 返回 wav/mp3 二进制）
 *   · http      —— 任意兼容 HTTP TTS 端点，POST { text, voice, speed } → 音频二进制
 *
 * 关键设计：
 *   · **分句播报**。长文本一次性合成会让首字延迟变得很长；这里先按标点切句，
 *     逐句合成、逐句返回，前端可以边收边播。
 *   · 不硬编码任何音色 id / 个人路径；voice 走配置。
 */

/** 按中英文标点切句，并保证每句不超过 maxChars（超长再硬切） */
export function splitSentences(text, { maxChars = 60, gapMs = 0 } = {}) {
  const src = String(text || '').replace(/\s+/g, ' ').trim();
  if (!src) return [];

  // 先按句末标点切
  const rough = [];
  let buf = '';
  const enders = /[。！？!?；;\n]/;
  for (const ch of src) {
    buf += ch;
    if (enders.test(ch)) {
      rough.push(buf.trim());
      buf = '';
    }
  }
  if (buf.trim()) rough.push(buf.trim());

  // 再按逗号类切，避免单句过长
  const maxLen = Math.max(12, Number(maxChars) || 60);
  const out = [];
  for (const seg of rough) {
    if (!seg) continue;
    if (seg.length <= maxLen) {
      out.push(seg);
      continue;
    }
    let cur = '';
    for (const ch of seg) {
      cur += ch;
      const soft = /[，,、：:—…]/.test(ch);
      if ((soft && cur.length >= maxLen * 0.6) || cur.length >= maxLen) {
        out.push(cur.trim());
        cur = '';
      }
    }
    if (cur.trim()) out.push(cur.trim());
  }

  return out.filter(Boolean).map((s, i, arr) => ({
    text: s,
    // 最后一句后不需要停顿
    gapMs: i === arr.length - 1 ? 0 : Math.max(0, Number(gapMs) || 0),
  }));
}

function toBuffer(ab) {
  if (Buffer.isBuffer(ab)) return ab;
  if (ab instanceof ArrayBuffer) return Buffer.from(ab);
  if (ArrayBuffer.isView(ab)) return Buffer.from(ab.buffer, ab.byteOffset, ab.byteLength);
  return null;
}

/**
 * 合成单句音频。
 * @returns {Promise<{ok:boolean,status:number,audio?:Buffer,mime?:string,error?:string,detail?:string,elapsedMs?:number}>}
 */
export async function synthesize(text, { cfg, fetchImpl = fetch } = {}) {
  const say = String(text || '').trim();
  if (!say) return { ok: false, status: 400, error: 'empty_text' };

  const provider = String(cfg?.tts?.provider || '').toLowerCase();
  if (provider === 'none') return { ok: false, status: 501, error: 'tts_disabled' };

  const endpoint = String(cfg?.tts?.endpoint || '').trim();
  if (!endpoint) return { ok: false, status: 500, error: 'tts_endpoint_missing' };

  const timeoutMs = Number(cfg?.tts?.timeoutMs) || 30000;
  const t0 = Date.now();

  try {
    const resp = await fetchImpl(endpoint, {
      method: 'POST',
      headers: {
        'Content-Type': 'application/json',
        Accept: 'audio/wav, audio/mpeg, application/octet-stream',
      },
      body: JSON.stringify({
        text: say,
        voice: String(cfg?.tts?.voice || 'neutral'),
        speed: Number(cfg?.tts?.speed) || 1.0,
        lang: String(cfg?.tts?.lang || 'zh'),
      }),
      signal: AbortSignal.timeout(timeoutMs),
    });

    if (!resp.ok) {
      const raw = await resp.text().catch(() => '');
      return {
        ok: false,
        status: 502,
        error: 'tts_http_error',
        detail: `tts_http_${resp.status}: ${String(raw).slice(0, 160)}`,
        elapsedMs: Date.now() - t0,
      };
    }

    const buf = toBuffer(await resp.arrayBuffer());
    if (!buf || buf.length < 64) {
      return { ok: false, status: 502, error: 'tts_empty_audio', elapsedMs: Date.now() - t0 };
    }

    const mime = String(resp.headers.get('content-type') || '').toLowerCase();
    return {
      ok: true,
      status: 200,
      audio: buf,
      mime: mime.includes('mpeg') || mime.includes('mp3') ? 'audio/mpeg' : 'audio/wav',
      elapsedMs: Date.now() - t0,
    };
  } catch (err) {
    const msg = String(err?.message || err);
    const isTimeout = err?.name === 'TimeoutError' || err?.name === 'AbortError' || /timeout/i.test(msg);
    return {
      ok: false,
      status: isTimeout ? 504 : 502,
      error: isTimeout ? 'tts_timeout' : 'tts_failed',
      detail: msg.slice(0, 200),
      elapsedMs: Date.now() - t0,
    };
  }
}

/** 探测 TTS 服务健康（供 /status 用）；不可达不算错误，只是 ready=false */
export async function probeTts(cfg, { fetchImpl = fetch, timeoutMs = 1800 } = {}) {
  const endpoint = String(cfg?.tts?.endpoint || '').trim();
  if (!endpoint) return { ok: false, latencyMs: 0, error: 'endpoint_missing' };
  const t0 = Date.now();
  try {
    const url = endpoint.replace(/\/+$/, '') + '/health';
    const resp = await fetchImpl(url, { signal: AbortSignal.timeout(timeoutMs) });
    let data = null;
    try { data = await resp.json(); } catch { /* 非 JSON 健康页也算可达 */ }
    return {
      ok: resp.ok,
      statusCode: resp.status,
      latencyMs: Date.now() - t0,
      ready: Boolean(data && (data.gsv_ready ?? data.ready ?? true)),
    };
  } catch (err) {
    return { ok: false, latencyMs: Date.now() - t0, error: String(err?.code || err?.message || 'unreachable') };
  }
}
