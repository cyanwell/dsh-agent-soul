// src/web/github-collab-http.mjs
// AgentSoul v2.6.0 —— GitHub CLI 社区协作引擎（零命令行门槛反馈 Issue / 自制主题 PR / 强制脱敏诊断包）
//
// 路由清单（严格仅允许本机回环；写操作需鉴权并遵守只读模式）：
//   GET  /api/github/status         探测本机 gh CLI 安装、版本与登录态（绝不触碰/回显 token）
//   POST /api/github/install-hint   返回各平台一键安装命令与 OAuth 登录指引
//   POST /api/github/auth-login     受控唤起 `gh auth login --web` 或返回安全交互指令
//   POST /api/github/diagnostics    收集标准化系统诊断包，强制过 privacy-guard + 二次脱敏
//   POST /api/github/issue          提交社区反馈 Issue（强制双重脱敏；未装/未登 gh 优雅降级 Web 预填链接）
//   POST /api/github/theme-pr       校验并提交本地自定义主题 PR（WCAG AA+ + <=2MB + 隐私零违规；支持优雅降级）
//
// ★ 2026-12-09（v2.6.0 审计修复）：
//   · 补齐 Cookie / Authorization / ?token= / JWT / 智谱 key / 邮箱 / IPv4 / QQ / 本机目录与用户名等漏擦形态；
//   · Issue 预览即提交：dryRun 返回最终全文 + contentHash，真提交凭 contentHash 取服务端缓存原样提交；
//   · 路由内的 gh / git 调用全部改为异步子进程（不再 execFileSync 卡住 Core），status 结果缓存 60 秒；
//   · Issue / PR 提交单飞锁（并发 409 BUSY）+ 10 分钟幂等窗口（客户端超时重试不再重复建 Issue/PR）；
//   · 正文经 stdin（--body-file -）传给 gh，不再受 Windows 命令行长度限制；最终正文超 GitHub 上限时明确拒绝；
//   · 写端点未注入鉴权依赖时默认拒绝（fail-closed）。

import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import crypto from 'node:crypto';
import { execFile, execFileSync, spawn } from 'node:child_process';
import { fileURLToPath } from 'node:url';
import { readonlyEnabled } from '../security/write-manifest.mjs';
import { redactHome } from '../util/redact-home.mjs';
import {
  validateThemeManifest,
  evaluateThemeWcag,
  readThemeState,
  ID_RE,
  FILE_RE,
  MAX_COMMUNITY_PR_BYTES,
} from './themes.mjs';
import {
  THEME_SCHEMA_V11,
  parseJsonRejectDuplicateKeys,
  buildThemeAssetGraph,
  auditThemeManifest,
  isValidAssetKey,
  isAllowedAssetKeyForRole,
  decodeBase64DataUri,
} from './theme-audit.mjs';
import {
  scanAndSanitizeText,
  loadLocalPrivacyRules,
} from './privacy-sanitizer.mjs';

const HERE = path.dirname(fileURLToPath(import.meta.url));
const DEFAULT_REPO_ROOT = path.resolve(HERE, '..', '..');

export const DEFAULT_GITHUB_REPO = 'cyanwell/dsh-agent-soul';
export const DEFAULT_GITHUB_BASE_BRANCH = 'v4main';

const LOOPBACK_ADDRS = new Set(['127.0.0.1', '::1', '::ffff:127.0.0.1', '::ffff:7f00:1']);
const FORBIDDEN_KEYS = new Set(['__proto__', 'constructor', 'prototype']);
const MAX_BODY_BYTES = 256 * 1024;
export const MAX_ATTACHMENT_BODY_BYTES = 12 * 1024 * 1024;
export const MAX_ATTACHMENTS_COUNT = 6;
export const MAX_SINGLE_ATTACHMENT_BYTES = 4 * 1024 * 1024;
export const MAX_TOTAL_ATTACHMENTS_BYTES = 8 * 1024 * 1024;
export const MAX_INLINE_TEXT_ATTACHMENT_BYTES = 16 * 1024;
const ALLOWED_ISSUE_CATEGORIES = Object.freeze({
  bug: { prefix: '[Bug]', labels: ['bug', 'community-report'] },
  feature: { prefix: '[Feature]', labels: ['enhancement', 'community-report'] },
  theme: { prefix: '[Theme]', labels: ['theme', 'community-report'] },
  question: { prefix: '[Question]', labels: ['question', 'community-report'] },
});
const ALLOWED_THEME_PR_EXTS = new Set(['.png', '.jpg', '.jpeg', '.webp', '.svg', '.woff2', '.ttf', '.otf', '.txt', '.md']);
const SAFE_REPO_RE = /^[A-Za-z0-9_.-]+\/[A-Za-z0-9_.-]+$/;
const SAFE_LOGIN_RE = /^[A-Za-z0-9](?:[A-Za-z0-9-]{0,38})$/;
const SAFE_BRANCH_RE = /^[A-Za-z0-9._/-]{1,64}$/;
const SAFE_BRANCH_PREFIX_RE = /^[a-z][a-z0-9-]{0,23}$/;
const ALLOWED_PR_BRANCH_PREFIXES = new Set(['contrib', 'community', 'feat', 'fix', 'docs', 'theme', 'plugin']);
const ALLOWED_PR_PATH_PREFIXES = Object.freeze([
  'community/submissions/',
  'themes/',
  'plugins/',
  'docs/community/',
]);
const SAFE_PATH_SEGMENT_RE = /^[A-Za-z0-9][A-Za-z0-9._-]{0,63}$/;
const FORBIDDEN_PR_PATH_PATTERNS = [
  /(^|\/)\.git(\/|$)/i,
  /(^|\/)\.githooks(\/|$)/i,
  /(^|\/)\.github(\/|$)/i,
  /(^|\/)\.env(\.|$)/i,
  /(^|\/)src\/security(\/|$)/i,
  /(^|\/)(?:secrets?|credentials?)(\/|\.|$)/i,
  /\.(?:pem|key|p12|pfx|keystore|jks|kdbx)$/i,
];
const FORBIDDEN_ARCHIVE_ENTRY_EXTS = new Set([
  '.exe', '.dll', '.bat', '.cmd', '.ps1', '.vbs', '.msi', '.scr', '.com', '.pif', '.sh', '.jar', '.app',
]);
const ATTACHMENT_EXT_SPECS = Object.freeze({
  '.png': { kind: 'image', canonicalMime: 'image/png', mimes: new Set(['image/png']) },
  '.jpg': { kind: 'image', canonicalMime: 'image/jpeg', mimes: new Set(['image/jpeg', 'image/jpg']) },
  '.jpeg': { kind: 'image', canonicalMime: 'image/jpeg', mimes: new Set(['image/jpeg', 'image/jpg']) },
  '.webp': { kind: 'image', canonicalMime: 'image/webp', mimes: new Set(['image/webp']) },
  '.zip': { kind: 'archive', canonicalMime: 'application/zip', mimes: new Set(['application/zip', 'application/x-zip-compressed', 'application/octet-stream']) },
  '.txt': { kind: 'text', canonicalMime: 'text/plain', mimes: new Set(['text/plain']) },
  '.log': { kind: 'text', canonicalMime: 'text/plain', mimes: new Set(['text/plain', 'text/x-log', 'application/octet-stream']) },
  '.md': { kind: 'text', canonicalMime: 'text/markdown', mimes: new Set(['text/markdown', 'text/plain', 'text/x-markdown']) },
  '.json': { kind: 'text', canonicalMime: 'application/json', mimes: new Set(['application/json', 'text/plain']) },
  '.patch': { kind: 'patch', canonicalMime: 'text/x-patch', mimes: new Set(['text/x-patch', 'text/x-diff', 'text/plain', 'application/octet-stream']) },
  '.diff': { kind: 'patch', canonicalMime: 'text/x-diff', mimes: new Set(['text/x-diff', 'text/x-patch', 'text/plain', 'application/octet-stream']) },
  '.svg': { kind: 'text', canonicalMime: 'image/svg+xml', mimes: new Set(['image/svg+xml', 'text/plain', 'application/xml', 'text/xml']) },
});

// GET /api/github/status 免鉴权、可被跨站页面反复触发：探测结果缓存 60 秒
export const GH_STATUS_CACHE_TTL_MS = 60 * 1000;
// dryRun 预览的最终内容在服务端保留 10 分钟，真提交凭 contentHash 原样取用
export const ISSUE_PREVIEW_TTL_MS = 10 * 60 * 1000;
// 同一内容 10 分钟内已成功提交过，直接返回上次结果（防客户端超时重试造成重复 Issue / PR）
export const SUBMISSION_IDEMPOTENCY_TTL_MS = 10 * 60 * 1000;
// GitHub Issue 正文硬上限（字符）。用户原文另有 30000 字符上限；这里管的是拼上诊断包、脱敏之后的最终正文
export const MAX_FINAL_ISSUE_BODY_CHARS = 65536;
const MAX_STATE_CACHE_ENTRIES = 32;
const CONTENT_HASH_RE = /^[a-f0-9]{64}$/;

export const GITHUB_COLLAB_READ_ROUTES = Object.freeze([
  '/api/github/status',
]);

export const GITHUB_COLLAB_WRITE_ROUTES = Object.freeze({
  'POST /api/github/install-hint': '获取 GitHub CLI 一键安装命令与浏览器 OAuth 登录指引',
  'POST /api/github/auth-login': '受控唤起 gh auth login --web（无明文凭据接触）',
  'POST /api/github/diagnostics': '收集并强制脱敏系统诊断报告，供提交前弹窗预览确认',
  'POST /api/github/issue': '通过 gh CLI 或 Web 预填链接创建脱敏社区反馈 Issue / PR（支持安全脱敏附件）',
  'POST /api/github/pr': '通过 gh CLI 一键提交脱敏社区贡献 PR（严格白名单目录与补丁门禁）',
  'POST /api/github/theme-pr': '校验 WCAG/体积/隐私门禁后提交社区主题 PR 到 v4main',
});

const GITHUB_COLLAB_PATH_SET = new Set([
  '/api/github/status',
  '/api/github/install-hint',
  '/api/github/auth-login',
  '/api/github/diagnostics',
  '/api/github/issue',
  '/api/github/pr',
  '/api/github/theme-pr',
]);

export function isGithubCollabPath(p) {
  const s = String(p || '').split('?')[0];
  return GITHUB_COLLAB_PATH_SET.has(s);
}

// ── 通用安全辅助 ────────────────────────────────────────────────────────────

function isPlainObject(v) {
  return Boolean(v) && typeof v === 'object' && !Array.isArray(v);
}

function hasDangerousKey(obj, depth = 0) {
  if (!obj || typeof obj !== 'object' || depth > 8) return false;
  if (Array.isArray(obj)) return obj.some((x) => hasDangerousKey(x, depth + 1));
  for (const k of Object.keys(obj)) {
    if (FORBIDDEN_KEYS.has(k)) return true;
    if (hasDangerousKey(obj[k], depth + 1)) return true;
  }
  return false;
}

function defaultIsLoopbackReq(req) {
  const addr = String((req && req.socket && req.socket.remoteAddress) || '').trim();
  return LOOPBACK_ADDRS.has(addr);
}

function resolveRepo(deps) {
  return (deps && typeof deps.repo === 'string' && SAFE_REPO_RE.test(deps.repo))
    ? deps.repo
    : DEFAULT_GITHUB_REPO;
}

// 时间源可注入（测试用 deps.nowFn 推进时钟验证 TTL）
function nowMs(deps) {
  return (deps && typeof deps.nowFn === 'function') ? Number(deps.nowFn()) : Date.now();
}

function escapeRegExp(s) {
  return String(s).replace(/[.*+?^${}()|[\]\\]/g, '\\$&');
}

function sendJson(res, code, obj, isHead = false) {
  if (!res || res.writableEnded || res.headersSent) return;
  const body = JSON.stringify(obj);
  res.writeHead(code, {
    'Content-Type': 'application/json; charset=utf-8',
    'Content-Length': Buffer.byteLength(body),
    'Cache-Control': 'no-store',
  });
  if (isHead || res.__isHead) res.end();
  else res.end(body);
}

function readJsonBody(req, maxBytes = MAX_BODY_BYTES, { nonAttachmentMaxBytes = null } = {}) {
  return new Promise((resolve, reject) => {
    if (req && req._parsedBody && isPlainObject(req._parsedBody)) {
      return resolve(req._parsedBody);
    }
    const chunks = [];
    let total = 0;
    let settled = false;
    const formatCap = (bytes) => (bytes >= 1024 * 1024
      ? `${Math.round(bytes / (1024 * 1024))}MB`
      : `${Math.round(bytes / 1024)}KB`);
    req.on('data', (c) => {
      if (settled) return;
      const buf = Buffer.isBuffer(c) ? c : Buffer.from(String(c));
      total += buf.length;
      if (total > maxBytes) {
        settled = true;
        const err = new Error(`请求体超过上限（${formatCap(maxBytes)}）`);
        err.statusCode = 413;
        reject(err);
        try { req.destroy(); } catch {}
        return;
      }
      chunks.push(buf);
    });
    req.on('end', () => {
      if (settled) return;
      settled = true;
      if (!total) return resolve({});
      try {
        const parsed = parseJsonRejectDuplicateKeys(Buffer.concat(chunks).toString('utf8'));
        if (!isPlainObject(parsed)) {
          const err = new Error('请求体必须是 JSON 对象');
          err.statusCode = 400;
          return reject(err);
        }
        const hasAttachments = Array.isArray(parsed.attachments) && parsed.attachments.length > 0;
        if (nonAttachmentMaxBytes && !hasAttachments && total > nonAttachmentMaxBytes) {
          const err = new Error(`无附件请求体超过上限（${formatCap(nonAttachmentMaxBytes)}）`);
          err.statusCode = 413;
          return reject(err);
        }
        resolve(parsed);
      } catch (parseErr) {
        const err = new Error(parseErr && parseErr.code === 'JSON_DUPLICATE_KEY' ? String(parseErr.message) : 'JSON 解析失败');
        err.statusCode = 400;
        if (parseErr && parseErr.code) err.code = parseErr.code;
        reject(err);
      }
    });
    req.on('error', (err) => {
      if (!settled) {
        settled = true;
        reject(err);
      }
    });
  });
}

