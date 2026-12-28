// AgentSoul 无痛检测更新与下载应用模块 (src/web/update-checker.mjs)
//
// 零新增 npm 依赖：基于 Node 22 内置 fetch / crypto / fs / child_process。
// 提供 4 个后端能力，对齐 Rust 原生桌面端契约：
//   1. GET  /api/update/check?force=0|1
//   2. POST /api/update/download
//   3. GET  /api/update/download-status
//   4. POST /api/update/apply

import fs from 'node:fs';
import fsPromises from 'node:fs/promises';
import path from 'node:path';
import crypto from 'node:crypto';
import { spawn } from 'node:child_process';
import { fileURLToPath } from 'node:url';
import { appRoot } from '../config.mjs';

const HERE = path.dirname(fileURLToPath(import.meta.url));
const PKG_JSON_PATH = path.resolve(HERE, '..', '..', 'package.json');

export const DEFAULT_UPDATE_RELEASE_URL = 'https://api.github.com/repos/cyanwell/dsh-agent-soul/releases/latest';
export const DEFAULT_CHECK_CACHE_TTL_MS = 20 * 60 * 1000; // 20 分钟
export const ALLOWED_DOWNLOAD_HOSTS = Object.freeze([
  'github.com',
  'api.github.com',
  'objects.githubusercontent.com',
  'release-assets.githubusercontent.com',
]);

// ── 1 · SemVer 解析与严格比较 ──────────────────────────────────────────

export function stripVersionPrefix(raw) {
  return String(raw || '').trim().replace(/^[vV]+/, '');
}

export function parseSemver(raw) {
  const s = stripVersionPrefix(raw);
  if (!s) return null;
  const noBuild = s.split('+')[0];
  const dashIdx = noBuild.indexOf('-');
  const corePart = dashIdx >= 0 ? noBuild.slice(0, dashIdx) : noBuild;
  const prePart = dashIdx >= 0 ? noBuild.slice(dashIdx + 1) : '';
  const m = /^(\d+)\.(\d+)\.(\d+)$/.exec(corePart);
  if (!m) return null;
  const major = Number(m[1]);
  const minor = Number(m[2]);
  const patch = Number(m[3]);
  if (!Number.isSafeInteger(major) || !Number.isSafeInteger(minor) || !Number.isSafeInteger(patch)) {
    return null;
  }
  const prerelease = prePart
    ? prePart.split('.').filter((p) => p.length > 0).map((p) => (/^\d+$/.test(p) ? Number(p) : p))
    : [];
  return { major, minor, patch, prerelease, normalized: `${major}.${minor}.${patch}${prePart ? '-' + prePart : ''}` };
}

/**
 * 严格 SemVer 2.0.0 对比：a > b 返回 1，a < b 返回 -1，相等返回 0。
 * 任一无法解析时返回 null。
 */
export function compareSemver(aRaw, bRaw) {
  const a = parseSemver(aRaw);
  const b = parseSemver(bRaw);
  if (!a || !b) return null;
  if (a.major !== b.major) return a.major > b.major ? 1 : -1;
  if (a.minor !== b.minor) return a.minor > b.minor ? 1 : -1;
  if (a.patch !== b.patch) return a.patch > b.patch ? 1 : -1;
  const aPre = a.prerelease;
  const bPre = b.prerelease;
  if (!aPre.length && !bPre.length) return 0;
  if (!aPre.length) return 1;
  if (!bPre.length) return -1;
  const len = Math.max(aPre.length, bPre.length);
  for (let i = 0; i < len; i++) {
    if (i >= aPre.length) return -1;
    if (i >= bPre.length) return 1;
    const x = aPre[i];
    const y = bPre[i];
    if (x === y) continue;
    const xNum = typeof x === 'number';
    const yNum = typeof y === 'number';
    if (xNum && yNum) return x > y ? 1 : -1;
    if (xNum && !yNum) return -1;
    if (!xNum && yNum) return 1;
    return String(x) > String(y) ? 1 : -1;
  }
  return 0;
}

// ── 2 · URL 白名单校验（防 SSRF）与路径边界校验 ─────────────────────────

export function isAllowedDownloadUrl(rawUrl, opts = {}) {
  if (!rawUrl || typeof rawUrl !== 'string') return false;
  let u;
  try {
    u = new URL(rawUrl);
  } catch {
    return false;
  }
  const allowInsecureLocal = Boolean(opts.allowLocalhostForTest);
  if (allowInsecureLocal && (u.protocol === 'http:' || u.protocol === 'https:') && (u.hostname === '127.0.0.1' || u.hostname === 'localhost')) {
    return true;
  }
  if (u.protocol !== 'https:') return false;
  const host = u.hostname.toLowerCase();
  const extra = Array.isArray(opts.allowedHosts) ? opts.allowedHosts.map((h) => String(h).toLowerCase()) : [];
  const allowed = extra.length ? new Set([...ALLOWED_DOWNLOAD_HOSTS, ...extra]) : new Set(ALLOWED_DOWNLOAD_HOSTS);
  return allowed.has(host);
}

function isSafeVersionDirName(ver) {
  const s = String(ver || '').trim();
  if (!s || s.length > 64) return false;
  if (s === '.' || s === '..' || s.includes('/') || s.includes('\\') || s.includes('..')) return false;
  return /^[0-9A-Za-z][0-9A-Za-z._-]*$/.test(s);
}

function isPathInsideDir(childPath, parentDir) {
  const parent = path.resolve(parentDir);
  const child = path.resolve(childPath);
  const rel = path.relative(parent, child);
  return Boolean(rel && !rel.startsWith('..') && !path.isAbsolute(rel));
}

// ── 3 · 安装形态识别、Release 解析与 SHA256SUMS 解析 ───────────────────

export function readCurrentPackageVersion(pkgPath = PKG_JSON_PATH) {
  try {
    const raw = fs.readFileSync(pkgPath, 'utf8');
    const j = JSON.parse(raw);
    return stripVersionPrefix(j && j.version) || '0.0.0';
  } catch {
    return '0.0.0';
  }
}

export function resolveInstallRoot({ installRoot, env = process.env } = {}) {
  const explicit = String(installRoot || (env && env.AGENT_SOUL_HOME) || '').trim();
  let resolved = path.resolve(explicit || appRoot() || '.');
  // 当 Core 运行在 <installRoot>/app/<ver>/src/core-entry.mjs（无论是否误传入了 app/<ver> 或未设 AGENT_SOUL_HOME），
  // 自动上退两级定位真实安装根目录，避免把新版本嵌套写进 app/<ver>/app/<newVer> 或丢掉根目录 config.json
  const parentDir = path.dirname(resolved);
  if (path.basename(parentDir).toLowerCase() === 'app') {
    const grandParent = path.dirname(parentDir);
    if (
      !explicit ||
      fs.existsSync(path.join(parentDir, 'current.txt')) ||
      fs.existsSync(path.join(grandParent, 'config.json')) ||
      fs.existsSync(path.join(grandParent, 'AgentSoulNative.exe')) ||
      fs.existsSync(path.join(grandParent, 'AgentSoul.exe')) ||
      fs.existsSync(path.join(grandParent, 'uninstall.exe')) ||
      fs.existsSync(path.join(grandParent, 'Uninstall.exe')) ||
      fs.existsSync(path.join(grandParent, 'unins000.exe'))
    ) {
      resolved = grandParent;
    }
  }
  return resolved;
}

