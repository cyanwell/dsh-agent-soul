// 手机通道配对 —— 一次性配对码换「每台设备一个长期凭证」（2026-12-02 审阅补）
// ============================================================================
// ★ 为什么要有：手机通道绑 0.0.0.0，而 /api/send 会**叫醒 agent 循环**（agent 有 run_shell /
//   edit_file）。没有认证 = 同一局域网（公司 / 宿舍 / 咖啡店 Wi-Fi）里任何人都能替你给 agent 下指令。
//
// ★ 旧注释里不加口令的理由是对的：「固定口令要落进 config.json，转发一次配置截图就没了」。
//   所以这里**不用固定口令**，而是配对：
//     ① 电脑端（7310，本机 + 主 token 保护）点「生成配对码」→ 6 位数字，10 分钟有效、只能用一次；
//     ② 手机打开局域网地址 → 输入配对码 → 换到一个随机 24 字节的设备凭证（HttpOnly Cookie）；
//     ③ 凭证只以 sha256 落盘（<dataDir>/chat-devices.json）—— 文件被看到也拿不到凭证本身；
//     ④ 防猜：每个来源 IP 对同一个码最多猜 5 次（之后这个 IP 连对的码也不认），全局猜错 30 次码作废；
//        失败一律回同一句话 —— 不告诉对方「现在有没有码」「还剩几次」；
//     ⑤ 电脑端可撤销单台或全部设备。
//   没有任何秘密进 config.json，截图转发也带不走能用的东西。
// ★ 残余风险（写在 README 里）：手机通道是明文 HTTP，不可信的 Wi-Fi 上凭证可能被嗅探后重放 ——
//   只在自己的局域网里用；不放心就随时撤销。
// ★ 2026-12-02 复核修：先落盘、成功了再换内存（以前先清内存后写盘，写盘失败时界面显示已撤销、
//   重启后设备复活）；Windows 上偶发的 EPERM（杀毒 / 备份软件占用）重试 3 次。
import fs from 'node:fs';
import path from 'node:path';
import crypto from 'node:crypto';

export const PAIR_CODE_TTL_MS = 10 * 60 * 1000;
export const PAIR_MAX_ATTEMPTS_PER_IP = 5;
export const PAIR_MAX_ATTEMPTS_TOTAL = 30;
export const CHAT_COOKIE = 'as_chat';
/** 所有失败都回这一句（不区分「没码 / 过期 / 猜错 / 已作废」—— 那些差别对猜码的人才有用）。 */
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
 * 设备名只留可见字符：控制字符（Cc）、格式字符（Cf：零宽、双向覆盖 / 隔离符、软连字符、Tag 字符 …）、
 * 行 / 段分隔符，以及 Unicode 标成「默认可忽略」的字符（U+034F、U+3164 一类看不见的填充字）一律换成空格。
 * 按码点截断（不会截出半个 emoji）。
 * ★ 第二轮复核修：以前是手列的几段区间，漏了 U+061C、U+180E、U+00AD、U+034F、U+FFF9–FFFB、Tag 字符、U+3164。
 */
export function cleanLabel(label) {
  const s = String(label || '')
    .replace(/[\p{Cc}\p{Cf}\p{Zl}\p{Zp}\p{Default_Ignorable_Code_Point}]/gu, ' ')
    .replace(/\s+/g, ' ').trim();
  return Array.from(s).slice(0, 60).join('').trim() || '手机';
}

/**
 * 从请求里取**所有**候选凭证：每一个 as_chat Cookie（同名 Cookie 可能有多个 —— 过期的在前、有效的在后）
 * 与 X-Chat-Token 头（curl / 脚本用）。任何一个有效就算认证通过。
 */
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
  return out.filter(Boolean);
}
/** 兼容旧调用：第一个候选。 */
export function presentedChatToken(req) { return presentedChatTokens(req)[0] || ''; }

/** 配对成功后下发的 Cookie：HttpOnly（页面脚本读不到）、SameSite=Strict（别的网站带不上）。 */
export function chatCookieHeader(token, maxAgeSec = 365 * 24 * 3600) {
  return CHAT_COOKIE + '=' + encodeURIComponent(token) + '; Path=/; HttpOnly; SameSite=Strict; Max-Age=' + maxAgeSec;
}