function sanitizePathDisplay(p) {
  if (!p) return null;
  let out = redactHome(String(p));
  const progFiles = process.env.ProgramFiles || 'C:\\Program Files';
  if (progFiles && out.toLowerCase().startsWith(progFiles.toLowerCase())) {
    out = '<ProgramFiles>' + out.slice(progFiles.length);
  }
  const localAppData = process.env.LOCALAPPDATA || '';
  if (localAppData && out.toLowerCase().startsWith(localAppData.toLowerCase())) {
    out = '<LocalAppData>' + out.slice(localAppData.length);
  }
  out = out
    .replace(/([A-Za-z]:\\Users\\)[^\\/\s"']+/gi, '$1<USER>')
    .replace(/(\/(?:Users|home)\/)[^/\s"']+/g, '$1<USER>');
  return out;
}

function buildInstallGuide() {
  return {
    windows: 'winget install --id GitHub.cli -e',
    macos: 'brew install gh',
    linux: 'https://github.com/cli/cli/blob/trunk/docs/install_linux.md',
    docsUrl: 'https://cli.github.com/',
    authCommand: 'gh auth login --web --hostname github.com --git-protocol https',
    steps: [
      '1. 运行 `winget install --id GitHub.cli -e`（Windows）或 `brew install gh`（macOS）安装 GitHub CLI',
      '2. 运行 `gh auth login --web --hostname github.com --git-protocol https`，在浏览器完成官方 OAuth 授权',
      '3. 回到 AgentSoul 刷新状态即可一键提交脱敏反馈或主题 PR',
    ],
  };
}

// ── 强制脱敏管线（privacy-sanitizer + 额外密钥/请求头/路径/邮箱/IP/QQ/本机身份兜底擦除） ──────
//
// ★ 2026-12-09（审计修复）：以下形态以前漏擦、且仍报 verifiedClean=true，现补齐：
//   · 手机通道设备凭据 `Cookie: as_chat=…` / `X-Chat-Token: …`、`Authorization: Basic …` —— 整段请求头值抹掉；
//   · 链接里的本机主 token `?token=…`；键名 token / refresh_token / session / as_chat / x-chat-token / x-api-key；
//   · JWT（eyJ…）、智谱形态 key（32 位十六进制 + "." + 16 位）；
//   · 邮箱、非回环 IPv4、`QQ 123456789` / `群123456789` 写法；
//   · 本机真实用户目录（os.homedir() 字面量，含正反斜杠与 JSON 转义写法）与系统用户名字面量。
//   这些规则只作用于 Core 的协作脱敏；privacy-sanitizer.mjs 与 git 钩子的判定保持不变。
//   所有规则都是幂等的：复检时再跑一遍若还有改动，就说明有残留，verifiedClean=false 并拦截提交。

const REDACTED_SECRET = '[REDACTED_SECRET]';
const REDACTED_EMAIL = '[REDACTED_EMAIL]';
const REDACTED_IP = '[REDACTED_IP]';
const REDACTED_QQ = '[REDACTED_QQ]';

// 值整段抹掉的请求头（Cookie 里是手机通道设备凭据 as_chat；Authorization 可能是 Basic / Bearer / 任意方案）
const SECRET_HEADER_NAMES = 'set-cookie|cookie|proxy-authorization|authorization|x-chat-token|x-soul-token|x-api-key';
// key=value / "key": "value" 形态的凭据键名（token 单独成词也算：本机主 token、手机通道 token）
const SECRET_KEY_NAMES = 'api[_-]?key|secret[_-]?key|access[_-]?token|refresh[_-]?token|auth[_-]?token|id[_-]?token'
  + '|client[_-]?secret|password|passwd|x-soul-token|x-chat-token|x-api-key|as_chat|session|token';
// URL 查询串 / 片段里的凭据参数
const SECRET_QUERY_NAMES = 'token|access_token|refresh_token|id_token|auth_token|session|as_chat|api_key|apikey|key|password|sig|signature';

const redactWhole = (full) => (full === REDACTED_SECRET ? full : REDACTED_SECRET);

const EXTRA_SECRET_SCRUBBERS = [
  {
    name: 'Private key block',
    re: /-----BEGIN (?:RSA |EC |OPENSSH |PGP |ENCRYPTED )?PRIVATE KEY-----[\s\S]*?-----END (?:RSA |EC |OPENSSH |PGP |ENCRYPTED )?PRIVATE KEY-----/g,
    replace: redactWhole,
  },
  {
    // 整段请求头值：`Cookie: as_chat=…; theme=…`、`Authorization: Basic …`、JSON 里的 "authorization": "…"
    name: 'Credential header value',
    re: new RegExp('(\\b(?:' + SECRET_HEADER_NAMES + ')\\b["\']?[ \\t]*[:=][ \\t]*)(["\']?)([^\\r\\n]*)', 'gi'),
    replace: (full, head, quote, rest) => {
      let value = rest;
      let tail = '';
      if (quote) {
        const end = rest.indexOf(quote);
        if (end >= 0) {
          value = rest.slice(0, end);
          tail = rest.slice(end);
        }
      }
      const trimmed = value.trim();
      if (!trimmed || trimmed === REDACTED_SECRET) return full;
      return head + quote + REDACTED_SECRET + tail;
    },
  },
  {
    name: 'Credential URL parameter',
    re: new RegExp('([?&#](?:' + SECRET_QUERY_NAMES + ')=)([^&#\\s"\'<>`]+)', 'gi'),
    replace: (full, head, value) => (value === REDACTED_SECRET ? full : head + REDACTED_SECRET),
  },
  { name: 'JWT', re: /\beyJ[A-Za-z0-9_-]{6,}\.[A-Za-z0-9_-]{6,}(?:\.[A-Za-z0-9_-]+)?/g, replace: redactWhole },
  { name: 'Anthropic key', re: /\bsk-ant-[A-Za-z0-9_-]{16,}/g, replace: redactWhole },
  { name: 'OpenAI/DeepSeek API key', re: /\bsk-[A-Za-z0-9_-]{16,}/g, replace: redactWhole },
  { name: 'GitHub classic token', re: /\bgh[pousr]_[A-Za-z0-9]{20,}/g, replace: redactWhole },
  { name: 'GitHub fine-grained PAT', re: /\bgithub_pat_[A-Za-z0-9_]{30,}/g, replace: redactWhole },
  { name: 'AWS Access Key', re: /\bAKIA[0-9A-Z]{16}\b/g, replace: redactWhole },
  { name: 'Google API key', re: /\bAIza[0-9A-Za-z_-]{35}\b/g, replace: redactWhole },
  { name: 'Slack token', re: /\bxox[baprs]-[0-9A-Za-z-]{10,}/g, replace: redactWhole },
  { name: 'Zhipu API key', re: /\b[0-9a-f]{32}\.[A-Za-z0-9]{16}\b/gi, replace: redactWhole },
  { name: 'Bearer token', re: /\b(Bearer\s+)[A-Za-z0-9._~+/=-]{16,}/gi, replace: (full, prefix) => prefix + REDACTED_SECRET },
  {
    name: 'Hardcoded secret literal',
    re: new RegExp('(["\']?(?:' + SECRET_KEY_NAMES + ')["\']?\\s*[:=]\\s*["\']?)([^"\'\\s,;)\\r\\n]{8,})(["\']?)', 'gi'),
    replace: (full, head, _value, tail) => (full.includes(REDACTED_SECRET) ? full : head + REDACTED_SECRET + (tail || '')),
  },
];

const EXTRA_CONTACT_SCRUBBERS = [
  {
    name: 'Email address',
    re: /(?<![A-Za-z0-9._%+-])[A-Za-z0-9._%+-]+@[A-Za-z0-9-]+(?:\.[A-Za-z0-9-]+)*\.[A-Za-z]{2,}(?![A-Za-z0-9-])/g,
    replace: () => REDACTED_EMAIL,
  },
  {
    // 非回环 IPv4（127.x 与 0.0.0.0 不含个人信息，保留；v1.2.3.4、1.2.3.4.5 这类版本号不算 IP）
    name: 'Non-loopback IPv4',
    re: /(?<![\w.])(?:(?:25[0-5]|2[0-4]\d|1\d\d|[1-9]?\d)\.){3}(?:25[0-5]|2[0-4]\d|1\d\d|[1-9]?\d)(?!\w|\.\d)/g,
    replace: (full) => ((/^127\./.test(full) || full === '0.0.0.0') ? full : REDACTED_IP),
  },
];

const EXTRA_PATH_SCRUBBERS = [
  {
    name: 'Windows user home directory',
    re: /([A-Za-z]:(?:\\{1,4}|\/)Users(?:\\{1,4}|\/))(?!<USER>|<HOME>|%[^%]+%)[^\\/:*?"'`<>|\r\n\t\s,;)]+/gi,
    replace: (full, prefix) => prefix + '<USER>',
  },
  {
    name: 'POSIX user home directory',
    re: /(\/(?:Users|home)\/)(?!<USER>|<HOME>)[^/\s"'`,;)\r\n]+/g,
    replace: (full, prefix) => prefix + '<USER>',
  },
];

const EXTRA_QQ_SCRUBBERS = [
  {
    name: 'QQ / group id (context)',
    re: /(\[CQ:at,qq=|\bqq\b["']?\s*(?:={2,3}|[=:：])\s*["']?(?:群|私聊)?|Q\s*Q\s*号(?:码)?\s*[:：]?\s*|群\s*号(?:码)?\s*[:：]?\s*|<at:|<reply:)(\d{5,11})(?!\d)/gi,
    replace: (full, prefix) => prefix + REDACTED_QQ,
  },
  {
    name: 'QQ / group id (field)',
    re: /(\b(?:group_id|user_id|self_id|target_id|operator_id|groupId|userId|selfId|targetId|uin|ownerQQ|botQQ|masterQQ|adminQQ|selfQQ|qqId|qqNumber)\b["']?\s*(?:[!=]={1,2}|[:=：])\s*["']?)(\d{6,11})(?!\d)/gi,
    replace: (full, prefix) => prefix + REDACTED_QQ,
  },
  {
    name: 'QQ / group id (chat id)',
    re: /(\b(?:group|private):)(\d{6,11})(?!\d)/gi,
    replace: (full, prefix) => prefix + REDACTED_QQ,
  },
  {
    // 行文写法：`QQ 123456789`、`群123456789`、`QQ群：123456789`（12 位以上视为时间戳等，不动）
    name: 'QQ / group id (prose)',
    re: /((?<![A-Za-z])QQ|群)([ \t\u3000]*[:：]?[ \t\u3000]*)(\d{5,11})(?!\d)/gi,
    replace: (full, label, gap) => label + gap + REDACTED_QQ,
  },
];

// 通用 / 过短的系统用户名不做全文替换，避免把正常词汇大面积误抹（真正的用户目录仍由路径规则兜底）
const MIN_IDENTITY_USERNAME_LEN = 3;
const GENERIC_OS_USERNAMES = new Set([
  'user', 'users', 'admin', 'administrator', 'root', 'guest', 'default', 'public', 'home', 'owner',
  'test', 'node', 'runner', 'runneradmin', 'ubuntu', 'system', 'redacted', 'secret', 'email',
]);

let _cachedLocalIdentity = null;
function getLocalIdentitySafe() {
  if (_cachedLocalIdentity) return _cachedLocalIdentity;
  let homeDir = '';
  let userName = '';
  try { homeDir = String(os.homedir() || ''); } catch {}
  try { userName = String((os.userInfo() || {}).username || ''); } catch {}
  _cachedLocalIdentity = { homeDir, userName };
  return _cachedLocalIdentity;
}

const _identityScrubberCache = new Map();
function buildIdentityScrubbers(identity) {
  const homeDir = String((identity && identity.homeDir) || '').trim().replace(/[\\/]+$/, '');
  const userName = String((identity && identity.userName) || '').trim();
  const cacheKey = homeDir + '\u0000' + userName;
  const hit = _identityScrubberCache.get(cacheKey);
  if (hit) return hit;

  const caseFlag = (process.platform === 'win32' || process.platform === 'darwin') ? 'i' : '';
  const home = [];
  const user = [];
  if (homeDir.length >= 4 && !/^[A-Za-z]:$/.test(homeDir)) {
    // 正斜杠、反斜杠与 JSON 转义（\\）写法统一匹配
    const pattern = homeDir.split(/[\\/]+/).map(escapeRegExp).join('(?:\\\\{1,4}|/)');
    home.push({
      name: 'Local home directory',
      re: new RegExp(pattern + '(?![A-Za-z0-9_-])', 'g' + caseFlag),
      replace: () => '<HOME>',
    });
  }
  if (userName.length >= MIN_IDENTITY_USERNAME_LEN && !GENERIC_OS_USERNAMES.has(userName.toLowerCase())) {
    user.push({
      name: 'Local OS username',
      re: new RegExp('(?<![A-Za-z0-9_])' + escapeRegExp(userName) + '(?![A-Za-z0-9_])', 'gi'),
      replace: () => '<USER>',
    });
  }
  const rules = { home, user };
  if (_identityScrubberCache.size >= 8) _identityScrubberCache.clear();
  _identityScrubberCache.set(cacheKey, rules);
  return rules;
}

function scrubWithRules(text, rules) {
  let out = text;
  let count = 0;
  for (const rule of rules) {
    rule.re.lastIndex = 0;
    out = out.replace(rule.re, (...args) => {
      const full = args[0];
      const next = rule.replace(...args);
      if (next !== full) count += 1;
      return next;
    });
  }
  return { text: out, count };
}

/** 跑一遍 Core 侧额外擦除规则；返回擦除后的文本与命中计数（密钥 / 隐私分开计）。 */
function applyExtraScrubbers(text, identity) {
  const idRules = buildIdentityScrubbers(identity);
  const secretPass = scrubWithRules(text, EXTRA_SECRET_SCRUBBERS);
  const privacyPass = scrubWithRules(secretPass.text, [
    ...EXTRA_CONTACT_SCRUBBERS,
    ...idRules.home,
    ...EXTRA_PATH_SCRUBBERS,
    ...idRules.user,
    ...EXTRA_QQ_SCRUBBERS,
  ]);
  return { text: privacyPass.text, secrets: secretPass.count, privacy: privacyPass.count };
}

let _cachedLocalPrivacyRules = null;
function getLocalPrivacyRulesSafe() {
  if (_cachedLocalPrivacyRules) return _cachedLocalPrivacyRules;
  try {
    _cachedLocalPrivacyRules = loadLocalPrivacyRules();
  } catch {
    _cachedLocalPrivacyRules = { literals: [] };
  }
  return _cachedLocalPrivacyRules;
}

/**
 * 强制双重脱敏管线：
 * 1) 跑 `src/web/privacy-sanitizer.mjs` 的 `scanAndSanitizeText(..., { autoFix: true })`（与 git 钩子同一套规则）
 * 2) 擦除额外形态：密钥 / 请求头凭据 / URL token / JWT / 邮箱 / IPv4 / 用户目录 / 本机用户名 / QQ 号
 * 3) 再次复检 `scanAndSanitizeText`，并把第 2 步规则再跑一遍 —— 任何一处仍有改动都记为残留
 *
 * @param {object} [opts]
 * @param {{homeDir?: string, userName?: string}} [opts.identity] 覆盖本机身份（测试用；默认取 os.homedir() / os.userInfo()）
 */
export function sanitizeCollaboratorText(rawText, relPath = 'github-collab.md', localRules = getLocalPrivacyRulesSafe(), opts = {}) {
  const input = String(rawText == null ? '' : rawText);
  const identity = (opts && opts.identity && typeof opts.identity === 'object')
    ? opts.identity
    : getLocalIdentitySafe();
  const firstPass = scanAndSanitizeText(relPath, input, localRules, { autoFix: true });

  const extra = applyExtraScrubbers(firstPass.sanitized, identity);
  let text = extra.text;
  let blockedSecretsCount = extra.secrets;
  const redactedPrivacyCount = firstPass.privacyHits.length + firstPass.unknownIdHits.length + extra.privacy;

  // 若 firstPass 检测到 secretHits 但上述兜底未计数，保留最高计数
  if (firstPass.secretHits.length > blockedSecretsCount) {
    blockedSecretsCount = firstPass.secretHits.length;
  }

  // 最终复检：确保输出完全通过 privacy-sanitizer 门禁，且额外规则再跑一遍零改动
  const verifyPass = scanAndSanitizeText(relPath, text, localRules, { autoFix: true });
  text = verifyPass.sanitized;
  const recheck = applyExtraScrubbers(text, identity);
  const residualSecrets = verifyPass.secretHits.length + recheck.secrets;
  const residualPrivacy = verifyPass.privacyHits.length + verifyPass.unknownIdHits.length + recheck.privacy;

  return {
    text,
    sanitized: true,
    changed: text !== input,
    blockedSecretsCount,
    redactedPrivacyCount,
    residualSecrets,
    residualPrivacy,
    verifiedClean: residualSecrets === 0 && residualPrivacy === 0,
    initialFindings: {
      secrets: firstPass.secretHits.length,
      privacy: firstPass.privacyHits.length,
      unknownIds: firstPass.unknownIdHits.length,
    },
  };
}

// ── 附件安全门禁（魔数校验 + 纯 Node.js EXIF/元数据剥离 + 文本脱敏 + PR 路径守卫） ──

const PNG_SIG = Buffer.from([0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a]);
const STRIP_PNG_CHUNKS = new Set(['tEXt', 'zTXt', 'iTXt', 'eXIf', 'tIME']);
const UTF8_FATAL_DECODER = new TextDecoder('utf-8', { fatal: true });

function makeAttachmentError(code, message, status = 400, extra = {}) {
  const err = new Error(message);
  err.code = code;
  err.statusCode = status;
  Object.assign(err, extra);
  return err;
}

function isPngMagic(buf) {
  return Buffer.isBuffer(buf) && buf.length >= 8 && buf.subarray(0, 8).equals(PNG_SIG);
}

function isJpegMagic(buf) {
  return Buffer.isBuffer(buf) && buf.length >= 4 && buf[0] === 0xff && buf[1] === 0xd8 && buf[2] === 0xff;
}

function isWebpMagic(buf) {
  return Buffer.isBuffer(buf)
    && buf.length >= 12
    && buf.toString('ascii', 0, 4) === 'RIFF'
    && buf.toString('ascii', 8, 12) === 'WEBP';
}

function isZipMagic(buf) {
  return Buffer.isBuffer(buf)
    && buf.length >= 4
    && buf[0] === 0x50
    && buf[1] === 0x4b
    && ((buf[2] === 0x03 && buf[3] === 0x04) || (buf[2] === 0x05 && buf[3] === 0x06));
}

function hasForbiddenBinaryMagic(buf) {
  if (!Buffer.isBuffer(buf) || buf.length < 2) return false;
  // PE/MZ executable, ELF, Mach-O, PDF, PNG, JPEG, WebP, ZIP, GIF, GZIP, 7z, RAR
  if (buf[0] === 0x4d && buf[1] === 0x5a) return true; // MZ (EXE/DLL)
  if (buf.length >= 4) {
    if (buf[0] === 0x7f && buf[1] === 0x45 && buf[2] === 0x4c && buf[3] === 0x46) return true; // ELF
    const u32 = buf.readUInt32BE(0);
    if (u32 === 0xfeedface || u32 === 0xfeedfacf || u32 === 0xcefaedfe || u32 === 0xcffaedfe || u32 === 0xcafebabe) {
      return true; // Mach-O / Java class
    }
    if (buf[0] === 0x25 && buf[1] === 0x50 && buf[2] === 0x44 && buf[3] === 0x46) return true; // %PDF
    if (buf[0] === 0x47 && buf[1] === 0x49 && buf[2] === 0x46 && buf[3] === 0x38) return true; // GIF8
    if (buf[0] === 0x1f && buf[1] === 0x8b) return true; // GZIP
    if (buf[0] === 0x52 && buf[1] === 0x61 && buf[2] === 0x72 && buf[3] === 0x21) return true; // Rar!
    if (buf[0] === 0x37 && buf[1] === 0x7a && buf[2] === 0xbc && buf[3] === 0xaf) return true; // 7z
  }
  return isPngMagic(buf) || isJpegMagic(buf) || isWebpMagic(buf) || isZipMagic(buf);
}

/**
 * 纯 Node.js 剥离 PNG 文本与 EXIF 元数据块（tEXt / zTXt / iTXt / eXIf / tIME），零第三方依赖。
 */
export function stripPngMetadata(buf) {
  if (!isPngMagic(buf)) {
    throw makeAttachmentError('INVALID_ATTACHMENT_TYPE', 'PNG 魔数校验失败，文件头不是合法 PNG');
  }
  const kept = [PNG_SIG];
  const removedChunks = [];
  let off = 8;
  let sawIhdr = false;
  let sawIend = false;
  while (off + 12 <= buf.length) {
    const len = buf.readUInt32BE(off);
    const type = buf.toString('ascii', off + 4, off + 8);
    if (!/^[A-Za-z]{4}$/.test(type)) {
      throw makeAttachmentError('INVALID_ATTACHMENT_TYPE', 'PNG 块结构损坏或含非法 chunk 类型');
    }
    const chunkTotal = 12 + len;
    if (off + chunkTotal > buf.length) {
      throw makeAttachmentError('INVALID_ATTACHMENT_TYPE', 'PNG 块长度越界，文件不完整或被篡改');
    }
    if (type === 'IHDR') sawIhdr = true;
    if (type === 'IEND') sawIend = true;
    if (STRIP_PNG_CHUNKS.has(type)) {
      removedChunks.push(type);
    } else {
      kept.push(buf.subarray(off, off + chunkTotal));
    }
    off += chunkTotal;
    if (type === 'IEND') break;
  }
  if (!sawIhdr || !sawIend) {
    throw makeAttachmentError('INVALID_ATTACHMENT_TYPE', 'PNG 缺少必要块（IHDR / IEND）');
  }
  return {
    buffer: Buffer.concat(kept),
    exifStripped: removedChunks.length > 0,
    removedChunks,
  };
}

/**
 * 纯 Node.js 剥离 JPEG EXIF / XMP / IPTC / 注释段（APP1–APP15 与 COM），保留 JFIF(APP0) 与图像扫描流。
 */
export function stripJpegMetadata(buf) {
  if (!isJpegMagic(buf)) {
    throw makeAttachmentError('INVALID_ATTACHMENT_TYPE', 'JPEG 魔数校验失败，文件头不是合法 JPEG');
  }
  const out = [buf.subarray(0, 2)];
  const removedMarkers = [];
  let off = 2;
  let sawSosOrEoi = false;

  while (off < buf.length) {
    if (buf[off] !== 0xff) {
      throw makeAttachmentError('INVALID_ATTACHMENT_TYPE', 'JPEG 标记流异常，疑似被伪造或损坏');
    }
    while (off < buf.length && buf[off] === 0xff) off += 1;
    if (off >= buf.length) break;
    const marker = buf[off];
    off += 1;

    if (marker === 0xd9) {
      // EOI
      out.push(Buffer.from([0xff, 0xd9]));
      sawSosOrEoi = true;
      break;
    }
    if (marker === 0xda) {
      // SOS：保留从 0xFF 0xDA 到结尾的完整压缩扫描流
      out.push(Buffer.from([0xff, 0xda]));
      out.push(buf.subarray(off));
      sawSosOrEoi = true;
      break;
    }
    if (marker === 0x01 || (marker >= 0xd0 && marker <= 0xd8)) {
      out.push(Buffer.from([0xff, marker]));
      continue;
    }
    if (off + 2 > buf.length) {
      throw makeAttachmentError('INVALID_ATTACHMENT_TYPE', 'JPEG 段长度头截断');
    }
    const segLen = buf.readUInt16BE(off);
    if (segLen < 2 || off + segLen > buf.length) {
      throw makeAttachmentError('INVALID_ATTACHMENT_TYPE', 'JPEG 段长度非法或越界');
    }
    if ((marker >= 0xe1 && marker <= 0xef) || marker === 0xfe) {
      removedMarkers.push(marker === 0xfe ? 'COM' : `APP${marker - 0xe0}`);
      off += segLen;
    } else {
      out.push(Buffer.from([0xff, marker]));
      out.push(buf.subarray(off, off + segLen));
      off += segLen;
    }
  }
  if (!sawSosOrEoi) {
    throw makeAttachmentError('INVALID_ATTACHMENT_TYPE', 'JPEG 缺少图像扫描段或结束标记');
  }
  return {
    buffer: Buffer.concat(out),
    exifStripped: removedMarkers.length > 0,
    removedMarkers,
  };
}

/**
 * 纯 Node.js 剥离 WebP EXIF / XMP 块并同步修正 RIFF 总长与 VP8X 标记位。
 */
export function stripWebpMetadata(buf) {
  if (!isWebpMagic(buf)) {
    throw makeAttachmentError('INVALID_ATTACHMENT_TYPE', 'WebP 魔数校验失败，文件头不是合法 RIFF/WEBP');
  }
  const kept = [];
  const removedChunks = [];
  let off = 12;
  let vp8xIdx = -1;

  while (off + 8 <= buf.length) {
    const fourcc = buf.toString('ascii', off, off + 4);
    const size = buf.readUInt32LE(off + 4);
    const padded = size + (size & 1);
    if (off + 8 + size > buf.length) {
      throw makeAttachmentError('INVALID_ATTACHMENT_TYPE', 'WebP 块长度越界，文件损坏');
    }
    const end = Math.min(buf.length, off + 8 + padded);
    if (fourcc === 'EXIF' || fourcc === 'XMP ') {
      removedChunks.push(fourcc.trim());
    } else {
      const chunk = Buffer.from(buf.subarray(off, end));
      if (fourcc === 'VP8X' && chunk.length >= 18) {
        vp8xIdx = kept.length;
      }
      kept.push(chunk);
    }
    off += 8 + padded;
  }

  if (removedChunks.length > 0 && vp8xIdx >= 0) {
    // 清除 VP8X flags 中的 EXIF (0x08) 与 XMP (0x04) 位
    kept[vp8xIdx][8] &= ~(0x08 | 0x04);
  }
  const payload = Buffer.concat(kept);
  const header = Buffer.alloc(12);
  header.write('RIFF', 0, 'ascii');
  header.writeUInt32LE(4 + payload.length, 4);
  header.write('WEBP', 8, 'ascii');
  return {
    buffer: Buffer.concat([header, payload]),
    exifStripped: removedChunks.length > 0,
    removedChunks,
  };
}

/** 按扩展名/MIME 剥离图片 EXIF 与元数据（PNG / JPEG / WebP）。 */
export function stripImageMetadata(buf, extOrMime = '.png') {
  const key = String(extOrMime || '').trim().toLowerCase();
  if (key === '.png' || key === 'png' || key === 'image/png') return stripPngMetadata(buf);
  if (key === '.jpg' || key === '.jpeg' || key === 'jpg' || key === 'jpeg' || key === 'image/jpeg' || key === 'image/jpg') {
    return stripJpegMetadata(buf);
  }
  if (key === '.webp' || key === 'webp' || key === 'image/webp') return stripWebpMetadata(buf);
  throw makeAttachmentError('INVALID_ATTACHMENT_TYPE', `不支持的图片元数据剥离类型：${extOrMime}`);
}

/** 扫描 ZIP 局部文件头，拦截 Zip Slip 路径穿越与可执行文件夹带。 */
function inspectZipSafety(buf) {
  if (!isZipMagic(buf)) {
    throw makeAttachmentError('INVALID_ATTACHMENT_TYPE', 'ZIP 魔数校验失败（需 PK\\x03\\x04）');
  }
  let off = 0;
  let entryCount = 0;
  while (off + 30 <= buf.length) {
    // Local file header signature: 0x04034b50
    if (buf[off] === 0x50 && buf[off + 1] === 0x4b && buf[off + 2] === 0x03 && buf[off + 3] === 0x04) {
      entryCount += 1;
      if (entryCount > 256) {
        throw makeAttachmentError('INVALID_ATTACHMENT_TYPE', 'ZIP 附件内条目数超过 256 安全上限');
      }
      const compSize = buf.readUInt32LE(off + 18);
      const nameLen = buf.readUInt16LE(off + 26);
      const extraLen = buf.readUInt16LE(off + 28);
      if (off + 30 + nameLen > buf.length) {
        throw makeAttachmentError('INVALID_ATTACHMENT_TYPE', 'ZIP 条目文件名头损坏');
      }
      const entryName = buf.toString('utf8', off + 30, off + 30 + nameLen);
      const norm = entryName.replace(/\\/g, '/');
      if (norm.startsWith('/') || norm.includes('..') || /^[A-Za-z]:/.test(norm) || entryName.includes('\0')) {
        throw makeAttachmentError('INVALID_ATTACHMENT_TYPE', `ZIP 包含非法路径穿越条目：${entryName}`);
      }
      const ext = path.extname(norm).toLowerCase();
      if (FORBIDDEN_ARCHIVE_ENTRY_EXTS.has(ext)) {
        throw makeAttachmentError('INVALID_ATTACHMENT_TYPE', `ZIP 禁止夹带可执行文件：${entryName}`);
      }
      const next = off + 30 + nameLen + extraLen + compSize;
      off = next > off ? next : off + 30 + nameLen + extraLen;
    } else {
      // 到达中央目录（PK\x01\x02）或 EOCD（PK\x05\x06）即结束扫描
      break;
    }
  }
}

function sanitizeAttachmentFileName(rawName, localRules, opts = {}) {
  const trimmed = String(rawName == null ? '' : rawName).trim();
  if (!trimmed || trimmed.length > 160) {
    throw makeAttachmentError('INVALID_ATTACHMENT_TYPE', '附件文件名必须为 1–160 字符的非空字符串');
  }
  if (trimmed.includes('..') || /[\\/]/.test(trimmed) || /^[A-Za-z]:/.test(trimmed) || /[\x00-\x1f]/.test(trimmed)) {
    throw makeAttachmentError('INVALID_ATTACHMENT_TYPE', `附件文件名包含非法路径或穿越字符：${trimmed.slice(0, 64)}`);
  }
  const ext = path.extname(trimmed).toLowerCase();
  if (!ext || !Object.prototype.hasOwnProperty.call(ATTACHMENT_EXT_SPECS, ext)) {
    throw makeAttachmentError('INVALID_ATTACHMENT_TYPE', `不支持的附件扩展名：${ext || '(无扩展名)'}`);
  }
  const rawStem = trimmed.slice(0, trimmed.length - ext.length);
  const scrubbedStem = sanitizeCollaboratorText(rawStem, 'attachment-name.txt', localRules, opts);
  let safeStem = scrubbedStem.text
    .replace(/\[REDACTED_[A-Z]+\]|<USER>|<HOME>/gi, 'redacted')
    .replace(/[^A-Za-z0-9._-]+/g, '-')
    .replace(/^-+|-+$/g, '')
    .slice(0, 80);
  if (!safeStem || safeStem === '.' || safeStem === '..') safeStem = 'attachment';
  return {
    safeName: safeStem + ext,
    ext,
    nameBlockedSecrets: scrubbedStem.blockedSecretsCount,
    nameRedactedPrivacy: scrubbedStem.redactedPrivacyCount,
  };
}

function decodeBase64Strict(raw) {
  if (typeof raw !== 'string') {
    throw makeAttachmentError('INVALID_ATTACHMENT_TYPE', '附件 contentBase64 必须为字符串');
  }
  let s = raw.trim();
  const dataPrefix = /^data:[^;]+;base64,/i;
  if (dataPrefix.test(s)) s = s.replace(dataPrefix, '');
  s = s.replace(/\s+/g, '');
  if (!s || s.length % 4 === 1 || !/^[A-Za-z0-9+/]*={0,2}$/.test(s)) {
    throw makeAttachmentError('INVALID_ATTACHMENT_TYPE', '附件 contentBase64 编码格式非法');
  }
  // 粗算解码上限，防止超大 base64 先占满内存
  const approxBytes = Math.floor((s.length * 3) / 4);
  if (approxBytes > MAX_SINGLE_ATTACHMENT_BYTES + 4) {
    throw makeAttachmentError(
      'ATTACHMENT_TOO_LARGE',
      `单个附件超过 ${Math.round(MAX_SINGLE_ATTACHMENT_BYTES / (1024 * 1024))} MiB 上限`,
    );
  }
  const buf = Buffer.from(s, 'base64');
  if (!buf.length) {
    throw makeAttachmentError('INVALID_ATTACHMENT_TYPE', '附件内容为空');
  }
  if (buf.length > MAX_SINGLE_ATTACHMENT_BYTES) {
    throw makeAttachmentError(
      'ATTACHMENT_TOO_LARGE',
      `单个附件 ${buf.length} 字节超过 ${Math.round(MAX_SINGLE_ATTACHMENT_BYTES / (1024 * 1024))} MiB 上限`,
    );
  }
  return buf;
}

/**
 * 校验并强制脱敏附件数组：
 * - 数量 <= 6、单文件 <= 4 MiB、总解码体积 <= 8 MiB；
 * - 严格扩展名 + 魔数校验（拦截伪装可执行文件 / 魔数错配）；
 * - PNG / JPEG / WebP 纯 Node.js 剥离 EXIF 与文本元数据块；
 * - 文本 / 日志 / 补丁 / SVG / JSON / MD 强制过 `sanitizeCollaboratorText` + `loadLocalPrivacyRules`；
 * - 返回 `{ items, audit, totalBlockedSecrets, totalRedactedPrivacy }`。
 */
export function validateAndSanitizeAttachments(rawAttachments, opts = {}) {
  if (rawAttachments === undefined || rawAttachments === null) {
    return { items: [], audit: [], totalBlockedSecrets: 0, totalRedactedPrivacy: 0 };
  }
  if (!Array.isArray(rawAttachments)) {
    throw makeAttachmentError('INVALID_ATTACHMENT_TYPE', 'attachments 必须为数组');
  }
  if (rawAttachments.length > MAX_ATTACHMENTS_COUNT) {
    throw makeAttachmentError('TOO_MANY_ATTACHMENTS', `附件数量不能超过 ${MAX_ATTACHMENTS_COUNT} 个`);
  }
  const localRules = opts.localRules || getLocalPrivacyRulesSafe();
  const seenNames = new Set();
  const items = [];
  const audit = [];
  let totalDecodedBytes = 0;
  let totalBlockedSecrets = 0;
  let totalRedactedPrivacy = 0;

  for (let idx = 0; idx < rawAttachments.length; idx += 1) {
    const entry = rawAttachments[idx];
    if (!isPlainObject(entry)) {
      throw makeAttachmentError('INVALID_ATTACHMENT_TYPE', `第 ${idx + 1} 个附件格式非法`);
    }
    const { safeName: baseSafeName, ext, nameBlockedSecrets, nameRedactedPrivacy } = sanitizeAttachmentFileName(
      entry.name,
      localRules,
      opts,
    );
    const spec = ATTACHMENT_EXT_SPECS[ext];
    // 校验声明的 MIME 与扩展名是否矛盾
    if (entry.mime !== undefined && entry.mime !== null && String(entry.mime).trim() !== '') {
      const declaredMime = String(entry.mime).trim().toLowerCase().split(';')[0].trim();
      if (!spec.mimes.has(declaredMime)) {
        throw makeAttachmentError(
          'INVALID_ATTACHMENT_TYPE',
          `附件 "${baseSafeName}" 的 MIME (${declaredMime}) 与扩展名 (${ext}) 不匹配`,
        );
      }
    }

    const decoded = decodeBase64Strict(entry.contentBase64);
    totalDecodedBytes += decoded.length;
    if (totalDecodedBytes > MAX_TOTAL_ATTACHMENTS_BYTES) {
      throw makeAttachmentError(
        'ATTACHMENTS_TOTAL_TOO_LARGE',
        `全部附件总大小超过 ${Math.round(MAX_TOTAL_ATTACHMENTS_BYTES / (1024 * 1024))} MiB 上限`,
      );
    }

    // 去重安全文件名
    let safeName = baseSafeName;
    if (seenNames.has(safeName.toLowerCase())) {
      const stem = baseSafeName.slice(0, baseSafeName.length - ext.length);
      let n = 2;
      while (seenNames.has(`${stem}-${n}${ext}`.toLowerCase())) n += 1;
      safeName = `${stem}-${n}${ext}`;
    }
    seenNames.add(safeName.toLowerCase());

    let cleanedBuf = decoded;
    let textContent = null;
    let exifStripped = false;
    let blockedSecrets = nameBlockedSecrets;
    let redactedPrivacy = nameRedactedPrivacy;

    if (spec.kind === 'image') {
      const stripped = stripImageMetadata(decoded, ext);
      cleanedBuf = stripped.buffer;
      exifStripped = Boolean(stripped.exifStripped);
    } else if (spec.kind === 'archive') {
      inspectZipSafety(decoded);
      cleanedBuf = decoded;
    } else {
      // UTF-8 文本 / 日志 / 补丁 / JSON / Markdown / SVG
      if (decoded.includes(0x00) || hasForbiddenBinaryMagic(decoded)) {
        throw makeAttachmentError(
          'INVALID_ATTACHMENT_TYPE',
          `文本附件 "${safeName}" 检出二进制或可执行魔数，已拦截`,
        );
      }
      let rawText;
      try {
        rawText = UTF8_FATAL_DECODER.decode(decoded);
      } catch {
        throw makeAttachmentError('INVALID_ATTACHMENT_TYPE', `文本附件 "${safeName}" 不是合法 UTF-8 文本`);
      }
      if (ext === '.svg') {
        if (!/<svg[\s>]/i.test(rawText)) {
          throw makeAttachmentError('INVALID_ATTACHMENT_TYPE', `SVG 附件 "${safeName}" 缺少 <svg> 根节点`);
        }
        if (/<script\b|javascript:|(?:\s|\/)on[a-z]{2,20}\s*=/i.test(rawText)) {
          throw makeAttachmentError('INVALID_ATTACHMENT_TYPE', `SVG 附件 "${safeName}" 包含脚本或事件处理器，已拦截`);
        }
      }
      const scrub = sanitizeCollaboratorText(rawText, safeName, localRules, opts);
      blockedSecrets += scrub.blockedSecretsCount;
      redactedPrivacy += scrub.redactedPrivacyCount;
      if (!scrub.verifiedClean) {
        throw makeAttachmentError(
          'PRIVACY_GATE_BLOCKED',
          `附件 "${safeName}" 存在未能自动清除的敏感凭据或隐私信息，已拦截`,
          400,
          { blockedSecretsCount: blockedSecrets },
        );
      }
      textContent = scrub.text;
      cleanedBuf = Buffer.from(scrub.text, 'utf8');
    }

    const sha256 = crypto.createHash('sha256').update(cleanedBuf).digest('hex');
    totalBlockedSecrets += blockedSecrets;
    totalRedactedPrivacy += redactedPrivacy;

    const inlineEligible = (spec.kind === 'text' || spec.kind === 'patch')
      && cleanedBuf.length <= MAX_INLINE_TEXT_ATTACHMENT_BYTES;
    const deliveryPlan = inlineEligible
      ? 'inline'
      : ((spec.kind === 'text' || spec.kind === 'patch') ? 'gh-gist' : 'gh-fork-asset');

    items.push({
      name: safeName,
      ext,
      kind: spec.kind,
      mime: spec.canonicalMime,
      buffer: cleanedBuf,
      textContent,
      sizeBytes: cleanedBuf.length,
      originalSizeBytes: decoded.length,
      exifStripped,
      blockedSecrets,
      redactedPrivacy,
      sanitized: true,
      sha256,
      inlineEligible,
      deliveryPlan,
    });
    audit.push({
      name: safeName,
      kind: spec.kind,
      mime: spec.canonicalMime,
      sizeBytes: cleanedBuf.length,
      exifStripped,
      blockedSecrets,
      redactedPrivacy,
      sanitized: true,
      sha256,
      deliveryPlan,
    });
  }

  return { items, audit, totalBlockedSecrets, totalRedactedPrivacy };
}

function isForbiddenRepoRelPath(relPath) {
  const norm = String(relPath || '').replace(/\\/g, '/').trim();
  if (!norm || norm.startsWith('/') || norm.startsWith('~') || /^[A-Za-z]:/.test(norm)) return true;
  if (/[\x00-\x1f`$;&|<>]/.test(norm)) return true;
  const parts = norm.split('/').filter(Boolean);
  if (parts.length === 0) return true;
  for (const seg of parts) {
    if (seg === '.' || seg === '..') return true;
  }
  return FORBIDDEN_PR_PATH_PATTERNS.some((re) => re.test(norm));
}

function derivePrSlug(title, seedHex = '') {
  const ascii = String(title || '')
    .toLowerCase()
    .replace(/^\[[a-z]+\]\s*/i, '')
    .replace(/[^a-z0-9]+/g, '-')
    .replace(/^-+|-+$/g, '')
    .slice(0, 32);
  const tail = String(seedHex || crypto.createHash('sha256').update(String(title || 'pr')).digest('hex')).slice(0, 8);
  return ascii ? `${ascii}-${tail}` : `contrib-${tail}`;
}

/** 校验 PR 目标相对目录：强制命中安全贡献白名单，严禁穿越或触碰 .github/.githooks/secrets。 */
export function validatePrTargetPath(rawTargetPath, fallbackTitle = '') {
  const raw = typeof rawTargetPath === 'string' ? rawTargetPath.trim() : '';
  if (!raw) {
    return `community/submissions/${derivePrSlug(fallbackTitle)}`;
  }
  const norm = raw.replace(/\\/g, '/').replace(/^\.\//, '').replace(/\/+$/, '');
  if (isForbiddenRepoRelPath(norm)) {
    throw makeAttachmentError(
      'FORBIDDEN_PR_PATH',
      `禁止向受保护或非法路径提交 PR：${norm.slice(0, 80)}`,
    );
  }
  const allowedPrefix = ALLOWED_PR_PATH_PREFIXES.find((p) => norm.startsWith(p) && norm.length > p.length);
  if (!allowedPrefix) {
    throw makeAttachmentError(
      'FORBIDDEN_PR_PATH',
      `PR 目标目录必须位于安全贡献白名单下（${ALLOWED_PR_PATH_PREFIXES.join(', ')}）`,
    );
  }
  const segments = norm.split('/');
  if (segments.length > 6 || segments.some((s) => !SAFE_PATH_SEGMENT_RE.test(s))) {
    throw makeAttachmentError(
      'FORBIDDEN_PR_PATH',
      `PR 目标目录包含非法路径段：${norm.slice(0, 80)}`,
    );
  }
  return norm;
}

/** 校验 .patch / .diff 附件里触碰到的每一个文件路径，拦截路径穿越及受保护目录。 */
export function validatePatchTargets(patchText, fileName = 'changes.patch') {
  const touched = new Set();
  const lines = String(patchText || '').split(/\r?\n/);
  for (const line of lines) {
    let candidates = [];
    const mGit = /^diff --git\s+a\/(.+?)\s+b\/(.+)$/.exec(line);
    if (mGit) {
      candidates = [mGit[1].trim(), mGit[2].trim()];
    } else if (/^(?:---|\+\+\+)\s+/.test(line)) {
      const target = line.slice(4).trim().split('\t')[0].trim().replace(/^"|"$/g, '');
      if (target && target !== '/dev/null') {
        candidates = [target.replace(/^[ab]\//, '')];
      }
    } else if (/^rename (?:from|to)\s+(.+)$/.test(line)) {
      candidates = [line.replace(/^rename (?:from|to)\s+/, '').trim()];
    }
    for (const rawPath of candidates) {
      const cleaned = rawPath.replace(/^"|"$/g, '').trim();
      if (isForbiddenRepoRelPath(cleaned)) {
        throw makeAttachmentError(
          'FORBIDDEN_PR_PATH',
          `补丁附件 "${fileName}" 试图修改受保护或越界路径：${cleaned.slice(0, 80)}`,
        );
      }
      touched.add(cleaned.replace(/\\/g, '/'));
    }
  }
  if (touched.size === 0) {
    throw makeAttachmentError(
      'INVALID_ATTACHMENT_TYPE',
      `补丁附件 "${fileName}" 未包含合法的 diff / patch 文件头`,
    );
  }
  return Array.from(touched);
}

function safeMarkdownFence(text, lang = 'text') {
  let maxTicks = 2;
  const matches = String(text || '').match(/`+/g);
  if (matches) {
    for (const m of matches) {
      if (m.length > maxTicks) maxTicks = m.length;
    }
  }
  const fence = '`'.repeat(maxTicks + 1);
  return `${fence}${lang}\n${text}\n${fence}`;
}

function attachmentFenceLang(ext) {
  if (ext === '.diff' || ext === '.patch') return 'diff';
  if (ext === '.json') return 'json';
  if (ext === '.md') return 'markdown';
  if (ext === '.svg') return 'xml';
  return 'text';
}

function buildInlineAttachmentsMarkdown(items) {
  const blocks = [];
  for (const item of items) {
    if (!item.inlineEligible || item.textContent === null) continue;
    const kb = (item.sizeBytes / 1024).toFixed(1);
    blocks.push([
      '<details>',
      `<summary>Attachment: ${item.name} (${kb} KB, sanitized)</summary>`,
      '',
      safeMarkdownFence(item.textContent, attachmentFenceLang(item.ext)),
      '',
      '</details>',
    ].join('\n'));
  }
  return blocks.join('\n\n');
}

function buildWebPrUrl({ repo = DEFAULT_GITHUB_REPO, baseBranch = DEFAULT_GITHUB_BASE_BRANCH, title = '', body = '' } = {}) {
  const safeRepo = SAFE_REPO_RE.test(repo) ? repo : DEFAULT_GITHUB_REPO;
  const safeBase = SAFE_BRANCH_RE.test(baseBranch) ? baseBranch : DEFAULT_GITHUB_BASE_BRANCH;
  return `https://github.com/${safeRepo}/compare/${encodeURIComponent(safeBase)}...${encodeURIComponent(safeBase)}?expand=1&title=`
    + encodeURIComponent(String(title || ''))
    + '&body=' + encodeURIComponent(String(body || '').slice(0, 4500));
}

// ── GitHub CLI 安全探测（绝不接触 token / 凭据文件） ─────────────────────────

function candidateGhPaths(deps = {}) {
  const list = [];
  if (deps && typeof deps.ghExe === 'string' && deps.ghExe.trim()) {
    list.push(deps.ghExe.trim());
  }
  if (process.env.GH_BIN && process.env.GH_BIN.trim()) {
    list.push(process.env.GH_BIN.trim());
  }
  list.push('gh');
  if (process.platform === 'win32') {
    const progFiles = process.env.ProgramFiles || 'C:\\Program Files';
    list.push(path.join(progFiles, 'GitHub CLI', 'gh.exe'));
    list.push('C:\\Program Files\\GitHub CLI\\gh.exe');
    if (process.env.LOCALAPPDATA) {
      list.push(path.join(process.env.LOCALAPPDATA, 'Programs', 'GitHub CLI', 'gh.exe'));
    }
  } else {
    list.push('/usr/local/bin/gh', '/opt/homebrew/bin/gh', '/usr/bin/gh');
  }
  return Array.from(new Set(list));
}

function parseGhVersion(output) {
  const m = /gh\s+version\s+([0-9]+\.[0-9]+\.[0-9]+(?:-[A-Za-z0-9.-]+)?)/i.exec(String(output || ''));
  return m ? m[1] : null;
}

function parseGhAuthStatus(output) {
  const text = String(output || '');
  // 兼容 gh 新旧版本输出格式：
  //   "Logged in to github.com account <login> (keyring)"
  //   "Logged in to github.com as <login> (...)"
  const loggedIn = /logged\s+in\s+to\s+github\.com/i.test(text);
  let account = null;
  const mAcc = /logged\s+in\s+to\s+github\.com\s+(?:account|as)\s+([A-Za-z0-9-]+)\b/i.exec(text);
  if (mAcc && SAFE_LOGIN_RE.test(mAcc[1])) {
    account = mAcc[1];
  }
  const mProto = /git\s+operations\s+protocol:\s*(https|ssh)\b/i.exec(text);
  const protocol = mProto ? mProto[1].toLowerCase() : 'https';
  return { authenticated: loggedIn && Boolean(account), account, protocol };
}

// ★ 2026-12-09（审计修复）：探测流程写成生成器 —— 只描述「跑哪条命令、拿到输出后怎么判」。
//   导出的 detectGhCli 仍用同步驱动（兼容既有调用方）；HTTP 路由一律走异步驱动，不再 execFileSync 卡住 Core 事件循环。
function* ghDetectFlow(deps = {}) {
  const existsFn = (deps && typeof deps.existsSyncFn === 'function') ? deps.existsSyncFn : fs.existsSync;
  const repo = resolveRepo(deps);

  let resolvedExe = null;
  let version = null;

  for (const cand of candidateGhPaths(deps)) {
    if (cand !== 'gh' && !existsFn(cand)) continue;
    try {
      const out = yield {
        file: cand,
        args: ['--version'],
        opts: {
          encoding: 'utf8',
          timeout: 4000,
          windowsHide: true,
          stdio: ['ignore', 'pipe', 'pipe'],
        },
      };
      const ver = parseGhVersion(out);
      if (ver) {
        resolvedExe = cand;
        version = ver;
        break;
      }
    } catch {
      // 探测下一个候选路径
    }
  }

  if (!resolvedExe) {
    return {
      installed: false,
      version: null,
      ghExeInternal: null,
      ghPath: null,
      authenticated: false,
      account: null,
      repo,
      installGuide: buildInstallGuide(),
    };
  }

  // 安全探测登录状态：仅执行 `gh auth status`，严禁传 `--show-token` 或调用 `gh auth token`
  const authOpts = {
    encoding: 'utf8',
    timeout: 5000,
    windowsHide: true,
    stdio: ['ignore', 'pipe', 'pipe'],
  };
  let authRaw = '';
  try {
    authRaw = String((yield { file: resolvedExe, args: ['auth', 'status', '--hostname', 'github.com'], opts: authOpts }) || '');
  } catch (err) {
    // gh auth status 未登录时返回非 0 退出码，stdout/stderr 仍可能含状态文本
    authRaw = String((err && err.stdout) || '') + '\n' + String((err && err.stderr) || '');
    if (/unknown flag.*--hostname/i.test(authRaw)) {
      try {
        authRaw = String((yield { file: resolvedExe, args: ['auth', 'status'], opts: authOpts }) || '');
      } catch (err2) {
        authRaw = String((err2 && err2.stdout) || '') + '\n' + String((err2 && err2.stderr) || '');
      }
    }
  }

  const parsedAuth = parseGhAuthStatus(authRaw);
  return {
    installed: true,
    version,
    ghExeInternal: resolvedExe,
    ghPath: sanitizePathDisplay(resolvedExe),
    authenticated: parsedAuth.authenticated,
    account: parsedAuth.account,
    protocol: parsedAuth.protocol || 'https',
    repo,
    installGuide: buildInstallGuide(),
  };
}

function runFlowSync(gen, execFn) {
  let step = gen.next();
  while (!step.done) {
    const { file, args, opts } = step.value;
    let out;
    let error = null;
    let failed = false;
    try {
      out = execFn(file, args, opts);
    } catch (err) {
      failed = true;
      error = err;
    }
    step = failed ? gen.throw(error) : gen.next(out);
  }
  return step.value;
}

async function runFlowAsync(gen, execAsync) {
  let step = gen.next();
  while (!step.done) {
    const { file, args, opts } = step.value;
    let out;
    let error = null;
    let failed = false;
    try {
      out = await execAsync(file, args, opts);
    } catch (err) {
      failed = true;
      error = err;
    }
    step = failed ? gen.throw(error) : gen.next(out);
  }
  return step.value;
}

function normalizeExecOutput(out) {
  if (out && typeof out === 'object' && !Buffer.isBuffer(out) && 'stdout' in out) return out.stdout;
  return out;
}

/**
 * 真实异步子进程：execFile（无 shell），opts.input 经 stdin 写入后关闭（gh 的 `--body-file -` 从这里读正文）。
 * 失败时 err.stdout / err.stderr 与 execFileSync 的错误对象同形，便于复用既有判错逻辑。
 */
function execFileAsyncReal(file, args, opts = {}) {
  return new Promise((resolve, reject) => {
    const { input, stdio: _ignoredStdio, ...rest } = opts || {};
    let child;
    try {
      child = execFile(file, args, { maxBuffer: 8 * 1024 * 1024, ...rest }, (err, stdout, stderr) => {
        if (err) {
          if (err.stdout === undefined) err.stdout = stdout;
          if (err.stderr === undefined) err.stderr = stderr;
          reject(err);
          return;
        }
        resolve(stdout);
      });
    } catch (err) {
      reject(err);
      return;
    }
    if (child && child.stdin) {
      // 子进程提前退出时写 stdin 可能 EPIPE —— 结果以进程退出码为准，这里忽略
      child.stdin.on('error', () => {});
      if (input === undefined || input === null) child.stdin.end();
      else child.stdin.end(input);
    }
  });
}

/**
 * 解析异步执行器：deps.execFileAsyncFn（可返回 string 或 { stdout }）优先；
 * 只注入了同步桩 deps.execFileSyncFn 时把它包成 Promise —— 测试 / 旧调用方注入桩时绝不回落到真实进程。
 */
function resolveExecAsync(deps) {
  if (deps && typeof deps.execFileAsyncFn === 'function') {
    const fn = deps.execFileAsyncFn;
    return async (file, args, opts) => normalizeExecOutput(await fn(file, args, opts));
  }
  if (deps && typeof deps.execFileSyncFn === 'function') {
    const fn = deps.execFileSyncFn;
    return async (file, args, opts) => normalizeExecOutput(fn(file, args, opts));
  }
  return execFileAsyncReal;
}

export function detectGhCli(deps = {}) {
  const execFn = (deps && typeof deps.execFileSyncFn === 'function') ? deps.execFileSyncFn : execFileSync;
  return runFlowSync(ghDetectFlow(deps), execFn);
}

/** 异步版探测（不阻塞事件循环）；HTTP 路由使用。 */
export async function detectGhCliAsync(deps = {}) {
  return runFlowAsync(ghDetectFlow(deps), resolveExecAsync(deps));
}

// ── gh 状态缓存（60 秒）与并发合并 ─────────────────────────────────────────
// GET /api/github/status 免鉴权、可被跨站页面反复触发：结果缓存 60 秒，同一时刻的并发探测合并成一次。
// 缓存键包含注入的探测桩（函数身份）、ghExe 与 repo —— 换了桩 / 配置就不会串用旧结果。

const _ghStatusCache = { entry: null, inflight: null };

function ghProbeKey(deps) {
  return {
    execSync: (deps && typeof deps.execFileSyncFn === 'function') ? deps.execFileSyncFn : null,
    execAsync: (deps && typeof deps.execFileAsyncFn === 'function') ? deps.execFileAsyncFn : null,
    exists: (deps && typeof deps.existsSyncFn === 'function') ? deps.existsSyncFn : null,
    ghExe: (deps && typeof deps.ghExe === 'string') ? deps.ghExe.trim() : '',
    ghBinEnv: String(process.env.GH_BIN || ''),
    repo: resolveRepo(deps),
  };
}

function sameGhProbeKey(a, b) {
  return Boolean(a && b)
    && a.execSync === b.execSync
    && a.execAsync === b.execAsync
    && a.exists === b.exists
    && a.ghExe === b.ghExe
    && a.ghBinEnv === b.ghBinEnv
    && a.repo === b.repo;
}

/** 丢弃缓存的 gh 状态（登录流程被唤起、提交完成后调用）。 */
export function invalidateGhStatusCache() {
  _ghStatusCache.entry = null;
}

/**
 * 取 gh 状态：60 秒内命中缓存直接返回（cached: true）；fresh=true 时跳过缓存重新探测并刷新缓存。
 * 并发调用共享同一个进行中的探测。
 */
export async function getGhStatusCached(deps = {}, { fresh = false } = {}) {
  const key = ghProbeKey(deps);
  const entry = _ghStatusCache.entry;
  if (!fresh && entry && sameGhProbeKey(entry.key, key) && nowMs(deps) - entry.at < GH_STATUS_CACHE_TTL_MS) {
    return { ...entry.value, cached: true };
  }
  const inflight = _ghStatusCache.inflight;
  if (inflight && sameGhProbeKey(inflight.key, key)) {
    return { ...(await inflight.promise), cached: false };
  }
  const promise = detectGhCliAsync(deps);
  const slot = { key, promise };
  _ghStatusCache.inflight = slot;
  try {
    const value = await promise;
    _ghStatusCache.entry = { key, at: nowMs(deps), value };
    return { ...value, cached: false };
  } finally {
    if (_ghStatusCache.inflight === slot) _ghStatusCache.inflight = null;
  }
}

function candidateGitPaths(deps = {}) {
  const list = [];
  if (deps && typeof deps.gitExe === 'string' && deps.gitExe.trim()) {
    list.push(deps.gitExe.trim());
  }
  list.push('git');
  if (process.platform === 'win32') {
    const progFiles = process.env.ProgramFiles || 'C:\\Program Files';
    list.push(path.join(progFiles, 'Git', 'cmd', 'git.exe'));
    list.push('C:\\Program Files\\Git\\cmd\\git.exe');
    if (process.env.LOCALAPPDATA) {
      list.push(path.join(process.env.LOCALAPPDATA, 'Programs', 'Git', 'cmd', 'git.exe'));
    }
  } else {
    list.push('/usr/bin/git', '/usr/local/bin/git', '/opt/homebrew/bin/git');
  }
  return Array.from(new Set(list));
}

function parseGitRemotesSummary(rawOutput, officialRepo = DEFAULT_GITHUB_REPO) {
  const lines = String(rawOutput || '').split(/\r?\n/);
  const remotes = new Map();
  for (const line of lines) {
    const m = /^([^\s]+)\s+([^\s]+)\s+\((fetch|push)\)\s*$/i.exec(line.trim());
    if (!m) continue;
    const name = m[1];
    // 仅提取 host/owner/repo 语义，绝不保留 URL 中任何凭据段
    const rawUrl = m[2].replace(/https?:\/\/[^@\s/]+@/i, 'https://');
    if (!remotes.has(name)) remotes.set(name, rawUrl);
  }
  if (remotes.size === 0) {
    return { fork: 'unknown', devRemote: 'unknown' };
  }
  const repoLower = String(officialRepo || DEFAULT_GITHUB_REPO).toLowerCase();
  const originUrl = String(remotes.get('origin') || '').toLowerCase();
  const hasUpstream = remotes.has('upstream');
  const hasDevRemote = remotes.has('dev') || remotes.has('origin') || hasUpstream;
  let fork = 'unknown';
  if (originUrl) {
    if (originUrl.includes(repoLower)) {
      fork = hasUpstream ? 'configured' : 'direct';
    } else if (/github\.com[:/][^/]+\/[^/\s]+/i.test(originUrl)) {
      fork = 'configured';
    }
  }
  return {
    fork,
    devRemote: hasDevRemote ? (remotes.has('dev') ? 'dev' : (remotes.has('origin') ? 'origin' : 'upstream')) : 'missing',
  };
}

async function probeGitRemotesAsync(repoRoot, deps = {}) {
  const dir = String(repoRoot || '').trim();
  if (!dir) return { fork: 'unknown', devRemote: 'unknown' };
  const existsFn = (deps && typeof deps.existsSyncFn === 'function') ? deps.existsSyncFn : fs.existsSync;
  const execAsync = resolveExecAsync(deps);
  const officialRepo = resolveRepo(deps);
  for (const cand of candidateGitPaths(deps)) {
    if (cand !== 'git' && !existsFn(cand)) continue;
    try {
      const out = await execAsync(cand, ['-C', dir, 'remote', '-v'], {
        encoding: 'utf8',
        timeout: 4000,
        windowsHide: true,
        stdio: ['ignore', 'pipe', 'pipe'],
      });
      return parseGitRemotesSummary(out, officialRepo);
    } catch {
      // 探测下一个候选路径或无 git 仓库
    }
  }
  return { fork: 'unknown', devRemote: 'unknown' };
}

/**
 * 供 Dev Hub（/api/dev/gh/status & /api/dev/gh/guide）使用的真实 gh CLI + 远端只读探测。
 * - 复用 60 秒缓存（支持 fresh=true 手动刷新）；
 * - 严格只执行 `gh --version`、`gh auth status` 与只读 `git remote -v`，绝不接触或输出任何 token。
 */
export async function probeDevGhStatus(deps = {}, { fresh = false } = {}) {
  const base = await getGhStatusCached(deps, { fresh });
  const repoRoot = (deps && (deps.repoRoot || deps.workspaceRoot)) || '';
  const gitSummary = repoRoot
    ? await probeGitRemotesAsync(repoRoot, deps).catch(() => ({ fork: 'unknown', devRemote: 'unknown' }))
    : { fork: 'unknown', devRemote: 'unknown' };
  return {
    installed: Boolean(base && base.installed),
    authenticated: Boolean(base && base.authenticated),
    version: (base && base.version) || null,
    account: (base && base.account) || null,
    protocol: (base && base.protocol) || 'https',
    fork: gitSummary.fork,
    devRemote: gitSummary.devRemote,
    ghPath: (base && base.ghPath) || null,
    cached: Boolean(base && base.cached),
  };
}

// ── 诊断包收集器（强制脱敏） ────────────────────────────────────────────────

function readPackageVersion(repoRoot) {
  try {
    const raw = fs.readFileSync(path.join(repoRoot || DEFAULT_REPO_ROOT, 'package.json'), 'utf8');
    const parsed = JSON.parse(raw.replace(/^\uFEFF/, ''));
    return typeof parsed.version === 'string' ? parsed.version : 'unknown';
  } catch {
    return 'unknown';
  }
}

function safeReadRecentErrorLines(dataDir, maxLines = 8) {
  if (!dataDir) return [];
  const candidates = [
    path.join(dataDir, 'logs', 'aurabot-error.log'),
    path.join(dataDir, 'aurabot', 'error.log'),
    path.join(dataDir, 'events', 'errors.jsonl'),
  ];
  const lines = [];
  for (const fp of candidates) {
    try {
      if (!fs.existsSync(fp)) continue;
      const st = fs.statSync(fp);
      if (!st.isFile() || st.size === 0) continue;
      const readLen = Math.min(st.size, 16 * 1024);
      const fd = fs.openSync(fp, 'r');
      const buf = Buffer.alloc(readLen);
      try {
        fs.readSync(fd, buf, 0, readLen, Math.max(0, st.size - readLen));
      } finally {
        fs.closeSync(fd);
      }
      const tail = buf.toString('utf8').split(/\r?\n/).filter(Boolean).slice(-maxLines);
      for (const l of tail) {
        lines.push(`[${path.basename(fp)}] ${l.slice(0, 220)}`);
      }
    } catch {
      // 忽略不可读日志
    }
  }
  return lines.slice(-maxLines);
}

export function collectSanitizedDiagnostics(deps = {}, options = {}) {
  const repoRoot = (deps && deps.repoRoot) || DEFAULT_REPO_ROOT;
  const config = (deps && deps.config) || {};
  const dataDir = (deps && deps.dataDir) || config.dataDir || null;
  const version = (deps && deps.version) || readPackageVersion(repoRoot);
  // HTTP 路由会先异步探测好 gh 状态再传进来（options.ghInfo），避免这里同步起子进程
  const ghInfo = (options && options.ghInfo && typeof options.ghInfo === 'object')
    ? options.ghInfo
    : detectGhCli(deps);

  let themeState = { activeThemeId: 'abyssal-biolume', overrides: {} };
  if (dataDir) {
    try {
      themeState = readThemeState(dataDir);
    } catch {}
  }

  // Core / Kernel 摘要（纯标量，不含路径/凭据）
  const kernelActive = Boolean(
    deps && deps.kernel && (
      (typeof deps.kernel.isReady === 'function' && deps.kernel.isReady())
      || deps.kernel.ready === true
      || deps.kernel.connected === true
    ),
  );
  const degradationState = (deps && deps.degradation && typeof deps.degradation.snapshot === 'function')
    ? deps.degradation.snapshot()
    : (deps && deps.degradation && typeof deps.degradation === 'object' ? deps.degradation : null);

  // ECHO 索引摘要
  let echoMode = 'unknown';
  let echoHealth = 'unknown';
  if (deps && deps.echoStatus && typeof deps.echoStatus === 'object') {
    echoMode = String(deps.echoStatus.mode || 'sqlite');
    echoHealth = String(deps.echoStatus.health || (deps.echoStatus.ok ? 'ok' : 'degraded'));
  } else if (deps && deps.echoSentinel && typeof deps.echoSentinel.last === 'function') {
    const snap = deps.echoSentinel.last() || {};
    echoMode = String(snap.mode || 'sqlite');
    echoHealth = String(snap.status || (snap.ok ? 'ok' : 'unknown'));
  } else if (config && config.echo) {
    echoMode = String(config.echo.mode || 'sqlite');
    echoHealth = config.echo.enabled === false ? 'disabled' : 'configured';
  }

  // AuraBot 状态与最近脱敏错误摘要
  const aurabotRaw = (deps && typeof deps.aurabotStatus === 'function')
    ? deps.aurabotStatus()
    : (deps && deps.aurabotStatus && typeof deps.aurabotStatus === 'object' ? deps.aurabotStatus : null);
  const aurabotEnabled = Boolean(
    (aurabotRaw && (aurabotRaw.enabled || aurabotRaw.running || aurabotRaw.connected))
    || (config && config.aurabot && config.aurabot.enabled),
  );
  const recentErrors = [];
  if (aurabotRaw && Array.isArray(aurabotRaw.recentErrors)) {
    for (const e of aurabotRaw.recentErrors.slice(-6)) {
      recentErrors.push(String(e).slice(0, 220));
    }
  }
  if (aurabotRaw && aurabotRaw.lastErrorCode) {
    recentErrors.push('lastErrorCode=' + String(aurabotRaw.lastErrorCode));
  }
  if (typeof options.extraLogs === 'string' && options.extraLogs.trim()) {
    recentErrors.push(...options.extraLogs.split(/\r?\n/).slice(0, 12));
  }
  if (recentErrors.length === 0 && dataDir) {
    recentErrors.push(...safeReadRecentErrorLines(dataDir, 6));
  }

  const summary = {
    agentSoulVersion: String(version),
    os: {
      platform: process.platform,
      arch: process.arch,
      release: os.release(),
    },
    nodeVersion: process.version,
    core: {
      uptimeSec: Math.round(process.uptime()),
      readonly: Boolean((deps && deps.readonly) || readonlyEnabled()),
      kernelActive,
      degraded: Boolean(degradationState && degradationState.degraded),
    },
    echo: {
      mode: echoMode,
      health: echoHealth,
    },
    aurabot: {
      enabled: aurabotEnabled,
      lastErrorCode: (aurabotRaw && aurabotRaw.lastErrorCode) ? String(aurabotRaw.lastErrorCode) : null,
      recentErrorCount: recentErrors.length,
    },
    theme: {
      activeThemeId: themeState.activeThemeId || 'abyssal-biolume',
      motionMode: (themeState.overrides && themeState.overrides.motionMode) || 'default',
    },
    services: {
      ghInstalled: ghInfo.installed,
      ghAuthenticated: ghInfo.authenticated,
      ghVersion: ghInfo.version,
    },
  };

  const mdLines = [
    '### AgentSoul Diagnostics (Sanitized)',
    '',
    `- **AgentSoul Version**: \`${summary.agentSoulVersion}\``,
    `- **OS**: \`${summary.os.platform} / ${summary.os.arch} (${summary.os.release})\``,
    `- **Node.js**: \`${summary.nodeVersion}\``,
    `- **Core / Kernel**: uptime=${summary.core.uptimeSec}s, readonly=${summary.core.readonly}, kernelActive=${summary.core.kernelActive}, degraded=${summary.core.degraded}`,
    `- **ECHO Index**: mode=\`${summary.echo.mode}\`, health=\`${summary.echo.health}\``,
    `- **AuraBot**: enabled=${summary.aurabot.enabled}, lastErrorCode=\`${summary.aurabot.lastErrorCode || 'none'}\``,
    `- **Active Theme**: \`${summary.theme.activeThemeId}\` (motion=\`${summary.theme.motionMode}\`)`,
    `- **GitHub CLI**: installed=${summary.services.ghInstalled}, authenticated=${summary.services.ghAuthenticated}${summary.services.ghVersion ? `, version=\`${summary.services.ghVersion}\`` : ''}`,
  ];

  if (recentErrors.length > 0) {
    mdLines.push('', '#### Recent Error Summary (Sanitized)', '```text', ...recentErrors, '```');
  }
  if (typeof options.userNote === 'string' && options.userNote.trim()) {
    mdLines.push('', '#### Additional Notes', options.userNote.trim());
  }

  const rawMd = mdLines.join('\n') + '\n';
  const scrubbed = sanitizeCollaboratorText(rawMd, 'diagnostics-report.md');
  const summaryPass = sanitizeCollaboratorText(JSON.stringify(summary), 'diagnostics-summary.json');
  let cleanSummary;
  try {
    cleanSummary = JSON.parse(summaryPass.text);
  } catch {
    // 整段请求头擦除可能吞掉同一行 JSON 的收尾 —— 宁可不给结构化摘要，也不回退未脱敏数据
    cleanSummary = { sanitized: true, unavailable: 'SUMMARY_REDACTION_UNPARSABLE' };
  }

  return {
    ok: true,
    markdown: scrubbed.text,
    summary: cleanSummary,
    sanitized: true,
    blockedSecretsCount: scrubbed.blockedSecretsCount,
    redactedPrivacyCount: scrubbed.redactedPrivacyCount,
    verifiedClean: scrubbed.verifiedClean && summaryPass.verifiedClean,
  };
}

// ── Issue 预填 URL 与创建 ───────────────────────────────────────────────────

export function buildIssuePrefillUrl({ repo = DEFAULT_GITHUB_REPO, title = '', body = '', labels = [] } = {}) {
  const safeRepo = SAFE_REPO_RE.test(repo) ? repo : DEFAULT_GITHUB_REPO;
  const maxUrlBody = 5500;
  const trimmedBody = body.length > maxUrlBody
    ? body.slice(0, maxUrlBody) + '\n\n...(内容较长，请从弹窗复制完整 Markdown 粘贴)'
    : body;
  const params = new URLSearchParams();
  if (title) params.set('title', title);
  if (trimmedBody) params.set('body', trimmedBody);
  if (Array.isArray(labels) && labels.length) params.set('labels', labels.join(','));
  return `https://github.com/${safeRepo}/issues/new?${params.toString()}`;
}

// ── Theme PR 门禁与目录同步 ─────────────────────────────────────────────────

function dirSizeBytes(dir) {
  let total = 0;
  for (const ent of fs.readdirSync(dir, { withFileTypes: true })) {
    const full = path.join(dir, ent.name);
    if (ent.isDirectory()) total += dirSizeBytes(full);
    else if (ent.isFile()) total += fs.statSync(full).size;
  }
  return total;
}

function collectSafeThemeFiles(themeDir, relPrefix = '', depth = 0, acc = { files: [], disallowed: [] }) {
  if (depth > 4) {
    acc.disallowed.push(relPrefix + ' (目录深度超过 4 级限制)');
    return acc;
  }
  const curDir = relPrefix ? path.join(themeDir, ...relPrefix.split('/')) : themeDir;
  for (const ent of fs.readdirSync(curDir, { withFileTypes: true })) {
    const rel = relPrefix ? `${relPrefix}/${ent.name}` : ent.name;
    if (ent.isSymbolicLink()) {
      acc.disallowed.push(rel + ' (禁止符号链接)');
      continue;
    }
    if (ent.isDirectory()) {
      if (ent.name.startsWith('.')) {
        acc.disallowed.push(rel + '/ (禁止隐藏目录)');
        continue;
      }
      collectSafeThemeFiles(themeDir, rel, depth + 1, acc);
      continue;
    }
    if (!ent.isFile()) continue;
    if (rel === 'manifest.json' || rel === 'README.md') {
      acc.files.push(rel);
      continue;
    }
    if (isAllowedAssetKeyForRole(rel, 'any')) {
      acc.files.push(rel);
    } else {
      acc.disallowed.push(rel);
    }
  }
  return acc;
}

function rebuildThemesRegistryInDir(themesRoot) {
  const entries = [];
  for (const ent of fs.readdirSync(themesRoot, { withFileTypes: true })) {
    if (!ent.isDirectory() || ent.name.startsWith('_') || ent.name.startsWith('.')) continue;
    const slug = ent.name;
    const dir = path.join(themesRoot, slug);
    const mfPath = path.join(dir, 'manifest.json');
    if (!fs.existsSync(mfPath)) continue;
    const m = JSON.parse(fs.readFileSync(mfPath, 'utf8').replace(/^\uFEFF/, ''));
    const wcag = evaluateThemeWcag(m);
    entries.push({
      id: m.id,
      codeNum: m.codeNum || '',
      name: m.name || m.id,
      shortLabel: m.shortLabel || m.id,
      author: m.author || 'Community',
      version: m.version || '1.0.0',
      colorScheme: m.colorScheme || 'dark',
      official: String(m.author || '').toLowerCase() === 'agentsoul',
      tags: Array.isArray(m.tags) ? m.tags : [],
      sizeBytes: dirSizeBytes(dir),
      wcagPass: Boolean(wcag && wcag.pass),
      path: `themes/${slug}/manifest.json`,
    });
  }
  entries.sort((a, b) => String(a.codeNum || 'ZZ').localeCompare(String(b.codeNum || 'ZZ')) || a.id.localeCompare(b.id));
  const registry = {
    schema: 'agentsoul.theme-registry/v1',
    maxGitThemeBytes: MAX_COMMUNITY_PR_BYTES,
    count: entries.length,
    themes: entries,
  };
  fs.writeFileSync(path.join(themesRoot, 'registry.json'), JSON.stringify(registry, null, 2) + '\n', 'utf8');
  return registry;
}

function validateThemeForPr({ themeId, manifest: inlineManifest = null, assets: inlineAssets = null, dataDir, repoRoot, allowBuiltinPreview = false }) {
  const errors = [];
  const hasInlineManifest = isPlainObject(inlineManifest);
  const effectiveId = (typeof themeId === 'string' && themeId.trim())
    ? themeId.trim()
    : (hasInlineManifest && typeof inlineManifest.id === 'string' ? inlineManifest.id.trim() : '');

  if (!effectiveId || !ID_RE.test(effectiveId) || FORBIDDEN_KEYS.has(effectiveId)) {
    return { ok: false, status: 400, errors: ['非法 themeId：仅允许小写字母、数字、连字符和下划线'] };
  }

  const userDir = dataDir ? path.join(dataDir, 'themes', effectiveId) : null;
  const builtinRepoDir = path.join(repoRoot || DEFAULT_REPO_ROOT, 'themes', effectiveId);
  const builtinLegacyDir = path.join(HERE, 'themes', effectiveId);

  const existsUser = Boolean(userDir && fs.existsSync(path.join(userDir, 'manifest.json')));
  const existsBuiltin = fs.existsSync(path.join(builtinRepoDir, 'manifest.json'))
    || fs.existsSync(path.join(builtinLegacyDir, 'manifest.json'));

  if (existsBuiltin && !allowBuiltinPreview) {
    return {
      ok: false,
      status: 400,
      errors: [`主题 ID "${effectiveId}" 与仓库已有主题重名，请更换新的唯一 ID 后再提交 PR`],
    };
  }

  if (!existsUser && !hasInlineManifest && (!allowBuiltinPreview || !existsBuiltin)) {
    return {
      ok: false,
      status: 404,
      errors: [`未找到本地自定义主题 "${effectiveId}"：请先点击「保存到本地主题库」，或在请求体中直接附带 manifest 对象。`],
    };
  }

  const themeDir = existsUser
    ? userDir
    : ((!hasInlineManifest && allowBuiltinPreview)
      ? (fs.existsSync(path.join(builtinRepoDir, 'manifest.json')) ? builtinRepoDir : builtinLegacyDir)
      : null);

  let rawManifest;
  let manifestRawText;
  if (hasInlineManifest) {
    rawManifest = inlineManifest;
    manifestRawText = JSON.stringify(inlineManifest, null, 2);
  } else {
    manifestRawText = fs.readFileSync(path.join(themeDir, 'manifest.json'), 'utf8');
    try {
      rawManifest = parseJsonRejectDuplicateKeys(manifestRawText);
    } catch (e) {
      return { ok: false, status: 400, errors: ['manifest.json JSON 解析失败：' + e.message] };
    }
  }

  const checked = validateThemeManifest({ ...rawManifest, id: effectiveId });
  const schemaOk = Boolean(checked.ok);
  if (!schemaOk) {
    errors.push(...(checked.errors || ['Schema 校验失败']));
  }

  const wcag = checked.ok ? checked.wcag : evaluateThemeWcag(rawManifest);
  const wcagPass = Boolean(wcag && wcag.pass);
  if (!wcagPass) {
    errors.push('WCAG 2.1 AA 对比度门禁未通过：' + (wcag && wcag.violations ? wcag.violations.join('; ') : '对比度不足'));
  }

  const normalizedManifestText = checked.ok
    ? JSON.stringify(checked.manifest, null, 2) + '\n'
    : manifestRawText;
  const isV11Flow = Boolean(
    checked.ok && (
      checked.manifest.schema === THEME_SCHEMA_V11
      || checked.manifest.typography
      || checked.manifest.iconOverrides
      || checked.manifest.sceneSlots
    ),
  );

  // P1-14: 统一使用 ThemeAssetGraph 收集完整资产（支持磁盘目录或 Studio 提交的 inlineAssets）并在隔离目录执行 community 三红线审核
  let sizeBytes = Buffer.byteLength(normalizedManifestText, 'utf8');
  let files = ['manifest.json'];
  let disallowed = [];
  const decodedInlineAssets = [];
  let auditReport = null;

  if (isPlainObject(inlineAssets) && checked.ok) {
    const graph = buildThemeAssetGraph(checked.manifest);
    for (const [relKey, node] of graph.nodes.entries()) {
      const rawVal = inlineAssets[relKey]
        ?? (!isV11Flow && node.role === 'backdrop' ? inlineAssets.backdrop : null)
        ?? (!isV11Flow && node.role === 'preview' ? inlineAssets.preview : null);
      if (typeof rawVal !== 'string' || !rawVal) {
        errors.push(`社区主题 PR 资产缺失：${relKey}`);
        continue;
      }
      const dec = decodeBase64DataUri(rawVal, MAX_COMMUNITY_PR_BYTES, { strictBase64: isV11Flow });
      if (!dec.ok) {
        errors.push(`社区主题 PR 资产校验失败 (${relKey})：${dec.error}`);
        continue;
      }
      decodedInlineAssets.push({ relKey, buf: dec.buf });
      files.push(relKey);
      sizeBytes += dec.buf.length;
    }
    // 检查是否存在未被引用的多余资产
    for (const k of Object.keys(inlineAssets)) {
      if (!graph.nodes.has(k) && !(!isV11Flow && (k === 'backdrop' || k === 'preview'))) {
        disallowed.push(k + ' (未被 manifest 引用)');
      }
    }
    if (errors.length === 0) {
      const tmpAuditDir = fs.mkdtempSync(path.join(os.tmpdir(), 'as-pr-audit-'));
      try {
        fs.writeFileSync(path.join(tmpAuditDir, 'manifest.json'), normalizedManifestText, 'utf8');
        for (const item of decodedInlineAssets) {
          const dst = path.join(tmpAuditDir, ...item.relKey.split('/'));
          fs.mkdirSync(path.dirname(dst), { recursive: true });
          fs.writeFileSync(dst, item.buf);
        }
        auditReport = auditThemeManifest(checked.manifest, {
          profile: 'community',
          themeDir: tmpAuditDir,
          allowBuiltinId: allowBuiltinPreview,
          legacyV1BorderAdvisory: !isV11Flow,
        });
      } finally {
        try { fs.rmSync(tmpAuditDir, { recursive: true, force: true }); } catch {}
      }
    }
  } else if (themeDir && fs.existsSync(themeDir)) {
    const collected = collectSafeThemeFiles(themeDir);
    files = collected.files;
    disallowed = collected.disallowed;
    sizeBytes = dirSizeBytes(themeDir);
    if (hasInlineManifest) {
      const diskMfSize = fs.existsSync(path.join(themeDir, 'manifest.json'))
        ? fs.statSync(path.join(themeDir, 'manifest.json')).size
        : 0;
      sizeBytes = Math.max(0, sizeBytes - diskMfSize) + Buffer.byteLength(normalizedManifestText, 'utf8');
    }
    if (checked.ok) {
      auditReport = auditThemeManifest(checked.manifest, {
        profile: 'community',
        themeDir,
        allowBuiltinId: allowBuiltinPreview,
        legacyV1BorderAdvisory: !isV11Flow,
      });
    }
  } else if (checked.ok) {
    const graph = buildThemeAssetGraph(checked.manifest);
    if (graph.nodes.size > 0) {
      for (const missingKey of graph.nodes.keys()) {
        errors.push(`manifest 声明的本地资产未随 PR 提供：${missingKey}`);
      }
    }
    auditReport = auditThemeManifest(checked.manifest, {
      profile: 'community',
      allowBuiltinId: allowBuiltinPreview,
      legacyV1BorderAdvisory: !isV11Flow,
    });
  }

  const sizePass = sizeBytes <= MAX_COMMUNITY_PR_BYTES;
  if (!sizePass) {
    errors.push(`主题包总体积 ${sizeBytes} 字节超过 2MB（${MAX_COMMUNITY_PR_BYTES} 字节）Git PR 限制，请将大资源迁移至 externalAssets`);
  }

  if (disallowed.length > 0) {
    errors.push('主题目录包含不允许提交的文件类型：' + disallowed.join(', '));
  }

  if (auditReport && !auditReport.ok) {
    for (const issue of auditReport.blockingIssues) {
      // 避免与已报错的 WCAG/size 重复，同时保留全部三红线阻断详情
      if (issue.code !== 'R2_COMMUNITY_SIZE_EXCEEDED' && issue.code !== 'R1_TEXT_CONTRAST') {
        errors.push(`[${issue.redline}][${issue.code}] ${issue.message}`);
      }
    }
  }

  // 隐私零违规扫描（manifest.json + 可选磁盘 README.md）
  const localRules = getLocalPrivacyRulesSafe();
  const privacyFindings = [];
  const manifestScan = scanAndSanitizeText(`themes/${effectiveId}/manifest.json`, manifestRawText, localRules, { autoFix: false });
  if (manifestScan.secretHits.length > 0) {
    privacyFindings.push(`manifest.json 命中密钥规则 (${manifestScan.secretHits.length} 处)`);
  }
  if (manifestScan.privacyHits.length > 0) {
    privacyFindings.push(`manifest.json 命中本机隐私/路径规则 (${manifestScan.privacyHits.length} 处)`);
  }
  if (manifestScan.unknownIdHits.length > 0) {
    privacyFindings.push(`manifest.json 命中非占位 QQ/群号规则 (${manifestScan.unknownIdHits.length} 处)`);
  }
  if (themeDir && fs.existsSync(path.join(themeDir, 'README.md'))) {
    const content = fs.readFileSync(path.join(themeDir, 'README.md'), 'utf8');
    const scan = scanAndSanitizeText(`themes/${effectiveId}/README.md`, content, localRules, { autoFix: false });
    if (scan.secretHits.length > 0) {
      privacyFindings.push(`README.md 命中密钥规则 (${scan.secretHits.length} 处)`);
    }
    if (scan.privacyHits.length > 0) {
      privacyFindings.push(`README.md 命中本机隐私/路径规则 (${scan.privacyHits.length} 处)`);
    }
    if (scan.unknownIdHits.length > 0) {
      privacyFindings.push(`README.md 命中非占位 QQ/群号规则 (${scan.unknownIdHits.length} 处)`);
    }
  }
  const privacyPass = privacyFindings.length === 0;
  if (!privacyPass) {
    errors.push('隐私脱敏门禁未通过：' + privacyFindings.join('；'));
  }

  const checks = {
    schema: { pass: schemaOk, errors: checked.ok ? [] : (checked.errors || []) },
    wcag: { pass: wcagPass, level: wcag ? wcag.level : 'FAIL', minRatio: wcag ? wcag.minRatio : 0, violations: wcag ? wcag.violations : [] },
    size: { pass: sizePass, sizeBytes, maxBytes: MAX_COMMUNITY_PR_BYTES },
    files: { pass: disallowed.length === 0, files, disallowed },
    privacy: { pass: privacyPass, findings: privacyFindings },
    audit: auditReport
      ? { ok: auditReport.ok, redlines: auditReport.redlines, blockers: auditReport.blockingIssues.length, blockingIssues: auditReport.blockingIssues }
      : null,
  };

  return {
    ok: errors.length === 0,
    status: errors.length === 0 ? 200 : 400,
    themeId: effectiveId,
    errors,
    checks,
    themeDir,
    manifest: checked.ok ? checked.manifest : null,
    files,
    decodedInlineAssets,
    sizeBytes,
  };
}

// ── 鉴权与只读守卫 ──────────────────────────────────────────────────────────

function checkWriteAuth(req, url, deps) {
  if (deps && typeof deps.checkAuth === 'function') {
    return Boolean(deps.checkAuth(req, url));
  }
  if (deps && deps.auth && typeof deps.auth.ok === 'function') {
    return Boolean(deps.auth.ok(req, url));
  }
  // Fail-Closed：未注入鉴权依赖时默认拒绝写操作（server.mjs 始终传入 auth）
  return false;
}

function isReadonlyMode(deps) {
  if (deps && typeof deps.readonly === 'boolean') return deps.readonly;
  return readonlyEnabled();
}

function sendReadonlyRejection(res, route) {
  sendJson(res, 403, {
    ok: false,
    status: 'rejected',
    reason: 'UNAVAILABLE',
    code: 'SOUL_READONLY',
    route,
    error: '只读模式（AGENT_SOUL_READONLY）已开启，禁止执行写操作或外部提交',
  });
}

// ── 提交一致性：预览缓存 / 幂等记录 / 单飞锁 ────────────────────────────────
// ★ 2026-12-09（审计修复）：
//   · dryRun 返回的 title / body 就是最终要提交的全文，附 contentHash = sha256(JSON.stringify([title, body]))；
//     真提交带 contentHash 时直接取服务端缓存的那一份（10 分钟有效），不再重新收集诊断包 —— 用户看到的就是提交的。
//   · 同一时刻只允许一个 Issue / PR 提交在跑，第二个并发请求 409 BUSY。
//   · 同一内容 10 分钟内已成功提交过，直接返回上次结果（idempotent: true），客户端超时重试不会再建重复 Issue / PR。

const _issuePreviewCache = new Map();
const _recentSubmissions = new Map();
let _submissionLock = null;

/**
 * Issue / PR 最终内容的指纹，十六进制小写。
 * - 无附件的纯 Issue（默认兼容形态）：`sha256(JSON.stringify([title, body]))`；
 * - 含附件或 PR 模式：额外绑定 `mode + attachments(name, sha256) + prTargetPath + baseBranch`，
 *   增删改任意附件或切换模式都会立刻使旧预览失效。
 */
export function computeIssueContentHash(title, body, opts = null) {
  const mode = (opts && typeof opts.mode === 'string' && opts.mode.trim()) ? opts.mode.trim().toLowerCase() : 'issue';
  const atts = (opts && Array.isArray(opts.attachments)) ? opts.attachments : [];
  const prTargetPath = (opts && typeof opts.prTargetPath === 'string') ? opts.prTargetPath.trim() : '';
  const baseBranch = (opts && typeof opts.baseBranch === 'string') ? opts.baseBranch.trim() : '';
  if (mode === 'issue' && atts.length === 0 && !prTargetPath) {
    return crypto.createHash('sha256').update(JSON.stringify([String(title), String(body)]), 'utf8').digest('hex');
  }
  const attTuple = atts.map((a) => [String(a.name || ''), String(a.sha256 || '')]);
  return crypto
    .createHash('sha256')
    .update(JSON.stringify([mode, String(title), String(body), attTuple, prTargetPath, baseBranch]), 'utf8')
    .digest('hex');
}

function pruneExpired(map, now) {
  for (const [k, v] of map) {
    if (!v || v.expiresAt <= now) map.delete(k);
  }
}

function putBounded(map, key, value) {
  map.delete(key);
  map.set(key, value);
  while (map.size > MAX_STATE_CACHE_ENTRIES) map.delete(map.keys().next().value);
}

function lookupUnexpired(map, key, now) {
  const v = map.get(key);
  if (!v) return null;
  if (v.expiresAt <= now) {
    map.delete(key);
    return null;
  }
  return v;
}

function rememberIssuePreview(hash, content, now) {
  pruneExpired(_issuePreviewCache, now);
  putBounded(_issuePreviewCache, hash, { content: { ...content }, expiresAt: now + ISSUE_PREVIEW_TTL_MS });
}

function lookupIssuePreview(hash, now) {
  const v = lookupUnexpired(_issuePreviewCache, hash, now);
  return v ? { ...v.content } : null;
}

function rememberSubmission(key, result, now) {
  pruneExpired(_recentSubmissions, now);
  putBounded(_recentSubmissions, key, { result: { ...result }, expiresAt: now + SUBMISSION_IDEMPOTENCY_TTL_MS });
}

function lookupSubmission(key, now) {
  const v = lookupUnexpired(_recentSubmissions, key, now);
  return v ? { ...v.result } : null;
}

/** 单飞锁：拿到返回令牌，拿不到返回 null。检查与加锁之间不能有 await。 */
function tryAcquireSubmissionLock(kind) {
  if (_submissionLock) return null;
  const token = { kind, since: Date.now() };
  _submissionLock = token;
  return token;
}

function releaseSubmissionLock(token) {
  if (token && _submissionLock === token) _submissionLock = null;
}

function sendBusy(res, route) {
  sendJson(res, 409, {
    ok: false,
    code: 'BUSY',
    route,
    error: '已有一个 GitHub Issue / PR 提交正在进行，请等它完成后再试（避免重复创建）',
  });
}

/** 仅供测试：清空 gh 状态缓存、预览缓存、幂等记录与提交锁。 */
export function __resetGithubCollabStateForTests() {
  _ghStatusCache.entry = null;
  _ghStatusCache.inflight = null;
  _issuePreviewCache.clear();
  _recentSubmissions.clear();
  _submissionLock = null;
  _cachedLocalIdentity = null;
  _identityScrubberCache.clear();
}

/**
 * 通过 `gh` CLI 上传 Issue 附件（严格参数数组 + stdin 传输，零 shell 注入）：
 * - 已内联小文本（<=16 KiB）：直接记 `embedded-inline`；
 * - 大文本/日志/补丁（>16 KiB）：走 `gh gist create --public=false`（stdin）；
 * - 图片/压缩包：上传到用户 fork 的独立 `feedback-assets` 分支（`gh api` Contents API，stdin JSON）；
 * - 任何单项上传失败绝不静默丢弃或谎报成功，如实记为 `manual-upload-required` 并附人工拖拽指引。
 */
async function uploadIssueAttachmentsWithGh({ attachments, status, repo, baseBranch, execAsync }) {
  const uploads = [];
  const markdownLines = [];
  let hasManualFallback = false;

  const needForkAsset = attachments.some((a) => !a.inlineEligible && a.deliveryPlan === 'gh-fork-asset');
  let forkRepo = null;
  let forkAssetsReady = false;
  let forkPrepError = null;
  const assetBranch = 'feedback-assets';

  if (needForkAsset && status.account) {
    const repoNameOnly = repo.split('/')[1] || 'dsh-agent-soul';
    forkRepo = `${status.account}/${repoNameOnly}`;
    const apiOpts = (timeout, extra = {}) => ({
      encoding: 'utf8',
      timeout,
      windowsHide: true,
      stdio: ['pipe', 'pipe', 'pipe'],
      ...extra,
    });
    try {
      try {
        await execAsync(status.ghExeInternal, ['repo', 'fork', repo, '--clone=false'], apiOpts(30000));
      } catch {
        // 已存在 fork 时继续检查分支引用
      }
      let branchExists = false;
      try {
        await execAsync(status.ghExeInternal, ['api', `repos/${forkRepo}/git/ref/heads/${assetBranch}`], apiOpts(15000));
        branchExists = true;
      } catch {
        branchExists = false;
      }
      if (!branchExists) {
        let baseSha = null;
        for (const cand of [baseBranch, 'main', 'master']) {
          try {
            const refOut = String((await execAsync(
              status.ghExeInternal,
              ['api', `repos/${forkRepo}/git/ref/heads/${cand}`],
              apiOpts(15000),
            )) || '');
            const parsed = JSON.parse(refOut);
            if (parsed && parsed.object && typeof parsed.object.sha === 'string' && parsed.object.sha) {
              baseSha = parsed.object.sha;
              break;
            }
          } catch {
            // 尝试下一个候选基线分支
          }
        }
        if (baseSha) {
          await execAsync(
            status.ghExeInternal,
            ['api', '--method', 'POST', `repos/${forkRepo}/git/refs`, '--input', '-'],
            apiOpts(15000, { input: JSON.stringify({ ref: `refs/heads/${assetBranch}`, sha: baseSha }) }),
          );
          branchExists = true;
        }
      }
      forkAssetsReady = branchExists;
      if (!forkAssetsReady) {
        forkPrepError = '未能准备 fork 附件分支 feedback-assets';
      }
    } catch (err) {
      forkPrepError = sanitizePathDisplay(String((err && err.stderr) || (err && err.message) || err));
    }
  } else if (needForkAsset) {
    forkPrepError = '无法解析当前 GitHub 登录账号，无法定位 fork 附件分支';
  }

  const dateTag = new Date().toISOString().slice(0, 10);

  for (const att of attachments) {
    if (att.inlineEligible) {
      uploads.push({ name: att.name, kind: att.kind, status: 'embedded-inline', sha256: att.sha256 });
      continue;
    }

    if (att.deliveryPlan === 'gh-gist') {
      try {
        const gistOut = String((await execAsync(
          status.ghExeInternal,
          ['gist', 'create', '--public=false', '--filename', att.name, '--desc', 'AgentSoul sanitized feedback attachment', '-'],
          {
            encoding: 'utf8',
            timeout: 25000,
            windowsHide: true,
            input: att.textContent || '',
            stdio: ['pipe', 'pipe', 'pipe'],
          },
        )) || '');
        const mUrl = /https:\/\/gist\.github\.com\/[^\s]+/i.exec(gistOut);
        if (mUrl) {
          const url = mUrl[0].trim();
          uploads.push({ name: att.name, kind: att.kind, status: 'uploaded-gist', url, sha256: att.sha256 });
          markdownLines.push(`- **Attachment (Secret Gist)**: [\`${att.name}\`](${url}) (\`${att.sha256.slice(0, 12)}\`)`);
        } else {
          hasManualFallback = true;
          uploads.push({
            name: att.name,
            kind: att.kind,
            status: 'manual-upload-required',
            reason: 'gh gist create 未返回可识别的 Gist 链接',
            sha256: att.sha256,
          });
        }
      } catch (err) {
        hasManualFallback = true;
        uploads.push({
          name: att.name,
          kind: att.kind,
          status: 'manual-upload-required',
          reason: sanitizePathDisplay(String((err && err.stderr) || (err && err.message) || err)),
          sha256: att.sha256,
        });
      }
      continue;
    }

    // Binary image / archive via fork Contents API
    if (!forkAssetsReady || !forkRepo) {
      hasManualFallback = true;
      uploads.push({
        name: att.name,
        kind: att.kind,
        status: 'manual-upload-required',
        reason: forkPrepError || 'fork 附件分支不可用',
        sha256: att.sha256,
      });
      continue;
    }

    const assetRelPath = `feedback-assets/${dateTag}-${att.sha256.slice(0, 10)}/${att.name}`;
    try {
      const apiPayload = JSON.stringify({
        message: `chore(feedback): upload sanitized asset ${att.name}`,
        content: att.buffer.toString('base64'),
        branch: assetBranch,
      });
      const putOut = String((await execAsync(
        status.ghExeInternal,
        ['api', '--method', 'PUT', `repos/${forkRepo}/contents/${assetRelPath}`, '--input', '-'],
        {
          encoding: 'utf8',
          timeout: 30000,
          windowsHide: true,
          input: apiPayload,
          stdio: ['pipe', 'pipe', 'pipe'],
        },
      )) || '');
      let assetUrl = `https://raw.githubusercontent.com/${forkRepo}/${assetBranch}/${assetRelPath}`;
      try {
        const parsed = JSON.parse(putOut);
        const dl = parsed && parsed.content && typeof parsed.content.download_url === 'string'
          ? parsed.content.download_url.trim()
          : '';
        if (/^https:\/\/(?:raw\.githubusercontent\.com|github\.com)\//i.test(dl)) {
          assetUrl = dl;
        }
      } catch {
        // 使用确定性的 raw.githubusercontent.com 链接
      }
      uploads.push({
        name: att.name,
        kind: att.kind,
        status: 'uploaded-asset',
        url: assetUrl,
        sha256: att.sha256,
      });
      if (att.kind === 'image') {
        markdownLines.push(`![${att.name}](${assetUrl})`);
      } else {
        markdownLines.push(`- **Archive Attachment**: [\`${att.name}\`](${assetUrl}) (\`${att.sha256.slice(0, 12)}\`)`);
      }
    } catch (err) {
      hasManualFallback = true;
      uploads.push({
        name: att.name,
        kind: att.kind,
        status: 'manual-upload-required',
        reason: sanitizePathDisplay(String((err && err.stderr) || (err && err.message) || err)),
        sha256: att.sha256,
      });
    }
  }

  return { uploads, markdownLines, hasManualFallback };
}

/**
 * 真提交 Issue（调用方已完成脱敏 / 门禁 / 幂等检查）：持单飞锁 → 新鲜探测 gh → 附件上传（如有）→ `gh issue create --body-file -`。
 * 正文经 stdin 传入，不再受 Windows 命令行长度上限（约 32K 字符）影响。
 */
async function submitIssueContent(res, content, deps) {
  const {
    repo, category, title, body, labels, prefillUrl, blockedSecretsCount, contentHash, previewed,
    attachments = [], attachmentsAudit = [], baseBranch = DEFAULT_GITHUB_BASE_BRANCH,
  } = content;
  const base = {
    repo,
    submissionMode: 'issue',
    category,
    title,
    labels,
    sanitized: true,
    blockedSecretsCount,
    contentHash,
    previewed,
    ...(attachmentsAudit.length ? { attachmentsAudit } : {}),
  };
  const lockToken = tryAcquireSubmissionLock('issue');
  if (!lockToken) {
    sendBusy(res, 'POST /api/github/issue');
    return;
  }
  try {
    const status = await getGhStatusCached(deps, { fresh: true });
    if (!status.installed || !status.authenticated || !status.ghExeInternal) {
      const fallbackUploads = attachments.map((a) => ({
        name: a.name,
        kind: a.kind,
        status: a.inlineEligible ? 'embedded-inline' : 'manual-upload-required',
        sha256: a.sha256,
        ...(a.inlineEligible ? {} : { reason: '未通过 gh CLI 登录，请在浏览器 Issue 编辑框手动拖入该脱敏附件' }),
      }));
      const needManual = fallbackUploads.filter((u) => u.status === 'manual-upload-required');
      const extraHint = needManual.length
        ? `；另有 ${needManual.length} 个二进制/大附件（${needManual.map((u) => u.name).join(', ')}）需在打开的 GitHub 网页编辑框中手动拖入。`
        : '';
      sendJson(res, 200, {
        ok: true,
        mode: 'web-fallback',
        ...base,
        markdown: body,
        prefillUrl,
        ...(fallbackUploads.length ? { attachmentUploads: fallbackUploads, attachmentsPartialFallback: needManual.length > 0 } : {}),
        hint: (!status.installed
          ? '本机未安装 GitHub CLI，已为您生成脱敏后的 Web 预填链接，点击即可在浏览器提交 Issue'
          : 'GitHub CLI 尚未登录，已降级为浏览器预填链接；也可先完成 gh auth login 后一键直提') + extraHint,
      });
      return;
    }

    const execAsync = resolveExecAsync(deps);
    let submitBody = body;
    let attachmentUploads = [];
    let hasManualFallback = false;

    if (attachments.length > 0) {
      const uploaded = await uploadIssueAttachmentsWithGh({
        attachments,
        status,
        repo,
        baseBranch,
        execAsync,
      });
      attachmentUploads = uploaded.uploads;
      hasManualFallback = uploaded.hasManualFallback;
      if (uploaded.markdownLines.length > 0) {
        const section = '\n\n### Attached Media & Files (Sanitized)\n\n' + uploaded.markdownLines.join('\n\n') + '\n';
        if ((submitBody + section).length <= MAX_FINAL_ISSUE_BODY_CHARS) {
          submitBody += section;
        }
      }
      if (hasManualFallback) {
        const failedNames = attachmentUploads
          .filter((u) => u.status === 'manual-upload-required')
          .map((u) => u.name);
        const note = `\n\n> Note: The following sanitized attachment(s) could not be uploaded automatically and should be attached manually on GitHub: ${failedNames.map((n) => `\`${n}\``).join(', ')}\n`;
        if ((submitBody + note).length <= MAX_FINAL_ISSUE_BODY_CHARS) {
          submitBody += note;
        }
      }
    }

    // 真实提交：严格使用参数数组，零 shell 注入；正文走 stdin
    const ghOpts = {
      encoding: 'utf8',
      timeout: 20000,
      windowsHide: true,
      input: submitBody,
      stdio: ['pipe', 'pipe', 'pipe'],
    };
    const baseArgs = ['issue', 'create', '--repo', repo, '--title', title, '--body-file', '-'];
    let stdout = '';
    try {
      stdout = String((await execAsync(status.ghExeInternal, [...baseArgs, '--label', labels.join(',')], ghOpts)) || '');
    } catch (err) {
      const errMsg = String((err && err.stderr) || (err && err.message) || '');
      // 仓库未建该 label 时自动回退无 label 重试一次
      if (/label.*not found|could not add label/i.test(errMsg)) {
        try {
          stdout = String((await execAsync(status.ghExeInternal, baseArgs, ghOpts)) || '');
        } catch (err2) {
          sendJson(res, 200, {
            ok: true,
            mode: 'web-fallback',
            ...base,
            markdown: submitBody,
            prefillUrl,
            ...(attachmentUploads.length ? { attachmentUploads, attachmentsPartialFallback: hasManualFallback } : {}),
            hint: 'gh CLI 提交失败，已自动降级为 Web 预填链接：' + sanitizePathDisplay(String((err2 && err2.message) || err2)),
          });
          return;
        }
      } else {
        sendJson(res, 200, {
          ok: true,
          mode: 'web-fallback',
          ...base,
          markdown: submitBody,
          prefillUrl,
          ...(attachmentUploads.length ? { attachmentUploads, attachmentsPartialFallback: hasManualFallback } : {}),
          hint: 'gh CLI 提交失败，已自动降级为 Web 预填链接：' + sanitizePathDisplay(errMsg || 'network/auth error'),
        });
        return;
      }
    }

    const urlMatch = /https:\/\/github\.com\/[^\s]+/i.exec(stdout);
    const result = {
      ok: true,
      mode: 'gh-cli',
      ...base,
      issueUrl: urlMatch ? urlMatch[0].trim() : null,
      ...(attachmentUploads.length ? { attachmentUploads, attachmentsPartialFallback: hasManualFallback } : {}),
      ...(hasManualFallback
        ? { hint: 'Issue 已创建，但部分附件未能自动上传（请查看 attachmentUploads 并在 Issue 网页手动拖入对应文件）。' }
        : {}),
    };
    rememberSubmission('issue:' + contentHash, result, nowMs(deps));
    sendJson(res, 200, result);
  } finally {
    releaseSubmissionLock(lockToken);
  }
}

/**
 * 真提交社区贡献 PR（`mode: 'pr'` 或 `POST /api/github/pr`）：
 * - 持单飞锁（409 BUSY）+ 10 分钟幂等；
 * - 严格在隔离临时目录执行 fork -> shallow clone -> checkout -b -> 校验写入安全白名单目录 / `git apply` 脱敏补丁 -> commit -> push -> `gh pr create --body-file -`；
 * - 全部子进程异步无 shell；不可用或遇阻时优雅降级为 Web PR 预填引导。
 */
async function submitCommunityPrContent(res, content, deps, routeLabel = 'POST /api/github/pr') {
  const {
    repo, baseBranch, branchPrefix, prTargetPath, title, body, webPrUrl,
    blockedSecretsCount, contentHash, previewed,
    attachments = [], attachmentsAudit = [],
  } = content;

  const base = {
    repo,
    submissionMode: 'pr',
    baseBranch,
    prTargetPath,
    title,
    prTitle: title,
    sanitized: true,
    blockedSecretsCount,
    contentHash,
    previewed,
    attachmentsAudit,
  };

  const lockToken = tryAcquireSubmissionLock('pr');
  if (!lockToken) {
    sendBusy(res, routeLabel);
    return;
  }

  try {
    const status = await getGhStatusCached(deps, { fresh: true });
    if (!status.installed || !status.authenticated || !status.ghExeInternal || !status.account) {
      sendJson(res, 200, {
        ok: true,
        mode: 'web-fallback',
        ...base,
        prBody: body,
        markdown: body,
        webPrUrl,
        prefillUrl: webPrUrl,
        hint: !status.installed
          ? '本机未安装 GitHub CLI，已生成脱敏 PR 引导链接，请在 GitHub 网页端 Fork 后提交 PR。'
          : 'GitHub CLI 尚未登录，已降级为 Web PR 引导；也可先完成 gh auth login 后一键提交 PR。',
      });
      return;
    }

    const execAsync = resolveExecAsync(deps);
    const gitExe = (deps && typeof deps.gitExe === 'string' && deps.gitExe) || 'git';
    const tmpRoot = fs.mkdtempSync(path.join(os.tmpdir(), 'agentsoul-contrib-pr-'));
    const cloneDir = path.join(tmpRoot, 'repo');
    const slug = derivePrSlug(title, contentHash);
    const branchName = `${branchPrefix || 'contrib'}/${slug}-${Date.now().toString(36)}`;
    const repoNameOnly = repo.split('/')[1] || 'dsh-agent-soul';
    const forkRepo = `${status.account}/${repoNameOnly}`;
    const cmdOpts = (timeout, extra = {}) => ({
      encoding: 'utf8',
      timeout,
      windowsHide: true,
      stdio: ['ignore', 'pipe', 'pipe'],
      ...extra,
    });

    try {
      // 1) 确保用户账号下已有 fork
      try {
        await execAsync(status.ghExeInternal, ['repo', 'fork', repo, '--clone=false'], cmdOpts(30000));
      } catch {
        // 已存在 fork 时继续 clone
      }

      // 2) 浅克隆 fork 仓库的 baseBranch 到隔离临时目录
      await execAsync(
        status.ghExeInternal,
        ['repo', 'clone', forkRepo, cloneDir, '--', '--depth', '1', '--branch', baseBranch],
        cmdOpts(60000),
      );
      // 某些 mock 测试中 clone 桩不真正创建目录，确保隔离目录存在
      fs.mkdirSync(cloneDir, { recursive: true });

      // 3) 切出贡献分支
      await execAsync(gitExe, ['checkout', '-b', branchName], cmdOpts(15000, { cwd: cloneDir }));

      // 4) 应用已验证的 .patch/.diff 补丁，或向安全白名单目录写入脱敏/去 EXIF 附件
      const stagePaths = new Set();
      const patchItems = attachments.filter((a) => a.kind === 'patch');
      const fileItems = attachments.filter((a) => a.kind !== 'patch');

      for (let i = 0; i < patchItems.length; i += 1) {
        const patch = patchItems[i];
        const touched = validatePatchTargets(patch.textContent || '', patch.name);
        const patchFile = path.join(tmpRoot, `contrib-${i}.patch`);
        fs.writeFileSync(patchFile, patch.textContent || '', 'utf8');
        await execAsync(gitExe, ['apply', '--check', patchFile], cmdOpts(15000, { cwd: cloneDir }));
        await execAsync(gitExe, ['apply', patchFile], cmdOpts(15000, { cwd: cloneDir }));
        for (const tp of touched) stagePaths.add(tp);
      }

      const resolvedCloneRoot = path.resolve(cloneDir);
      if (fileItems.length > 0 || patchItems.length === 0) {
        const safeTargetDir = validatePrTargetPath(prTargetPath, title);
        const dstDir = path.resolve(cloneDir, safeTargetDir);
        if (!dstDir.startsWith(resolvedCloneRoot + path.sep)) {
          throw makeAttachmentError('FORBIDDEN_PR_PATH', '目标目录越界，已中断 PR 写入');
        }
        fs.mkdirSync(dstDir, { recursive: true });
        for (const item of fileItems) {
          const dstFile = path.resolve(dstDir, item.name);
          if (!dstFile.startsWith(dstDir + path.sep)) {
            throw makeAttachmentError('FORBIDDEN_PR_PATH', `附件写入路径越界：${item.name}`);
          }
          fs.writeFileSync(dstFile, item.buffer);
        }
        if (fileItems.length === 0) {
          const summaryMd = `# ${title}\n\n${body.trim()}\n`;
          fs.writeFileSync(path.join(dstDir, 'SUBMISSION.md'), summaryMd, 'utf8');
        }
        stagePaths.add(safeTargetDir);
      }

      // 5) git add / commit / push（仅添加显式通过校验的路径）
      await execAsync(gitExe, ['add', '--', ...Array.from(stagePaths)], cmdOpts(15000, { cwd: cloneDir }));
      const safeCommitSubject = title.replace(/[\r\n]+/g, ' ').trim().slice(0, 100) || 'community contribution';
      await execAsync(gitExe, ['commit', '-m', `contrib: ${safeCommitSubject}`], cmdOpts(15000, { cwd: cloneDir }));
      await execAsync(gitExe, ['push', '-u', 'origin', branchName], cmdOpts(60000, { cwd: cloneDir }));

      // 6) gh pr create（正文走 stdin：--body-file -）
      const prOut = String((await execAsync(status.ghExeInternal, [
        'pr', 'create',
        '--repo', repo,
        '--base', baseBranch,
        '--head', `${status.account}:${branchName}`,
        '--title', title,
        '--body-file', '-',
      ], cmdOpts(30000, { cwd: cloneDir, input: body, stdio: ['pipe', 'pipe', 'pipe'] }))) || '');

      const prUrlMatch = /https:\/\/github\.com\/[^\s]+/i.exec(prOut);
      const prUrl = prUrlMatch ? prUrlMatch[0].trim() : null;
      const result = {
        ok: true,
        mode: 'gh-cli',
        ...base,
        branch: branchName,
        prUrl,
        issueUrl: prUrl,
        url: prUrl,
      };
      rememberSubmission('pr:' + contentHash, result, nowMs(deps));
      sendJson(res, 200, result);
    } catch (err) {
      if (err && err.code === 'FORBIDDEN_PR_PATH') {
        sendJson(res, 400, { ok: false, code: err.code, error: err.message });
        return;
      }
      sendJson(res, 200, {
        ok: true,
        mode: 'web-fallback',
        ...base,
        prBody: body,
        markdown: body,
        webPrUrl,
        prefillUrl: webPrUrl,
        hint: '自动创建 PR 失败，已安全降级为 Web PR 引导：' + sanitizePathDisplay(String((err && err.stderr) || (err && err.message) || err)),
      });
    } finally {
      try { fs.rmSync(tmpRoot, { recursive: true, force: true }); } catch {}
    }
  } finally {
    releaseSubmissionLock(lockToken);
  }
}

/**
 * 处理社区反馈 Issue 与社区贡献 PR（`POST /api/github/issue` 与 `POST /api/github/pr` 共用内核）。
 */
async function processFeedbackOrPrRequest({ res, body, deps, repo, defaultBaseBranch, forcedMode = null, routeLabel = 'POST /api/github/issue' }) {
  const requestedModeRaw = forcedMode || (typeof body.mode === 'string' ? body.mode.trim().toLowerCase() : 'issue');
  if (requestedModeRaw !== 'issue' && requestedModeRaw !== 'pr') {
    sendJson(res, 400, { ok: false, code: 'INVALID_MODE', error: 'mode 仅支持 issue 或 pr' });
    return true;
  }
  const submissionMode = requestedModeRaw;
  const rawTitle = typeof body.title === 'string' ? body.title.trim() : '';
  const rawBody = typeof body.body === 'string' ? body.body.trim() : '';
  const categoryKey = typeof body.category === 'string'
    ? body.category.trim().toLowerCase()
    : (submissionMode === 'pr' ? 'feature' : 'bug');
  const includeDiagnostics = body.includeDiagnostics !== undefined
    ? body.includeDiagnostics !== false
    : (submissionMode === 'issue');
  const dryRun = body.dryRun === true;
  const rawContentHash = body.contentHash;
  const hasContentHash = !dryRun
    && rawContentHash !== undefined && rawContentHash !== null && rawContentHash !== '';

  // a) 带 contentHash 的真提交：只认 dryRun 时缓存的那份最终内容与脱敏附件，原样提交
  if (hasContentHash) {
    const contentHash = typeof rawContentHash === 'string' ? rawContentHash.trim().toLowerCase() : '';
    if (!CONTENT_HASH_RE.test(contentHash)) {
      sendJson(res, 400, {
        ok: false,
        code: 'INVALID_CONTENT_HASH',
        error: 'contentHash 必须是 dryRun 预览返回的 64 位十六进制 SHA-256',
      });
      return true;
    }
    if (isReadonlyMode(deps)) {
      sendReadonlyRejection(res, routeLabel);
      return true;
    }
    const now = nowMs(deps);
    // 幂等检查与加锁之间不能有 await
    const prior = lookupSubmission('issue:' + contentHash, now) || lookupSubmission('pr:' + contentHash, now);
    if (prior) {
      sendJson(res, 200, { ...prior, idempotent: true });
      return true;
    }
    const preview = lookupIssuePreview(contentHash, now);
    if (!preview) {
      sendJson(res, 410, {
        ok: false,
        code: 'PREVIEW_EXPIRED',
        contentHash,
        error: '预览已过期或不存在（有效期 10 分钟），请重新预览并确认后再提交',
      });
      return true;
    }
    if (preview.submissionMode === 'pr') {
      await submitCommunityPrContent(res, { ...preview, contentHash, previewed: true }, deps, routeLabel);
    } else {
      await submitIssueContent(res, { ...preview, contentHash, previewed: true }, deps);
    }
    return true;
  }

  if (!rawTitle || rawTitle.length > 160) {
    sendJson(res, 400, { ok: false, error: 'title 必须为 1–160 字符的非空字符串' });
    return true;
  }
  if (rawBody.length > 30000) {
    sendJson(res, 400, { ok: false, error: 'body 长度超过 30000 字符上限' });
    return true;
  }
  const catCfg = ALLOWED_ISSUE_CATEGORIES[categoryKey];
  if (!catCfg) {
    sendJson(res, 400, { ok: false, error: 'category 仅支持 bug / feature / theme / question' });
    return true;
  }

  const effectiveBaseBranch = (typeof body.baseBranch === 'string' && body.baseBranch.trim())
    ? body.baseBranch.trim()
    : defaultBaseBranch;
  if (!SAFE_BRANCH_RE.test(effectiveBaseBranch) || effectiveBaseBranch.includes('..') || effectiveBaseBranch.startsWith('-')) {
    sendJson(res, 400, { ok: false, code: 'INVALID_BASE_BRANCH', error: 'baseBranch 分支名格式非法' });
    return true;
  }

  let branchPrefix = 'contrib';
  if (typeof body.branchPrefix === 'string' && body.branchPrefix.trim()) {
    const bp = body.branchPrefix.trim().toLowerCase();
    if (!SAFE_BRANCH_PREFIX_RE.test(bp) || !ALLOWED_PR_BRANCH_PREFIXES.has(bp)) {
      sendJson(res, 400, {
        ok: false,
        code: 'INVALID_BRANCH_PREFIX',
        error: `branchPrefix 仅支持：${Array.from(ALLOWED_PR_BRANCH_PREFIXES).join(', ')}`,
      });
      return true;
    }
    branchPrefix = bp;
  }

  if (!dryRun && isReadonlyMode(deps)) {
    sendReadonlyRejection(res, routeLabel);
    return true;
  }

  // 附件强制校验 + EXIF 剥离 + 文本脱敏
  let attBundle;
  try {
    attBundle = validateAndSanitizeAttachments(body.attachments, {
      identity: deps && deps.identity,
    });
  } catch (err) {
    sendJson(res, err.statusCode || 400, {
      ok: false,
      code: err.code || 'INVALID_ATTACHMENT_TYPE',
      error: String((err && err.message) || err),
      ...(err && typeof err.blockedSecretsCount === 'number' ? { blockedSecretsCount: err.blockedSecretsCount } : {}),
    });
    return true;
  }

  // PR 模式下：严格校验目标目录白名单与每个 .patch/.diff 触及的仓库路径
  let prTargetPath = '';
  let patchTouchedPaths = [];
  if (submissionMode === 'pr') {
    try {
      prTargetPath = validatePrTargetPath(body.prTargetPath, rawTitle);
      for (const att of attBundle.items) {
        if (att.kind === 'patch') {
          patchTouchedPaths.push(...validatePatchTargets(att.textContent || '', att.name));
        }
      }
      patchTouchedPaths = Array.from(new Set(patchTouchedPaths));
    } catch (err) {
      sendJson(res, err.statusCode || 400, {
        ok: false,
        code: err.code || 'FORBIDDEN_PR_PATH',
        error: String((err && err.message) || err),
      });
      return true;
    }
  }

  // 第一道脱敏：标题与正文各自清洗
  const cleanTitleRes = sanitizeCollaboratorText(rawTitle, 'issue-title.txt', undefined, { identity: deps && deps.identity });
  const cleanBodyRes = sanitizeCollaboratorText(rawBody, 'issue-body.md', undefined, { identity: deps && deps.identity });

  let combinedBody = cleanBodyRes.text;

  // Issue 模式下内联 <=16 KiB 的安全脱敏文本/补丁附件
  if (submissionMode === 'issue' && attBundle.items.length > 0) {
    const inlineBlock = buildInlineAttachmentsMarkdown(attBundle.items);
    if (inlineBlock) {
      combinedBody = (combinedBody ? combinedBody + '\n\n' : '') + inlineBlock;
    }
  }

  // PR 模式下附带文件与安全门禁摘要
  if (submissionMode === 'pr') {
    const prMetaLines = [
      '',
      '### Community PR Checklist (Sanitized)',
      `- **Target Path**: \`${prTargetPath}\``,
      `- **Base Branch**: \`${effectiveBaseBranch}\``,
      `- **Attachments**: ${attBundle.audit.length ? attBundle.audit.map((a) => `\`${a.name}\` (${(a.sizeBytes / 1024).toFixed(1)} KB${a.exifStripped ? ', EXIF stripped' : ''})`).join(', ') : 'summary only'}`,
      ...(patchTouchedPaths.length ? [`- **Patched Files**: ${patchTouchedPaths.map((p) => `\`${p}\``).join(', ')}`] : []),
      '- [x] Privacy & secret sanitizer gate passed (`privacy-guard`)',
      '- [x] Safe contribution allowlist verified (no `.github/workflows` or `.githooks` changes)',
    ];
    combinedBody = (combinedBody ? combinedBody + '\n' : '') + prMetaLines.join('\n') + '\n';
  }

  let diagBlockedSecrets = 0;
  if (includeDiagnostics) {
    const ghInfo = await getGhStatusCached(deps);
    const diag = collectSanitizedDiagnostics(deps, { ghInfo });
    diagBlockedSecrets = diag.blockedSecretsCount;
    combinedBody = (combinedBody ? combinedBody + '\n\n' : '')
      + '<details>\n<summary>System Diagnostics (Sanitized)</summary>\n\n'
      + diag.markdown.trim()
      + '\n\n</details>\n';
  }

  // 第二道脱敏：合并后整体再次强制过 privacy-guard 复检
  const prefixedTitle = submissionMode === 'pr'
    ? cleanTitleRes.text
    : (cleanTitleRes.text.startsWith('[') ? cleanTitleRes.text : `${catCfg.prefix} ${cleanTitleRes.text}`);
  const finalTitlePass = sanitizeCollaboratorText(prefixedTitle, 'issue-title-final.txt', undefined, { identity: deps && deps.identity });
  const finalBodyPass = sanitizeCollaboratorText(combinedBody, 'issue-body-final.md', undefined, { identity: deps && deps.identity });

  const totalBlockedSecrets = cleanTitleRes.blockedSecretsCount
    + cleanBodyRes.blockedSecretsCount
    + diagBlockedSecrets
    + attBundle.totalBlockedSecrets
    + finalTitlePass.blockedSecretsCount
    + finalBodyPass.blockedSecretsCount;

  if (!finalTitlePass.verifiedClean || !finalBodyPass.verifiedClean) {
    sendJson(res, 400, {
      ok: false,
      code: 'PRIVACY_GATE_BLOCKED',
      error: '检测到未能自动清除的敏感凭据或隐私信息，已拦截提交。请移除敏感内容后重试。',
      blockedSecretsCount: totalBlockedSecrets,
    });
    return true;
  }

  const finalTitle = finalTitlePass.text;
  const finalBody = finalBodyPass.text;
  if (finalBody.length > MAX_FINAL_ISSUE_BODY_CHARS) {
    sendJson(res, 400, {
      ok: false,
      code: 'BODY_TOO_LONG',
      error: `脱敏并附加诊断/附件后的最终正文 ${finalBody.length} 字符，超过 GitHub 上限 ${MAX_FINAL_ISSUE_BODY_CHARS} 字符；请精简正文或将大文本作为独立附件`,
      finalBodyChars: finalBody.length,
      maxChars: MAX_FINAL_ISSUE_BODY_CHARS,
    });
    return true;
  }

  const prefillUrl = submissionMode === 'pr'
    ? buildWebPrUrl({ repo, baseBranch: effectiveBaseBranch, title: finalTitle, body: finalBody })
    : buildIssuePrefillUrl({ repo, title: finalTitle, body: finalBody, labels: catCfg.labels });

  const contentHash = computeIssueContentHash(finalTitle, finalBody, {
    mode: submissionMode,
    attachments: attBundle.audit,
    prTargetPath,
    baseBranch: submissionMode === 'pr' ? effectiveBaseBranch : '',
  });

  const content = {
    repo,
    submissionMode,
    baseBranch: effectiveBaseBranch,
    branchPrefix,
    prTargetPath,
    category: categoryKey,
    title: finalTitle,
    body: finalBody,
    labels: catCfg.labels,
    prefillUrl,
    webPrUrl: submissionMode === 'pr' ? prefillUrl : undefined,
    blockedSecretsCount: totalBlockedSecrets,
    attachments: attBundle.items,
    attachmentsAudit: attBundle.audit,
  };

  if (dryRun) {
    rememberIssuePreview(contentHash, content, nowMs(deps));
    sendJson(res, 200, {
      ok: true,
      dryRun: true,
      mode: 'dry-run',
      submissionMode,
      repo,
      ...(submissionMode === 'pr' ? { baseBranch: effectiveBaseBranch, prTargetPath, webPrUrl: prefillUrl } : {}),
      category: categoryKey,
      title: finalTitle,
      body: finalBody,
      labels: catCfg.labels,
      prefillUrl,
      attachmentsAudit: attBundle.audit,
      sanitized: true,
      blockedSecretsCount: totalBlockedSecrets,
      verifiedClean: true,
      contentHash,
      previewExpiresInSec: Math.round(ISSUE_PREVIEW_TTL_MS / 1000),
    });
    return true;
  }

  // b) 未带 contentHash 的直提（向后兼容旧客户端）
  const idempPrefix = submissionMode === 'pr' ? 'pr:' : 'issue:';
  const prior = lookupSubmission(idempPrefix + contentHash, nowMs(deps));
  if (prior) {
    sendJson(res, 200, { ...prior, idempotent: true, previewed: false });
    return true;
  }
  if (submissionMode === 'pr') {
    await submitCommunityPrContent(res, { ...content, contentHash, previewed: false }, deps, routeLabel);
  } else {
    await submitIssueContent(res, { ...content, contentHash, previewed: false }, deps);
  }
  return true;
}

/** 独立导出：`POST /api/github/pr` 路由入口（供 server.mjs 集成或单测直接调用）。 */
export async function handleGithubPr(req, res, url, deps = {}) {
  const effectiveUrl = url || new URL('/api/github/pr', 'http://127.0.0.1:7310');
  const clonedUrl = new URL(effectiveUrl.href);
  clonedUrl.pathname = '/api/github/pr';
  return handleGithubCollabApi(req, res, clonedUrl, deps);
}

// ── 主 HTTP 分派器 ──────────────────────────────────────────────────────────

export async function handleGithubCollabApi(req, res, url, deps = {}) {
  const pathname = (url && url.pathname) ? url.pathname : String((req && req.url) || '').split('?')[0];
  if (!isGithubCollabPath(pathname)) return false;

  const isHead = req.method === 'HEAD';
  const isLoopback = (deps && typeof deps.isLoopbackReq === 'function')
    ? deps.isLoopbackReq(req)
    : defaultIsLoopbackReq(req);

  if (!isLoopback) {
    sendJson(res, 403, { ok: false, code: 'LOOPBACK_ONLY', error: 'GitHub 协作接口仅允许本机回环访问' }, isHead);
    return true;
  }

  const repo = resolveRepo(deps);
  const baseBranch = (deps && typeof deps.baseBranch === 'string' && /^[A-Za-z0-9._/-]{1,64}$/.test(deps.baseBranch))
    ? deps.baseBranch
    : DEFAULT_GITHUB_BASE_BRANCH;
  const config = (deps && deps.config) || {};
  const dataDir = (deps && deps.dataDir) || config.dataDir || null;
  const repoRoot = (deps && deps.repoRoot) || DEFAULT_REPO_ROOT;
  const spawnFn = (deps && typeof deps.spawnFn === 'function') ? deps.spawnFn : spawn;

  // 1) GET /api/github/status（只读探测，绝不触碰 token）
  if (pathname === '/api/github/status') {
    if (req.method !== 'GET' && !isHead) {
      sendJson(res, 405, { ok: false, error: '只支持 GET / HEAD' });
      return true;
    }
    // 免鉴权口：结果缓存 60 秒 + 异步探测，跨站反复触发也卡不住 Core。
    // ?fresh=1 只有带有效 token 时才绕过缓存（例如登录完成后桌面端主动刷新）。
    const wantFresh = Boolean(url && url.searchParams && url.searchParams.get('fresh') === '1')
      && checkWriteAuth(req, url, deps);
    let status;
    try {
      status = await getGhStatusCached(deps, { fresh: wantFresh });
    } catch (err) {
      sendJson(res, 500, {
        ok: false,
        code: 'GH_STATUS_PROBE_FAILED',
        error: '探测 GitHub CLI 状态失败：' + sanitizePathDisplay(String((err && err.message) || err)),
      }, isHead);
      return true;
    }
    sendJson(res, 200, {
      ok: true,
      installed: status.installed,
      version: status.version,
      ghPath: status.ghPath,
      authenticated: status.authenticated,
      account: status.account,
      repo: status.repo,
      installGuide: status.installGuide,
      cached: Boolean(status.cached),
    }, isHead);
    return true;
  }

  // 所有其余端点只接受 POST 且要求写操作鉴权
  if (req.method !== 'POST') {
    sendJson(res, 405, { ok: false, error: '该端点仅支持 POST 方法' });
    return true;
  }
  if (!checkWriteAuth(req, url, deps)) {
    sendJson(res, 401, { ok: false, code: 'UNAUTHORIZED', error: '缺少有效鉴权 token（X-Soul-Token）' });
    return true;
  }

  const allowAttachmentsCap = pathname === '/api/github/issue' || pathname === '/api/github/pr';
  let body = {};
  try {
    body = allowAttachmentsCap
      ? await readJsonBody(req, MAX_ATTACHMENT_BODY_BYTES, { nonAttachmentMaxBytes: MAX_BODY_BYTES })
      : await readJsonBody(req, MAX_BODY_BYTES);
  } catch (e) {
    sendJson(res, e.statusCode || 400, {
      ok: false,
      ...(e && e.code ? { code: e.code } : {}),
      error: String((e && e.message) || e),
    });
    return true;
  }
  if (hasDangerousKey(body)) {
    sendJson(res, 400, { ok: false, error: '请求体包含非法原型键' });
    return true;
  }

  // 2a) POST /api/github/install-hint
  if (pathname === '/api/github/install-hint') {
    const status = await getGhStatusCached(deps);
    sendJson(res, 200, {
      ok: true,
      installed: status.installed,
      version: status.version,
      authenticated: status.authenticated,
      account: status.account,
      installCommand: 'winget install --id GitHub.cli -e',
      installGuide: buildInstallGuide(),
    });
    return true;
  }

  // 2b) POST /api/github/auth-login（安全受控 OAuth 浏览器登录）
  if (pathname === '/api/github/auth-login') {
    if (isReadonlyMode(deps)) {
      sendReadonlyRejection(res, 'POST /api/github/auth-login');
      return true;
    }
    // 用户主动发起的登录：跳过缓存，按当下真实状态判断
    const status = await getGhStatusCached(deps, { fresh: true });
    const guide = buildInstallGuide();
    if (!status.installed || !status.ghExeInternal) {
      sendJson(res, 200, {
        ok: true,
        launched: false,
        installed: false,
        mode: 'install-required',
        installCommand: guide.windows,
        authCommand: guide.authCommand,
        installGuide: guide,
        hint: '本机尚未检测到 GitHub CLI，请先运行安装命令后再授权登录。',
      });
      return true;
    }
    if (status.authenticated) {
      sendJson(res, 200, {
        ok: true,
        launched: false,
        installed: true,
        authenticated: true,
        account: status.account,
        mode: 'already-authenticated',
        hint: `当前已登录 GitHub 账号 @${status.account}，无需重复登录。`,
      });
      return true;
    }
    const shouldLaunch = body.launch === true;
    if (shouldLaunch) {
      try {
        const child = spawnFn(
          status.ghExeInternal,
          ['auth', 'login', '--web', '--hostname', 'github.com', '--git-protocol', 'https'],
          {
            detached: true,
            stdio: 'ignore',
            shell: false,
            windowsHide: false,
          },
        );
        if (child && typeof child.unref === 'function') child.unref();
        // 登录完成后状态会变：丢弃缓存，下一次 status 重新探测
        invalidateGhStatusCache();
        sendJson(res, 200, {
          ok: true,
          launched: true,
          installed: true,
          mode: 'oauth-web',
          authCommand: guide.authCommand,
          hint: '已安全唤起 GitHub 官方浏览器 OAuth 登录流程（AgentSoul 不会接触任何密码或明文 Token）。',
        });
      } catch (err) {
        sendJson(res, 500, {
          ok: false,
          code: 'GH_AUTH_LAUNCH_FAILED',
          error: '唤起 gh auth login 失败：' + sanitizePathDisplay(String((err && err.message) || err)),
          authCommand: guide.authCommand,
        });
      }
      return true;
    }
    sendJson(res, 200, {
      ok: true,
      launched: false,
      installed: true,
      authenticated: false,
      mode: 'manual-instructions',
      authCommand: guide.authCommand,
      installGuide: guide,
      hint: '传入 { "launch": true } 可直接唤起浏览器 OAuth，或在终端运行 authCommand 完成授权。',
    });
    return true;
  }

  // 3) POST /api/github/diagnostics（强制脱敏诊断包）
  if (pathname === '/api/github/diagnostics') {
    const ghInfo = await getGhStatusCached(deps);
    const diag = collectSanitizedDiagnostics(deps, {
      extraLogs: typeof body.extraLogs === 'string' ? body.extraLogs : '',
      userNote: typeof body.userNote === 'string' ? body.userNote : '',
      ghInfo,
    });
    sendJson(res, 200, diag);
    return true;
  }

  // 4) POST /api/github/issue（支持 mode: 'issue' | 'pr'、拖拽附件脱敏与 EXIF 剥离、预览即提交）
  if (pathname === '/api/github/issue') {
    return processFeedbackOrPrRequest({
      res,
      body,
      deps,
      repo,
      defaultBaseBranch: baseBranch,
      forcedMode: null,
      routeLabel: 'POST /api/github/issue',
    });
  }

  // 4b) POST /api/github/pr（专用一键社区贡献 PR 路由）
  if (pathname === '/api/github/pr') {
    return processFeedbackOrPrRequest({
      res,
      body,
      deps,
      repo,
      defaultBaseBranch: baseBranch,
      forcedMode: 'pr',
      routeLabel: 'POST /api/github/pr',
    });
  }

  // 5) POST /api/github/theme-pr（自定义主题严格门禁 + gh CLI PR / Web 降级；支持直接附带 manifest 免先落盘）
  if (pathname === '/api/github/theme-pr') {
    const inlineManifest = isPlainObject(body.manifest) ? body.manifest : null;
    const rawThemeId = typeof body.themeId === 'string' && body.themeId.trim()
      ? body.themeId.trim()
      : (inlineManifest && typeof inlineManifest.id === 'string' ? inlineManifest.id.trim() : '');
    const dryRun = body.dryRun === true;
    const allowBuiltinPreview = body.allowBuiltinPreview === true;

    if (!dryRun && isReadonlyMode(deps)) {
      sendReadonlyRejection(res, 'POST /api/github/theme-pr');
      return true;
    }

    const gate = validateThemeForPr({
      themeId: rawThemeId,
      manifest: inlineManifest,
      assets: isPlainObject(body.assets) ? body.assets : null,
      dataDir,
      repoRoot,
      allowBuiltinPreview,
    });
    const themeId = gate.themeId || rawThemeId;
    if (!gate.ok) {
      const primaryMsg = Array.isArray(gate.errors) && gate.errors.length ? gate.errors[0] : '主题投稿校验未通过';
      sendJson(res, gate.status || 400, {
        ok: false,
        code: gate.status === 404 ? 'THEME_NOT_FOUND' : 'THEME_PR_GATE_FAILED',
        themeId,
        checks: gate.checks || null,
        errors: gate.errors,
        error: primaryMsg,
        message: primaryMsg,
      });
      return true;
    }

    const mf = gate.manifest;
    const rawPrTitle = (typeof body.title === 'string' && body.title.trim())
      ? body.title.trim().slice(0, 140)
      : `feat(themes): add community theme "${mf.name}" (${themeId})`;
    const rawPrDesc = (typeof body.description === 'string' && body.description.trim())
      ? body.description.trim().slice(0, 4000)
      : (mf.description || `Community theme submission for ${mf.name}.`);

    const cleanPrTitle = sanitizeCollaboratorText(rawPrTitle, 'theme-pr-title.txt');
    const cleanPrDesc = sanitizeCollaboratorText(rawPrDesc, 'theme-pr-desc.md');
    const prBody = [
      `## Community Theme Submission: ${mf.name} (\`${themeId}\`)`,
      '',
      cleanPrDesc.text,
      '',
      `- **Theme ID**: \`${themeId}\``,
      `- **Author**: ${mf.author || 'Community'}`,
      `- **Color Scheme**: \`${mf.colorScheme}\``,
      `- **WCAG 2.1 AA+**: PASS (${gate.checks.wcag.level}, minRatio=${gate.checks.wcag.minRatio}:1)`,
      `- **Package Size**: ${(gate.sizeBytes / 1024).toFixed(1)} KB / ${(MAX_COMMUNITY_PR_BYTES / 1024).toFixed(0)} KB`,
      `- **Files**: ${gate.files.map((f) => `\`themes/${themeId}/${f}\``).join(', ')}`,
      '',
      '### Automated Gate Checklist',
      '- [x] `agentsoul.theme/v1` schema validated',
      '- [x] WCAG 2.1 AA+ contrast gate passed',
      '- [x] Total theme directory size <= 2 MB',
      '- [x] Zero privacy / secret leaks (`privacy-guard`)',
    ].join('\n');

    const finalPrBody = sanitizeCollaboratorText(prBody, 'theme-pr-body.md');
    const webPrUrl = `https://github.com/${repo}/compare/${encodeURIComponent(baseBranch)}...${encodeURIComponent(baseBranch)}?expand=1&title=`
      + encodeURIComponent(cleanPrTitle.text)
      + '&body=' + encodeURIComponent(finalPrBody.text.slice(0, 4500));

    if (dryRun) {
      sendJson(res, 200, {
        ok: true,
        dryRun: true,
        mode: 'dry-run',
        repo,
        baseBranch,
        themeId,
        checks: gate.checks,
        files: gate.files,
        sizeBytes: gate.sizeBytes,
        prTitle: cleanPrTitle.text,
        prBody: finalPrBody.text,
        webPrUrl,
        soulthemeHint: '可通过主题中心「打包 .soultheme」导出单文件附件作为备选分享方式。',
      });
      return true;
    }

    // 幂等：同一主题、同一标题/正文 10 分钟内已成功开过 PR，直接返回上次结果（客户端超时重试不会重复开 PR）
    const prSubmissionKey = 'theme-pr:' + crypto.createHash('sha256')
      .update(JSON.stringify([repo, baseBranch, themeId, cleanPrTitle.text, finalPrBody.text]), 'utf8')
      .digest('hex');
    const priorPr = lookupSubmission(prSubmissionKey, nowMs(deps));
    if (priorPr) {
      sendJson(res, 200, { ...priorPr, idempotent: true });
      return true;
    }
    // 单飞锁：检查与加锁之间不能有 await
    const lockToken = tryAcquireSubmissionLock('theme-pr');
    if (!lockToken) {
      sendBusy(res, 'POST /api/github/theme-pr');
      return true;
    }

    try {
      const status = await getGhStatusCached(deps, { fresh: true });
      if (!status.installed || !status.authenticated || !status.ghExeInternal || !status.account) {
        sendJson(res, 200, {
          ok: true,
          mode: 'web-fallback',
          repo,
          baseBranch,
          themeId,
          checks: gate.checks,
          prTitle: cleanPrTitle.text,
          prBody: finalPrBody.text,
          webPrUrl,
          soulthemeHint: '未登录 GitHub CLI：请通过主题中心导出 .soultheme，或按 webPrUrl 引导在 GitHub 网页端提交 PR。',
          hint: !status.installed
            ? '本机未安装 gh CLI，已提供完整校验清单与 Web PR 引导。'
            : 'gh CLI 未登录，请先执行 gh auth login --web 或使用 Web PR 引导提交。',
        });
        return true;
      }

      // 真实提交：在隔离临时目录执行 fork -> clone -> 写入 themes/<slug> -> 同步 registry.json -> commit -> push -> gh pr create
      // 全程异步子进程（clone / push 最长各 60 秒），不阻塞 Core 事件循环
      const execAsync = resolveExecAsync(deps);
      const gitExe = (deps && typeof deps.gitExe === 'string' && deps.gitExe) || 'git';
      const tmpRoot = fs.mkdtempSync(path.join(os.tmpdir(), 'agentsoul-theme-pr-'));
      const cloneDir = path.join(tmpRoot, 'repo');
      const branchName = `theme/${themeId}-${Date.now().toString(36)}`;
      const repoNameOnly = repo.split('/')[1] || 'dsh-agent-soul';
      const forkRepo = `${status.account}/${repoNameOnly}`;
      const cmdOpts = (timeout, extra = {}) => ({
        encoding: 'utf8',
        timeout,
        windowsHide: true,
        stdio: ['ignore', 'pipe', 'pipe'],
        ...extra,
      });

      try {
        // 1) 确保用户账号下已有 fork（如已存在 gh fork 返回 0 或提示已存在）
        try {
          await execAsync(status.ghExeInternal, ['repo', 'fork', repo, '--clone=false'], cmdOpts(30000));
        } catch {
          // 已存在 fork 或由后续 clone 直接验证
        }

        // 2) 浅克隆 fork 仓库的 baseBranch 到隔离临时目录
        await execAsync(status.ghExeInternal, ['repo', 'clone', forkRepo, cloneDir, '--', '--depth', '1', '--branch', baseBranch], cmdOpts(60000));

        // 3) 切出主题投稿分支
        await execAsync(gitExe, ['checkout', '-b', branchName], cmdOpts(15000, { cwd: cloneDir }));

        // 4) 写入 themes/<themeId>/ 与安全文件（含 v1.1 子目录资产与 inlineAssets），并更新 themes/registry.json
        const dstThemesRoot = path.join(cloneDir, 'themes');
        const dstThemeDir = path.join(dstThemesRoot, themeId);
        fs.mkdirSync(dstThemeDir, { recursive: true });
        fs.writeFileSync(path.join(dstThemeDir, 'manifest.json'), JSON.stringify(mf, null, 2) + '\n', 'utf8');
        if (Array.isArray(gate.decodedInlineAssets) && gate.decodedInlineAssets.length > 0) {
          for (const item of gate.decodedInlineAssets) {
            const dstFile = path.join(dstThemeDir, ...item.relKey.split('/'));
            fs.mkdirSync(path.dirname(dstFile), { recursive: true });
            fs.writeFileSync(dstFile, item.buf);
          }
        } else if (gate.themeDir) {
          for (const fname of gate.files) {
            if (fname === 'manifest.json') continue;
            const srcFile = path.join(gate.themeDir, ...fname.split('/'));
            const dstFile = path.join(dstThemeDir, ...fname.split('/'));
            fs.mkdirSync(path.dirname(dstFile), { recursive: true });
            fs.copyFileSync(srcFile, dstFile);
          }
        }
        rebuildThemesRegistryInDir(dstThemesRoot);

        // 5) git add / commit / push
        await execAsync(gitExe, ['add', `themes/${themeId}`, 'themes/registry.json'], cmdOpts(15000, { cwd: cloneDir }));
        await execAsync(gitExe, ['commit', '-m', `feat(themes): add community theme ${themeId}`], cmdOpts(15000, { cwd: cloneDir }));
        await execAsync(gitExe, ['push', '-u', 'origin', branchName], cmdOpts(60000, { cwd: cloneDir }));

        // 6) gh pr create（正文经 stdin：--body-file -）
        const prOut = String((await execAsync(status.ghExeInternal, [
          'pr', 'create',
          '--repo', repo,
          '--base', baseBranch,
          '--head', `${status.account}:${branchName}`,
          '--title', cleanPrTitle.text,
          '--body-file', '-',
        ], cmdOpts(30000, { cwd: cloneDir, input: finalPrBody.text, stdio: ['pipe', 'pipe', 'pipe'] }))) || '');

        const prUrlMatch = /https:\/\/github\.com\/[^\s]+/i.exec(prOut);
        const result = {
          ok: true,
          mode: 'gh-cli',
          repo,
          baseBranch,
          branch: branchName,
          themeId,
          prUrl: prUrlMatch ? prUrlMatch[0].trim() : null,
          checks: gate.checks,
        };
        rememberSubmission(prSubmissionKey, result, nowMs(deps));
        sendJson(res, 200, result);
        return true;
      } catch (err) {
        sendJson(res, 200, {
          ok: true,
          mode: 'web-fallback',
          repo,
          baseBranch,
          themeId,
          checks: gate.checks,
          prTitle: cleanPrTitle.text,
          prBody: finalPrBody.text,
          webPrUrl,
          soulthemeHint: '自动提交 PR 遇阻，已安全回退为 Web PR 引导，也可以导出 .soultheme 附件提交。',
          hint: '自动提交失败：' + sanitizePathDisplay(String((err && err.stderr) || (err && err.message) || err)),
        });
        return true;
      } finally {
        try { fs.rmSync(tmpRoot, { recursive: true, force: true }); } catch {}
      }
    } finally {
      releaseSubmissionLock(lockToken);
    }
  }

  sendJson(res, 404, { ok: false, error: '未知 GitHub 协作路由：' + pathname });
  return true;
}