export function detectInstallMode({ installRoot, env = process.env } = {}) {
  const home = resolveInstallRoot({ installRoot, env });
  if (!home) return 'portable';
  try {
    const abs = path.resolve(home);
    if (fs.existsSync(path.join(abs, 'current.txt')) || fs.existsSync(path.join(abs, 'portable.flag'))) {
      return 'portable';
    }
    if (
      fs.existsSync(path.join(abs, 'unins000.exe')) ||
      fs.existsSync(path.join(abs, 'Uninstall.exe')) ||
      fs.existsSync(path.join(abs, 'uninstall.exe')) ||
      /[\\/](Program Files|Program Files \(x86\)|AppData[\\/]Local[\\/]Programs)[\\/]/i.test(abs)
    ) {
      return 'installed';
    }
    if (fs.existsSync(path.join(abs, 'app')) && fs.existsSync(path.join(abs, 'data'))) {
      return 'portable';
    }
  } catch { /* fallback */ }
  return 'portable';
}

export function extractReleaseHighlights(body, limit = 5) {
  const text = String(body || '');
  if (!text.trim()) return [];
  const out = [];
  const lines = text.split(/\r?\n/);
  for (const rawLine of lines) {
    if (out.length >= limit) break;
    const line = rawLine.trim();
    if (!line) continue;
    const m = /^(?:[-*+]|(?:\d+[.)]))\s+(.+)$/.exec(line);
    if (!m) continue;
    const cleaned = m[1]
      .replace(/\[([^\]]+)\]\([^)]+\)/g, '$1')
      .replace(/`([^`]+)`/g, '$1')
      .replace(/\*\*([^*]+)\*\*/g, '$1')
      .replace(/__([^_]+)__/g, '$1')
      .trim();
    if (!cleaned || /^[-=_*]{3,}$/.test(cleaned)) continue;
    out.push(cleaned.slice(0, 220));
  }
  return out;
}

function normalizeAsset(raw) {
  if (!raw || typeof raw !== 'object') return null;
  const name = String(raw.name || '').trim();
  const downloadUrl = String(raw.browser_download_url || raw.downloadUrl || '').trim();
  if (!name || !downloadUrl) return null;
  const size = Number.isFinite(Number(raw.size)) ? Number(raw.size) : null;
  return {
    name,
    size,
    downloadUrl,
    contentType: raw.content_type || raw.contentType || null,
    updatedAt: raw.updated_at || raw.updatedAt || null,
  };
}

export function pickReleaseAssets(rawAssets, installMode = 'portable') {
  const assets = (Array.isArray(rawAssets) ? rawAssets : []).map(normalizeAsset).filter(Boolean);
  const setupAsset =
    assets.find((a) => /^AgentSoul-Setup-.*\.exe$/i.test(a.name)) ||
    assets.find((a) => /setup.*\.exe$/i.test(a.name)) ||
    null;
  const portableAsset =
    assets.find((a) => /^AgentSoul-.*-portable\.zip$/i.test(a.name)) ||
    assets.find((a) => /portable.*\.zip$/i.test(a.name)) ||
    null;
  const sha256Asset =
    assets.find((a) => /^SHA256SUMS\.txt$/i.test(a.name)) ||
    assets.find((a) => /sha256.*\.txt$/i.test(a.name)) ||
    null;
  const recommendedAsset = installMode === 'installed'
    ? (setupAsset || portableAsset || null)
    : (portableAsset || setupAsset || null);
  return { setupAsset, portableAsset, sha256Asset, recommendedAsset };
}

export function parseSha256Sums(content, targetFileName) {
  const target = path.basename(String(targetFileName || '').trim());
  if (!target) return null;
  const lines = String(content || '').split(/\r?\n/);
  for (const rawLine of lines) {
    const line = rawLine.trim();
    if (!line || line.startsWith('#')) continue;
    const m = /^([0-9a-fA-F]{64})\s+\*?(.+)$/.exec(line);
    if (!m) continue;
    const hash = m[1].toLowerCase();
    const fname = path.basename(m[2].trim().replace(/^\.\//, ''));
    if (fname.toLowerCase() === target.toLowerCase()) {
      return hash;
    }
  }
  return null;
}

export function buildPortableUpdateScript({
  zipPath,
  installRoot,
  version,
  corePid,
  logPath,
}) {
  const esc = (s) => String(s || '').replace(/'/g, "''");
  return [
    '# AgentSoul Portable In-Place Updater (auto-generated)',
    '$ErrorActionPreference = "Stop"',
    `$zipPath = '${esc(zipPath)}'`,
    `$installRoot = '${esc(installRoot)}'`,
    `$version = '${esc(version)}'`,
    `$corePid = ${Number.isFinite(Number(corePid)) ? Math.floor(Number(corePid)) : 0}`,
    `$logPath = '${esc(logPath)}'`,
    '',
    'function Write-Log([string]$msg) {',
    '  $ts = (Get-Date).ToString("o")',
    '  try { Add-Content -LiteralPath $logPath -Value "[$ts] $msg" -Encoding UTF8 } catch {}',
    '}',
    '',
    'Write-Log "Starting portable update to $version from $zipPath"',
    'Start-Sleep -Milliseconds 600',
    '',
    '# 0. Snapshot existing user config.json / config.local.json before touching any files (never overwrites user config)',
    'try {',
    '  $cfgMain = Join-Path $installRoot "config.json"',
    '  $cfgLocal = Join-Path $installRoot "config.local.json"',
    '  if ((Test-Path -LiteralPath $cfgMain) -or (Test-Path -LiteralPath $cfgLocal)) {',
    '    $bakRoot = Join-Path (Join-Path (Join-Path $installRoot "data") "backups") ("pre-update-" + $version + "-" + (Get-Date).ToString("yyyyMMdd-HHmmss"))',
    '    New-Item -ItemType Directory -Path $bakRoot -Force | Out-Null',
    '    if (Test-Path -LiteralPath $cfgMain) { Copy-Item -LiteralPath $cfgMain -Destination (Join-Path $bakRoot "config.json") -Force }',
    '    if (Test-Path -LiteralPath $cfgLocal) { Copy-Item -LiteralPath $cfgLocal -Destination (Join-Path $bakRoot "config.local.json") -Force }',
    '    Write-Log "Backed up user config to $bakRoot"',
    '  }',
    '} catch {',
    '  Write-Log ("Config backup skipped: " + $_.Exception.Message)',
    '}',
    '',
    '# 1. Wait up to 30s for AgentSoulNative.exe / AgentSoul.exe / Core / kernel / always-on-engine under $installRoot to exit cleanly',
    '$normRoot = [System.IO.Path]::GetFullPath($installRoot).TrimEnd("\\") + "\\"',
    '$deadline = (Get-Date).AddSeconds(30)',
    'while ((Get-Date) -lt $deadline) {',
    '  $alive = $false',
    '  foreach ($pname in @("AgentSoulNative", "AgentSoul", "agent-soul-kernel", "always-on-engine")) {',
    '    $procs = Get-Process -Name $pname -ErrorAction SilentlyContinue',
    '    foreach ($pr in $procs) {',
    '      try {',
    '        $pPath = $pr.Path',
    '        if (-not $pPath -or $pPath.StartsWith($normRoot, [System.StringComparison]::OrdinalIgnoreCase)) { $alive = $true; break }',
    '      } catch { $alive = $true; break }',
    '    }',
    '    if ($alive) { break }',
    '  }',
    '  if (-not $alive -and $corePid -gt 0) {',
    '    try { $null = Get-Process -Id $corePid -ErrorAction Stop; $alive = $true } catch { $alive = $false }',
    '  }',
    '  if (-not $alive) { break }',
    '  Start-Sleep -Milliseconds 400',
    '}',
    '',
    '$stageDir = Join-Path ([System.IO.Path]::GetDirectoryName($zipPath)) ("stage-" + $version)',
    'if (Test-Path -LiteralPath $stageDir) { Remove-Item -LiteralPath $stageDir -Recurse -Force }',
    'New-Item -ItemType Directory -Path $stageDir -Force | Out-Null',
    '',
    'Write-Log "Extracting archive to $stageDir"',
    'Expand-Archive -LiteralPath $zipPath -DestinationPath $stageDir -Force',
    '',
    '# Unwrap single top-level folder if archive contains one wrapper directory',
    '$entries = Get-ChildItem -LiteralPath $stageDir',
    '$payloadRoot = $stageDir',
    'if ($entries.Count -eq 1 -and $entries[0].PSIsContainer -and ($entries[0].Name -ne "app")) {',
    '  $payloadRoot = $entries[0].FullName',
    '}',
    '',
    '# 2. Stage new version into <installRoot>\\app\\<version>.new, verify critical entry files, then swap (never touch data/ or config.json)',
    '$appRootDir = Join-Path $installRoot "app"',
    '$targetAppVerDir = Join-Path $appRootDir $version',
    '$stagingAppVerDir = Join-Path $appRootDir ($version + ".new")',
    'New-Item -ItemType Directory -Path $appRootDir -Force | Out-Null',
    'if (Test-Path -LiteralPath $stagingAppVerDir) { Remove-Item -LiteralPath $stagingAppVerDir -Recurse -Force }',
    '',
    '$bundledAppVer = Join-Path (Join-Path $payloadRoot "app") $version',
    '$bundledAppDir = Join-Path $payloadRoot "app"',
    'if (Test-Path -LiteralPath $bundledAppVer) {',
    '  Copy-Item -LiteralPath $bundledAppVer -Destination $stagingAppVerDir -Recurse -Force',
    '} elseif (Test-Path -LiteralPath $bundledAppDir) {',
    '  $subVers = Get-ChildItem -LiteralPath $bundledAppDir -Directory',
    '  if ($subVers.Count -eq 1) {',
    '    Copy-Item -LiteralPath $subVers[0].FullName -Destination $stagingAppVerDir -Recurse -Force',
    '  } else {',
    '    Copy-Item -LiteralPath $bundledAppDir -Destination $stagingAppVerDir -Recurse -Force',
    '  }',
    '} else {',
    '  New-Item -ItemType Directory -Path $stagingAppVerDir -Force | Out-Null',
    '  Get-ChildItem -LiteralPath $payloadRoot | ForEach-Object {',
    '    if ($_.Name -ieq "data" -or $_.Name -ieq "workspace" -or $_.Name -ieq "config.json" -or $_.Name -ieq "config.local.json" -or $_.Name -ieq "SELF.md" -or $_.Name -ieq "token.txt" -or $_.Name -like "*.sqlite*" -or $_.Name -like "*.db*" -or $_.Name -like "*.key" -or $_.Name -like "*.dpapi") {',
    '      return',
    '    }',
    '    Copy-Item -LiteralPath $_.FullName -Destination (Join-Path $stagingAppVerDir $_.Name) -Recurse -Force',
    '  }',
    '}',
    '$entryCore = Join-Path (Join-Path $stagingAppVerDir "src") "core-entry.mjs"',
    '$entryIdx = Join-Path (Join-Path $stagingAppVerDir "src") "index.mjs"',
    'if ((-not (Test-Path -LiteralPath $entryCore)) -or (-not (Test-Path -LiteralPath $entryIdx))) {',
    '  try { Remove-Item -LiteralPath $stagingAppVerDir -Recurse -Force } catch {}',
    '  throw "Update verification failed: missing src/core-entry.mjs or src/index.mjs; aborted without touching current.txt or config.json"',
    '}',
    'if (Test-Path -LiteralPath $targetAppVerDir) { Remove-Item -LiteralPath $targetAppVerDir -Recurse -Force }',
    'Move-Item -LiteralPath $stagingAppVerDir -Destination $targetAppVerDir -Force',
    '',
    '# 3. Update root AgentSoulNative.exe / AgentSoul.exe if provided in archive (never overwrite config.json / config.local.json / data/ / workspace/ / secrets)',
    'foreach ($exeName in @("AgentSoulNative.exe", "AgentSoul.exe", "AgentSoul.exe.config")) {',
    '  $cand = Join-Path $payloadRoot $exeName',
    '  if (Test-Path -LiteralPath $cand) {',
    '    Copy-Item -LiteralPath $cand -Destination (Join-Path $installRoot $exeName) -Force',
    '    Write-Log "Updated root binary: $exeName"',
    '  }',
    '}',
    '',
    '# 3b. Sync plugins/, assets/, and gsv.cpp/ if provided (never overwrite user data/, workspace/, or config.json)',
    'foreach ($syncDir in @("plugins", "assets", "gsv.cpp")) {',
    '  $bundledSub = Join-Path $payloadRoot $syncDir',
    '  if (Test-Path -LiteralPath $bundledSub) {',
    '    $dstSub = Join-Path $installRoot $syncDir',
    '    New-Item -ItemType Directory -Path $dstSub -Force | Out-Null',
    '    Copy-Item -Path (Join-Path $bundledSub "*") -Destination $dstSub -Recurse -Force',
    '    Write-Log "Synced $syncDir/ directory"',
    '  }',
    '}',
    '',
    '# 4. Atomically write app\\current.txt (UTF-8 no-BOM) and self-verify before declaring complete',
    '$curTmp = Join-Path $appRootDir "current.txt.tmp"',
    '$curFile = Join-Path $appRootDir "current.txt"',
    '[System.IO.File]::WriteAllText($curTmp, ($version + "`n"), [System.Text.UTF8Encoding]::new($false))',
    'Move-Item -LiteralPath $curTmp -Destination $curFile -Force',
    '$rootCur = Join-Path $installRoot "current.txt"',
    'if (Test-Path -LiteralPath $rootCur) {',
    '  $rootTmp = Join-Path $installRoot "current.txt.tmp"',
    '  [System.IO.File]::WriteAllText($rootTmp, ($version + "`n"), [System.Text.UTF8Encoding]::new($false))',
    '  Move-Item -LiteralPath $rootTmp -Destination $rootCur -Force',
    '}',
    '$readBack = (Get-Content -LiteralPath $curFile -Raw -Encoding UTF8).Trim()',
    '$verifyEntry = Join-Path (Join-Path $targetAppVerDir "src") "index.mjs"',
    'if (($readBack -ne $version) -or (-not (Test-Path -LiteralPath $verifyEntry))) {',
    '  Write-Log "ERROR: app\\current.txt self-verify failed (readBack=$readBack, expected=$version)"',
    '  throw "Update pointer self-verification failed: app\\current.txt=$readBack != $version"',
    '}',
    'Write-Log "Updated & verified app\\current.txt -> $version (config.json & data/ untouched)"',
    '',
    '# Cleanup staging directory',
    'try { Remove-Item -LiteralPath $stageDir -Recurse -Force } catch {}',
    '',
    '# 5. Relaunch AgentSoulNative.exe',
    '$desktopExe = Join-Path $installRoot "AgentSoulNative.exe"',
    'if (Test-Path -LiteralPath $desktopExe) {',
    '  Write-Log "Relaunching $desktopExe"',
    '  Start-Process -FilePath $desktopExe -WorkingDirectory $installRoot',
    '} else {',
    '  Write-Log "AgentSoulNative.exe not found at $desktopExe; skipping relaunch"',
    '}',
    'Write-Log "Portable update complete"',
  ].join('\r\n') + '\r\n';
}

