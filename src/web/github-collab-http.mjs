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

import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import crypto from 'node:crypto';
import { execFileSync, spawn } from 'node:child_process';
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

// ── 强制脱敏管线（privacy-guard + 额外密钥/路径/QQ 兜底擦除） ─────────────────

const EXTRA_SECRET_SCRUBBERS = [
  { name: 'Private key block', re: /-----BEGIN (?:RSA |EC |OPENSSH |PGP )?PRIVATE KEY-----[\s\S]*?-----END (?:RSA |EC |OPENSSH |PGP )?PRIVATE KEY-----/g },
  { name: 'Anthropic key', re: /\bsk-ant-[A-Za-z0-9_-]{16,}/g },
  { name: 'OpenAI/DeepSeek API key', re: /\bsk-[A-Za-z0-9_-]{16,}/g },
  { name: 'GitHub classic token', re: /\bgh[pousr]_[A-Za-z0-9]{20,}/g },
  { name: 'GitHub fine-grained PAT', re: /\bgithub_pat_[A-Za-z0-9_]{30,}/g },
  { name: 'AWS Access Key', re: /\bAKIA[0-9A-Z]{16}\b/g },
  { name: 'Google API key', re: /\bAIza[0-9A-Za-z_-]{35}\b/g },
  { name: 'Slack token', re: /\bxox[baprs]-[0-9A-Za-z-]{10,}/g },
  { name: 'Bearer token', re: /\b(Bearer\s+)[A-Za-z0-9._~+/=-]{16,}/gi, keepPrefix: true },
  {
    name: 'Hardcoded secret literal',
    re: /(["']?(?:api[_-]?key|secret[_-]?key|access[_-]?token|auth[_-]?token|client[_-]?secret|password|passwd|x-soul-token)["']?\s*[:=]\s*["']?)([^"'\s,;)\r\n]{8,})(["']?)/gi,
    replaceKeyVal: true,
  },
];

const EXTRA_PATH_SCRUBBERS = [
  { re: /([A-Za-z]:(?:\\{1,4}|\/)Users(?:\\{1,4}|\/))(?!<USER>|<HOME>|%[^%]+%)[^\\/:*?"'`<>|\r\n\t\s,;)]+/gi, replace: '$1<USER>' },
  { re: /(\/(?:Users|home)\/)(?!<USER>|<HOME>)[^/\s"'`,;)\r\n]+/g, replace: '$1<USER>' },
];

const EXTRA_QQ_SCRUBBERS = [
  {
    re: /(\[CQ:at,qq=|\bqq\b["']?\s*(?:={2,3}|[=:：])\s*["']?(?:群|私聊)?|Q\s*Q\s*号(?:码)?\s*[:：]?\s*|群\s*号(?:码)?\s*[:：]?\s*|<at:|<reply:)(\d{5,11})(?!\d)/gi,
    replace: '$1[REDACTED_QQ]',
  },
  {
    re: /(\b(?:group_id|user_id|self_id|target_id|operator_id|groupId|userId|selfId|targetId|uin|ownerQQ|botQQ|masterQQ|adminQQ|selfQQ|qqId|qqNumber)\b["']?\s*(?:[!=]={1,2}|[:=：])\s*["']?)(\d{6,11})(?!\d)/gi,
    replace: '$1[REDACTED_QQ]',
  },
  {
    re: /(\b(?:group|private):)(\d{6,11})(?!\d)/gi,
    replace: '$1[REDACTED_QQ]',
  },
];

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
 * 1) 跑 `.githooks/privacy-guard.mjs` 的 `scanAndSanitizeText(..., { autoFix: true })`
 * 2) 擦除所有命中及额外形态的密钥、Bearer Token、Windows/POSIX 用户目录、QQ 号
 * 3) 再次复检 `scanAndSanitizeText`，确保残留零命中
 */
export function sanitizeCollaboratorText(rawText, relPath = 'github-collab.md', localRules = getLocalPrivacyRulesSafe()) {
  const input = String(rawText == null ? '' : rawText);
  const firstPass = scanAndSanitizeText(relPath, input, localRules, { autoFix: true });

  let text = firstPass.sanitized;
  let blockedSecretsCount = 0;
  let redactedPrivacyCount = firstPass.privacyHits.length + firstPass.unknownIdHits.length;

  for (const rule of EXTRA_SECRET_SCRUBBERS) {
    rule.re.lastIndex = 0;
    text = text.replace(rule.re, (...args) => {
      const full = args[0];
      if (full.includes('[REDACTED_SECRET]')) return full;
      blockedSecretsCount += 1;
      if (rule.keepPrefix) return args[1] + '[REDACTED_SECRET]';
      if (rule.replaceKeyVal) return args[1] + '[REDACTED_SECRET]' + (args[3] || '');
      return '[REDACTED_SECRET]';
    });
  }

  for (const rule of EXTRA_PATH_SCRUBBERS) {
    rule.re.lastIndex = 0;
    const before = text;
    text = text.replace(rule.re, rule.replace);
    if (text !== before) redactedPrivacyCount += 1;
  }

  for (const rule of EXTRA_QQ_SCRUBBERS) {
    rule.re.lastIndex = 0;
    const before = text;
    text = text.replace(rule.re, rule.replace);
    if (text !== before) redactedPrivacyCount += 1;
  }

  // 若 firstPass 检测到 secretHits 但上述兜底未计数，保留最高计数
  if (firstPass.secretHits.length > blockedSecretsCount) {
    blockedSecretsCount = firstPass.secretHits.length;
  }

  // 最终复检：确保输出完全通过 privacy-guard 门禁
  const verifyPass = scanAndSanitizeText(relPath, text, localRules, { autoFix: true });
  text = verifyPass.sanitized;
  const residualSecrets = verifyPass.secretHits.length;
  const residualPrivacy = verifyPass.privacyHits.length + verifyPass.unknownIdHits.length;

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

export function detectGhCli(deps = {}) {
  const execFn = (deps && typeof deps.execFileSyncFn === 'function') ? deps.execFileSyncFn : execFileSync;
  const existsFn = (deps && typeof deps.existsSyncFn === 'function') ? deps.existsSyncFn : fs.existsSync;
  const repo = (deps && typeof deps.repo === 'string' && SAFE_REPO_RE.test(deps.repo))
    ? deps.repo
    : DEFAULT_GITHUB_REPO;

  let resolvedExe = null;
  let version = null;

  for (const cand of candidateGhPaths(deps)) {
    if (cand !== 'gh' && !existsFn(cand)) continue;
    try {
      const out = execFn(cand, ['--version'], {
        encoding: 'utf8',
        timeout: 4000,
        windowsHide: true,
        stdio: ['ignore', 'pipe', 'pipe'],
      });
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
  let authRaw = '';
  try {
    authRaw = String(execFn(resolvedExe, ['auth', 'status', '--hostname', 'github.com'], {
      encoding: 'utf8',
      timeout: 5000,
      windowsHide: true,
      stdio: ['ignore', 'pipe', 'pipe'],
    }) || '');
  } catch (err) {
    // gh auth status 未登录时返回非 0 退出码，stdout/stderr 仍可能含状态文本
    authRaw = String((err && err.stdout) || '') + '\n' + String((err && err.stderr) || '');
    if (/unknown flag.*--hostname/i.test(authRaw)) {
      try {
        authRaw = String(execFn(resolvedExe, ['auth', 'status'], {
          encoding: 'utf8',
          timeout: 5000,
          windowsHide: true,
          stdio: ['ignore', 'pipe', 'pipe'],
        }) || '');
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
  const ghInfo = detectGhCli(deps);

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
  const cleanSummary = JSON.parse(sanitizeCollaboratorText(JSON.stringify(summary), 'diagnostics-summary.json').text);

  return {
    ok: true,
    markdown: scrubbed.text,
    summary: cleanSummary,
    sanitized: true,
    blockedSecretsCount: scrubbed.blockedSecretsCount,
    redactedPrivacyCount: scrubbed.redactedPrivacyCount,
    verifiedClean: scrubbed.verifiedClean,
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
  // Fail-Closed：未提供鉴权器时默认拒绝写操作，杜绝无鉴权旁路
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

  const repo = (deps && typeof deps.repo === 'string' && SAFE_REPO_RE.test(deps.repo))
    ? deps.repo
    : DEFAULT_GITHUB_REPO;
  const baseBranch = (deps && typeof deps.baseBranch === 'string' && /^[A-Za-z0-9._/-]{1,64}$/.test(deps.baseBranch))
    ? deps.baseBranch
    : DEFAULT_GITHUB_BASE_BRANCH;
  const config = (deps && deps.config) || {};
  const dataDir = (deps && deps.dataDir) || config.dataDir || null;
  const repoRoot = (deps && deps.repoRoot) || DEFAULT_REPO_ROOT;
  const execFn = (deps && typeof deps.execFileSyncFn === 'function') ? deps.execFileSyncFn : execFileSync;
  const spawnFn = (deps && typeof deps.spawnFn === 'function') ? deps.spawnFn : spawn;

  // 1) GET /api/github/status（只读探测，绝不触碰 token）
  if (pathname === '/api/github/status') {
    if (req.method !== 'GET' && !isHead) {
      sendJson(res, 405, { ok: false, error: '只支持 GET / HEAD' });
      return true;
    }
    const status = detectGhCli(deps);
    sendJson(res, 200, {
      ok: true,
      installed: status.installed,
      version: status.version,
      ghPath: status.ghPath,
      authenticated: status.authenticated,
      account: status.account,
      repo: status.repo,
      installGuide: status.installGuide,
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
    const status = detectGhCli(deps);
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
    const status = detectGhCli(deps);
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
    const diag = collectSanitizedDiagnostics(deps, {
      extraLogs: typeof body.extraLogs === 'string' ? body.extraLogs : '',
      userNote: typeof body.userNote === 'string' ? body.userNote : '',
    });
    sendJson(res, 200, diag);
    return true;
  }

  // 4) POST /api/github/issue（双重脱敏 + gh CLI 或 Web 降级）
  if (pathname === '/api/github/issue') {
    const rawTitle = typeof body.title === 'string' ? body.title.trim() : '';
    const rawBody = typeof body.body === 'string' ? body.body.trim() : '';
    const categoryKey = typeof body.category === 'string' ? body.category.trim().toLowerCase() : 'bug';
    const includeDiagnostics = body.includeDiagnostics !== false;
    const dryRun = body.dryRun === true;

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
      const diag = collectSanitizedDiagnostics(deps);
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

    const prefillUrl = buildIssuePrefillUrl({
      repo,
      title: finalTitlePass.text,
      body: finalBodyPass.text,
      labels: catCfg.labels,
    });

    if (dryRun) {
      sendJson(res, 200, {
        ok: true,
        dryRun: true,
        mode: 'dry-run',
        repo,
        category: categoryKey,
        title: finalTitlePass.text,
        body: finalBodyPass.text,
        labels: catCfg.labels,
        prefillUrl,
        sanitized: true,
        blockedSecretsCount: totalBlockedSecrets,
        verifiedClean: true,
      });
      return true;
    }

    const status = detectGhCli(deps);
    if (!status.installed || !status.authenticated || !status.ghExeInternal) {
      sendJson(res, 200, {
        ok: true,
        mode: 'web-fallback',
        repo,
        title: finalTitlePass.text,
        markdown: finalBodyPass.text,
        labels: catCfg.labels,
        prefillUrl,
        sanitized: true,
        blockedSecretsCount: totalBlockedSecrets,
        hint: !status.installed
          ? '本机未安装 GitHub CLI，已为您生成脱敏后的 Web 预填链接，点击即可在浏览器提交 Issue。'
          : 'GitHub CLI 尚未登录，已降级为浏览器预填链接；也可先完成 gh auth login 后一键直提。',
      });
      return true;
    }

    // 真实提交：严格使用参数数组，零 shell 注入
    const argsWithLabels = [
      'issue', 'create',
      '--repo', repo,
      '--title', finalTitlePass.text,
      '--body', finalBodyPass.text,
      '--label', catCfg.labels.join(','),
    ];
    let stdout = '';
    try {
      stdout = String(execFn(status.ghExeInternal, argsWithLabels, {
        encoding: 'utf8',
        timeout: 20000,
        windowsHide: true,
        stdio: ['ignore', 'pipe', 'pipe'],
      }) || '');
    } catch (err) {
      const errMsg = String((err && err.stderr) || (err && err.message) || '');
      // 仓库未建该 label 时自动回退无 label 重试一次
      if (/label.*not found|could not add label/i.test(errMsg)) {
        try {
          stdout = String(execFn(status.ghExeInternal, [
            'issue', 'create',
            '--repo', repo,
            '--title', finalTitlePass.text,
            '--body', finalBodyPass.text,
          ], {
            encoding: 'utf8',
            timeout: 20000,
            windowsHide: true,
            stdio: ['ignore', 'pipe', 'pipe'],
          }) || '');
        } catch (err2) {
          sendJson(res, 200, {
            ok: true,
            mode: 'web-fallback',
            repo,
            title: finalTitlePass.text,
            markdown: finalBodyPass.text,
            labels: catCfg.labels,
            prefillUrl,
            sanitized: true,
            blockedSecretsCount: totalBlockedSecrets,
            hint: 'gh CLI 提交失败，已自动降级为 Web 预填链接：' + sanitizePathDisplay(String((err2 && err2.message) || err2)),
          });
          return true;
        }
      } else {
        sendJson(res, 200, {
          ok: true,
          mode: 'web-fallback',
          repo,
          title: finalTitlePass.text,
          markdown: finalBodyPass.text,
          labels: catCfg.labels,
          prefillUrl,
          sanitized: true,
          blockedSecretsCount: totalBlockedSecrets,
          hint: 'gh CLI 提交失败，已自动降级为 Web 预填链接：' + sanitizePathDisplay(errMsg || 'network/auth error'),
        });
        return true;
      }
    }

    const urlMatch = /https:\/\/github\.com\/[^\s]+/i.exec(stdout);
    sendJson(res, 200, {
      ok: true,
      mode: 'gh-cli',
      repo,
      issueUrl: urlMatch ? urlMatch[0].trim() : null,
      title: finalTitlePass.text,
      labels: catCfg.labels,
      sanitized: true,
      blockedSecretsCount: totalBlockedSecrets,
    });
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

    const status = detectGhCli(deps);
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
    const gitExe = (deps && typeof deps.gitExe === 'string' && deps.gitExe) || 'git';
    const tmpRoot = fs.mkdtempSync(path.join(os.tmpdir(), 'agentsoul-theme-pr-'));
    const cloneDir = path.join(tmpRoot, 'repo');
    const branchName = `theme/${themeId}-${Date.now().toString(36)}`;
    const repoNameOnly = repo.split('/')[1] || 'dsh-agent-soul';
    const forkRepo = `${status.account}/${repoNameOnly}`;

    try {
      // 1) 确保用户账号下已有 fork（如已存在 gh fork 返回 0 或提示已存在）
      try {
        execFn(status.ghExeInternal, ['repo', 'fork', repo, '--clone=false'], {
          encoding: 'utf8',
          timeout: 30000,
          windowsHide: true,
          stdio: ['ignore', 'pipe', 'pipe'],
        });
      } catch {
        // 已存在 fork 或由后续 clone 直接验证
      }

      // 2) 浅克隆 fork 仓库的 baseBranch 到隔离临时目录
      execFn(status.ghExeInternal, ['repo', 'clone', forkRepo, cloneDir, '--', '--depth', '1', '--branch', baseBranch], {
        encoding: 'utf8',
        timeout: 60000,
        windowsHide: true,
        stdio: ['ignore', 'pipe', 'pipe'],
      });

      // 3) 切出主题投稿分支
      execFn(gitExe, ['checkout', '-b', branchName], {
        cwd: cloneDir,
        encoding: 'utf8',
        timeout: 15000,
        windowsHide: true,
        stdio: ['ignore', 'pipe', 'pipe'],
      });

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
      execFn(gitExe, ['add', `themes/${themeId}`, 'themes/registry.json'], {
        cwd: cloneDir,
        encoding: 'utf8',
        timeout: 15000,
        windowsHide: true,
        stdio: ['ignore', 'pipe', 'pipe'],
      });
      execFn(gitExe, ['commit', '-m', `feat(themes): add community theme ${themeId}`], {
        cwd: cloneDir,
        encoding: 'utf8',
        timeout: 15000,
        windowsHide: true,
        stdio: ['ignore', 'pipe', 'pipe'],
      });
      execFn(gitExe, ['push', '-u', 'origin', branchName], {
        cwd: cloneDir,
        encoding: 'utf8',
        timeout: 60000,
        windowsHide: true,
        stdio: ['ignore', 'pipe', 'pipe'],
      });

      // 6) gh pr create
      const prOut = String(execFn(status.ghExeInternal, [
        'pr', 'create',
        '--repo', repo,
        '--base', baseBranch,
        '--head', `${status.account}:${branchName}`,
        '--title', cleanPrTitle.text,
        '--body', finalPrBody.text,
      ], {
        cwd: cloneDir,
        encoding: 'utf8',
        timeout: 30000,
        windowsHide: true,
        stdio: ['ignore', 'pipe', 'pipe'],
      }) || '');

      const prUrlMatch = /https:\/\/github\.com\/[^\s]+/i.exec(prOut);
      sendJson(res, 200, {
        ok: true,
        mode: 'gh-cli',
        repo,
        baseBranch,
        branch: branchName,
        themeId,
        prUrl: prUrlMatch ? prUrlMatch[0].trim() : null,
        checks: gate.checks,
      });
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
  }

  sendJson(res, 404, { ok: false, error: '未知 GitHub 协作路由：' + pathname });
  return true;
}
