// src/presence/envelope.mjs —— AgentSoul v4 Wave 8 多通道同构 Envelope、硬安全防火墙、原始字节 Webhook 验签与诚实媒体校验
// ============================================================================
// 核心保障：
//   1. 同构归一化 Envelope（P1-04 / P0-04）：
//      修复空串回退截断、精准识别 Telegram/Discord/OneBot/Webhook/Federation 群与频道、
//      按通道隔离主人 ID 池、补齐 adapter_version/trace_id/source_at、无平台时间用稳定内容指纹（绝不用 Date.now()）、
//      服务端生成不可逆 rawPtr（绝不透出客户端提交的 rawPtr）；
//   2. 不可绕过安全防火墙（P1-05）：
//      严禁嵌套 safety 覆盖外层 domain/identityDomain，未知域一律 fail-closed 拒绝，
//      社会隔离域硬锁定只读 ECHO 工具白名单并强制覆写 track=false, redact=true；
//   3. Webhook 原始字节 HMAC-SHA256 + 限流 + 有界持久防重放（P0-07 / P1-08 / P1-09）：
//      对原始 Buffer + 规范无歧义元数据（version/channelId/source/integer timestamp/strict nonce）验签，
//      通过 resolveSecretRef 读取密钥（零明文配置），支持 rateLimitPerMin 与跨重启持久有界 nonce 账；
//   4. 媒体引用诚实状态（P1-10）：
//      未携带真实限长字节的 URL/本地路径引用严格标为 status='pending_fetch', validated=false；
//      完善 IPv4/IPv6 转换与私网/回环/元数据阻断，严格校验 bytes 类型与真实魔数。

import crypto from 'node:crypto';
import fs from 'node:fs';
import net from 'node:net';
import path from 'node:path';
import {
  SOCIAL_ISOLATED_ECHO_TOOLS,
  PRIVATE_FILE_MODE,
  atomicWriteJson,
  presenceDirOf,
  resolveSecretRef,
} from './config.mjs';

export const PRESENCE_ENVELOPE_SCHEMA = 'agentsoul.presence.envelope/v1';
export const PRESENCE_ADAPTER_VERSION = 'presence-v4.0';
export const WEBHOOK_SIGNATURE_VERSION = 'v1';

export const PRESENCE_CHANNEL_KINDS = Object.freeze([
  'onebot_qq',
  'webhook',
  'telegram',
  'discord',
  'federation_internal',
]);
const CHANNEL_KIND_SET = new Set(PRESENCE_CHANNEL_KINDS);

export const IDENTITY_DOMAINS = Object.freeze([
  'owner_private',
  'social_isolated',
  'internal_federation',
]);
const IDENTITY_DOMAIN_SET = new Set(IDENTITY_DOMAINS);

export const SOCIAL_ISOLATED_TOOL_WHITELIST = Object.freeze([...SOCIAL_ISOLATED_ECHO_TOOLS]);
const SOCIAL_WHITELIST_SET = new Set(SOCIAL_ISOLATED_TOOL_WHITELIST);

export const DEFAULT_WEBHOOK_MAX_SKEW_MS = 5 * 60 * 1000;
export const DEFAULT_WEBHOOK_MAX_BODY_BYTES = 256 * 1024;
export const DEFAULT_WEBHOOK_NONCE_TTL_MS = 10 * 60 * 1000;
export const DEFAULT_MAX_NONCES = 50_000;

const SAFE_CHANNEL_ID_RE = /^[a-zA-Z0-9._-]{1,64}$/;
const SAFE_SOURCE_RE = /^[a-zA-Z0-9._:@/-]{1,64}$/;
const STRICT_NONCE_RE = /^[A-Za-z0-9_-]{8,96}$/;
const STRICT_INT_TS_RE = /^\d{10,13}$/;
const SAFE_TRACE_ID_RE = /^[a-zA-Z0-9._:-]{4,80}$/;

