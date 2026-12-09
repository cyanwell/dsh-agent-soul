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
const ALLOWED_ISSUE_CATEGORIES = Object.freeze({
  bug: { prefix: '[Bug]', labels: ['bug', 'community-report'] },
  feature: { prefix: '[Feature]', labels: ['enhancement', 'community-report'] },
  theme: { prefix: '[Theme]', labels: ['theme', 'community-report'] },
  question: { prefix: '[Question]', labels: ['question', 'community-report'] },
});
const ALLOWED_THEME_PR_EXTS = new Set(['.png', '.jpg', '.jpeg', '.webp', '.svg']);
const SAFE_REPO_RE = /^[A-Za-z0-9_.-]+\/[A-Za-z0-9_.-]+$/;
const SAFE_LOGIN_RE = /^[A-Za-z0-9](?:[A-Za-z0-9-]{0,38})$/;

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
  'POST /api/github/issue': '通过 gh CLI 或 Web 预填链接创建脱敏社区反馈 Issue',
  'POST /api/github/theme-pr': '校验 WCAG/体积/隐私门禁后提交社区主题 PR 到 v4main',
});

const GITHUB_COLLAB_PATH_SET = new Set([
  '/api/github/status',
  '/api/github/install-hint',
  '/api/github/auth-login',
  '/api/github/diagnostics',
  '/api/github/issue',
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

function readJsonBody(req, maxBytes = MAX_BODY_BYTES) {
  return new Promise((resolve, reject) => {
    if (req && req._parsedBody && isPlainObject(req._parsedBody)) {
      return resolve(req._parsedBody);
    }
    const chunks = [];
    let total = 0;
    let settled = false;
    req.on('data', (c) => {
      if (settled) return;
      const buf = Buffer.isBuffer(c) ? c : Buffer.from(String(c));
      total += buf.length;
      if (total > maxBytes) {
        settled = true;
        const err = new Error('请求体超过上限（256KB）');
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
        const parsed = JSON.parse(Buffer.concat(chunks).toString('utf8'));
        if (!isPlainObject(parsed)) {
          const err = new Error('请求体必须是 JSON 对象');
          err.statusCode = 400;
          return reject(err);
        }
        resolve(parsed);
      } catch {
        const err = new Error('JSON 解析失败');
        err.statusCode = 400;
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
  return { authenticated: loggedIn && Boolean(account), account };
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

function collectSafeThemeFiles(themeDir) {
  const files = [];
  const disallowed = [];
  for (const ent of fs.readdirSync(themeDir, { withFileTypes: true })) {
    if (ent.isDirectory()) {
      disallowed.push(ent.name + '/ (社区主题包暂不支持嵌套子目录)');
      continue;
    }
    if (!ent.isFile()) continue;
    if (ent.name === 'manifest.json' || ent.name === 'README.md') {
      files.push(ent.name);
      continue;
    }
    const ext = path.extname(ent.name).toLowerCase();
    if (FILE_RE.test(ent.name) && ALLOWED_THEME_PR_EXTS.has(ext)) {
      files.push(ent.name);
    } else {
      disallowed.push(ent.name);
    }
  }
  return { files, disallowed };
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

function validateThemeForPr({ themeId, manifest: inlineManifest = null, dataDir, repoRoot, allowBuiltinPreview = false }) {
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
      rawManifest = JSON.parse(manifestRawText.replace(/^\uFEFF/, ''));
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
  let sizeBytes = 0;
  let files = ['manifest.json'];
  let disallowed = [];
  if (themeDir && fs.existsSync(themeDir)) {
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
  } else {
    sizeBytes = Buffer.byteLength(normalizedManifestText, 'utf8');
  }

  const sizePass = sizeBytes <= MAX_COMMUNITY_PR_BYTES;
  if (!sizePass) {
    errors.push(`主题包总体积 ${sizeBytes} 字节超过 2MB（${MAX_COMMUNITY_PR_BYTES} 字节）Git PR 限制，请将大资源迁移至 externalAssets`);
  }

  if (disallowed.length > 0) {
    errors.push('主题目录包含不允许提交的文件类型：' + disallowed.join(', '));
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
  // ★ 2026-12-09：未注入鉴权依赖时默认拒绝（fail-closed）。server.mjs 始终传入 auth；
  //   漏传依赖的调用方宁可 401，也不能把「对外发帖 / 开 PR」变成免鉴权写口。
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

/** Issue 最终内容的指纹：sha256(JSON.stringify([title, body]))，十六进制小写。 */
export function computeIssueContentHash(title, body) {
  return crypto.createHash('sha256').update(JSON.stringify([String(title), String(body)]), 'utf8').digest('hex');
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
 * 真提交 Issue（调用方已完成脱敏 / 门禁 / 幂等检查）：持单飞锁 → 新鲜探测 gh → `gh issue create --body-file -`。
 * 正文经 stdin 传入，不再受 Windows 命令行长度上限（约 32K 字符）影响。
 */
async function submitIssueContent(res, content, deps) {
  const {
    repo, category, title, body, labels, prefillUrl, blockedSecretsCount, contentHash, previewed,
  } = content;
  const base = {
    repo, category, title, labels, sanitized: true, blockedSecretsCount, contentHash, previewed,
  };
  const lockToken = tryAcquireSubmissionLock('issue');
  if (!lockToken) {
    sendBusy(res, 'POST /api/github/issue');
    return;
  }
  try {
    const status = await getGhStatusCached(deps, { fresh: true });
    if (!status.installed || !status.authenticated || !status.ghExeInternal) {
      sendJson(res, 200, {
        ok: true,
        mode: 'web-fallback',
        ...base,
        markdown: body,
        prefillUrl,
        hint: !status.installed
          ? '本机未安装 GitHub CLI，已为您生成脱敏后的 Web 预填链接，点击即可在浏览器提交 Issue。'
          : 'GitHub CLI 尚未登录，已降级为浏览器预填链接；也可先完成 gh auth login 后一键直提。',
      });
      return;
    }

    // 真实提交：严格使用参数数组，零 shell 注入；正文走 stdin
    const execAsync = resolveExecAsync(deps);
    const ghOpts = {
      encoding: 'utf8',
      timeout: 20000,
      windowsHide: true,
      input: body,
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
            markdown: body,
            prefillUrl,
            hint: 'gh CLI 提交失败，已自动降级为 Web 预填链接：' + sanitizePathDisplay(String((err2 && err2.message) || err2)),
          });
          return;
        }
      } else {
        sendJson(res, 200, {
          ok: true,
          mode: 'web-fallback',
          ...base,
          markdown: body,
          prefillUrl,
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
    };
    rememberSubmission('issue:' + contentHash, result, nowMs(deps));
    sendJson(res, 200, result);
  } finally {
    releaseSubmissionLock(lockToken);
  }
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

  let body = {};
  try {
    body = await readJsonBody(req);
  } catch (e) {
    sendJson(res, e.statusCode || 400, { ok: false, error: String((e && e.message) || e) });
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

  // 4) POST /api/github/issue（双重脱敏 + 预览即提交 + gh CLI 或 Web 降级）
  if (pathname === '/api/github/issue') {
    const rawTitle = typeof body.title === 'string' ? body.title.trim() : '';
    const rawBody = typeof body.body === 'string' ? body.body.trim() : '';
    const categoryKey = typeof body.category === 'string' ? body.category.trim().toLowerCase() : 'bug';
    const includeDiagnostics = body.includeDiagnostics !== false;
    const dryRun = body.dryRun === true;
    const rawContentHash = body.contentHash;
    const hasContentHash = !dryRun
      && rawContentHash !== undefined && rawContentHash !== null && rawContentHash !== '';

    // 4a) 带 contentHash 的真提交：只认 dryRun 时缓存的那份最终内容，原样提交，不再重新收集诊断包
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
        sendReadonlyRejection(res, 'POST /api/github/issue');
        return true;
      }
      const now = nowMs(deps);
      // 幂等检查与加锁（submitIssueContent 开头）之间不能有 await
      const prior = lookupSubmission('issue:' + contentHash, now);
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
      await submitIssueContent(res, { ...preview, contentHash, previewed: true }, deps);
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

    if (!dryRun && isReadonlyMode(deps)) {
      sendReadonlyRejection(res, 'POST /api/github/issue');
      return true;
    }

    // 第一道脱敏：标题与正文各自清洗
    const cleanTitleRes = sanitizeCollaboratorText(rawTitle, 'issue-title.txt');
    const cleanBodyRes = sanitizeCollaboratorText(rawBody, 'issue-body.md');

    let combinedBody = cleanBodyRes.text;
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
    const finalTitlePass = sanitizeCollaboratorText(
      cleanTitleRes.text.startsWith('[') ? cleanTitleRes.text : `${catCfg.prefix} ${cleanTitleRes.text}`,
      'issue-title-final.txt',
    );
    const finalBodyPass = sanitizeCollaboratorText(combinedBody, 'issue-body-final.md');

    const totalBlockedSecrets = cleanTitleRes.blockedSecretsCount
      + cleanBodyRes.blockedSecretsCount
      + diagBlockedSecrets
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

    // 长度以「脱敏 + 附诊断」之后的最终正文为准（脱敏占位符可能让正文变长）
    const finalTitle = finalTitlePass.text;
    const finalBody = finalBodyPass.text;
    if (finalBody.length > MAX_FINAL_ISSUE_BODY_CHARS) {
      sendJson(res, 400, {
        ok: false,
        code: 'BODY_TOO_LONG',
        error: `脱敏并附加诊断后的最终正文 ${finalBody.length} 字符，超过 GitHub 上限 ${MAX_FINAL_ISSUE_BODY_CHARS} 字符；请精简正文或取消附带诊断`,
        finalBodyChars: finalBody.length,
        maxChars: MAX_FINAL_ISSUE_BODY_CHARS,
      });
      return true;
    }

    const prefillUrl = buildIssuePrefillUrl({
      repo,
      title: finalTitle,
      body: finalBody,
      labels: catCfg.labels,
    });
    const contentHash = computeIssueContentHash(finalTitle, finalBody);
    const content = {
      repo,
      category: categoryKey,
      title: finalTitle,
      body: finalBody,
      labels: catCfg.labels,
      prefillUrl,
      blockedSecretsCount: totalBlockedSecrets,
    };

    if (dryRun) {
      // 预览里的 title / body 就是最终提交内容；真提交带回 contentHash 即原样提交这一份
      rememberIssuePreview(contentHash, content, nowMs(deps));
      sendJson(res, 200, {
        ok: true,
        dryRun: true,
        mode: 'dry-run',
        repo,
        category: categoryKey,
        title: finalTitle,
        body: finalBody,
        labels: catCfg.labels,
        prefillUrl,
        sanitized: true,
        blockedSecretsCount: totalBlockedSecrets,
        verifiedClean: true,
        contentHash,
        previewExpiresInSec: Math.round(ISSUE_PREVIEW_TTL_MS / 1000),
      });
      return true;
    }

    // 4b) 旧客户端（未带 contentHash）：保持兼容（服务端此刻重新组装的内容），但标注 previewed:false
    const prior = lookupSubmission('issue:' + contentHash, nowMs(deps));
    if (prior) {
      sendJson(res, 200, { ...prior, idempotent: true, previewed: false });
      return true;
    }
    await submitIssueContent(res, { ...content, contentHash, previewed: false }, deps);
    return true;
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

        // 4) 写入 themes/<themeId>/ 与安全文件，并更新 themes/registry.json
        const dstThemesRoot = path.join(cloneDir, 'themes');
        const dstThemeDir = path.join(dstThemesRoot, themeId);
        fs.mkdirSync(dstThemeDir, { recursive: true });
        fs.writeFileSync(path.join(dstThemeDir, 'manifest.json'), JSON.stringify(mf, null, 2) + '\n', 'utf8');
        for (const fname of gate.files) {
          if (fname === 'manifest.json' || !gate.themeDir) continue;
          fs.copyFileSync(path.join(gate.themeDir, fname), path.join(dstThemeDir, fname));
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
