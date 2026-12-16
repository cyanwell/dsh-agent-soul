// 手机通道配对 —— 一次性配对码换「每台设备一个长期凭证」（2026-12-02 审阅补）
// ============================================================================
// ① 电脑端（7310，本机 + 主 token 保护）点「生成配对码」→ 6 位数字，10 分钟有效、只能用一次；
// ② 手机打开局域网地址 → 输入配对码 → 换到一个随机 24 字节的设备凭证（HttpOnly + SameSite=Strict Cookie）；
// ③ 凭证只以 sha256 落盘（<dataDir>/chat-devices.json）—— 先落盘、成功再改内存；读不出旧文件时 fail-closed 且绝不覆盖；
// ④ 防猜：每个来源 IP 对同一个码最多猜 5 次，全局猜错 30 次码作废；失败一律回 PAIR_FAILED；
// ⑤ 电脑端可撤销单台或全部设备。
import fs from 'node:fs';
import path from 'node:path';
import crypto from 'node:crypto';

export const PAIR_CODE_TTL_MS = 10 * 60 * 1000;
export const PAIR_MAX_ATTEMPTS_PER_IP = 5;
export const PAIR_MAX_ATTEMPTS_TOTAL = 30;
export const CHAT_COOKIE = 'as_chat';

export const PAIR_FAILED = Object.freeze({
  ok: false, error: 'PAIRING_FAILED',
  hint: '配对失败：配对码不对、已过期或已用过。请在电脑上（设置 → 手机配对）重新生成后再试。',
});

const sha256 = (s) => crypto.createHash('sha256').update(String(s)).digest('hex');

function safeEq(a, b) {
  const x = Buffer.from(String(a || ''));
  const y = Buffer.from(String(b || ''));
  if (x.length !== y.length || x.length === 0) return false;
  try { return crypto.timingSafeEqual(x, y); } catch { return false; }
}

function sleepSync(ms) {
  try { Atomics.wait(new Int32Array(new SharedArrayBuffer(4)), 0, 0, ms); } catch {}
}

/**
 * 设备名只留可见字符：控制字符、格式字符、行/段分隔符与 Default_Ignorable_Code_Point 一律换成空格，按码点截断。
 */
export function cleanLabel(label) {
  const s = String(label || '')
    .replace(/[\p{Cc}\p{Cf}\p{Zl}\p{Zp}\p{Default_Ignorable_Code_Point}]/gu, ' ')
    .replace(/\s+/g, ' ').trim();
  return Array.from(s).slice(0, 60).join('').trim() || '手机';
}

/** 从请求里取所有候选凭证：每一个 as_chat Cookie、X-Chat-Token 头与 Authorization: Bearer 头。任何一个有效就算认证通过。 */
export function presentedChatTokens(req) {
  const h = (req && req.headers) || {};
  const out = [];
  const raw = Array.isArray(h.cookie) ? h.cookie.join(';') : String(h.cookie || '');
  for (const part of raw.split(';')) {
    const i = part.indexOf('=');
    if (i < 0 || part.slice(0, i).trim() !== CHAT_COOKIE) continue;
    const v = part.slice(i + 1).trim();
    try { out.push(decodeURIComponent(v)); } catch { out.push(v); }
  }
  const x = h['x-chat-token'];
  if (x) out.push(String(Array.isArray(x) ? x[0] : x).trim());
  const auth = h.authorization;
  if (auth) {
    const first = String(Array.isArray(auth) ? auth[0] : auth).trim();
    const m = /^Bearer\s+(.+)$/i.exec(first);
    if (m && m[1] && m[1].trim()) out.push(m[1].trim());
  }
  return out.filter(Boolean);
}