const WINDOWS_DEVICE_RE = /^(?:CON|PRN|AUX|NUL|COM[1-9]|LPT[1-9])(?:\..*)?$/i;
const SECRET_SNIPPET_RE = /(?:\b(?:sk-|sk-ant-|ghp_|gho_|ghs_|AKIA)[A-Za-z0-9_-]{8,}|\bBearer\s+[A-Za-z0-9._-]{8,})/gi;
const ABS_PATH_RE = /(?:[A-Za-z]:\\[^\s"'`]+|\/(?:Users|home|etc|var|opt|tmp|root)\/[^\s"'`]+)/gi;

export function stableStringify(value) {
  const walk = (v) => {
    if (v === null || typeof v !== 'object') return v;
    if (Array.isArray(v)) return v.map(walk);
    const out = {};
    for (const k of Object.keys(v).sort()) {
      if (v[k] !== undefined) out[k] = walk(v[k]);
    }
    return out;
  };
  return JSON.stringify(walk(value));
}

export function sha256Hex(textOrBuf) {
  return crypto.createHash('sha256').update(textOrBuf).digest('hex');
}

function firstNonEmpty(...candidates) {
  for (const val of candidates) {
    if (val === undefined || val === null) continue;
    const s = String(val).trim();
    if (s.length > 0) return s;
  }
  return '';
}

function parseOptionalIsoTimestamp(value) {
  if (value === undefined || value === null || value === '') {
    return { ok: true, iso: null };
  }
  if (typeof value === 'number') {
    if (!Number.isFinite(value) || value < 0) return { ok: false, code: 'INVALID_TIMESTAMP' };
    const ms = value < 1e11 ? Math.trunc(value * 1000) : Math.trunc(value);
    const d = new Date(ms);
    if (Number.isNaN(d.getTime()) || d.getUTCFullYear() < 1970 || d.getUTCFullYear() > 9999) {
      return { ok: false, code: 'INVALID_TIMESTAMP' };
    }
    return { ok: true, iso: d.toISOString() };
  }
  if (typeof value === 'string') {
    const s = value.trim();
    if (!s) return { ok: true, iso: null };
    if (/^\d{10,13}$/.test(s)) {
      const n = Number(s);
      const ms = s.length <= 10 ? n * 1000 : n;
      const d = new Date(ms);
      if (Number.isNaN(d.getTime())) return { ok: false, code: 'INVALID_TIMESTAMP' };
      return { ok: true, iso: d.toISOString() };
    }
    const parsed = Date.parse(s);
    if (!Number.isFinite(parsed)) return { ok: false, code: 'INVALID_TIMESTAMP' };
    const d = new Date(parsed);
    if (Number.isNaN(d.getTime()) || d.getUTCFullYear() < 1970 || d.getUTCFullYear() > 9999) {
      return { ok: false, code: 'INVALID_TIMESTAMP' };
    }
    return { ok: true, iso: d.toISOString() };
  }
  return { ok: false, code: 'INVALID_TIMESTAMP' };
}

function redactText(raw, maxLen = 4000) {
  const s = String(raw == null ? '' : raw)
    .replace(SECRET_SNIPPET_RE, '[REDACTED_SECRET]')
    .replace(ABS_PATH_RE, '<path>');
  return maxLen > 0 && s.length > maxLen ? s.slice(0, maxLen) : s;
}

// ═══════════════════════════════════════════════════════════════════════════
// 一 · 媒体 URL / 本机文件 SSRF、路径穿越、严格字节类型与魔数校验（P1-10）
// ═══════════════════════════════════════════════════════════════════════════

function parseIpv4Octets(ip) {
  const parts = String(ip || '').split('.');
  if (parts.length !== 4) return null;
  const nums = [];
  for (const p of parts) {
    if (!/^\d{1,3}$/.test(p)) return null;
    const n = Number(p);
    if (!Number.isInteger(n) || n < 0 || n > 255) return null;
    nums.push(n);
  }
  return nums;
}

function isBlockedIpv4(ip) {
  const oct = parseIpv4Octets(ip);
  if (!oct) return true;
  const [a, b, c] = oct;
  if (a === 0) return true;                          // 0.0.0.0/8
  if (a === 10) return true;                         // 10.0.0.0/8 (RFC1918)
  if (a === 100 && b >= 64 && b <= 127) return true; // 100.64.0.0/10 (CGNAT)
  if (a === 127) return true;                        // 127.0.0.0/8 (loopback)
  if (a === 169 && b === 254) return true;           // 169.254.0.0/16 (link-local & metadata)
  if (a === 172 && b >= 16 && b <= 31) return true;  // 172.16.0.0/12 (RFC1918)
  if (a === 192 && b === 0 && c === 0) return true;  // 192.0.0.0/24
  if (a === 192 && b === 0 && c === 2) return true;  // TEST-NET-1
  if (a === 192 && b === 168) return true;           // 192.168.0.0/16 (RFC1918)
  if (a === 198 && (b === 18 || b === 19)) return true; // 198.18.0.0/15
  if (a === 198 && b === 51 && c === 100) return true;  // TEST-NET-2
  if (a === 203 && b === 0 && c === 113) return true;   // TEST-NET-3
  if (a >= 224) return true;                         // multicast & reserved
  return false;
}

function expandIpv6ToWords(rawIp) {
  let ip = String(rawIp || '').trim().toLowerCase().replace(/^\[|\]$/g, '');
  const zoneIdx = ip.indexOf('%');
  if (zoneIdx >= 0) ip = ip.slice(0, zoneIdx);

  const lastColon = ip.lastIndexOf(':');
  if (lastColon >= 0 && ip.slice(lastColon + 1).includes('.')) {
    const v4 = parseIpv4Octets(ip.slice(lastColon + 1));
    if (!v4) return null;
    const hi = ((v4[0] << 8) | v4[1]).toString(16);
    const lo = ((v4[2] << 8) | v4[3]).toString(16);
    ip = `${ip.slice(0, lastColon)}:${hi}:${lo}`;
  }

  const halves = ip.split('::');
  if (halves.length > 2) return null;
  const left = halves[0] ? halves[0].split(':') : [];
  const right = halves.length === 2 && halves[1] ? halves[1].split(':') : [];
  if (halves.length === 1 && left.length !== 8) return null;
  const missing = 8 - (left.length + right.length);
  if (missing < 0) return null;
  const full = halves.length === 2
    ? [...left, ...Array(missing).fill('0'), ...right]
    : left;
  if (full.length !== 8) return null;
  const words = [];
  for (const w of full) {
    if (!/^[0-9a-f]{1,4}$/.test(w)) return null;
    words.push(parseInt(w, 16));
  }
  return words;
}

function wordsToIpv4(wHi, wLo) {
  return `${(wHi >> 8) & 0xff}.${wHi & 0xff}.${(wLo >> 8) & 0xff}.${wLo & 0xff}`;
}

function isBlockedIpv6(ip) {
  const words = expandIpv6ToWords(ip);
  if (!words) return true;
  if (words.every((w) => w === 0)) return true; // ::
  if (words.slice(0, 7).every((w) => w === 0) && words[7] === 1) return true; // ::1
  if ((words[0] & 0xfe00) === 0xfc00) return true; // fc00::/7 ULA
  if ((words[0] & 0xffc0) === 0xfe80) return true; // fe80::/10 link-local
  if ((words[0] & 0xffc0) === 0xfec0) return true; // fec0::/10 deprecated site-local
  if ((words[0] & 0xff00) === 0xff00) return true; // ff00::/8 multicast
  if (words[0] === 0x0100 && words[1] === 0 && words[2] === 0 && words[3] === 0) return true; // 100::/64 discard
  if (words[0] === 0x2001 && words[1] === 0x0db8) return true; // 2001:db8::/32 documentation
  if (words[0] === 0x2001 && words[1] === 0x0002 && words[2] === 0) return true; // 2001:2::/48 benchmark

  // IPv4-mapped ::ffff:0:0/96, IPv4-compatible ::/96, IPv4-translated ::ffff:0:0:0/96
  const isV4Mapped = words.slice(0, 5).every((w) => w === 0) && (words[5] === 0xffff || words[5] === 0x0000);
  if (isV4Mapped) return isBlockedIpv4(wordsToIpv4(words[6], words[7]));
  const isV4Translated = words.slice(0, 4).every((w) => w === 0) && words[4] === 0xffff && words[5] === 0x0000;
  if (isV4Translated) return isBlockedIpv4(wordsToIpv4(words[6], words[7]));

  // NAT64 well-known prefix 64:ff9b::/96 & local-use 64:ff9b:1::/48
  if (words[0] === 0x0064 && words[1] === 0xff9b) {
    if (words[2] === 0 && words[3] === 0 && words[4] === 0 && words[5] === 0) {
      return isBlockedIpv4(wordsToIpv4(words[6], words[7]));
    }
    if (words[2] === 0x0001) return true;
  }

  // 6to4 2002::/16 内嵌 IPv4
  if (words[0] === 0x2002) {
    return isBlockedIpv4(wordsToIpv4(words[1], words[2]));
  }

  // Teredo 2001:0000::/32（后 32 位取反为客户端 IPv4，整段统一阻断防绕过）
  if (words[0] === 0x2001 && words[1] === 0x0000) {
    return true;
  }

  return false;
}

export function isBlockedIpAddress(ip) {
  const clean = String(ip || '').trim().replace(/^\[|\]$/g, '');
  const version = net.isIP(clean);
  if (version === 4) return isBlockedIpv4(clean);
  if (version === 6) return isBlockedIpv6(clean);
  if (/^(?:0x[0-9a-f]+|\d+)$/i.test(clean)) return true;
  if (/^(?:0[0-7]+|0x[0-9a-f]+|\d+)(?:\.(?:0[0-7]+|0x[0-9a-f]+|\d+)){1,3}$/i.test(clean)) return true;
  return false;
}

function isBlockedHostname(hostname) {
  const h = String(hostname || '').trim().toLowerCase().replace(/^\[|\]$/g, '').replace(/\.$/, '');
  if (!h) return true;
  if (h === 'localhost' || h.endsWith('.localhost') || h.endsWith('.local') || h.endsWith('.internal')) return true;
  if (h === 'metadata' || h === 'metadata.google.internal' || h === 'instance-data') return true;
  if (net.isIP(h) !== 0) return isBlockedIpAddress(h);
  if (/^(?:0x[0-9a-f]+|\d+)$/i.test(h)) return true;
  if (/^(?:0[0-7]+|0x[0-9a-f]+|\d+)(?:\.(?:0[0-7]+|0x[0-9a-f]+|\d+)){1,3}$/i.test(h)) return true;
  return false;
}

export function detectSafeMediaMagic(buf) {
  if (!buf || buf.length < 4) return null;
  const b = Buffer.isBuffer(buf) ? buf : Buffer.from(buf);

  // 阻断可执行与脚本魔数
  if (b[0] === 0x4d && b[1] === 0x5a) return null; // PE/MZ
  if (b[0] === 0x7f && b[1] === 0x45 && b[2] === 0x4c && b[3] === 0x46) return null; // ELF
  if (b[0] === 0x23 && b[1] === 0x21) return null; // #!
  const asciiHead = b.subarray(0, Math.min(64, b.length)).toString('utf8').trimStart().toLowerCase();
  if (asciiHead.startsWith('<html') || asciiHead.startsWith('<!doctype') || asciiHead.startsWith('<script') || asciiHead.startsWith('<svg') || asciiHead.startsWith('<?xml')) {
    return null;
  }

  if (b.length >= 8 && b[0] === 0x89 && b[1] === 0x50 && b[2] === 0x4e && b[3] === 0x47
      && b[4] === 0x0d && b[5] === 0x0a && b[6] === 0x1a && b[7] === 0x0a) return 'image/png';
  if (b.length >= 3 && b[0] === 0xff && b[1] === 0xd8 && b[2] === 0xff) return 'image/jpeg';
  if (b.length >= 6 && b[0] === 0x47 && b[1] === 0x49 && b[2] === 0x46 && b[3] === 0x38
      && (b[4] === 0x37 || b[4] === 0x39) && b[5] === 0x61) return 'image/gif';
  if (b.length >= 12 && b.subarray(0, 4).toString('ascii') === 'RIFF' && b.subarray(8, 12).toString('ascii') === 'WEBP') return 'image/webp';
  if (b.length >= 12 && b.subarray(0, 4).toString('ascii') === 'RIFF' && b.subarray(8, 12).toString('ascii') === 'WAVE') return 'audio/wav';
  if (b.length >= 4 && b.subarray(0, 4).toString('ascii') === 'OggS') return 'audio/ogg';
  if (b.length >= 4 && b.subarray(0, 4).toString('ascii') === 'fLaC') return 'audio/flac';
  if ((b.length >= 3 && b.subarray(0, 3).toString('ascii') === 'ID3')
      || (b[0] === 0xff && (b[1] === 0xfb || b[1] === 0xf3 || b[1] === 0xf2))) return 'audio/mpeg';
  return null;
}

function normComparePath(p) {
  const s = path.resolve(p).replace(/\\/g, '/').replace(/\/+$/, '');
  return process.platform === 'win32' ? s.toLowerCase() : s;
}

/**
 * 校验单条媒体引用（P1-10）：
 * - 未携带真实限长字节的 URL / 本地路径只能标为 status='pending_fetch', validated=false；
 * - 携带了 ref.bytes 但非 Buffer/Uint8Array 立即拒绝 MEDIA_INVALID_BYTES_TYPE；
 * - 仅真实字节通过长度上限 + 魔数 + 声明 MIME 校验后才标为 status='verified_bytes', validated=true。
 */
export function validateMediaRef(ref, { allowedLocalRoot = null, maxBytes = 10 * 1024 * 1024 } = {}) {
  if (!ref || typeof ref !== 'object' || Array.isArray(ref)) {
    return { ok: false, code: 'MEDIA_INVALID_REF', error: '媒体引用必须为对象' };
  }

  const kind = String(ref.kind || 'image').trim().toLowerCase();
  const declaredMime = ref.mime ? String(ref.mime).trim().toLowerCase() : null;
  let validatedUrl = null;
  let validatedRelPath = null;

  if (ref.url != null && String(ref.url).trim() !== '') {
    const rawUrl = String(ref.url).trim();
    let parsed;
    try {
      parsed = new URL(rawUrl);
    } catch {
      return { ok: false, code: 'MEDIA_URL_INVALID', error: '媒体 URL 格式不合法' };
    }
    const proto = parsed.protocol.toLowerCase();
    if (proto !== 'http:' && proto !== 'https:') {
      return { ok: false, code: 'MEDIA_SSRF_BLOCKED', error: '不允许的媒体 URL 协议' };
    }
    if (parsed.username || parsed.password) {
      return { ok: false, code: 'MEDIA_SSRF_BLOCKED', error: '媒体 URL 禁止携带认证信息' };
    }
    if (isBlockedHostname(parsed.hostname)) {
      return { ok: false, code: 'MEDIA_SSRF_BLOCKED', error: '禁止访问私网、回环、链路本地或元数据主机' };
    }
    if (Array.isArray(ref.resolvedIps)) {
      for (const ip of ref.resolvedIps) {
        if (isBlockedIpAddress(ip)) {
          return { ok: false, code: 'MEDIA_SSRF_BLOCKED', error: '媒体解析地址命中受限内网段' };
        }
      }
    }
    validatedUrl = parsed.toString();
  }

  if (ref.localPath != null && String(ref.localPath).trim() !== '') {
    const rawPath = String(ref.localPath).trim();
    if (/[\x00-\x1f\x7f]/.test(rawPath)) {
      return { ok: false, code: 'MEDIA_PATH_TRAVERSAL', error: '媒体路径包含非法控制字符' };
    }
    if (!allowedLocalRoot || typeof allowedLocalRoot !== 'string' || !allowedLocalRoot.trim()) {
      return { ok: false, code: 'MEDIA_LOCAL_ROOT_REQUIRED', error: '未配置受限媒体根目录，拒绝访问本机文件' };
    }
    const segments = rawPath.replace(/\\/g, '/').split('/');
    for (const seg of segments) {
      if (seg === '..' || WINDOWS_DEVICE_RE.test(seg)) {
        return { ok: false, code: 'MEDIA_PATH_TRAVERSAL', error: '媒体路径包含穿越或保留设备名' };
      }
    }
    const rootResolved = fs.existsSync(allowedLocalRoot)
      ? fs.realpathSync(allowedLocalRoot)
      : path.resolve(allowedLocalRoot);
    const rootNorm = normComparePath(rootResolved);
    if (path.isAbsolute(rawPath) && !normComparePath(rawPath).startsWith(rootNorm + '/')) {
      return { ok: false, code: 'MEDIA_PATH_TRAVERSAL', error: '绝对媒体路径越出受限根目录' };
    }
    const candidate = path.isAbsolute(rawPath)
      ? path.resolve(rawPath)
      : path.resolve(rootResolved, rawPath);
    const candidateReal = fs.existsSync(candidate) ? fs.realpathSync(candidate) : candidate;
    const candNorm = normComparePath(candidateReal);
    if (candNorm !== rootNorm && !candNorm.startsWith(rootNorm + '/')) {
      return { ok: false, code: 'MEDIA_PATH_TRAVERSAL', error: '媒体文件解析路径逃逸出受限目录' };
    }
    validatedRelPath = path.relative(rootResolved, candidateReal).replace(/\\/g, '/');
  }

  // 严格校验 bytes 与 base64 类型（绝不放过错误类型）
  let sampleBuf = null;
  if (Object.prototype.hasOwnProperty.call(ref, 'bytes') && ref.bytes !== undefined && ref.bytes !== null) {
    if (!(Buffer.isBuffer(ref.bytes) || ref.bytes instanceof Uint8Array)) {
      return { ok: false, code: 'MEDIA_INVALID_BYTES_TYPE', error: '媒体 bytes 必须为 Buffer 或 Uint8Array' };
    }
    sampleBuf = Buffer.from(ref.bytes);
  } else if (Object.prototype.hasOwnProperty.call(ref, 'base64') && ref.base64 !== undefined && ref.base64 !== null) {
    if (typeof ref.base64 !== 'string' || !/^[A-Za-z0-9+/=\r\n]+$/.test(ref.base64.trim())) {
      return { ok: false, code: 'MEDIA_INVALID_BYTES_TYPE', error: '媒体 base64 格式不合法' };
    }
    const compact = ref.base64.replace(/\s+/g, '');
    if (!compact || compact.length % 4 !== 0) {
      return { ok: false, code: 'MEDIA_INVALID_BYTES_TYPE', error: '媒体 base64 编码长度不合法' };
    }
    sampleBuf = Buffer.from(compact, 'base64');
  }

  if (!validatedUrl && !validatedRelPath && !sampleBuf) {
    return { ok: false, code: 'MEDIA_EMPTY_REF', error: '媒体引用缺少有效来源' };
  }

  let detectedMime = null;
  if (sampleBuf) {
    if (sampleBuf.length === 0 || sampleBuf.length > maxBytes) {
      return { ok: false, code: 'MEDIA_TOO_LARGE', error: '媒体字节为空或超出上限' };
    }
    detectedMime = detectSafeMediaMagic(sampleBuf);
    if (!detectedMime) {
      return { ok: false, code: 'MEDIA_INVALID_MAGIC_BYTES', error: '媒体文件头魔数不合法或命中危险类型' };
    }
    if (declaredMime && declaredMime !== detectedMime) {
      return {
        ok: false,
        code: 'MEDIA_INVALID_MAGIC_BYTES',
        error: '声明 MIME 与真实魔数不一致',
      };
    }
  }

  // 诚实状态：仅真实校验过字节才标 validated=true；否则标 pending_fetch, validated=false
  const hasVerifiedBytes = Boolean(sampleBuf && detectedMime);

  return {
    ok: true,
    mediaRef: {
      kind,
      url: validatedUrl,
      relPath: validatedRelPath,
      mime: detectedMime || declaredMime || null,
      sizeBytes: sampleBuf ? sampleBuf.length : (Number.isFinite(Number(ref.sizeBytes)) ? Number(ref.sizeBytes) : null),
      status: hasVerifiedBytes ? 'verified_bytes' : 'pending_fetch',
      validated: hasVerifiedBytes,
    },
  };
}

// ═══════════════════════════════════════════════════════════════════════════
// 二 · 按平台隔离身份域解析与不可绕过工具访问闸门（P1-04 / P1-05）
// ═══════════════════════════════════════════════════════════════════════════

function extractScopedOwnerSet(channelKind, { ownerIdsByChannel = null, ownerIds = null, ownerChannelKind = null } = {}) {
  const out = new Set();
  if (ownerIdsByChannel && typeof ownerIdsByChannel === 'object' && !Array.isArray(ownerIdsByChannel)) {
    const list = ownerIdsByChannel[channelKind];
    if (Array.isArray(list)) {
      for (const id of list) {
        const s = String(id == null ? '' : id).trim();
        if (s) out.add(s);
      }
    }
    return out;
  }
  // 兼容仅传平面 ownerIds 的调用：若指定 ownerChannelKind 则严格匹配，否则仅允许与显式单通道匹配
  if (Array.isArray(ownerIds)) {
    if (ownerChannelKind && String(ownerChannelKind).trim().toLowerCase() !== channelKind) {
      return out;
    }
    for (const id of ownerIds) {
      const s = String(id == null ? '' : id).trim();
      if (s) out.add(s);
    }
  }
  return out;
}

/**
 * 权威身份域判定（P1-04）：
 * - 绝不采信载荷自称的 domain / isOwner / allowHostExecution；
 * - 按平台识别群/频道；任何群/频道或身份不完整（缺 senderId/conversationId/明确 private）一律归 social_isolated；
 * - 主人 ID 池按 channelKind 隔离，绝不跨平台混用。
 */
export function resolveIdentityDomain({
  channelKind,
  chatType = '',
  isGroup = false,
  groupId = '',
  guildId = '',
  senderId = '',
  conversationId = '',
  ownerIds = null,
  ownerIdsByChannel = null,
  ownerChannelKind = null,
  channelAuthenticated = false,
  federationSignatureVerified = false,
} = {}) {
  const kind = String(channelKind || '').trim().toLowerCase();
  if (!CHANNEL_KIND_SET.has(kind)) {
    return 'social_isolated';
  }
  if (kind === 'federation_internal') {
    return federationSignatureVerified === true ? 'internal_federation' : 'social_isolated';
  }
  if (kind === 'webhook') {
    return 'social_isolated';
  }

  const ct = String(chatType || '').trim().toLowerCase();
  if (
    isGroup === true
    || ct !== 'private'
    || firstNonEmpty(groupId, guildId) !== ''
  ) {
    return 'social_isolated';
  }

  const cleanSender = firstNonEmpty(senderId);
  const cleanConv = firstNonEmpty(conversationId);
  if (!cleanSender || !cleanConv || channelAuthenticated !== true) {
    return 'social_isolated';
  }

  const ownerSet = extractScopedOwnerSet(kind, { ownerIdsByChannel, ownerIds, ownerChannelKind });
  if (ownerSet.has(cleanSender)) {
    return 'owner_private';
  }
  return 'social_isolated';
}

export function buildSafetyPolicy(domain) {
  if (!IDENTITY_DOMAIN_SET.has(domain)) {
    // 未知域一律回落最严社会隔离策略
    return Object.freeze({
      domain: 'social_isolated',
      allowHostExecution: false,
      requiresExplicitApprovalForHost: true,
      echoRecallTrack: false,
      echoRecallRedact: true,
      allowDirectOutboxBypass: false,
      toolWhitelist: SOCIAL_ISOLATED_TOOL_WHITELIST,
    });
  }
  if (domain === 'owner_private') {
    return Object.freeze({
      domain: 'owner_private',
      allowHostExecution: false,
      requiresExplicitApprovalForHost: true,
      echoRecallTrack: false,
      echoRecallRedact: false,
      allowDirectOutboxBypass: false,
      toolWhitelist: null,
    });
  }
  if (domain === 'internal_federation') {
    return Object.freeze({
      domain: 'internal_federation',
      allowHostExecution: false,
      requiresExplicitApprovalForHost: true,
      echoRecallTrack: false,
      echoRecallRedact: true,
      allowDirectOutboxBypass: false,
      toolWhitelist: SOCIAL_ISOLATED_TOOL_WHITELIST,
    });
  }
  return Object.freeze({
    domain: 'social_isolated',
    allowHostExecution: false,
    requiresExplicitApprovalForHost: true,
    echoRecallTrack: false,
    echoRecallRedact: true,
    allowDirectOutboxBypass: false,
    toolWhitelist: SOCIAL_ISOLATED_TOOL_WHITELIST,
  });
}

/**
 * 不可绕过的工具调用硬闸门（P1-05）：
 * - 绝不允许对象内可构造的 `safety.domain` 覆盖外层权威 `identityDomain` / `domain`；
 * - 若外层域与嵌套 `safety.domain` 不一致，视为伪造/篡改立即硬拒；
 * - 未知域（不在 owner_private | social_isolated | internal_federation 内）一律 fail-closed 硬拒；
 * - 社会隔离域与联邦域对所有 ECHO 工具一律强制覆写 `track: false, redact: true`。
 */
export function enforceToolAccess(authorityContext, toolCall = {}) {
  const toolName = String((toolCall && toolCall.toolName) || '').trim();
  const rawArgs = (toolCall && toolCall.args && typeof toolCall.args === 'object' && !Array.isArray(toolCall.args))
    ? { ...toolCall.args }
    : {};

  if (!toolName) {
    return { allowed: false, code: 'INVALID_TOOL_CALL', domain: 'social_isolated', error: '缺少工具名称' };
  }

  if (!authorityContext || typeof authorityContext !== 'object') {
    return { allowed: false, code: 'UNKNOWN_IDENTITY_DOMAIN_DENIED', domain: 'unknown', error: '缺少权威身份域上下文，fail-closed 拒绝' };
  }

  // 外层权威身份域优先；若存在嵌套 safety.domain 且与外层冲突，严厉拒斥防提权伪造
  const hasOuterDomain = Object.prototype.hasOwnProperty.call(authorityContext, 'identityDomain')
    || Object.prototype.hasOwnProperty.call(authorityContext, 'domain');
  const outerDomain = hasOuterDomain
    ? firstNonEmpty(authorityContext.identityDomain, authorityContext.domain)
    : '';
  const nestedDomain = authorityContext.safety && typeof authorityContext.safety === 'object'
    ? firstNonEmpty(authorityContext.safety.domain)
    : '';

  if (hasOuterDomain && nestedDomain && outerDomain !== nestedDomain) {
    return {
      allowed: false,
      code: 'SAFETY_DOMAIN_TAMPERING_DENIED',
      domain: outerDomain || 'unknown',
      toolName,
      error: '检测到嵌套 safety 域与权威身份域不一致，拒绝提权绕过',
    };
  }

  // 未提供外层 domain 时拒绝单靠可伪造 safety 提权为 owner_private
  const effectiveDomain = hasOuterDomain ? outerDomain : (nestedDomain === 'social_isolated' ? 'social_isolated' : '');
  if (!IDENTITY_DOMAIN_SET.has(effectiveDomain)) {
    return {
      allowed: false,
      code: 'UNKNOWN_IDENTITY_DOMAIN_DENIED',
      domain: effectiveDomain || 'unknown',
      toolName,
      error: '未知或未认证的身份域，fail-closed 拒绝工具调用',
    };
  }

  if (effectiveDomain === 'social_isolated') {
    if (!SOCIAL_WHITELIST_SET.has(toolName)) {
      return {
        allowed: false,
        code: 'SOCIAL_ISOLATED_PRIVILEGE_DENIED',
        domain: 'social_isolated',
        toolName,
        error: '社会隔离域禁止调用非只读 ECHO 白名单工具',
      };
    }
    return {
      allowed: true,
      domain: 'social_isolated',
      toolName,
      sanitizedArgs: { ...rawArgs, track: false, redact: true },
      forcedTrackFalse: rawArgs.track !== false,
      forcedRedactTrue: rawArgs.redact !== true,
    };
  }

  if (effectiveDomain === 'internal_federation') {
    if (!SOCIAL_WHITELIST_SET.has(toolName)) {
      return {
        allowed: false,
        code: 'FEDERATION_APPROVAL_REQUIRED',
        domain: 'internal_federation',
        toolName,
        error: '联邦内部事件不可直接调用执行工具，须经 Waker 与 Wave 7 双闸审批',
      };
    }
    return {
      allowed: true,
      domain: 'internal_federation',
      toolName,
      sanitizedArgs: { ...rawArgs, track: false, redact: true },
      forcedTrackFalse: rawArgs.track !== false,
      forcedRedactTrue: rawArgs.redact !== true,
    };
  }

  // owner_private：事件层仍拦截直通宿主执行类工具与桌面 CUA 工具（QQ/外部通道绝不可触发 CUA）
  if (toolName.startsWith('soul_cua_')) {
    return {
      allowed: false,
      code: 'CUA_SOCIAL_DOMAIN_DENIED',
      domain: 'owner_private',
      toolName,
      error: '外部通道（含 QQ 私聊）严禁调用 Computer Use 桌面控制工具',
    };
  }
  const hostExecBlocked = new Set(['run_command', 'shell_exec', 'bash', 'powershell', 'harness_exec', 'direct_outbox_send', 'write_file', 'edit_file']);
  if (hostExecBlocked.has(toolName)) {
    return {
      allowed: false,
      code: 'OWNER_APPROVAL_REQUIRED',
      domain: 'owner_private',
      toolName,
      error: '事件层不直接执行本机命令或写盘工具，须经 Waker 审批链路',
    };
  }

  const sanitizedArgs = SOCIAL_WHITELIST_SET.has(toolName)
    ? { ...rawArgs, track: false }
    : rawArgs;

  return {
    allowed: true,
    domain: 'owner_private',
    toolName,
    sanitizedArgs,
    forcedTrackFalse: SOCIAL_WHITELIST_SET.has(toolName) && rawArgs.track !== false,
    forcedRedactTrue: false,
  };
}

// ═══════════════════════════════════════════════════════════════════════════
// 三 · 同构 Envelope 归一化（P1-04 + P0-04）
// ═══════════════════════════════════════════════════════════════════════════

function resolvePlatformChatInfo(channelKind, input) {
  if (channelKind === 'federation_internal') {
    const senderId = firstNonEmpty(input.senderId, input.originInstanceId, input.fromPeer);
    const conversationId = firstNonEmpty(input.conversationId, input.channelId, 'federation:internal');
    return { chatType: 'internal', isGroup: false, groupId: '', guildId: '', senderId, conversationId };
  }

  if (channelKind === 'telegram') {
    const tgChatType = firstNonEmpty(input.chat && input.chat.type, input.chatType).toLowerCase();
    const isGroup = tgChatType === 'group' || tgChatType === 'supergroup' || tgChatType === 'channel'
      || input.isGroup === true
      || firstNonEmpty(input.groupId, input.group_id) !== '';
    // Telegram 必须明确 chat.type === 'private' 才视作私聊，否则 fail-closed 视作非私聊
    const chatType = isGroup ? (tgChatType === 'channel' ? 'channel' : 'group') : (tgChatType === 'private' ? 'private' : 'unknown');
    const senderId = firstNonEmpty(input.senderId, input.userId, input.from && input.from.id);
    const chatId = firstNonEmpty(input.conversationId, input.chat && input.chat.id, input.chatId, input.groupId);
    const conversationId = chatId || (chatType === 'private' && senderId ? `private:${senderId}` : '');
    return { chatType, isGroup, groupId: isGroup ? chatId : '', guildId: '', senderId, conversationId };
  }

  if (channelKind === 'discord') {
    const guildId = firstNonEmpty(input.guildId, input.guild_id, input.guild && input.guild.id);
    const rawChannelType = input.channelType !== undefined ? input.channelType : input.channel_type;
    const isDmNumeric = rawChannelType === 1 || rawChannelType === '1';
    const rawCtStr = firstNonEmpty(input.chatType, typeof rawChannelType === 'string' ? rawChannelType : '').toLowerCase();
    const isExplicitDm = !guildId && (isDmNumeric || rawCtStr === 'dm' || rawCtStr === 'private');
    const isGroup = Boolean(guildId) || input.isGroup === true || (!isExplicitDm && (rawCtStr === 'group' || rawCtStr === 'channel' || rawChannelType !== undefined));
    const chatType = isExplicitDm ? 'private' : (guildId || rawCtStr === 'channel' ? 'channel' : (isGroup ? 'group' : 'unknown'));
    const senderId = firstNonEmpty(input.senderId, input.author && input.author.id, input.userId);
    const chId = firstNonEmpty(input.conversationId, input.channel_id, input.chatId);
    const conversationId = chId || (isExplicitDm && senderId ? `private:${senderId}` : '');
    return { chatType, isGroup, groupId: isGroup ? chId : '', guildId, senderId, conversationId };
  }

  if (channelKind === 'webhook') {
    const senderId = firstNonEmpty(input.senderId, input.userId, input.actor);
    const conversationId = firstNonEmpty(input.conversationId, input.chatId, input.channelId, 'webhook:default');
    return { chatType: 'webhook', isGroup: false, groupId: '', guildId: '', senderId, conversationId };
  }

  // onebot_qq
  const groupId = firstNonEmpty(input.groupId, input.group_id);
  const rawMsgType = firstNonEmpty(input.message_type, input.chatType).toLowerCase();
  const isGroup = input.isGroup === true || rawMsgType === 'group' || groupId !== '';
  const chatType = isGroup ? 'group' : (rawMsgType === 'private' ? 'private' : 'unknown');
  const senderId = firstNonEmpty(input.senderId, input.userId, input.user_id, input.sender && input.sender.user_id);
  const conversationId = firstNonEmpty(
    input.conversationId,
    groupId ? `group:${groupId}` : '',
    input.chatId,
    chatType === 'private' && senderId ? `private:${senderId}` : '',
  );
  return { chatType, isGroup, groupId, guildId: '', senderId, conversationId };
}

export function computeIdempotencyKey({
  channelKind,
  channelId,
  conversationId,
  messageId,
  senderId,
  sourceAt,
  payloadHash,
}) {
  const kind = String(channelKind || 'unknown').trim().toLowerCase();
  const cid = String(channelId || 'default').trim();
  const conv = firstNonEmpty(conversationId, '-');
  const mid = firstNonEmpty(messageId);
  if (mid) {
    return `mid:${kind}:${cid}:${conv}:${mid}`;
  }
  const sender = firstNonEmpty(senderId, '-');
  // 绝不使用 Date.now() / receivedAt：无平台时间戳时固定为 'none'，由内容哈希稳定去重
  const tsPart = firstNonEmpty(sourceAt, 'none');
  return `fp:${kind}:${cid}:${conv}:${sender}:${tsPart}:${payloadHash}`;
}

export function normalizePresenceEnvelope(input = {}, opts = {}) {
  const channelKind = String(input.channelKind || input.source || '').trim().toLowerCase();
  if (!CHANNEL_KIND_SET.has(channelKind)) {
    const err = new Error('UNSUPPORTED_CHANNEL_KIND');
    err.code = 'UNSUPPORTED_CHANNEL_KIND';
    err.statusCode = 400;
    throw err;
  }

  const channelId = firstNonEmpty(input.channelId, `${channelKind}_default`);
  const nowMs = typeof opts.now === 'function' ? opts.now() : Date.now();

  const tsParsed = parseOptionalIsoTimestamp(input.timestamp ?? input.time ?? input.createdAt);
  if (!tsParsed.ok) {
    const err = new Error('INVALID_TIMESTAMP');
    err.code = 'INVALID_TIMESTAMP';
    err.statusCode = 400;
    throw err;
  }
  const sourceAt = tsParsed.iso;
  const receivedAt = new Date(nowMs).toISOString();

  const chatInfo = resolvePlatformChatInfo(channelKind, input);
  const messageId = firstNonEmpty(input.messageId, input.message_id, input.externalEventId, input.id);
  const eventType = firstNonEmpty(
    input.eventType,
    channelKind === 'federation_internal' ? 'federation_signal' : '',
    input.post_type,
    'message',
  ).toLowerCase();

  const rawContent = typeof input.content === 'string'
    ? input.content
    : (typeof input.raw_message === 'string'
      ? input.raw_message
      : (typeof input.text === 'string' ? input.text : ''));
  const content = redactText(rawContent, 4000);

  const mediaInputs = Array.isArray(input.mediaRefs) ? input.mediaRefs : [];
  const mediaRefs = [];
  const rejectedMediaRefs = [];
  for (const m of mediaInputs) {
    const check = validateMediaRef(m, { allowedLocalRoot: opts.allowedLocalRoot || null });
    if (check.ok) {
      mediaRefs.push(check.mediaRef);
    } else {
      rejectedMediaRefs.push({ code: check.code });
    }
  }

  const domain = resolveIdentityDomain({
    channelKind,
    chatType: chatInfo.chatType,
    isGroup: chatInfo.isGroup,
    groupId: chatInfo.groupId,
    guildId: chatInfo.guildId,
    senderId: chatInfo.senderId,
    conversationId: chatInfo.conversationId,
    ownerIds: opts.ownerIds || null,
    ownerIdsByChannel: opts.ownerIdsByChannel || null,
    ownerChannelKind: opts.ownerChannelKind || null,
    channelAuthenticated: Boolean(opts.channelAuthenticated),
    federationSignatureVerified: Boolean(opts.federationSignatureVerified),
  });
  const safety = buildSafetyPolicy(domain);
  const privacyClass = domain === 'owner_private'
    ? 'private_owner'
    : (domain === 'internal_federation' ? 'internal_signed' : 'social_public');

  // payloadHash 仅覆盖规范源内容，绝不包含 receivedAt / Date.now()
  const hashCore = {
    channelKind,
    channelId,
    conversationId: chatInfo.conversationId,
    senderId: chatInfo.senderId,
    eventType,
    messageId,
    sourceAt,
    content,
    mediaRefs: mediaRefs.map((m) => ({
      kind: m.kind,
      mime: m.mime,
      status: m.status,
      sizeBytes: m.sizeBytes,
    })),
  };
  const payloadHash = sha256Hex(stableStringify(hashCore)).slice(0, 40);
  const idempotencyKey = computeIdempotencyKey({
    channelKind,
    channelId,
    conversationId: chatInfo.conversationId,
    messageId,
    senderId: chatInfo.senderId,
    sourceAt,
    payloadHash,
  });
  const eventId = `evp_${sha256Hex(`${idempotencyKey}|${payloadHash}`).slice(0, 16)}`;

  const adapterVersion = firstNonEmpty(opts.adapterVersion, PRESENCE_ADAPTER_VERSION).slice(0, 32);
  const rawTrace = firstNonEmpty(opts.traceId, input.trace_id, input.traceId);
  const traceId = SAFE_TRACE_ID_RE.test(rawTrace)
    ? rawTrace
    : `tr_${sha256Hex(`${eventId}|${receivedAt}`).slice(0, 16)}`;

  // P0-04：服务端生成不可逆 rawPtr，绝不透出客户端提交的任意 rawPtr
  const serverRawPtr = `srv:${channelKind}:${channelId}:${payloadHash.slice(0, 16)}`;

  return Object.freeze({
    schema: PRESENCE_ENVELOPE_SCHEMA,
    eventId,
    event_id: eventId,
    idempotencyKey,
    dedupe_key: idempotencyKey,
    channelKind,
    source: channelKind,
    channelId,
    channel_id: channelId,
    eventType,
    event_type: eventType,
    chatType: chatInfo.chatType,
    conversationId: chatInfo.conversationId,
    conversation_ref: chatInfo.conversationId,
    domain,
    identityDomain: domain,
    privacyClass,
    privacy_class: privacyClass,
    senderId: chatInfo.senderId,
    actor_ref: chatInfo.senderId,
    messageId,
    sourceAt,
    source_at: sourceAt,
    timestamp: sourceAt || receivedAt,
    receivedAt,
    received_at: receivedAt,
    payloadHash,
    payload_hash: payloadHash,
    rawPtr: serverRawPtr,
    raw_ptr: serverRawPtr,
    adapterVersion,
    adapter_version: adapterVersion,
    traceId,
    trace_id: traceId,
    content,
    mediaRefs: Object.freeze(mediaRefs),
    rejectedMediaRefs: Object.freeze(rejectedMediaRefs),
    safety,
  });
}

// ═══════════════════════════════════════════════════════════════════════════
// 四 · Webhook 原始字节 HMAC-SHA256、限流与有界持久防重放（P0-07 / P1-08 / P1-09）
// ═══════════════════════════════════════════════════════════════════════════

/**
 * 规范无歧义原始字节 Webhook 签名：
 * HMAC-SHA256(secret, UTF8(`${version}\n${channelId}\n${source}\n${timestamp}\n${nonce}\n`) || rawBodyBuffer)
 */
export function signWebhookPayload({
  secret,
  version = WEBHOOK_SIGNATURE_VERSION,
  channelId,
  source,
  timestamp,
  nonce,
  rawBody,
}) {
  const cid = String(channelId || '').trim();
  const src = String(source || '').trim();
  const ts = String(timestamp || '').trim();
  const nc = String(nonce || '').trim();
  if (!SAFE_CHANNEL_ID_RE.test(cid)) throw new Error('INVALID_CHANNEL_ID');
  if (!SAFE_SOURCE_RE.test(src)) throw new Error('INVALID_SOURCE');
  if (!STRICT_INT_TS_RE.test(ts)) throw new Error('INVALID_TIMESTAMP');
  if (!STRICT_NONCE_RE.test(nc)) throw new Error('INVALID_NONCE');

  const bodyBuf = Buffer.isBuffer(rawBody)
    ? rawBody
    : (rawBody instanceof Uint8Array ? Buffer.from(rawBody) : Buffer.from(String(rawBody || ''), 'utf8'));
  const headerBuf = Buffer.from(`${version}\n${cid}\n${src}\n${ts}\n${nc}\n`, 'utf8');
  const hmac = crypto.createHmac('sha256', Buffer.from(String(secret), 'utf8'));
  hmac.update(headerBuf);
  hmac.update(bodyBuf);
  return `sha256=${hmac.digest('hex')}`;
}

export function createWebhookVerifier({
  dataDir = null,
  env = process.env,
  secretResolver = null,
  maxSkewMs = DEFAULT_WEBHOOK_MAX_SKEW_MS,
  maxBodyBytes = DEFAULT_WEBHOOK_MAX_BODY_BYTES,
  nonceTtlMs = DEFAULT_WEBHOOK_NONCE_TTL_MS,
  maxNonces = DEFAULT_MAX_NONCES,
  now = () => Date.now(),
} = {}) {
  const seenNonces = new Map(); // `${channelId}:${nonce}` -> expiresAtMs
  const rateBuckets = new Map(); // channelId -> number[] (epoch ms within 60s window)
  const nonceFilePath = dataDir ? path.join(presenceDirOf(dataDir), 'webhook-nonces.json') : null;
  let lastPruneMs = 0;

  function loadPersistedNonces() {
    if (!nonceFilePath || !fs.existsSync(nonceFilePath)) return;
    try {
      const raw = JSON.parse(fs.readFileSync(nonceFilePath, 'utf8').replace(/^\uFEFF/, ''));
      if (!raw || typeof raw !== 'object' || !raw.entries || typeof raw.entries !== 'object') return;
      const nowMs = now();
      for (const [k, exp] of Object.entries(raw.entries)) {
        const expMs = Number(exp);
        if (Number.isFinite(expMs) && expMs > nowMs) {
          seenNonces.set(k, expMs);
        }
      }
    } catch { /* ignore unreadable nonce file on startup */ }
  }

  function persistNonces() {
    if (!nonceFilePath) return;
    const entries = {};
    for (const [k, exp] of seenNonces.entries()) {
      entries[k] = exp;
    }
    atomicWriteJson(nonceFilePath, {
      schema: 'agentsoul.presence.webhook-nonces/v1',
      updatedAt: new Date(now()).toISOString(),
      entries,
    }, { mode: PRIVATE_FILE_MODE });
  }

  function pruneExpired(nowMs, force = false) {
    if (!force && (nowMs - lastPruneMs) < 5_000 && seenNonces.size < Math.floor(maxNonces * 0.8)) {
      return;
    }
    lastPruneMs = nowMs;
    for (const [k, exp] of seenNonces.entries()) {
      if (exp <= nowMs) seenNonces.delete(k);
    }
  }

  function checkRateLimit(channelId, rateLimitPerMin, nowMs) {
    const limit = Number.isFinite(Number(rateLimitPerMin)) && Number(rateLimitPerMin) > 0
      ? Math.floor(Number(rateLimitPerMin))
      : 60;
    const windowMs = 60_000;
    const arr = rateBuckets.get(channelId) || [];
    while (arr.length > 0 && (nowMs - arr[0]) >= windowMs) {
      arr.shift();
    }
    if (arr.length >= limit) {
      rateBuckets.set(channelId, arr);
      return { ok: false, statusCode: 429, code: 'WEBHOOK_RATE_LIMITED', error: 'Webhook 请求频率超过通道每分钟限流上限' };
    }
    arr.push(nowMs);
    rateBuckets.set(channelId, arr);
    return { ok: true };
  }

  function resolveChannelSecret(channelCfg) {
    // P0-07：强制通过 secretRef 解析，绝不从规范配置读明文 signingSecret
    const ref = String((channelCfg && channelCfg.secretRef) || '').trim();
    if (!ref) {
      return { ok: false, statusCode: 503, code: 'WEBHOOK_SECRET_UNCONFIGURED', error: 'Webhook 通道未配置受控 secretRef' };
    }
    if (typeof secretResolver === 'function') {
      const val = secretResolver(ref, channelCfg);
      if (typeof val === 'string' && val.trim().length > 0) {
        return { ok: true, value: val.trim() };
      }
      return { ok: false, statusCode: 503, code: 'WEBHOOK_SECRET_UNCONFIGURED', error: 'Webhook 密钥引用解析失败' };
    }
    const resolved = resolveSecretRef({ secretRef: ref, dataDir, env });
    if (!resolved.ok) {
      return { ok: false, statusCode: 503, code: 'WEBHOOK_SECRET_UNCONFIGURED', error: 'Webhook 密钥引用不可用' };
    }
    return { ok: true, value: resolved.value };
  }

  function verify({
    channelId,
    channelConfig,
    rawBody,
    signature,
    timestamp,
    nonce,
    source = '',
    version = WEBHOOK_SIGNATURE_VERSION,
    skipRateLimit = false,
  }) {
    const nowMs = now();
    pruneExpired(nowMs);

    const cid = String(channelId || (channelConfig && channelConfig.id) || '').trim();
    if (!SAFE_CHANNEL_ID_RE.test(cid)) {
      return { ok: false, statusCode: 400, code: 'INVALID_CHANNEL_ID', error: 'Webhook 通道标识不合法' };
    }

    const cfg = channelConfig && typeof channelConfig === 'object' ? channelConfig : null;
    if (!cfg || cfg.enabled !== true) {
      return { ok: false, statusCode: 403, code: 'WEBHOOK_DISABLED', error: 'Webhook 通道默认关闭，必须显式启用' };
    }

    if (!skipRateLimit) {
      const rl = checkRateLimit(cid, cfg.rateLimitPerMin, nowMs);
      if (!rl.ok) return rl;
    }

    const bodyBuf = Buffer.isBuffer(rawBody)
      ? rawBody
      : (rawBody instanceof Uint8Array ? Buffer.from(rawBody) : Buffer.from(String(rawBody || ''), 'utf8'));
    // 统一单一体积上限：优先通道配置，上限受全局 maxBodyBytes 保护
    const cap = Number.isFinite(Number(cfg.maxBodyBytes)) && Number(cfg.maxBodyBytes) > 0
      ? Number(cfg.maxBodyBytes)
      : maxBodyBytes;
    if (bodyBuf.length > cap) {
      return { ok: false, statusCode: 413, code: 'WEBHOOK_BODY_TOO_LARGE', error: 'Webhook 请求体超过通道体积上限' };
    }

    const allowSources = Array.isArray(cfg.allowSources) ? cfg.allowSources.map((s) => String(s).trim()).filter(Boolean) : [];
    const cleanSource = String(source || '').trim();
    if (!SAFE_SOURCE_RE.test(cleanSource) || allowSources.length === 0 || !allowSources.includes(cleanSource)) {
      return { ok: false, statusCode: 403, code: 'WEBHOOK_SOURCE_NOT_ALLOWED', error: 'Webhook 来源不在允许白名单中' };
    }

    // 严格整数时间戳校验（禁止小数与任意文本日期串）
    const tsRaw = String(timestamp == null ? '' : timestamp).trim();
    if (!STRICT_INT_TS_RE.test(tsRaw)) {
      return { ok: false, statusCode: 400, code: 'WEBHOOK_TIMESTAMP_INVALID', error: 'Webhook 时间戳必须为整数 Unix 时间戳' };
    }
    const tsNum = Number(tsRaw);
    const tsMs = tsRaw.length <= 10 ? tsNum * 1000 : tsNum;
    if (!Number.isFinite(tsMs) || Math.abs(nowMs - tsMs) > maxSkewMs) {
      return { ok: false, statusCode: 401, code: 'WEBHOOK_TIMESTAMP_OUT_OF_WINDOW', error: 'Webhook 时间戳超出 5 分钟允许窗口' };
    }

    // 严格字符集 nonce（禁止包含分隔符）
    const cleanNonce = String(nonce == null ? '' : nonce).trim();
    if (!STRICT_NONCE_RE.test(cleanNonce)) {
      return { ok: false, statusCode: 400, code: 'WEBHOOK_NONCE_INVALID', error: 'Webhook nonce 格式不合法' };
    }
    if (version !== WEBHOOK_SIGNATURE_VERSION) {
      return { ok: false, statusCode: 400, code: 'WEBHOOK_VERSION_UNSUPPORTED', error: '不支持的 Webhook 签名版本' };
    }

    const nonceKey = `${cid}:${cleanNonce}`;
    // 若跨进程持久化，检查前如本地未命中先轻量重读磁盘确认
    if (!seenNonces.has(nonceKey) && nonceFilePath && fs.existsSync(nonceFilePath)) {
      loadPersistedNonces();
    }
    if (seenNonces.has(nonceKey)) {
      return { ok: false, statusCode: 409, code: 'WEBHOOK_REPLAY_DETECTED', error: '检测到重复 Webhook nonce（重放拦截）' };
    }

    const secRes = resolveChannelSecret(cfg);
    if (!secRes.ok) return secRes;

    const sigStr = String(signature == null ? '' : signature).trim();
    const presentedHex = sigStr.replace(/^sha256=/i, '').toLowerCase();
    if (!/^[0-9a-f]{64}$/.test(presentedHex)) {
      return { ok: false, statusCode: 401, code: 'WEBHOOK_SIGNATURE_INVALID', error: 'Webhook 签名格式无效' };
    }

    const expectedSig = signWebhookPayload({
      secret: secRes.value,
      version,
      channelId: cid,
      source: cleanSource,
      timestamp: tsRaw,
      nonce: cleanNonce,
      rawBody: bodyBuf,
    });
    const expectedHex = expectedSig.slice('sha256='.length);
    const a = Buffer.from(presentedHex, 'hex');
    const b = Buffer.from(expectedHex, 'hex');
    if (a.length !== b.length || !crypto.timingSafeEqual(a, b)) {
      return { ok: false, statusCode: 401, code: 'WEBHOOK_SIGNATURE_INVALID', error: 'Webhook HMAC-SHA256 签名校验失败' };
    }

    // 有界防重放容量检查：满容时只清彻底过期条目；若窗口内未过期仍满则 fail-closed 绝不提前淘汰
    if (seenNonces.size >= maxNonces) {
      pruneExpired(nowMs, true);
      if (seenNonces.size >= maxNonces) {
        return { ok: false, statusCode: 429, code: 'WEBHOOK_NONCE_CAPACITY_EXCEEDED', error: '防重放缓存已达窗口上限，拒绝接收' };
      }
    }

    // 保留至签名时间戳 + maxSkewMs 彻底失效之后（至少 nonceTtlMs）
    const expireAt = Math.max(nowMs + nonceTtlMs, tsMs + maxSkewMs + 60_000);
    seenNonces.set(nonceKey, expireAt);
    try {
      persistNonces();
    } catch {
      seenNonces.delete(nonceKey);
      return { ok: false, statusCode: 503, code: 'WEBHOOK_NONCE_PERSIST_FAILED', error: '防重放账本持久化失败' };
    }

    return {
      ok: true,
      channelId: cid,
      source: cleanSource,
      timestampMs: tsMs,
      nonce: cleanNonce,
    };
  }

  loadPersistedNonces();

  return {
    verify,
    checkRateLimit: (channelId, rateLimitPerMin) => checkRateLimit(channelId, rateLimitPerMin, now()),
    clearNonces: () => { seenNonces.clear(); },
    nonceCount: () => seenNonces.size,
  };
}