export function createChatPairing({ dataDir, now = () => Date.now(), log = () => {}, fsImpl = fs } = {}) {
  if (!dataDir) throw new Error('createChatPairing: dataDir required (devices file lives there)');
  const file = path.join(dataDir, 'chat-devices.json');
  // ★ 第二轮复核修：读不出（被杀毒 / 备份软件占用、权限）≠ 没有设备。以前一律当成「零台设备」且不吭声，
  //   之后再配对一台就把文件覆盖掉 —— 已配对的手机永久失效（实测）。
  //   现在：文件不存在才是「还没配对过」；别的读错误重试 3 次，仍失败就记下 loadError：
  //   这期间谁都不认（fail-closed），**也不写盘**（不覆盖读不出来的那份），之后用到时再试着读（最多每 5 秒一次）。
  let loadError = null;
  let lastRetryAt = 0;
  let devices = load();
  let pending = null;   // { code, expiresAt, perIp: Map<ip, n>, total }
  let lastBurnedAt = null;

  function load() {
    let text = null;
    let lastErr = null;
    for (let i = 0; i < 3; i++) {
      try { text = fsImpl.readFileSync(file, 'utf8'); lastErr = null; break; }
      catch (e) {
        if (e && e.code === 'ENOENT') { loadError = null; return []; }   // 没有文件 = 还没配对过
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
      // 损坏的文件按「零台设备」处理（fail-closed：谁都不认），但要说出来 —— 不然用户只会看到「手机掉线了」
      log('⚠ ' + file + ' 解析失败，按「没有已配对设备」处理（需要重新配对）：' + String((e && e.message) || e).slice(0, 120));
      return [];
    }
  }
  /** 上次读失败时，隔一会儿再读一次（最多每 5 秒一次）。 */
  function retryLoad() {
    if (!loadError) return;
    const t = now();
    if (t - lastRetryAt < 5000) return;
    lastRetryAt = t;
    devices = load();
  }
  /** 写盘；失败抛错（调用方据此不改内存）。读不出旧文件时不写（免得覆盖）—— 撤销全部（force）除外。 */
  function save(next, { force = false } = {}) {
    if (loadError && !force) {
      lastRetryAt = 0;
      retryLoad();
      if (loadError) throw Object.assign(new Error('设备文件读不出来（' + loadError + '），先不写 —— 免得覆盖已配对的设备'), { code: 'PERSIST_FAILED' });
      // 读回来了：在读回来的那份上重做这次改动（调用方传进来的 next 是基于「零台设备」算的）
      throw Object.assign(new Error('设备文件刚刚恢复可读，请重试一次'), { code: 'PERSIST_FAILED' });
    }
    fsImpl.mkdirSync(path.dirname(file), { recursive: true });
    const tmp = file + '.tmp-' + process.pid;
    try {
      fsImpl.writeFileSync(tmp, JSON.stringify({ version: 1, devices: next }, null, 2), { mode: 0o600 });
      let lastErr = null;
      for (let i = 0; i < 3; i++) {
        try { fsImpl.renameSync(tmp, file); return; } catch (e) { lastErr = e; if (!e || (e.code !== 'EPERM' && e.code !== 'EBUSY' && e.code !== 'EACCES')) break; sleepSync(50); }
      }
      throw lastErr;
    } catch (e) {
      try { fsImpl.unlinkSync(tmp); } catch {}
      throw Object.assign(new Error('设备文件写不进去：' + String((e && e.message) || e)), { code: 'PERSIST_FAILED' });
    }
  }
  const publicDevice = (d) => ({ id: d.id, label: d.label, createdAt: d.createdAt, lastSeenAt: d.lastSeenAt || null });

  /** 生成新配对码（旧的立即作废）。 */
  function newCode() {
    const code = String(crypto.randomInt(0, 1000000)).padStart(6, '0');
    pending = { code, expiresAt: now() + PAIR_CODE_TTL_MS, perIp: new Map(), total: 0 };
    log('手机配对码已生成（10 分钟有效，单次）');
    return { code, expiresAt: new Date(pending.expiresAt).toISOString(), ttlSec: PAIR_CODE_TTL_MS / 1000, maxAttemptsPerDevice: PAIR_MAX_ATTEMPTS_PER_IP };
  }

  /**
   * 用配对码换设备凭证。凭证明文只在这一次返回值里出现。
   * 失败一律返回 PAIR_FAILED（不暴露原因）；写盘失败抛 PERSIST_FAILED。
   */
  function redeem(code, label, { remote = 'unknown' } = {}) {
    retryLoad();
    if (!pending) return PAIR_FAILED;
    if (now() > pending.expiresAt) { pending = null; return PAIR_FAILED; }
    const tried = pending.perIp.get(remote) || 0;
    if (tried >= PAIR_MAX_ATTEMPTS_PER_IP) return PAIR_FAILED;   // 这个来源已经猜够了：连对的码也不认
    if (!safeEq(String(code || '').trim(), pending.code)) {
      pending.perIp.set(remote, tried + 1);
      pending.total += 1;
      if (pending.total >= PAIR_MAX_ATTEMPTS_TOTAL) {
        // ★ 残余风险（写在 README）：局域网里的人换几个源地址，各猜 5 次就能把码猜作废 —— 主人得重新生成。
        //   电脑端配对页会显示「上一个配对码因猜错过多被作废」（lastBurnedAt），至少知道发生了什么。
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
    save(next);                 // 先落盘；失败就抛，内存与配对码都不动（还能再试）
    devices = next;
    pending = null;
    log('手机已配对：' + dev.label + '（' + dev.id + '）');
    return { ok: true, token, device: publicDevice(dev) };
  }

  /** 校验候选凭证（单个或数组）；任一有效返回设备（并在内存里记最近出现时间）。 */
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
    save([], { force: true });   // 目标就是「一台都不留」：旧文件读不出时也照写
    loadError = null;
    devices = [];
    pending = null;
    log('已撤销全部手机配对（' + n + ' 台）');
    return n;
  }

  /** 撤销一台；返回是否找到。 */
  function revoke(id) {
    retryLoad();
    const next = devices.filter((d) => d.id !== String(id || ''));
    if (next.length === devices.length) return false;
    save(next);
    devices = next;
    log('已撤销手机：' + id);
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

  return { newCode, redeem, verify, revoke, revokeAll, view, file };
}