/** 构造配对 QR 载荷（供桌面端/网页渲染二维码及手机端一键解析配对，含「电脑为主」推荐）。 */
export function buildPairingQrPayload({
  code,
  expiresAt,
  urls = [],
  wsPath = '/api/acp/ws',
  recallPath = '/api/memory/recall',
  memsyncPath = '/api/memory',
  syncRole = 'pc-primary',
} = {}) {
  const cleanUrls = Array.isArray(urls)
    ? urls.map((u) => String(u || '').trim()).filter(Boolean)
    : [];
  return {
    v: 1,
    code: String(code || '').trim(),
    urls: cleanUrls,
    wsPath: String(wsPath || '/api/acp/ws'),
    recallPath: String(recallPath || '/api/memory/recall'),
    memsyncPath: String(memsyncPath || '/api/memory'),
    syncRole: String(syncRole || 'pc-primary'),
    expiresAt: expiresAt ? String(expiresAt) : null,
  };
}

/** 兼容旧调用：第一个候选。 */
export function presentedChatToken(req) { return presentedChatTokens(req)[0] || ''; }

/** 配对成功后下发的 Cookie：HttpOnly、SameSite=Strict。 */
export function chatCookieHeader(token, maxAgeSec = 365 * 24 * 3600) {
  return CHAT_COOKIE + '=' + encodeURIComponent(token) + '; Path=/; HttpOnly; SameSite=Strict; Max-Age=' + maxAgeSec;
}

