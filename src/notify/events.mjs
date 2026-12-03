// src/notify/events.mjs —— 提示事件中心：SSE 推送、轮询兜底、按播放端路由、冷却。
//
// ★ 一条事件长这样（接口约定 v1，字段只增不删）：
//   { type:'notify', seq, kind, sessionId, title, text, audio:{ url, volume, mode }, sink, ts, source, [reason], [fallback], [test] }
// ★ sink 在发出那一刻算好：playOn=auto 时，有原生端连着事件流（或 20 秒内带 client=native 轮询过）
//   就只给原生端放，否则网页端放；native / web / both 照字面。客户端只在 sink 是自己或 all 时出声。
//   所有连着的客户端都收到同一条（各自按 sink 决定响不响）—— 这样设置页还能看到「刚才那条给了谁」。
// ★ 「原生端在线」只认带对令牌的（verified）：事件流和轮询本身是只读接口、不要令牌（接口约定），
//   但「谁算原生端」会改变 auto 的路由 —— 不认令牌的话，本机任意进程、甚至跨站网页的一个
//   no-cors 请求（`fetch(…?client=native, {mode:'no-cors'})` 能一直挂着）都能冒充原生端，让网页端从此不响。
//   没带对令牌的 client=native 照样能连、照样收事件，只是不算在线（状态里单独计数 nativeUnverified）。
// ★ 冷却按类：同一类在 cooldownSec 秒内只发一次；被冷却挡掉的不占 seq。测试事件不受总开关与冷却约束。
// ★ seq 落盘（<dataDir>/notify/state.json）：内核重启后接着往上数，轮询的客户端不会被「seq 倒退」卡住。
// ★ 心跳：每 15 秒一行注释 `: ping`；连接一断立刻从名单里摘掉，心跳定时器在没人连着时停掉。

import { EVENT_KINDS } from './settings.mjs';
import { chimeUrl } from './chime.mjs';

// ★ 回退原因的日志说法：按 resolveAudio 给的 fallbackCause 说准 —— 常用语音被删了不是「语音失败」
const FALLBACK_LOG = Object.freeze({
  'phrase-missing': '设定的常用语音找不到了（可能被删了），改用默认提示音',
  'tts-timeout': '语音合成超时，改用默认提示音',
  'tts-readonly': '只读模式下缓存里没有这句语音，改用默认提示音',
  'tts-failed': '语音合成失败，改用默认提示音',
});

const clip = (s, n) => {
  const a = Array.from(String(s == null ? '' : s).replace(/\s+/g, ' ').trim());
  return a.length > n ? a.slice(0, n).join('') + '…' : a.join('');
};