// ── 4 · 带白名单校验的重定向安全 Fetch ─────────────────────────────────

async function safeWhitelistedFetch(url, { fetchImpl = globalThis.fetch, headers = {}, whitelistOpts = {}, maxRedirects = 5, timeoutMs = 30000 } = {}) {
  let currentUrl = String(url || '');
  for (let hop = 0; hop <= maxRedirects; hop++) {
    if (!isAllowedDownloadUrl(currentUrl, whitelistOpts)) {
      const err = new Error('下载 URL 不在允许的白名单域名内（已拦截）: ' + currentUrl);
      err.code = 'URL_NOT_WHITELISTED';
      throw err;
    }
    const controller = new AbortController();
    const timer = setTimeout(() => controller.abort(), timeoutMs);
    timer.unref?.();
    let res;
    try {
      res = await fetchImpl(currentUrl, {
        method: 'GET',
        headers: Object.assign({ 'User-Agent': 'AgentSoul-Updater' }, headers),
        redirect: 'manual',
        signal: controller.signal,
      });
    } finally {
      clearTimeout(timer);
    }

    if (res.status >= 300 && res.status < 400) {
      const loc = res.headers && typeof res.headers.get === 'function' ? res.headers.get('location') : null;
      if (!loc) {
        const err = new Error(`重定向响应缺少 Location 头（HTTP ${res.status}）`);
        err.code = 'REDIRECT_INVALID';
        throw err;
      }
      currentUrl = new URL(loc, currentUrl).toString();
      continue;
    }
    return res;
  }
  const err = new Error('下载重定向次数过多');
  err.code = 'TOO_MANY_REDIRECTS';
  throw err;
}

