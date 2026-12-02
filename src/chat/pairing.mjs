// 手机通道配对 —— 一次性配对码换「每台设备一个长期凭证」（2026-12-02 审阅补）
// ============================================================================
// ★ 为什么要有：手机通道绑 0.0.0.0，而 /api/send 会**叫醒 agent 循环**（agent 有 run_shell /
//   edit_file）。没有认证 = 同一局域网（公司 / 宿舍 / 咖啡店 Wi-Fi）里任何人都能替你给 agent 下指令。
//
// ★ 旧注释里不加口令的理由是对的：「固定口令要落进 config.json，转发一次配置截图就没了」。
//   所以这里**不用固定口令**，而是配对：
//     ① 电脑端（7310，本机 + 主 token 保护）点「生成配对码」→ 6 位数字，10 分钟有效、只能用一次；
//     ② 手机打开局域网地址 → 输入配对码 → 换到一个随机 24 字节的设备凭证（HttpOnly Cookie）；
//     ③ 凭证只以 sha256 落盘（<dataDir>/chat-devices.json，0600）—— 文件被看到也拿不到凭证本身；
//     ④ 配对码猜错 5 次即作废（局域网暴力猜：每生成一次码最多 5 次机会，一百万分之五）；
//     ⑤ 电脑端可一键撤销全部设备。
//   没有任何秘密进 config.json，截图转发也带不走能用的东西。
import fs from 'node:fs';
import path from 'node:path';
import crypto from 'node:crypto';

export const PAIR_CODE_TTL_MS = 10 * 60 * 1000;
export const PAIR_MAX_ATTEMPTS = 5;
export const CHAT_COOKIE = 'as_chat';

const sha256 = (s) => crypto.createHash('sha256').update(String(s)).digest('hex');

function safeEq(a, b) {
  const x = Buffer.from(String(a || ''));
  const y = Buffer.from(String(b || ''));
  if (x.length !== y.length || x.length === 0) return false;
  try { return crypto.timingSafeEqual(x, y); } catch { return false; }
}

/** 从请求里取设备凭证：Cookie as_chat 优先，其次 X-Chat-Token 头（curl / 脚本用）。 */
export function presentedChatToken(req) {
  const h = (req && req.headers) || {};
  const raw = String(h.cookie || '');
  for (const part of raw.split(';')) {
    const i = part.indexOf('=');
    if (i < 0) continue;
    if (part.slice(0, i).trim() === CHAT_COOKIE) {
      try { return decodeURIComponent(part.slice(i + 1).trim()); } catch { return part.slice(i + 1).trim(); }
    }
  }
  const x = h['x-chat-token'];
  return x ? String(Array.isArray(x) ? x[0] : x).trim() : '';
}

/** 配对成功后下发的 Cookie：HttpOnly（页面脚本读不到）、SameSite=Strict（别的网站带不上）。 */
export function chatCookieHeader(token, maxAgeSec = 365 * 24 * 3600) {
  return CHAT_COOKIE + '=' + encodeURIComponent(token) + '; Path=/; HttpOnly; SameSite=Strict; Max-Age=' + maxAgeSec;
}

export function createChatPairing({ dataDir, now = () => Date.now(), log = () => {} } = {}) {
  if (!dataDir) throw new Error('createChatPairing: dataDir required (devices file lives there)');
  const file = path.join(dataDir, 'chat-devices.json');
  let devices = load();
  let pending = null;   // { code, expiresAt, attempts }

  function load() {
    try {
      const j = JSON.parse(fs.readFileSync(file, 'utf8').replace(/^\uFEFF/, ''));
      return Array.isArray(j && j.devices) ? j.devices.filter((d) => d && typeof d.hash === 'string' && d.hash.length === 64) : [];
    } catch { return []; }
  }
  function save() {
    fs.mkdirSync(path.dirname(file), { recursive: true });
    const tmp = file + '.tmp-' + process.pid;
    fs.writeFileSync(tmp, JSON.stringify({ version: 1, devices }, null, 2), { mode: 0o600 });
    fs.renameSync(tmp, file);
  }
  const publicDevice = (d) => ({ id: d.id, label: d.label, createdAt: d.createdAt, lastSeenAt: d.lastSeenAt || null });

  /** 生成新配对码（旧的立即作废）。 */
  function newCode() {
    const code = String(crypto.randomInt(0, 1000000)).padStart(6, '0');
    pending = { code, expiresAt: now() + PAIR_CODE_TTL_MS, attempts: 0 };
    log('手机配对码已生成（10 分钟有效，单次）');
    return { code, expiresAt: new Date(pending.expiresAt).toISOString(), ttlSec: PAIR_CODE_TTL_MS / 1000, maxAttempts: PAIR_MAX_ATTEMPTS };
  }

  /** 用配对码换设备凭证。凭证明文只在这一次返回值里出现。 */
  function redeem(code, label) {
    if (!pending) return { ok: false, error: 'NO_ACTIVE_CODE', hint: '电脑上还没有生成配对码（或已用过 / 已过期）' };
    if (now() > pending.expiresAt) { pending = null; return { ok: false, error: 'CODE_EXPIRED', hint: '配对码已过期，请在电脑上重新生成' }; }
    pending.attempts += 1;
    if (!safeEq(String(code || '').trim(), pending.code)) {
      const left = PAIR_MAX_ATTEMPTS - pending.attempts;
      if (left <= 0) pending = null;
      return left <= 0
        ? { ok: false, error: 'CODE_BURNED', attemptsLeft: 0, hint: '输错次数过多，这个配对码已作废，请在电脑上重新生成' }
        : { ok: false, error: 'CODE_MISMATCH', attemptsLeft: left, hint: '配对码不对，还可以再试 ' + left + ' 次' };
    }
    pending = null;
    const token = crypto.randomBytes(24).toString('base64url');
    const dev = {
      id: crypto.randomBytes(6).toString('hex'),
      hash: sha256(token),
      label: String(label || '').replace(/[\r\n\t]/g, ' ').slice(0, 60) || '手机',
      createdAt: new Date(now()).toISOString(),
    };
    devices.push(dev);
    save();
    log('手机已配对：' + dev.label + '（' + dev.id + '）');
    return { ok: true, token, device: publicDevice(dev) };
  }

  /** 校验设备凭证；通过返回设备（并记一下最近出现时间，只在内存里）。 */
  function verify(token) {
    if (!token) return null;
    const h = sha256(token);
    const d = devices.find((x) => safeEq(x.hash, h));
    if (d) d.lastSeenAt = new Date(now()).toISOString();
    return d ? publicDevice(d) : null;
  }

  function revokeAll() {
    const n = devices.length;
    devices = [];
    pending = null;
    save();
    log('已撤销全部手机配对（' + n + ' 台）');
    return n;
  }

  function view() {
    return {
      devices: devices.map(publicDevice),
      pendingCode: pending && now() <= pending.expiresAt
        ? { expiresAt: new Date(pending.expiresAt).toISOString(), attemptsLeft: PAIR_MAX_ATTEMPTS - pending.attempts }
        : null,
    };
  }

  return { newCode, redeem, verify, revokeAll, view, file };
}