export function createEventHub({
  getSettings,
  resolveAudio,
  now = Date.now,
  heartbeatMs = 15000,
  ringSize = 100,
  maxClients = 32,
  nativeWindowMs = 20000,
  replayWindowMs = 60000,
  loadSeq = () => 0,
  saveSeq = () => {},
  log = () => {},
} = {}) {
  const clients = new Set();
  const ring = [];
  let seq = Math.max(0, Math.floor(Number(loadSeq()) || 0));
  const lastEmitAt = { attention: -Infinity, done: -Infinity };
  const attentionAt = new Map();     // sessionId → 最近一次「需要操作」的时间（回合结束时用来去重）
  let lastNativePollAt = -Infinity;
  let lastUnverifiedLogAt = -Infinity;
  let beat = null;
  let lastEvent = null;
  const stats = { emitted: 0, suppressed: { disabled: 0, kindDisabled: 0, cooldown: 0 } };

  /** native 只数带对令牌的；自称原生端、令牌不对的单独数（不参与路由）。 */
  function counts() {
    let web = 0;
    let native = 0;
    let nativeUnverified = 0;
    for (const c of clients) {
      if (c.kind !== 'native') web += 1;
      else if (c.verified) native += 1;
      else nativeUnverified += 1;
    }
    return { web, native, nativeUnverified };
  }

  function noteUnverifiedNative(what) {
    const t = now();
    if (t - lastUnverifiedLogAt < 60000) return;
    lastUnverifiedLogAt = t;
    log('有客户端以 client=native ' + what + '，但没带对令牌：不算原生端在线（auto 仍由网页端放）');
  }

  function nativeOnline() {
    return counts().native > 0 || (now() - lastNativePollAt) < nativeWindowMs;
  }

  function sinkFor(playOn) {
    if (playOn === 'native') return 'native';
    if (playOn === 'web') return 'web';
    if (playOn === 'both') return 'all';
    return nativeOnline() ? 'native' : 'web';
  }

  function stopBeatIfIdle() {
    if (!clients.size && beat) { clearInterval(beat); beat = null; }
  }

  function drop(c) {
    if (!clients.delete(c)) return;
    try { if (!c.res.writableEnded) c.res.end(); } catch { /* ignore */ }
    stopBeatIfIdle();
  }

  function write(c, chunk) {
    if (c.res.writableEnded || c.res.destroyed) { drop(c); return; }
    try { c.res.write(chunk); } catch { drop(c); }
  }

  function ensureBeat() {
    if (beat || !(heartbeatMs > 0)) return;
    beat = setInterval(() => { for (const c of [...clients]) write(c, ': ping\n\n'); }, heartbeatMs);
    if (beat.unref) beat.unref();
  }

  /**
   * 接上一个 SSE 客户端。超出人数上限返回 false（调用方回 503）。
   * @param {{ client: 'web'|'native', after: number|null, verified?: boolean }} o
   *   after：补发 seq 更大、且 60 秒内的事件（断线重连用）；
   *   verified：带对了令牌（只对 client=native 有意义：没带对的不算原生端在线）
   */
  function addClient(req, res, { client = 'web', after = null, verified = false } = {}) {
    if (clients.size >= maxClients) return false;
    res.writeHead(200, {
      'Content-Type': 'text/event-stream; charset=utf-8',
      'Cache-Control': 'no-cache, no-transform',
      Connection: 'keep-alive',
      'X-Accel-Buffering': 'no',
    });
    try { if (req && req.socket) { req.socket.setNoDelay(true); req.socket.setTimeout(0); } } catch { /* ignore */ }
    const kind = client === 'native' ? 'native' : 'web';
    const c = { res, kind, verified: kind === 'native' && verified === true, since: now() };
    if (kind === 'native' && !c.verified) noteUnverifiedNative('连事件流');
    clients.add(c);
    res.on('close', () => drop(c));
    res.on('error', () => drop(c));
    write(c, ': connected\n\n');
    if (after !== null && after !== undefined) {
      const t = now();
      for (const ev of ring) {
        if (ev.seq > after && t - ev.ts <= replayWindowMs) write(c, 'data: ' + JSON.stringify(ev) + '\n\n');
      }
    }
    ensureBeat();
    return true;
  }

  /**
   * 轮询兜底：seq 比 after 大的事件（环形缓冲里最多 ringSize 条）。after 比当前 seq 还大 = 内核的状态丢过，按 0 算。
   * ★ client=native 且带对令牌（verified）才记成「原生端在轮询」—— 一个 <img src> 就能发出的 GET 不该改路由。
   */
  function recent(after = 0, client = null, verified = false) {
    if (client === 'native') {
      if (verified === true) lastNativePollAt = now();
      else noteUnverifiedNative('轮询');
    }
    const a = Number(after) > seq ? 0 : Number(after) || 0;
    return { items: ring.filter((ev) => ev.seq > a), seq };
  }

  function noteAttention(sessionId) {
    if (!sessionId) return;
    const t = now();
    attentionAt.set(String(sessionId), t);
    if (attentionAt.size > 500) {
      for (const [k, v] of attentionAt) if (t - v > 3600000) attentionAt.delete(k);
    }
  }

  /** 这个会话从 since 起有没有响过「需要操作」（回合结束时用：响过就不再补一声完成）。 */
  function attentionSince(sessionId, since) {
    if (!sessionId) return false;
    const t = attentionAt.get(String(sessionId));
    return Number.isFinite(t) && t >= since;
  }

  /**
   * 发一条事件。
   * @returns {Promise<{ emitted: boolean, event?: object, why?: string }>}
   *   why：disabled（总开关关着）/ kind-disabled（这一类关着）/ cooldown / bad-kind
   */
  async function emit({ kind, sessionId = null, title = '', text = '', source = 'turn', reason = '', test = false } = {}) {
    if (!EVENT_KINDS.includes(kind)) return { emitted: false, why: 'bad-kind' };
    const s = getSettings();
    if (!test) {
      if (!s.enabled) { stats.suppressed.disabled += 1; return { emitted: false, why: 'disabled' }; }
      if (!s.events[kind].enabled) { stats.suppressed.kindDisabled += 1; return { emitted: false, why: 'kind-disabled' }; }
      if (kind === 'attention') noteAttention(sessionId);
      const t = now();
      if (t - lastEmitAt[kind] < s.cooldownSec * 1000) { stats.suppressed.cooldown += 1; return { emitted: false, why: 'cooldown' }; }
      lastEmitAt[kind] = t;   // ★ 在等声音解析之前就占住：两个几乎同时的触发只放过一个
    }
    let audio;
    try {
      audio = await resolveAudio(kind, s, { test });
    } catch (e) {
      audio = { url: chimeUrl(kind), mode: 'chime', fallback: 'chime', fallbackReason: String((e && e.message) || e), fallbackCause: 'resolve-error' };
    }
    const cur = getSettings();   // 合成可能花了几秒，这期间改过的音量 / 播放端以最新的为准
    seq += 1;
    try { saveSeq(seq); } catch { /* seq 落不了盘不影响这一条发出去 */ }
    const ev = {
      type: 'notify',
      seq,
      kind,
      sessionId: sessionId ? String(sessionId) : null,
      title: clip(title, 60),
      text: clip(text, 160),
      audio: { url: audio.url, volume: cur.volume, mode: audio.mode || 'chime' },
      sink: sinkFor(cur.playOn),
      ts: now(),
      source: String(source || ''),
    };
    if (reason) ev.reason = String(reason);
    if (audio.fallback) {
      ev.fallback = audio.fallback;
      if (audio.fallbackReason) ev.fallbackReason = clip(audio.fallbackReason, 160);
    }
    if (test) ev.test = true;
    ring.push(ev);
    while (ring.length > ringSize) ring.shift();
    lastEvent = ev;
    stats.emitted += 1;
    const line = 'data: ' + JSON.stringify(ev) + '\n\n';
    for (const c of [...clients]) write(c, line);
    const fb = ev.fallback ? '，' + (FALLBACK_LOG[audio.fallbackCause] || '声音没解析出来，改用默认提示音') : '';
    log(kind + ' → ' + ev.sink + '（第 ' + seq + ' 条' + fb + (test ? '，测试' : '') + '）');
    return { emitted: true, event: ev };
  }

  function view() {
    const s = getSettings();
    return {
      clients: counts(),
      nativePolling: (now() - lastNativePollAt) < nativeWindowMs,
      sinkNow: sinkFor(s.playOn),
      seq,
      lastEvent,
      stats: { emitted: stats.emitted, suppressed: { ...stats.suppressed } },
    };
  }

  function dispose() {
    for (const c of [...clients]) drop(c);
    if (beat) { clearInterval(beat); beat = null; }
  }

  return { addClient, recent, emit, attentionSince, sinkFor, counts, view, dispose, get seq() { return seq; } };
}