export function createChatPairing({ dataDir, now = () => Date.now(), log = () => {}, fsImpl = fs } = {}) {
  if (!dataDir) throw new Error('createChatPairing: dataDir required (devices file lives there)');
  const file = path.join(dataDir, 'chat-devices.json');
  let loadError = null;
  let lastRetryAt = 0;
  let devices = load();
  let pending = null;   // { code, expiresAt, perIp: Map<ip, n>, total }
  let lastBurnedAt = null;
  const revokeListeners = new Set();

  function notifyRevoke(event) {
    for (const fn of [...revokeListeners]) {
      try { fn(event); } catch {}
    }
  }

  function onRevoke(fn) {
    if (typeof fn !== 'function') return () => {};
    revokeListeners.add(fn);
    return () => { revokeListeners.delete(fn); };
  }

  function isDeviceValid(deviceId) {
    retryLoad();
    if (loadError) return false;
    const target = String(deviceId || '').trim();
    if (!target) return false;
    return devices.some((d) => d.id === target);
  }

  function load() {
    let text = null;
    let lastErr = null;
    for (let i = 0; i < 3; i++) {
      try { text = fsImpl.readFileSync(file, 'utf8'); lastErr = null; break; }
      catch (e) {
        if (e && e.code === 'ENOENT') { loadError = null; return []; }
        lastErr = e;
        sleepSync(50);
      }
    }
    if (lastErr) {
      loadError = String((lastErr && lastErr.code) || (lastErr && lastErr.message) || lastErr);
      log('⚠ ' + file + ' 读不出（' + loadError + '）—— 暂时谁都不认、也不改这个文件；稍后会再试');
      return [];
    }
    loadError = null;
    try {
      const j = JSON.parse(text.replace(/^\ufeff/, ''));
      return Array.isArray(j && j.devices) ? j.devices.filter((d) => d && typeof d.hash === 'string' && d.hash.length === 64) : [];
    } catch (e) {
      log('⚠ ' + file + ' 解析失败，按「没有已配对设备」处理（需要重新配对）：' + String((e && e.message) || e).slice(0, 120));
      return [];
    }
  }

  function retryLoad() {
    if (!loadError) return;
    const t = now();
    if (t - lastRetryAt < 5000) return;
    lastRetryAt = t;
    devices = load();
  }

  function save(next, { force = false } = {}) {
    if (loadError && !force) {
      lastRetryAt = 0;
      retryLoad();
      if (loadError) throw Object.assign(new Error('设备文件读不出来（' + loadError + '），先不写 —— 免得覆盖已配对的设备'), { code: 'PERSIST_FAILED' });
      throw Object.assign(new Error('设备文件刚刚恢复可读，请重试一次'), { code: 'PERSIST_FAILED' });
    }
    fsImpl.mkdirSync(path.dirname(file), { recursive: true });
    const tmp = file + '.tmp-' + process.pid;
    try {
      fsImpl.writeFileSync(tmp, JSON.stringify({ version: 1, devices: next }, null, 2), { mode: 0o600 });
      let lastErr = null;
      for (let i = 0; i < 3; i++) {
        try { fsImpl.renameSync(tmp, file); return; } catch (e) {
          lastErr = e;
          if (!e || (e.code !== 'EPERM' && e.code !== 'EBUSY' && e.code !== 'EACCES')) break;
          sleepSync(50);
        }
      }
      throw lastErr;
    } catch (e) {
      try { fsImpl.unlinkSync(tmp); } catch {}
      throw Object.assign(new Error('设备文件写不进去：' + String((e && e.message) || e)), { code: 'PERSIST_FAILED' });
    }
  }

  const publicDevice = (d) => ({ id: d.id, label: d.label, createdAt: d.createdAt, lastSeenAt: d.lastSeenAt || null });

  function newCode() {
    const code = String(crypto.randomInt(0, 1000000)).padStart(6, '0');
    pending = { code, expiresAt: now() + PAIR_CODE_TTL_MS, perIp: new Map(), total: 0 };
    log('手机配对码已生成（10 分钟有效，单次）');
    return { code, expiresAt: new Date(pending.expiresAt).toISOString(), ttlSec: PAIR_CODE_TTL_MS / 1000, maxAttemptsPerDevice: PAIR_MAX_ATTEMPTS_PER_IP };
  }

  function redeem(code, label, { remote = 'unknown' } = {}) {
    retryLoad();
    if (!pending) return PAIR_FAILED;
    if (now() > pending.expiresAt) { pending = null; return PAIR_FAILED; }
    const tried = pending.perIp.get(remote) || 0;
    if (tried >= PAIR_MAX_ATTEMPTS_PER_IP) return PAIR_FAILED;
    if (!safeEq(String(code || '').trim(), pending.code)) {
      pending.perIp.set(remote, tried + 1);
      pending.total += 1;
      if (pending.total >= PAIR_MAX_ATTEMPTS_TOTAL) {
        pending = null;
        lastBurnedAt = new Date(now()).toISOString();
        log('配对码猜错次数过多，已作废');
      }
      return PAIR_FAILED;
    }
    const token = crypto.randomBytes(24).toString('base64url');
    const dev = {
      id: crypto.randomBytes(6).toString('hex'),
      hash: sha256(token),
      label: cleanLabel(label),
      createdAt: new Date(now()).toISOString(),
    };
    const next = [...devices, dev];
    save(next);
    devices = next;
    pending = null;
    log('手机已配对：' + dev.label + '（' + dev.id + '）');
    return { ok: true, token, device: publicDevice(dev) };
  }

  function verify(tokens) {
    retryLoad();
    const list = Array.isArray(tokens) ? tokens : [tokens];
    for (const t of list) {
      if (!t) continue;
      const h = sha256(t);
      const d = devices.find((x) => safeEq(x.hash, h));
      if (d) { d.lastSeenAt = new Date(now()).toISOString(); return publicDevice(d); }
    }
    return null;
  }

  function revokeAll() {
    const n = devices.length;
    const ids = devices.map((d) => d.id);
    save([], { force: true });
    loadError = null;
    devices = [];
    pending = null;
    log('已撤销全部手机配对（' + n + ' 台）');
    notifyRevoke({ type: 'all', ids });
    return n;
  }

  function revoke(id) {
    retryLoad();
    const targetId = String(id || '');
    const next = devices.filter((d) => d.id !== targetId);
    if (next.length === devices.length) return false;
    save(next);
    devices = next;
    log('已撤销手机：' + targetId);
    notifyRevoke({ type: 'device', id: targetId });
    return true;
  }

  function view() {
    retryLoad();
    return {
      devices: devices.map(publicDevice),
      pendingCode: pending && now() <= pending.expiresAt
        ? { expiresAt: new Date(pending.expiresAt).toISOString(), attemptsLeft: PAIR_MAX_ATTEMPTS_TOTAL - pending.total }
        : null,
      lastBurnedAt,
      ...(loadError ? { loadError: '设备文件读不出（' + loadError + '）：暂时谁都不认，稍后会自动再读' } : {}),
    };
  }

  return { newCode, redeem, verify, isDeviceValid, onRevoke, revoke, revokeAll, view, file };
}