// ── 5 · 更新检查与下载器实例 ───────────────────────────────────────────

function computeFileSha256Sync(filePath) {
  let fd = null;
  try {
    fd = fs.openSync(filePath, 'r');
    const hash = crypto.createHash('sha256');
    const buf = Buffer.allocUnsafe(1024 * 1024);
    let bytesRead = 0;
    while ((bytesRead = fs.readSync(fd, buf, 0, buf.length, null)) > 0) {
      hash.update(bytesRead === buf.length ? buf : buf.subarray(0, bytesRead));
    }
    return hash.digest('hex').toLowerCase();
  } catch {
    return null;
  } finally {
    if (fd !== null) {
      try { fs.closeSync(fd); } catch { /* ignore */ }
    }
  }
}

export function createUpdateChecker(opts = {}) {
  const dataDir = path.resolve(opts.dataDir || path.join(appRoot(), 'data'));
  const updatesRoot = path.join(dataDir, 'updates');
  const fetchImpl = opts.fetch || globalThis.fetch;
  const cacheTtlMs = Number(opts.cacheTtlMs) > 0 ? Number(opts.cacheTtlMs) : DEFAULT_CHECK_CACHE_TTL_MS;
  const spawnProcess = typeof opts.spawnProcess === 'function'
    ? opts.spawnProcess
    : (cmd, args, spawnOpts) => {
        const child = spawn(cmd, args, spawnOpts);
        child.unref?.();
        return child;
      };
  const whitelistOpts = {
    allowedHosts: opts.allowedHosts,
    allowLocalhostForTest: Boolean(opts.allowLocalhostForTest),
  };

  const checkCache = new Map(); // updateChannel -> { at, etag, releaseData }
  const checkInflight = new Map();

  let downloadState = {
    state: 'idle', // 'idle' | 'downloading' | 'verifying' | 'ready' | 'error'
    version: null,
    assetName: null,
    downloadedBytes: 0,
    totalBytes: 0,
    progress: 0,
    sha256Verified: null,
    filePath: null,
    dirPath: null,
    error: null,
  };
  let activeDownloadPromise = null;
  let downloadStarting = false;
  let downloadRunSeq = 0;

  function normalizeUpdateChannel(value) {
    return String(value || '').trim().toLowerCase() === 'preview' ? 'preview' : 'stable';
  }

  function resolveChannel(explicitChannel) {
    const raw = explicitChannel !== undefined && explicitChannel !== null && String(explicitChannel).trim() !== ''
      ? explicitChannel
      : (typeof opts.getUpdateChannel === 'function' ? opts.getUpdateChannel() : undefined);
    const fallback = raw !== undefined && raw !== null && String(raw).trim() !== ''
      ? raw
      : (opts.updateChannel || process.env.AGENT_SOUL_UPDATE_CHANNEL || 'stable');
    return normalizeUpdateChannel(fallback);
  }

  function getReleaseUrl(channel) {
    let url;
    let isExplicitUrl = false;
    if (opts.releaseUrl) {
      url = String(opts.releaseUrl);
      isExplicitUrl = true;
    }
    if (process.env.AGENT_SOUL_UPDATE_URL && process.env.AGENT_SOUL_UPDATE_URL.trim()) {
      url = process.env.AGENT_SOUL_UPDATE_URL.trim();
      isExplicitUrl = true;
    }
    if (!url) url = DEFAULT_UPDATE_RELEASE_URL;
    // 官方默认端点对 stable 与 preview 统一拉 releases 列表过滤，彻底避免单条 /releases/latest 误判漏版本；
    // 自定义测试 URL 仅在 preview 轨改写，stable 轨若单条未命中会在 checkUpdate 中自动回退拉列表。
    if ((!isExplicitUrl || channel === 'preview') && /\/releases\/latest(?:\?.*)?$/i.test(url)) {
      return url.replace(/\/releases\/latest(?:\?.*)?$/i, '/releases?per_page=100');
    }
    return url;
  }

  function isPrereleaseTagName(tagOrName) {
    return /-(?:preview|pre|alpha|beta|rc)(?:\.\d+)?$/i.test(String(tagOrName || '').trim());
  }

  function isStableFormalRelease(release) {
    if (!release || release.draft === true) return false;
    if (release.prerelease === true) return false;
    if (isPrereleaseTagName(release.tag_name || release.name || '')) return false;
    return release.prerelease === false || typeof release.prerelease !== 'boolean';
  }

  function isCommitShaTarget(target) {
    return /^[0-9a-f]{7,40}$/i.test(String(target || '').trim());
  }

  function releaseMatchesChannel(release, channel, { strictTarget = true } = {}) {
    if (!release || release.draft === true) return false;
    const target = String(release.target_commitish || '').trim().toLowerCase();
    if (opts.allowLocalhostForTest && channel === 'stable'
      && typeof release.prerelease !== 'boolean' && !target) return true;
    if (channel === 'preview') {
      return release.prerelease === true && (target === 'v4main' || isCommitShaTarget(target));
    }
    if (!isStableFormalRelease(release)) return false;
    // stable 轨正式版（draft=false、prerelease=false 且非预发布标签）允许 target_commitish 为
    // ASstable、v4main（v4.5.0+ 正式版发版主分支）、空字符串或 7~40 位 commit SHA。
    if (strictTarget) {
      return target === 'asstable'
        || target === 'v4main'
        || (!target && release.prerelease === false)
        || (release.prerelease === false && isCommitShaTarget(target));
    }
    return true;
  }

  function sortReleasesBySemverDesc(list) {
    return list.slice().sort((a, b) => compareSemver(
      stripVersionPrefix(b.tag_name || b.name || ''),
      stripVersionPrefix(a.tag_name || a.name || ''),
    ));
  }

  function selectChannelRelease(payload, channel, releaseUrl, { allowFallbackTarget = true } = {}) {
    const isOfficialStableLatest = channel === 'stable'
      && /\/repos\/cyanwell\/dsh-agent-soul\/releases\/latest(?:\?.*)?$/i.test(releaseUrl);
    const strictMatches = (release) => releaseMatchesChannel(release, channel, { strictTarget: true })
      || (isOfficialStableLatest && release && release.draft !== true
        && typeof release.prerelease !== 'boolean' && !String(release.target_commitish || '').trim());
    if (!Array.isArray(payload)) {
      if (strictMatches(payload)) return payload;
      if (allowFallbackTarget && channel === 'stable' && isStableFormalRelease(payload)) {
        return payload;
      }
      return null;
    }
    // stable 轨优先匹配 target_commitish === 'ASstable' 的正式版；若列表中无 ASstable 命中，
    // 回退匹配 draft===false && prerelease===false 的最高 SemVer 正式版，不因单条或分支标签漏版本。
    const strictHits = payload.filter(strictMatches);
    if (strictHits.length > 0) {
      return sortReleasesBySemverDesc(strictHits)[0] || null;
    }
    if (allowFallbackTarget && channel === 'stable') {
      const formalHits = payload.filter((release) => releaseMatchesChannel(release, 'stable', { strictTarget: false }));
      if (formalHits.length > 0) {
        return sortReleasesBySemverDesc(formalHits)[0] || null;
      }
    }
    return null;
  }

  function getCurrentVersion() {
    if (opts.currentVersion) return stripVersionPrefix(opts.currentVersion);
    return readCurrentPackageVersion(opts.packageJsonPath || PKG_JSON_PATH);
  }

  function getInstallMode() {
    if (opts.installMode === 'portable' || opts.installMode === 'installed') return opts.installMode;
    return detectInstallMode({ installRoot: opts.installRoot });
  }

  function buildCheckResponse(releaseData, { fromCache = false, checkedAt = new Date().toISOString(), error = null, ok = true } = {}) {
    const currentVersion = getCurrentVersion();
    const installMode = getInstallMode();
    if (!releaseData) {
      return {
        ok,
        currentVersion,
        latestVersion: null,
        hasUpdate: false,
        releaseUrl: null,
        releaseName: null,
        publishedAt: null,
        notes: '',
        highlights: [],
        installMode,
        recommendedAsset: null,
        setupAsset: null,
        portableAsset: null,
        sha256Asset: null,
        checkedAt,
        fromCache,
        error,
      };
    }
    const latestVersion = stripVersionPrefix(releaseData.tag_name || releaseData.name || '');
    const cmp = latestVersion ? compareSemver(latestVersion, currentVersion) : null;
    const hasUpdate = cmp !== null ? cmp > 0 : false;
    const notes = String(releaseData.body || '');
    const highlights = extractReleaseHighlights(notes, 5);
    const { setupAsset, portableAsset, sha256Asset, recommendedAsset } = pickReleaseAssets(releaseData.assets, installMode);

    return {
      ok,
      currentVersion,
      latestVersion: latestVersion || null,
      hasUpdate,
      releaseUrl: releaseData.html_url || null,
      releaseName: releaseData.name || releaseData.tag_name || null,
      publishedAt: releaseData.published_at || null,
      notes,
      highlights,
      installMode,
      recommendedAsset,
      setupAsset,
      portableAsset,
      sha256Asset,
      checkedAt,
      fromCache,
      error,
    };
  }

  async function checkUpdate({ force = false, updateChannel, channel: channelAlias } = {}) {
    const channel = resolveChannel(updateChannel ?? channelAlias);
    const cached = checkCache.get(channel);
    const now = Date.now();
    if (!force && cached && (now - cached.at) < cacheTtlMs) {
      return { ...buildCheckResponse(cached.releaseData, {
        fromCache: true,
        checkedAt: new Date(cached.at).toISOString(),
        ok: true,
        error: null,
      }), updateChannel: channel };
    }
    if (!force && checkInflight.has(channel)) {
      return checkInflight.get(channel);
    }

    const job = (async () => {
      const releaseUrl = getReleaseUrl(channel);
      const headers = {
        Accept: 'application/vnd.github+json',
        'User-Agent': 'AgentSoul-Updater/' + getCurrentVersion(),
      };
      if (cached && cached.etag) {
        headers['If-None-Match'] = cached.etag;
      }

      const controller = new AbortController();
      const timer = setTimeout(() => controller.abort(), Number(opts.checkTimeoutMs) > 0 ? Number(opts.checkTimeoutMs) : 12000);
      timer.unref?.();
      try {
        const res = await fetchImpl(releaseUrl, { method: 'GET', headers, signal: controller.signal });
        const checkedAt = new Date().toISOString();

        if (res.status === 304 && cached && cached.releaseData) {
          cached.at = Date.now();
          return { ...buildCheckResponse(cached.releaseData, {
            fromCache: true,
            checkedAt,
            ok: true,
            error: null,
          }), updateChannel: channel };
        }

        if (!res.ok) {
          const msg = `检查更新失败（HTTP ${res.status}）`;
          if (cached && cached.releaseData) {
            return { ...buildCheckResponse(cached.releaseData, {
              fromCache: true,
              checkedAt,
              ok: false,
              error: msg,
            }), updateChannel: channel };
          }
          return { ...buildCheckResponse(null, { fromCache: false, checkedAt, ok: false, error: msg }), updateChannel: channel };
        }

        const responseData = await res.json();
        let releaseData = selectChannelRelease(responseData, channel, releaseUrl, { allowFallbackTarget: false });
        // 当 stable 轨请求的是单条 /releases/latest 且未严格命中 ASstable 时，自动回退拉取 /releases?per_page=100 列表过滤
        if (!releaseData && channel === 'stable' && !Array.isArray(responseData) && /\/releases\/latest(?:\?.*)?$/i.test(releaseUrl)) {
          try {
            const listUrl = releaseUrl.replace(/\/releases\/latest(?:\?.*)?$/i, '/releases?per_page=100');
            const listRes = await fetchImpl(listUrl, { method: 'GET', headers: { Accept: headers.Accept, 'User-Agent': headers['User-Agent'] }, signal: controller.signal });
            if (listRes && listRes.ok) {
              const listData = await listRes.json();
              releaseData = selectChannelRelease(listData, channel, listUrl, { allowFallbackTarget: true });
            }
          } catch { /* fallback below */ }
        }
        if (!releaseData) {
          releaseData = selectChannelRelease(responseData, channel, releaseUrl, { allowFallbackTarget: true });
        }
        const etag = res.headers && typeof res.headers.get === 'function' ? res.headers.get('etag') : null;
        checkCache.set(channel, { at: Date.now(), etag: etag || (cached && cached.etag) || null, releaseData });
        if (!releaseData) {
          const msg = `没有找到属于 ${channel} 通道的正式发行版`;
          return { ...buildCheckResponse(null, { fromCache: false, checkedAt, ok: false, error: msg }), updateChannel: channel };
        }
        return { ...buildCheckResponse(releaseData, { fromCache: false, checkedAt, ok: true, error: null }), updateChannel: channel };
      } catch (e) {
        const checkedAt = new Date().toISOString();
        const msg = '检查更新请求失败：' + String((e && e.message) || e);
        if (cached && cached.releaseData) {
          return { ...buildCheckResponse(cached.releaseData, {
            fromCache: true,
            checkedAt,
            ok: false,
            error: msg,
          }), updateChannel: channel };
        }
        return { ...buildCheckResponse(null, { fromCache: false, checkedAt, ok: false, error: msg }), updateChannel: channel };
      } finally {
        clearTimeout(timer);
      }
    })();

    if (!force) {
      const inflight = job.finally(() => { checkInflight.delete(channel); });
      checkInflight.set(channel, inflight);
      return inflight;
    }
    return job;
  }

  function getDownloadStatus() {
    return Object.assign({ ok: downloadState.state !== 'error' }, downloadState);
  }

  async function startDownload({ version, assetKind = 'auto', updateChannel, channel: channelAlias } = {}) {
    if (downloadStarting || downloadState.state === 'downloading' || downloadState.state === 'verifying') {
      return { httpStatus: 200, body: getDownloadStatus() };
    }

    const kind = String(assetKind || 'auto').toLowerCase();
    if (!['auto', 'portable', 'setup'].includes(kind)) {
      return {
        httpStatus: 400,
        body: { ok: false, error: '无效的 assetKind，只能是 auto / portable / setup' },
      };
    }

    downloadStarting = true;
    try {
      const channel = resolveChannel(updateChannel ?? channelAlias);
      downloadState.updateChannel = channel;
      const requestedVersion = version ? stripVersionPrefix(version) : '';
      const cachedForChannel = checkCache.get(channel);
      let checkRes = cachedForChannel && cachedForChannel.releaseData
        ? { ...buildCheckResponse(cachedForChannel.releaseData, { fromCache: true, ok: true }), updateChannel: channel }
        : await checkUpdate({ force: false, updateChannel: channel });
      if (requestedVersion && checkRes.latestVersion && requestedVersion !== checkRes.latestVersion) {
        checkRes = await checkUpdate({ force: true, updateChannel: channel });
      }
      if (!checkRes.ok && !checkRes.latestVersion) {
        return {
          httpStatus: 502,
          body: { ok: false, error: checkRes.error || '无法获取最新发行版信息' },
        };
      }

      const resolvedVersion = stripVersionPrefix(checkRes.latestVersion || '');
      if (requestedVersion && resolvedVersion && requestedVersion !== resolvedVersion) {
        return {
          httpStatus: 409,
          body: {
            ok: false,
            code: 'VERSION_MISMATCH',
            error: `请求下载 v${requestedVersion}，但当前通道解析到的发行版为 v${resolvedVersion}，已拦截防止张冠李戴重装旧版`,
            requestedVersion,
            resolvedVersion,
          },
        };
      }

      const targetVersion = stripVersionPrefix(requestedVersion || resolvedVersion || '');
      if (!isSafeVersionDirName(targetVersion)) {
        return { httpStatus: 400, body: { ok: false, error: '版本号非法，无法创建更新目录' } };
      }

      const chosenAsset = kind === 'setup'
        ? checkRes.setupAsset
        : (kind === 'portable' ? checkRes.portableAsset : checkRes.recommendedAsset);
      if (!chosenAsset) {
        return { httpStatus: 404, body: { ok: false, error: `发行版中未找到匹配的安装包资产（assetKind=${kind}）` } };
      }
      // 硬校验资产文件名中的版本号与目标版本一致（防止把旧版安装包存进新版本目录）
      const assetVerMatch = String(chosenAsset.name || '').match(
        /AgentSoul-(?:Setup-|Mobile-)?v?(\d+\.\d+\.\d+(?:-(?:preview|pre|beta|alpha|rc)\.\d+)?)/i,
      );
      if (assetVerMatch && stripVersionPrefix(assetVerMatch[1]) !== targetVersion) {
        return {
          httpStatus: 409,
          body: {
            ok: false,
            code: 'ASSET_VERSION_MISMATCH',
            error: `安装包资产 ${chosenAsset.name} 与目标版本 v${targetVersion} 不一致，已拦截下载`,
            targetVersion,
            assetName: chosenAsset.name,
          },
        };
      }
      if (!checkRes.sha256Asset) {
        return { httpStatus: 422, body: { ok: false, error: '发行版缺少 SHA256SUMS.txt，拒绝未校验下载' } };
      }

      if (!isAllowedDownloadUrl(chosenAsset.downloadUrl, whitelistOpts)) {
        return { httpStatus: 403, body: { ok: false, error: '安装包下载地址不在允许的 GitHub 域名白名单内' } };
      }
      if (!isAllowedDownloadUrl(checkRes.sha256Asset.downloadUrl, whitelistOpts)) {
        return { httpStatus: 403, body: { ok: false, error: 'SHA256SUMS.txt 下载地址不在允许的 GitHub 域名白名单内' } };
      }

      const targetDir = path.resolve(updatesRoot, targetVersion);
      if (!isPathInsideDir(targetDir, updatesRoot)) {
        return { httpStatus: 400, body: { ok: false, error: '目标目录越界，已拒绝' } };
      }
      const safeAssetName = path.basename(chosenAsset.name);
      const finalFilePath = path.resolve(targetDir, safeAssetName);
      if (!isPathInsideDir(finalFilePath, targetDir)) {
        return { httpStatus: 400, body: { ok: false, error: '资产文件名非法，已拒绝' } };
      }

      const thisRunSeq = ++downloadRunSeq;
      downloadState = {
        state: 'downloading',
        updateChannel: channel,
        version: targetVersion,
        assetName: safeAssetName,
        downloadedBytes: 0,
        totalBytes: Number.isFinite(chosenAsset.size) ? chosenAsset.size : 0,
        progress: 0,
        sha256Verified: null,
        filePath: finalFilePath,
        dirPath: targetDir,
        error: null,
      };

      activeDownloadPromise = (async () => {
        const partPath = finalFilePath + '.part';
        const sumsPath = path.join(targetDir, 'SHA256SUMS.txt');
        let runDownloaded = 0;
        try {
          await fsPromises.mkdir(targetDir, { recursive: true });

          // 1. 下载 SHA256SUMS.txt
          const sumRes = await safeWhitelistedFetch(checkRes.sha256Asset.downloadUrl, {
            fetchImpl,
            whitelistOpts,
            timeoutMs: Number(opts.downloadTimeoutMs) > 0 ? Number(opts.downloadTimeoutMs) : 60000,
          });
          if (!sumRes.ok) {
            throw new Error(`下载 SHA256SUMS.txt 失败（HTTP ${sumRes.status}）`);
          }
          const sumsText = await sumRes.text();
          await fsPromises.writeFile(sumsPath, sumsText, 'utf8');
          const expectedSha256 = parseSha256Sums(sumsText, safeAssetName);
          if (!expectedSha256) {
            throw new Error(`SHA256SUMS.txt 中未找到 ${safeAssetName} 的校验条目`);
          }

          // 2. 流式下载资产并同步计算 SHA256
          const assetRes = await safeWhitelistedFetch(chosenAsset.downloadUrl, {
            fetchImpl,
            whitelistOpts,
            timeoutMs: Number(opts.downloadTimeoutMs) > 0 ? Number(opts.downloadTimeoutMs) : 10 * 60 * 1000,
          });
          if (!assetRes.ok) {
            throw new Error(`下载安装包失败（HTTP ${assetRes.status}）`);
          }
          const cl = assetRes.headers && typeof assetRes.headers.get === 'function'
            ? Number(assetRes.headers.get('content-length'))
            : 0;
          if (Number.isFinite(cl) && cl > 0 && thisRunSeq === downloadRunSeq) {
            downloadState.totalBytes = cl;
          }

          const hash = crypto.createHash('sha256');
          const outStream = fs.createWriteStream(partPath);
          try {
            if (assetRes.body && typeof assetRes.body[Symbol.asyncIterator] === 'function') {
              for await (const chunk of assetRes.body) {
                const buf = Buffer.isBuffer(chunk) ? chunk : Buffer.from(chunk);
                hash.update(buf);
                if (!outStream.write(buf)) {
                  await new Promise((r) => outStream.once('drain', r));
                }
                runDownloaded += buf.length;
                if (thisRunSeq === downloadRunSeq) {
                  downloadState.downloadedBytes = runDownloaded;
                  if (downloadState.totalBytes > 0) {
                    downloadState.progress = Math.min(0.99, Number((runDownloaded / downloadState.totalBytes).toFixed(4)));
                  }
                }
              }
            } else {
              const buf = Buffer.from(await assetRes.arrayBuffer());
              hash.update(buf);
              outStream.write(buf);
              runDownloaded = buf.length;
              if (thisRunSeq === downloadRunSeq) {
                downloadState.downloadedBytes = runDownloaded;
                if (!downloadState.totalBytes) downloadState.totalBytes = buf.length;
                downloadState.progress = 0.99;
              }
            }
            await new Promise((resolve, reject) => {
              outStream.once('error', reject);
              outStream.end(resolve);
            });
          } catch (streamErr) {
            try { outStream.destroy(); } catch {}
            throw streamErr;
          }

          // 3. 校验 SHA256
          if (thisRunSeq === downloadRunSeq) {
            downloadState.state = 'verifying';
          }
          const actualSha256 = hash.digest('hex').toLowerCase();
          if (actualSha256 !== expectedSha256) {
            try { await fsPromises.unlink(partPath); } catch {}
            try { await fsPromises.unlink(finalFilePath); } catch {}
            const mismatchErr = new Error(`SHA256 校验失败：期望 ${expectedSha256.slice(0, 12)}… 实际 ${actualSha256.slice(0, 12)}…（已删除损坏文件）`);
            mismatchErr.code = 'SHA256_MISMATCH';
            throw mismatchErr;
          }

          if (fs.existsSync(finalFilePath)) {
            await fsPromises.unlink(finalFilePath);
          }
          await fsPromises.rename(partPath, finalFilePath);
          const finalTotal = downloadState.totalBytes || runDownloaded;
          await fsPromises.writeFile(
            path.join(targetDir, '.verified.json'),
            JSON.stringify({
              version: targetVersion,
              assetName: safeAssetName,
              sha256: actualSha256,
              size: runDownloaded,
              verifiedAt: new Date().toISOString(),
            }, null, 2),
            'utf8',
          );

          if (thisRunSeq === downloadRunSeq) {
            downloadState = {
              state: 'ready',
              version: targetVersion,
              assetName: safeAssetName,
              downloadedBytes: runDownloaded,
              totalBytes: finalTotal,
              progress: 1,
              sha256Verified: true,
              filePath: finalFilePath,
              dirPath: targetDir,
              error: null,
            };
          }
        } catch (e) {
          try { if (fs.existsSync(partPath)) await fsPromises.unlink(partPath); } catch {}
          const isShaMismatch = Boolean(e && e.code === 'SHA256_MISMATCH');
          if (thisRunSeq === downloadRunSeq) {
            downloadState = Object.assign({}, downloadState, {
              state: 'error',
              sha256Verified: isShaMismatch ? false : null,
              error: String((e && e.message) || e),
            });
          }
        } finally {
          activeDownloadPromise = null;
        }
      })();

      return { httpStatus: 200, body: getDownloadStatus() };
    } finally {
      downloadStarting = false;
    }
  }

  function resolveVerifiedArtifact(requestedVersion) {
    const reqVer = requestedVersion ? stripVersionPrefix(requestedVersion) : null;
    if (
      downloadState.state === 'ready' &&
      downloadState.sha256Verified === true &&
      downloadState.filePath &&
      fs.existsSync(downloadState.filePath) &&
      (!reqVer || reqVer === downloadState.version)
    ) {
      return {
        version: downloadState.version,
        assetName: downloadState.assetName,
        filePath: downloadState.filePath,
        dirPath: downloadState.dirPath,
        sha256Verified: true,
      };
    }

    // 兼容进程重启后从磁盘 .verified.json 恢复（仍严格校验路径边界、文件存在，并重算 SHA-256 断言匹配）
    const ver = reqVer || downloadState.version;
    if (ver && isSafeVersionDirName(ver)) {
      const dir = path.resolve(updatesRoot, ver);
      if (isPathInsideDir(dir, updatesRoot)) {
        const metaFile = path.join(dir, '.verified.json');
        try {
          if (fs.existsSync(metaFile)) {
            const meta = JSON.parse(fs.readFileSync(metaFile, 'utf8'));
            const assetName = path.basename(String(meta && meta.assetName || ''));
            const expectedHash = String(meta && meta.sha256 || '').trim().toLowerCase();
            const fp = assetName ? path.resolve(dir, assetName) : null;
            if (fp && isPathInsideDir(fp, dir) && fs.existsSync(fp) && /^[0-9a-f]{64}$/.test(expectedHash)) {
              const actualHash = computeFileSha256Sync(fp);
              if (actualHash && actualHash === expectedHash) {
                return {
                  version: ver,
                  assetName,
                  filePath: fp,
                  dirPath: dir,
                  sha256Verified: true,
                };
              }
            }
          }
        } catch { /* ignore */ }
      }
    }
    return null;
  }

  async function applyUpdate({ mode, version } = {}) {
    const m = String(mode || '').trim();
    if (!['in_place', 'open_folder', 'launch_setup'].includes(m)) {
      return { httpStatus: 400, body: { ok: false, error: '无效的 mode，只能是 in_place / open_folder / launch_setup' } };
    }

    const verified = resolveVerifiedArtifact(version);

    if (m === 'open_folder') {
      let dirPath = verified ? verified.dirPath : null;
      let filePath = verified ? verified.filePath : null;
      if (!dirPath) {
        const ver = version ? stripVersionPrefix(version) : downloadState.version;
        if (ver && isSafeVersionDirName(ver)) {
          const candDir = path.resolve(updatesRoot, ver);
          if (isPathInsideDir(candDir, updatesRoot) && fs.existsSync(candDir)) {
            dirPath = candDir;
            if (downloadState.filePath && isPathInsideDir(downloadState.filePath, candDir) && fs.existsSync(downloadState.filePath)) {
              filePath = downloadState.filePath;
            }
          }
        }
      }
      if (!dirPath || !isPathInsideDir(dirPath, updatesRoot) || !fs.existsSync(dirPath)) {
        return { httpStatus: 404, body: { ok: false, error: '更新目录不存在或不在安全 updates 目录内' } };
      }

      if (process.platform === 'win32') {
        const args = filePath && fs.existsSync(filePath)
          ? ['/select,' + filePath]
          : [dirPath];
        spawnProcess('explorer.exe', args, { detached: true, stdio: 'ignore', windowsHide: false });
      }
      return {
        httpStatus: 200,
        body: {
          ok: true,
          mode: 'open_folder',
          shouldExitDesktop: false,
          message: '已打开更新文件目录',
          dirPath,
          filePath,
        },
      };
    }

    if (!verified || verified.sha256Verified !== true || !verified.filePath || !isPathInsideDir(verified.filePath, updatesRoot)) {
      return {
        httpStatus: 409,
        body: { ok: false, error: '更新包尚未完成下载或未通过 SHA256 校验，禁止应用更新' },
      };
    }

    const ext = path.extname(verified.filePath).toLowerCase();
    const launchDelayMs = Number.isFinite(Number(opts.applyLaunchDelayMs)) ? Math.max(0, Number(opts.applyLaunchDelayMs)) : 300;

    if (m === 'launch_setup' || (m === 'in_place' && ext === '.exe')) {
      if (ext !== '.exe') {
        return { httpStatus: 400, body: { ok: false, error: '当前已下载的更新包不是 .exe 安装包，无法使用 launch_setup' } };
      }
      if (process.platform !== 'win32') {
        const launchTimer = setTimeout(() => {
          try {
            spawnProcess(verified.filePath, [], { detached: true, stdio: 'ignore', windowsHide: false });
          } catch { /* ignore */ }
        }, launchDelayMs);
        launchTimer.unref?.();
      }
      return {
        httpStatus: 200,
        body: {
          ok: true,
          mode: m,
          shouldExitDesktop: true,
          message: '即将静默安装更新并自动重启…',
          dirPath: verified.dirPath,
          filePath: verified.filePath,
        },
      };
    }

    // m === 'in_place' && 便携版 .zip
    if (ext !== '.zip') {
      return { httpStatus: 400, body: { ok: false, error: `不支持的便携包格式：${ext || '(无扩展名)'}` } };
    }

    const installRoot = resolveInstallRoot({ installRoot: opts.installRoot });
    const scriptPath = path.join(verified.dirPath, 'apply-portable-update.ps1');
    const logPath = path.join(verified.dirPath, 'apply-portable-update.log');
    const scriptBody = buildPortableUpdateScript({
      zipPath: verified.filePath,
      installRoot,
      version: verified.version,
      corePid: process.pid,
      logPath,
    });
    // Windows PowerShell 5.1 解析含中文路径/字符的 .ps1 时必须带 UTF-8 BOM 防乱码
    await fsPromises.writeFile(scriptPath, '\uFEFF' + scriptBody, 'utf8');

    const launchTimer = setTimeout(() => {
      try {
        spawnProcess(
          'powershell.exe',
          ['-NoProfile', '-ExecutionPolicy', 'Bypass', '-WindowStyle', 'Hidden', '-File', scriptPath],
          { detached: true, stdio: 'ignore', windowsHide: true },
        );
      } catch { /* ignore */ }
    }, launchDelayMs);
    launchTimer.unref?.();

    return {
      httpStatus: 200,
      body: {
        ok: true,
        mode: 'in_place',
        shouldExitDesktop: true,
        message: '已启动便携版无缝就地更新脚本（严格保留 data/ 与密钥配置），正在退出桌面端以完成替换',
        dirPath: verified.dirPath,
        filePath: verified.filePath,
        scriptPath,
      },
    };
  }

  return {
    checkUpdate,
    startDownload,
    getDownloadStatus,
    applyUpdate,
    waitForActiveDownload: () => activeDownloadPromise,
  };
}
