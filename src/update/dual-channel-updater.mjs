// AgentSoul 双轨更新检测与偏好持久化模块 (src/update/dual-channel-updater.mjs)
//
// 零新增外部依赖：基于 Node 22 内置 fetch / fs / path / crypto。
// 能力总览：
//   1. 严格 SemVer 2.0.0 比较器（完整支持 stable 与 -pre.1 / -rc.1 / -beta / -alpha 等预发布标签）
//   2. 原子偏好持久化：<dataDir>/update-prefs.json（默认 channel='stable', enablePreviewUpdates=false）
//   3. 多源容错拉取：
//        1) https://agentsoul.ink/version.json
//        2) https://agentsoul.ink/api/releases-channels
//        3) https://api.github.com/repos/cyanwell/dsh-agent-soul/releases?per_page=30
//   4. 双轨推荐引擎：默认仅检测稳定版；开启 enablePreviewUpdates 后同时检测稳定版与预览版，
//      清晰打标 [稳定版] / [预览版]，同主版本或更高稳定版始终优于预览版。
//   5. HTTP 路由 createUpdateRouter(deps)：
//        - GET  /api/update/prefs
//        - POST /api/update/prefs
//        - GET  /api/update/check
//        - POST /api/update/dismiss

import fs from 'node:fs';
import path from 'node:path';
import crypto from 'node:crypto';
import { fileURLToPath } from 'node:url';

const HERE = path.dirname(fileURLToPath(import.meta.url));
const DEFAULT_PKG_PATH = path.resolve(HERE, '..', '..', 'package.json');

export const UPDATE_PREFS_FILENAME = 'update-prefs.json';
export const DEFAULT_CHECK_TIMEOUT_MS = 8000;
export const DEFAULT_CACHE_TTL_MS = 5 * 60 * 1000; // 5 分钟缓存，force=1 可穿透

export const DEFAULT_UPDATE_SOURCES = Object.freeze([
  'https://agentsoul.ink/version.json',
  'https://agentsoul.ink/api/releases-channels',
  'https://api.github.com/repos/cyanwell/dsh-agent-soul/releases?per_page=30',
]);

export const DEFAULT_UPDATE_PREFS = Object.freeze({
  channel: 'stable',
  enablePreviewUpdates: false,
  autoCheckOnStartup: true,
  dismissedVersion: null,
  lastCheckedAt: null,
});

const UPDATE_API_PATHS = new Set([
  '/api/update/prefs',
  '/api/update/check',
  '/api/update/dismiss',
]);

// ── 1 · 严格 SemVer 2.0.0 解析与比较 ─────────────────────────────────────

export function stripVersionPrefix(raw) {
  return String(raw ?? '').trim().replace(/^[vV]+/, '');
}

/**
 * 解析 SemVer 2.0.0 版本号（兼容前导 v/V 与 +build 元数据）。
 * 支持稳定版（4.3.1, 4.3.2）与预发布版（4.3.2-pre.1, 4.3.2-rc.1, 4.2.9-pre 等）。
 * 无法解析返回 null。
 */
export function parseSemver(raw) {
  const cleaned = stripVersionPrefix(raw);
  if (!cleaned) return null;

  const plusIdx = cleaned.indexOf('+');
  const withoutBuild = plusIdx >= 0 ? cleaned.slice(0, plusIdx) : cleaned;
  const build = plusIdx >= 0 ? cleaned.slice(plusIdx + 1) : '';

  const dashIdx = withoutBuild.indexOf('-');
  const corePart = dashIdx >= 0 ? withoutBuild.slice(0, dashIdx) : withoutBuild;
  const prePart = dashIdx >= 0 ? withoutBuild.slice(dashIdx + 1) : '';

  const m = /^(\d+)\.(\d+)\.(\d+)$/.exec(corePart);
  if (!m) return null;

  const major = Number(m[1]);
  const minor = Number(m[2]);
  const patch = Number(m[3]);
  if (!Number.isSafeInteger(major) || !Number.isSafeInteger(minor) || !Number.isSafeInteger(patch)) {
    return null;
  }

  let prerelease = [];
  if (dashIdx >= 0) {
    if (!prePart) return null; // 例如 "4.3.2-" 非法
    const parts = prePart.split('.');
    if (parts.some((p) => p.length === 0 || !/^[0-9A-Za-z-]+$/.test(p))) return null;
    prerelease = parts.map((p) => (/^\d+$/.test(p) ? Number(p) : p));
  }

  return {
    major,
    minor,
    patch,
    prerelease,
    build,
    isPrerelease: prerelease.length > 0,
    normalized: `${major}.${minor}.${patch}${prePart ? `-${prePart}` : ''}`,
  };
}

export function isPrereleaseVersion(raw) {
  const parsed = parseSemver(raw);
  return Boolean(parsed && parsed.isPrerelease);
}

/**
 * 严格 SemVer 2.0.0 比较：a > b 返回 1，a < b 返回 -1，相等返回 0。
 * 任一参数无法解析时返回 null。
 *
 * 规则：
 * - 主/次/修订按数值比较
 * - 同主版本下，正式版 > 任意预发布版（4.3.2 > 4.3.2-rc.1 > 4.3.2-pre.2 > 4.3.2-pre.1）
 * - 预发布标识符逐段比较：纯数字按数值；纯数字 < 非数字；非数字按 ASCII 字典序；更长者更大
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
  if (aPre.length === 0 && bPre.length === 0) return 0;
  if (aPre.length === 0) return 1;
  if (bPre.length === 0) return -1;

  const maxLen = Math.max(aPre.length, bPre.length);
  for (let i = 0; i < maxLen; i += 1) {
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

export function isSameVersion(aRaw, bRaw) {
  const aClean = stripVersionPrefix(aRaw);
  const bClean = stripVersionPrefix(bRaw);
  if (!aClean || !bClean) return false;
  const cmp = compareSemver(aClean, bClean);
  if (cmp !== null) return cmp === 0;
  return aClean.toLowerCase() === bClean.toLowerCase();
}

export function readCurrentPackageVersion(pkgPath = DEFAULT_PKG_PATH) {
  try {
    const raw = fs.readFileSync(pkgPath, 'utf8');
    const parsed = JSON.parse(raw);
    return stripVersionPrefix(parsed && parsed.version) || '0.0.0';
  } catch {
    return '0.0.0';
  }
}

// ── 2 · 偏好规范化与原子持久化 ──────────────────────────────────────────

export function normalizeUpdatePrefs(patch = {}, base = DEFAULT_UPDATE_PREFS) {
  const prev = base && typeof base === 'object' ? base : DEFAULT_UPDATE_PREFS;
  const input = patch && typeof patch === 'object' && !Array.isArray(patch) ? patch : {};

  const hasEnablePreview = Object.prototype.hasOwnProperty.call(input, 'enablePreviewUpdates');
  const hasChannel = Object.prototype.hasOwnProperty.call(input, 'channel');

  let enablePreviewUpdates = typeof prev.enablePreviewUpdates === 'boolean'
    ? prev.enablePreviewUpdates
    : DEFAULT_UPDATE_PREFS.enablePreviewUpdates;

  if (hasEnablePreview) {
    enablePreviewUpdates = Boolean(input.enablePreviewUpdates);
  } else if (hasChannel) {
    enablePreviewUpdates = String(input.channel || '').trim().toLowerCase() === 'preview';
  }

  const channel = enablePreviewUpdates ? 'preview' : 'stable';

  let autoCheckOnStartup = typeof prev.autoCheckOnStartup === 'boolean'
    ? prev.autoCheckOnStartup
    : DEFAULT_UPDATE_PREFS.autoCheckOnStartup;
  if (Object.prototype.hasOwnProperty.call(input, 'autoCheckOnStartup')) {
    autoCheckOnStartup = Boolean(input.autoCheckOnStartup);
  }

  let dismissedVersion = prev.dismissedVersion ? stripVersionPrefix(prev.dismissedVersion) : null;
  if (Object.prototype.hasOwnProperty.call(input, 'dismissedVersion')) {
    if (input.dismissedVersion === null || input.dismissedVersion === undefined || String(input.dismissedVersion).trim() === '') {
      dismissedVersion = null;
    } else {
      dismissedVersion = stripVersionPrefix(input.dismissedVersion) || null;
    }
  }

  let lastCheckedAt = typeof prev.lastCheckedAt === 'string' && prev.lastCheckedAt.trim()
    ? prev.lastCheckedAt.trim()
    : null;
  if (Object.prototype.hasOwnProperty.call(input, 'lastCheckedAt')) {
    lastCheckedAt = typeof input.lastCheckedAt === 'string' && input.lastCheckedAt.trim()
      ? input.lastCheckedAt.trim()
      : null;
  }

  return {
    channel,
    enablePreviewUpdates,
    autoCheckOnStartup,
    dismissedVersion,
    lastCheckedAt,
  };
}

export function loadUpdatePrefs(prefsPath) {
  try {
    if (!prefsPath || !fs.existsSync(prefsPath)) {
      return { ...DEFAULT_UPDATE_PREFS };
    }
    const raw = fs.readFileSync(prefsPath, 'utf8');
    const parsed = JSON.parse(raw);
    return normalizeUpdatePrefs(parsed, DEFAULT_UPDATE_PREFS);
  } catch {
    return { ...DEFAULT_UPDATE_PREFS };
  }
}

export function saveUpdatePrefsAtomic(prefsPath, prefs) {
  const normalized = normalizeUpdatePrefs(prefs, DEFAULT_UPDATE_PREFS);
  const dir = path.dirname(prefsPath);
  fs.mkdirSync(dir, { recursive: true });
  const tmpName = `${path.basename(prefsPath)}.${process.pid}.${crypto.randomBytes(6).toString('hex')}.tmp`;
  const tmpPath = path.join(dir, tmpName);
  const serialized = `${JSON.stringify(normalized, null, 2)}\n`;
  try {
    fs.writeFileSync(tmpPath, serialized, 'utf8');
    fs.renameSync(tmpPath, prefsPath);
  } catch (err) {
    try {
      if (fs.existsSync(tmpPath)) fs.unlinkSync(tmpPath);
    } catch { /* ignore cleanup errors */ }
    throw err;
  }
  return normalized;
}

// ── 3 · 多格式发行元数据解析与规范化 ─────────────────────────────────────

export function extractHighlightsFromNotes(notes, limit = 6) {
  const text = String(notes || '');
  if (!text.trim()) return [];
  const out = [];
  for (const rawLine of text.split(/\r?\n/)) {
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
    out.push(cleaned.slice(0, 240));
  }
  return out;
}

function makeChannelLabels(channel) {
  const isPreview = channel === 'preview';
  return {
    channel: isPreview ? 'preview' : 'stable',
    channelTag: isPreview ? '[预览版]' : '[稳定版]',
    channelLabel: isPreview ? '预览版' : '稳定版',
  };
}

function normalizeHighlightsList(rawHighlights, notes) {
  if (Array.isArray(rawHighlights) && rawHighlights.length > 0) {
    return rawHighlights
      .map((item) => String(item ?? '').trim())
      .filter(Boolean)
      .slice(0, 8);
  }
  return extractHighlightsFromNotes(notes, 6);
}

function matchesDesktopReleaseAsset(asset, version) {
  if (!asset) return true;
  const object = typeof asset === "object" ? asset : {};
  const url = typeof asset === "string" ? asset :
    object.browser_download_url || object.downloadUrl || object.url;
  const name = typeof object.name === "string" ? object.name : "";
  if (/\.apk$/i.test(name || String(url || ""))) return true; // Android has its own release track.
  if (typeof url === "string" && url) {
    const m = url.match(/\/releases\/download\/([^/?#]+)\/([^/?#]+)(?:[?#].*)?$/i);
    if (m) {
      try {
        const tag = decodeURIComponent(m[1]);
        const leaf = decodeURIComponent(m[2]);
        if (!parseSemver(tag) || compareSemver(tag, version) !== 0 || (name && name !== leaf)) return false;
        const loc = new URL(url);
        if (loc.hostname === "github.com" &&
            !loc.pathname.toLowerCase().startsWith("/" + "cyanwell/dsh-agent-soul" + "/releases/download/")) return false;
        if (!name) return matchesDesktopReleaseAsset({ name:leaf }, version);
      } catch { return false; }
    } else if (url.includes("/releases/download/")) return false;
  }
  const n = name.match(/^(?:AgentSoul-(?:Setup-)?|SHA256SUMS-)(v?\d+\.\d+\.\d+.*?)(?:-portable\.zip|-htmlpatch\.zip|\.exe|\.msi|\.txt)$/i);
  return !n || !!parseSemver(n[1]) && compareSemver(n[1], version) === 0;
}
function listedAssetsFit(raw,tag) {
  const items = Array.isArray(raw.assets) ? raw.assets : [];
  const flat = raw.assets && !Array.isArray(raw.assets) ? raw.assets : {};
  for (const item of items) {
    if (/\.(exe|msi|txt|zip|7z|dmg|deb|rpm)$/i.test(item?.name||"")&&!matchesDesktopReleaseAsset(item,tag)) return false;
  }
  for (const source of [raw, flat]) {
    for (const kind of ["installer","portable","htmlPatch","download","sha256"]) {
      if (!matchesDesktopReleaseAsset({url:source[kind+"Url"],name:source[kind+"Name"]},tag))return false;
      if (kind!=="sha256"&&!matchesDesktopReleaseAsset(source[kind],tag))return false;
    }
  }
  return true;
}

// A slot name is not proof of a release. Cross-check the identity at both
// ingestion and recommendation, including callers holding older cached data.
export function releaseMatchesTrack(raw, channel) {
  if (!raw || typeof raw !== 'object' || raw.draft === true || raw.available === false ||
      raw.artifactsPending === true || !['stable','preview'].includes(channel)) return false;
  const version = raw.version || raw.tag || raw.tag_name;
  const parsed = parseSemver(version);
  const preview = channel === 'preview';
  if (!parsed || parsed.isPrerelease !== preview) return false;
  if (raw.channel && raw.channel !== channel) return false;
  if (raw.prerelease != null && raw.prerelease !== preview) return false;
  if ([raw.tag, raw.tag_name].some(tag => tag && (!parseSemver(tag) || !isSameVersion(version, tag)))) return false;
  const branch = preview ? 'v4main' : 'ASstable';
  if ([raw.branch, raw.sourceBranch].some(ref => ref && ref !== branch)) return false;
  // A published GitHub tag can still name the repo default branch in
  // target_commitish. It is metadata, not the installer channel.
  if (!listedAssetsFit(raw, version)) return false;
  return true;
}

function normalizeStructuredChannelEntry(raw, channel, topLevel = {}) {
  if (!raw || typeof raw !== 'object') return null;
  if (!releaseMatchesTrack(raw, channel)) return null;

  const rawVersion = raw.version || raw.tag || raw.tag_name || '';
  const version = stripVersionPrefix(rawVersion);
  if (!version || !parseSemver(version)) return null;

  const labels = makeChannelLabels(channel);
  const tag = String(raw.tag || raw.tag_name || `v${version}`).trim();
  const assets = raw.assets && typeof raw.assets === 'object' && !Array.isArray(raw.assets)
    ? raw.assets
    : {};

  const installerUrl = raw.installerUrl || assets.installerUrl || null;
  const portableUrl = raw.portableUrl || assets.portableUrl || null;
  const htmlPatchUrl = raw.htmlPatchUrl || assets.htmlPatchUrl || null;
  const apkUrl = raw.apkUrl || assets.apkUrl || null;
  const sha256Url = raw.sha256Url || assets.sha256Url || null;
  const downloadUrl = raw.downloadUrl || installerUrl || portableUrl || null;
  const releaseUrl = raw.releaseUrl || raw.releaseNotesUrl || raw.htmlUrl || raw.html_url
    || (topLevel && isSameVersion(topLevel.version || topLevel.tag, version) ? (topLevel.htmlUrl || topLevel.releaseUrl) : null)
    || `https://github.com/cyanwell/dsh-agent-soul/releases/tag/${encodeURIComponent(tag)}`;

  const notes = String(raw.notes || raw.body || '').trim();
  let highlights = normalizeHighlightsList(raw.highlights, notes);
  if (highlights.length === 0 && topLevel && Array.isArray(topLevel.highlights)
    && isSameVersion(topLevel.version || topLevel.tag, version)) {
    highlights = normalizeHighlightsList(topLevel.highlights, '');
  }

  return {
    ...labels,
    branch: channel === 'preview' ? 'v4main' : 'ASstable',
    version,
    tag,
    name: String(raw.name || `AgentSoul v${version}`).trim(),
    publishedAt: raw.publishedAt || raw.published_at || null,
    releaseUrl,
    downloadUrl,
    installerUrl,
    portableUrl,
    htmlPatchUrl,
    apkUrl,
    sha256Url,
    highlights,
    notes,
    prerelease: channel === 'preview' ? true : isPrereleaseVersion(version),
    assets: {
      installerUrl,
      portableUrl,
      htmlPatchUrl,
      apkUrl,
      sha256Url,
    },
  };
}

function normalizeGitHubReleaseEntry(raw, channel) {
  if (!releaseMatchesTrack(raw, channel)) return null;
  const version = stripVersionPrefix(raw.tag_name || raw.name || '');
  if (!version || !parseSemver(version)) return null;

  const labels = makeChannelLabels(channel);
  const tag = String(raw.tag_name || `v${version}`).trim();
  const assetList = Array.isArray(raw.assets) ? raw.assets : [];
  const findAsset = (re) => assetList.find((a) => a && typeof a.name === 'string' && re.test(a.name) && (a.browser_download_url || a.downloadUrl));

  const installer = findAsset(/(?:setup.*)?\.(?:exe|msi)$/i);
  const portable = findAsset(/portable.*\.zip$/i);
  const htmlPatch = findAsset(/htmlpatch.*\.zip$/i);
  const apk = findAsset(/\.apk$/i);
  const sha = findAsset(/(?:sha-?256|checksums?).*\.txt$/i);

  const installerUrl = installer ? (installer.browser_download_url || installer.downloadUrl) : null;
  const portableUrl = portable ? (portable.browser_download_url || portable.downloadUrl) : null;
  const htmlPatchUrl = htmlPatch ? (htmlPatch.browser_download_url || htmlPatch.downloadUrl) : null;
  const apkUrl = apk ? (apk.browser_download_url || apk.downloadUrl) : null;
  const sha256Url = sha ? (sha.browser_download_url || sha.downloadUrl) : null;
  const downloadUrl = installerUrl || portableUrl || raw.html_url || null;

  const notes = String(raw.body || '').trim();
  const highlights = normalizeHighlightsList(raw.highlights, notes);

  return {
    ...labels,
    branch: channel === 'preview' ? 'v4main' : 'ASstable',
    version,
    tag,
    name: String(raw.name || tag || `AgentSoul v${version}`).trim(),
    publishedAt: raw.published_at || raw.created_at || null,
    releaseUrl: raw.html_url || `https://github.com/cyanwell/dsh-agent-soul/releases/tag/${encodeURIComponent(tag)}`,
    downloadUrl,
    installerUrl,
    portableUrl,
    htmlPatchUrl,
    apkUrl,
    sha256Url,
    highlights,
    notes,
    prerelease: Boolean(raw.prerelease) || isPrereleaseVersion(version),
    assets: {
      installerUrl,
      portableUrl,
      htmlPatchUrl,
      apkUrl,
      sha256Url,
    },
  };
}

function pickBestGitHubRelease(list, channel) {
  const preferredBranch = channel === 'preview' ? 'v4main' : 'asstable';
  const candidates = list.filter(item => releaseMatchesTrack(item, channel));

  if (candidates.length === 0) return null;

  candidates.sort((a, b) => {
    const cmp = compareSemver(
      stripVersionPrefix(b.tag_name || b.name || ''),
      stripVersionPrefix(a.tag_name || a.name || ''),
    );
    if (cmp !== null && cmp !== 0) return cmp;
    const aPref = String(a.target_commitish || '').trim().toLowerCase() === preferredBranch ? 1 : 0;
    const bPref = String(b.target_commitish || '').trim().toLowerCase() === preferredBranch ? 1 : 0;
    if (aPref !== bPref) return bPref - aPref;
    return Date.parse(b.published_at || b.created_at || 0) - Date.parse(a.published_at || a.created_at || 0);
  });

  return normalizeGitHubReleaseEntry(candidates[0], channel);
}

/**
 * 解析任意上游格式（version.json / /api/releases-channels / GitHub Releases API），
 * 产出统一的双轨结构 `{ latestStable, latestPreview }`。
 */
export function parseUpstreamReleasesPayload(payload) {
  if (!payload || typeof payload !== 'object') {
    return { latestStable: null, latestPreview: null };
  }

  // 格式 C1：GitHub Releases 列表（Array）
  if (Array.isArray(payload)) {
    return {
      latestStable: pickBestGitHubRelease(payload, 'stable'),
      latestPreview: pickBestGitHubRelease(payload, 'preview'),
    };
  }

  // 格式 A：agentsoul.ink/version.json（含 channels.stable / channels.preview）
  if (payload.channels && typeof payload.channels === 'object') {
    const latestStable = normalizeStructuredChannelEntry(payload.channels.stable, 'stable', payload);
    const latestPreview = normalizeStructuredChannelEntry(payload.channels.preview, 'preview', payload);
    return { latestStable, latestPreview };
  }

  // 格式 B：agentsoul.ink/api/releases-channels（顶层含 stable / preview 对象）
  if ((payload.stable && typeof payload.stable === 'object') || (payload.preview && typeof payload.preview === 'object')) {
    const latestStable = normalizeStructuredChannelEntry(payload.stable, 'stable', payload);
    const latestPreview = normalizeStructuredChannelEntry(payload.preview, 'preview', payload);
    return { latestStable, latestPreview };
  }

  // 格式 C2：GitHub 单条 Release 对象（含 tag_name）
  if (typeof payload.tag_name === 'string') {
    const isPre = Boolean(payload.prerelease) || isPrereleaseVersion(payload.tag_name);
    return isPre
      ? { latestStable: null, latestPreview: normalizeGitHubReleaseEntry(payload, 'preview') }
      : { latestStable: normalizeGitHubReleaseEntry(payload, 'stable'), latestPreview: null };
  }

  // 格式 A-legacy：旧版平铺 version.json（无 channels 字段，只有顶层 version/tag）
  if (payload.version || payload.tag) {
    const isPre = Boolean(payload.prerelease) || isPrereleaseVersion(payload.version || payload.tag);
    const entry = normalizeStructuredChannelEntry(payload, isPre ? 'preview' : 'stable', payload);
    return isPre
      ? { latestStable: null, latestPreview: entry }
      : { latestStable: entry, latestPreview: null };
  }

  return { latestStable: null, latestPreview: null };
}

// ── 4 · 双轨更新判定纯函数 ───────────────────────────────────────────────

/**
 * 根据当前版本、偏好与双轨最新发行版，计算推荐版本与弹窗决策。
 *
 * 核心不变量：
 * 1. enablePreviewUpdates === false：绝对忽略 preview 轨，仅当 stable > currentVersion 时提醒。
 * 2. enablePreviewUpdates === true：同时检查 stable 与 preview；若 stable >= preview（如 4.3.2 vs 4.3.2-pre.1），
 *    始终优先推荐 stable（[稳定版]）；仅当 preview 严格更新时推荐 preview（[预览版]）。
 * 3. dismissedVersion 命中 recommendedRelease.version 时 dismissed=true 且 shouldPopup=false；
 *    但只要未来出现更新的版本，dismissed 立即为 false、shouldPopup 重新恢复 true。
 */
export function evaluateDualChannelUpdate({
  currentVersion,
  prefs,
  latestStable = null,
  latestPreview = null,
}) {
  const normalizedPrefs = normalizeUpdatePrefs(prefs, DEFAULT_UPDATE_PREFS);
  const curVer = stripVersionPrefix(currentVersion || '0.0.0');
  const enablePreview = Boolean(normalizedPrefs.enablePreviewUpdates);
  const activeChannel = enablePreview ? 'preview' : 'stable';

  const stableValid = latestStable?.version && releaseMatchesTrack(latestStable, 'stable')
    ? latestStable
    : null;
  const previewValid = latestPreview?.version && releaseMatchesTrack(latestPreview, 'preview')
    ? latestPreview
    : null;

  const stableCmp = stableValid ? compareSemver(stableValid.version, curVer) : null;
  const previewCmp = previewValid ? compareSemver(previewValid.version, curVer) : null;

  const stableNewer = stableCmp !== null && stableCmp > 0;
  const previewNewer = enablePreview && previewCmp !== null && previewCmp > 0;

  let recommendedRelease = null;
  if (!enablePreview) {
    if (stableNewer) {
      recommendedRelease = { ...stableValid, ...makeChannelLabels('stable') };
    }
  } else if (stableNewer && previewNewer) {
    const vsCmp = compareSemver(stableValid.version, previewValid.version);
    if (vsCmp !== null && vsCmp >= 0) {
      recommendedRelease = { ...stableValid, ...makeChannelLabels('stable') };
    } else {
      recommendedRelease = { ...previewValid, ...makeChannelLabels('preview') };
    }
  } else if (stableNewer) {
    recommendedRelease = { ...stableValid, ...makeChannelLabels('stable') };
  } else if (previewNewer) {
    recommendedRelease = { ...previewValid, ...makeChannelLabels('preview') };
  }

  const hasUpdate = Boolean(recommendedRelease);
  const dismissed = Boolean(
    hasUpdate
    && normalizedPrefs.dismissedVersion
    && isSameVersion(normalizedPrefs.dismissedVersion, recommendedRelease.version),
  );
  const shouldPopup = Boolean(hasUpdate && !dismissed);

  return {
    currentVersion: curVer,
    activeChannel,
    updateChannel: activeChannel,
    enablePreviewUpdates: enablePreview,
    autoCheckOnStartup: normalizedPrefs.autoCheckOnStartup,
    hasUpdate,
    shouldPopup,
    dismissed,
    dismissedVersion: normalizedPrefs.dismissedVersion,
    latestStable: stableValid,
    latestPreview: previewValid,
    recommendedRelease,
    latestVersion: recommendedRelease ? recommendedRelease.version : (stableValid ? stableValid.version : null),
    tagName: recommendedRelease ? recommendedRelease.tag : null,
    releaseName: recommendedRelease ? recommendedRelease.name : null,
    releaseUrl: recommendedRelease ? recommendedRelease.releaseUrl : null,
    publishedAt: recommendedRelease ? recommendedRelease.publishedAt : null,
    highlights: recommendedRelease ? recommendedRelease.highlights : [],
    notes: recommendedRelease ? recommendedRelease.notes : '',
    channelTag: recommendedRelease ? recommendedRelease.channelTag : null,
  };
}

// ── 5 · 带超时与多源降级的双轨更新器实例 ──────────────────────────────────

async function fetchJsonWithTimeout(url, { fetchImpl, timeoutMs, currentVersion }) {
  const controller = new AbortController();
  const timer = setTimeout(() => controller.abort(new Error(`请求超时 (${timeoutMs}ms)`)), timeoutMs);
  timer.unref?.();
  try {
    const isGitHub = /api\.github\.com/i.test(url);
    const headers = {
      Accept: isGitHub ? 'application/vnd.github+json' : 'application/json',
      'User-Agent': `AgentSoul-DualChannelUpdater/${currentVersion || '0.0.0'}`,
    };
    const res = await fetchImpl(url, {
      method: 'GET',
      headers,
      signal: controller.signal,
    });
    if (!res || !res.ok) {
      const status = res ? res.status : 'NO_RESPONSE';
      throw new Error(`HTTP ${status}`);
    }
    const text = await res.text();
    let parsed;
    try {
      parsed = JSON.parse(text);
    } catch {
      throw new Error('响应不是合法 JSON');
    }
    if (!parsed || typeof parsed !== 'object') {
      throw new Error('响应体不是有效对象或数组');
    }
    return parsed;
  } finally {
    clearTimeout(timer);
  }
}

export function createDualChannelUpdater(opts = {}) {
  const dataDir = path.resolve(opts.dataDir || process.cwd());
  const prefsPath = opts.prefsPath
    ? path.resolve(opts.prefsPath)
    : path.join(dataDir, UPDATE_PREFS_FILENAME);
  const fetchImpl = opts.fetchImpl || opts.fetch || globalThis.fetch;
  const sources = Array.isArray(opts.sources) && opts.sources.length > 0
    ? opts.sources.map(String)
    : [...DEFAULT_UPDATE_SOURCES];
  const timeoutMs = Number(opts.timeoutMs) > 0 ? Number(opts.timeoutMs) : DEFAULT_CHECK_TIMEOUT_MS;
  const cacheTtlMs = Number.isFinite(Number(opts.cacheTtlMs)) && Number(opts.cacheTtlMs) >= 0
    ? Number(opts.cacheTtlMs)
    : DEFAULT_CACHE_TTL_MS;
  const nowFn = typeof opts.now === 'function' ? opts.now : () => Date.now();
  const onChannelChange = typeof opts.onChannelChange === 'function' ? opts.onChannelChange : null;
  const sharedConfig = (opts.config && typeof opts.config === 'object') ? opts.config : null;

  let cachedFetch = null; // { at, source, latestStable, latestPreview }
  let lastEvaluation = null;

  function getCurrentVersion() {
    if (typeof opts.getCurrentVersion === 'function') {
      return stripVersionPrefix(opts.getCurrentVersion()) || '0.0.0';
    }
    if (opts.currentVersion) {
      return stripVersionPrefix(opts.currentVersion) || '0.0.0';
    }
    return readCurrentPackageVersion(opts.packageJsonPath || DEFAULT_PKG_PATH);
  }

  function getPrefs() {
    return loadUpdatePrefs(prefsPath);
  }

  function updatePrefs(patch = {}) {
    const current = getPrefs();
    const merged = normalizeUpdatePrefs(patch, current);
    const saved = saveUpdatePrefsAtomic(prefsPath, merged);
    if (sharedConfig) {
      if (!sharedConfig.update || typeof sharedConfig.update !== 'object') sharedConfig.update = {};
      sharedConfig.update.channel = saved.channel;
    }
    if (onChannelChange) {
      try { onChannelChange(saved.channel, saved); } catch { /* ignore sync callback error */ }
    }
    return saved;
  }

  function dismissVersion(version) {
    if (version === null) {
      return updatePrefs({ dismissedVersion: null });
    }
    const cleaned = stripVersionPrefix(version);
    if (!cleaned) {
      throw Object.assign(new Error('需要提供有效的版本号'), { statusCode: 400, code: 'INVALID_VERSION' });
    }
    return updatePrefs({ dismissedVersion: cleaned });
  }

  async function fetchUpstreamReleases({ force = false, includePreview = false } = {}) {
    const now = nowFn();
    if (!force && cacheTtlMs > 0 && cachedFetch && (!includePreview || cachedFetch.previewChecked)
        && (now - cachedFetch.at) < cacheTtlMs) {
      return {
        ok: true,
        cached: true,
        source: cachedFetch.source,
        latestStable: cachedFetch.latestStable,
        latestPreview: cachedFetch.latestPreview,
        errors: [],
      };
    }

    if (typeof fetchImpl !== 'function') {
      return {
        ok: false,
        cached: false,
        source: null,
        latestStable: cachedFetch ? cachedFetch.latestStable : null,
        latestPreview: cachedFetch ? cachedFetch.latestPreview : null,
        errors: ['当前运行环境缺少 fetch 实现'],
      };
    }

    const errors = [];
    const curVer = getCurrentVersion();
    // A valid stable-only snapshot must not mask an opt-in preview. When
    // crossing sources, never downgrade a newer stable or lose its metadata.
    let stable = null, preview = null, used = null;
    const newer = (left, right) => !left || (right && compareSemver(right.version, left.version) > 0) ? right : left;
    for (const url of sources) {
      try {
        const payload = await fetchJsonWithTimeout(url, {
          fetchImpl,
          timeoutMs,
          currentVersion: curVer,
        });
        const { latestStable, latestPreview } = parseUpstreamReleasesPayload(payload);
        if (!latestStable && !latestPreview) {
          errors.push(`${url}: 未解析出任何可用发行版`);
          continue;
        }
        const nextStable = newer(stable, latestStable);
        const nextPreview = newer(preview, latestPreview);
        if (!used || nextStable !== stable || nextPreview !== preview) used = url;
        stable = nextStable;
        preview = nextPreview;
        if (stable && (!includePreview || (preview && compareSemver(preview.version, stable.version) > 0))) break;
        // A current live catalog can explicitly report that no preview is
        // available. An empty static placeholder makes no such claim.
        if (stable && !payload.channels && payload.preview?.available === false && !payload.stale) break;
      } catch (err) {
        const msg = err && err.message ? err.message : String(err);
        errors.push(`${url}: ${msg}`);
      }
    }

    if (stable || preview) {
      cachedFetch = { at: nowFn(), source: used, latestStable: stable, latestPreview: preview,
        previewChecked: includePreview || Boolean(preview && (!stable || compareSemver(preview.version, stable.version) > 0)) };
      return { ok: true, cached: false, source: used, latestStable: stable, latestPreview: preview, errors };
    }
    return {
      ok: false,
      cached: Boolean(cachedFetch),
      source: cachedFetch ? cachedFetch.source : null,
      latestStable: cachedFetch ? cachedFetch.latestStable : null,
      latestPreview: cachedFetch ? cachedFetch.latestPreview : null,
      errors,
    };
  }

  async function checkForUpdates({ force = false, channelOverride, enablePreviewOverride } = {}) {
    const storedPrefs = getPrefs();
    const effectivePatch = {};
    if (typeof enablePreviewOverride === 'boolean') {
      effectivePatch.enablePreviewUpdates = enablePreviewOverride;
    } else if (channelOverride === 'preview' || channelOverride === 'stable') {
      effectivePatch.channel = channelOverride;
    }
    const effectivePrefs = Object.keys(effectivePatch).length > 0
      ? normalizeUpdatePrefs(effectivePatch, storedPrefs)
      : storedPrefs;

    const checkedAt = new Date(nowFn()).toISOString();
    const upstream = await fetchUpstreamReleases({ force, includePreview: effectivePrefs.enablePreviewUpdates });

    // 更新 lastCheckedAt（仅当网络拉取成功或显式检查时尽力写盘，不阻断返回）
    if (upstream.ok) {
      try {
        saveUpdatePrefsAtomic(prefsPath, { ...getPrefs(), lastCheckedAt: checkedAt });
      } catch { /* ignore persistence failure during check */ }
    }

    const evalRes = evaluateDualChannelUpdate({
      currentVersion: getCurrentVersion(),
      prefs: effectivePrefs,
      latestStable: upstream.latestStable,
      latestPreview: upstream.latestPreview,
    });

    const result = {
      ok: upstream.ok,
      ...evalRes,
      source: upstream.source,
      cached: upstream.cached,
      checkedAt,
      error: upstream.ok ? null : (upstream.errors.join('；') || '所有更新源均不可达'),
    };
    lastEvaluation = result;
    return result;
  }

  function getLastEvaluation() {
    return lastEvaluation;
  }

  function clearCache() {
    cachedFetch = null;
  }

  return {
    prefsPath,
    getCurrentVersion,
    getPrefs,
    updatePrefs,
    dismissVersion,
    checkForUpdates,
    getLastEvaluation,
    clearCache,
  };
}

// ── 6 · HTTP 路由工厂 createUpdateRouter(deps) ───────────────────────────

function sendJson(res, status, value, isHead = false) {
  if (!res || res.writableEnded) return;
  const payload = JSON.stringify(value);
  res.writeHead(status, {
    'Content-Type': 'application/json; charset=utf-8',
    'Cache-Control': 'no-store',
    'X-Content-Type-Options': 'nosniff',
    'Content-Length': Buffer.byteLength(payload),
  });
  res.end(isHead ? undefined : payload);
}

function defaultIsLoopback(req) {
  const ip = String(req?.socket?.remoteAddress || '').toLowerCase();
  return !ip || ip === '::1' || ip === 'localhost' || ip.startsWith('127.') || ip === '::ffff:127.0.0.1';
}

async function readJsonBody(req, maxBytes = 16384) {
  if (req && req._parsedBody && typeof req._parsedBody === 'object') {
    return req._parsedBody;
  }
  const chunks = [];
  let total = 0;
  for await (const chunk of req) {
    total += chunk.length;
    if (total > maxBytes) {
      throw Object.assign(new Error('请求体超出限制'), { statusCode: 413, code: 'PAYLOAD_TOO_LARGE' });
    }
    chunks.push(chunk);
  }
  if (total === 0) return {};
  try {
    const parsed = JSON.parse(Buffer.concat(chunks).toString('utf8'));
    if (!parsed || typeof parsed !== 'object' || Array.isArray(parsed)) {
      throw new Error('JSON 顶层必须是对象');
    }
    return parsed;
  } catch (err) {
    throw Object.assign(new Error('请求体不是合法 JSON 对象: ' + (err?.message || err)), {
      statusCode: 400,
      code: 'INVALID_JSON',
    });
  }
}

export function isDualChannelUpdatePath(pathname) {
  const normalized = String(pathname || '').split('?')[0].replace(/\/+$/, '') || '/';
  return UPDATE_API_PATHS.has(normalized);
}

/**
 * 创建可独立挂载到 AgentSoul Web Server 的双轨更新 HTTP 路由处理器。
 *
 * 用法：
 *   const updateRouter = createUpdateRouter({ dataDir, currentVersion });
 *   if (await updateRouter(req, res, url)) return;
 */
export function createUpdateRouter(deps = {}) {
  const updater = deps.updater || createDualChannelUpdater(deps);
  const ownsUpdater = !deps.updater;
  const isLoopback = typeof deps.isLoopbackReq === 'function' ? deps.isLoopbackReq : defaultIsLoopback;
  const checkAuth = typeof deps.checkAuth === 'function' ? deps.checkAuth : null;
  const onChannelChange = ownsUpdater ? null : (typeof deps.onChannelChange === 'function' ? deps.onChannelChange : null);
  const sharedConfig = ownsUpdater ? null : ((deps.config && typeof deps.config === 'object') ? deps.config : null);

  async function handleUpdateRoute(req, res, urlOrPath) {
    const url = urlOrPath instanceof URL
      ? urlOrPath
      : new URL(req?.url || urlOrPath || '/', 'http://127.0.0.1');
    const pathname = url.pathname.replace(/\/+$/, '') || '/';
    if (!UPDATE_API_PATHS.has(pathname)) return false;

    const method = String(req?.method || 'GET').toUpperCase();
    const isGetOrHead = method === 'GET' || method === 'HEAD';
    const isHead = method === 'HEAD';

    // 写操作仅允许本机回环（并支持可选鉴权钩子）
    if (!isGetOrHead) {
      if (!isLoopback(req)) {
        sendJson(res, 403, { ok: false, code: 'LOOPBACK_ONLY', error: '只接受本机操作' });
        return true;
      }
      if (checkAuth && !checkAuth(req, url)) {
        sendJson(res, 401, { ok: false, code: 'UNAUTHORIZED', error: '未通过身份校验' });
        return true;
      }
    }

    try {
      // 1. GET/POST /api/update/prefs
      if (pathname === '/api/update/prefs') {
        if (isGetOrHead) {
          const prefs = updater.getPrefs();
          sendJson(res, 200, {
            ok: true,
            currentVersion: updater.getCurrentVersion(),
            activeChannel: prefs.channel,
            prefs,
          }, isHead);
          return true;
        }
        if (method === 'POST') {
          const body = await readJsonBody(req);
          const patch = {};

          if (Object.prototype.hasOwnProperty.call(body, 'enablePreviewUpdates')) {
            if (typeof body.enablePreviewUpdates !== 'boolean') {
              sendJson(res, 400, { ok: false, code: 'INVALID_FIELD', error: 'enablePreviewUpdates 必须是布尔值' });
              return true;
            }
            patch.enablePreviewUpdates = body.enablePreviewUpdates;
          }
          if (Object.prototype.hasOwnProperty.call(body, 'channel')) {
            const ch = String(body.channel || '').trim().toLowerCase();
            if (ch !== 'stable' && ch !== 'preview') {
              sendJson(res, 400, { ok: false, code: 'INVALID_FIELD', error: 'channel 只能是 stable 或 preview' });
              return true;
            }
            patch.channel = ch;
          }
          if (Object.prototype.hasOwnProperty.call(body, 'autoCheckOnStartup')) {
            if (typeof body.autoCheckOnStartup !== 'boolean') {
              sendJson(res, 400, { ok: false, code: 'INVALID_FIELD', error: 'autoCheckOnStartup 必须是布尔值' });
              return true;
            }
            patch.autoCheckOnStartup = body.autoCheckOnStartup;
          }
          if (Object.prototype.hasOwnProperty.call(body, 'dismissedVersion')) {
            if (body.dismissedVersion !== null && typeof body.dismissedVersion !== 'string') {
              sendJson(res, 400, { ok: false, code: 'INVALID_FIELD', error: 'dismissedVersion 必须是字符串或 null' });
              return true;
            }
            patch.dismissedVersion = body.dismissedVersion;
          }

          const prefs = updater.updatePrefs(patch);
          if (Object.prototype.hasOwnProperty.call(patch, 'channel') || Object.prototype.hasOwnProperty.call(patch, 'enablePreviewUpdates')) {
            if (sharedConfig) {
              if (!sharedConfig.update || typeof sharedConfig.update !== 'object') sharedConfig.update = {};
              sharedConfig.update.channel = prefs.channel;
            }
            if (onChannelChange) {
              try { onChannelChange(prefs.channel, prefs); } catch { /* ignore sync callback error */ }
            }
          }
          sendJson(res, 200, {
            ok: true,
            currentVersion: updater.getCurrentVersion(),
            activeChannel: prefs.channel,
            prefs,
          });
          return true;
        }
        sendJson(res, 405, { ok: false, error: '仅支持 GET 或 POST' });
        return true;
      }

      // 2. GET /api/update/check
      if (pathname === '/api/update/check') {
        if (!isGetOrHead) {
          sendJson(res, 405, { ok: false, error: '仅支持 GET' });
          return true;
        }
        const forceParam = url.searchParams.get('force');
        const force = forceParam === '1' || forceParam === 'true';

        const chParam = (url.searchParams.get('channel') || url.searchParams.get('updateChannel') || '').trim().toLowerCase();
        const channelOverride = chParam === 'stable' || chParam === 'preview' ? chParam : undefined;

        const incParam = url.searchParams.get('includePreview');
        const enablePreviewOverride = incParam === '1' || incParam === 'true'
          ? true
          : (incParam === '0' || incParam === 'false' ? false : undefined);

        const result = await updater.checkForUpdates({
          force,
          channelOverride,
          enablePreviewOverride,
        });
        sendJson(res, 200, result, isHead);
        return true;
      }

      // 3. POST /api/update/dismiss
      if (pathname === '/api/update/dismiss') {
        if (method !== 'POST') {
          sendJson(res, 405, { ok: false, error: '仅支持 POST' });
          return true;
        }
        const body = await readJsonBody(req);
        if (body.clear === true || body.version === null) {
          const prefs = updater.dismissVersion(null);
          sendJson(res, 200, { ok: true, dismissedVersion: null, prefs });
          return true;
        }
        const targetVer = typeof body.version === 'string' && body.version.trim()
          ? body.version.trim()
          : (updater.getLastEvaluation()?.recommendedRelease?.version || '');
        if (!targetVer) {
          sendJson(res, 400, { ok: false, code: 'MISSING_VERSION', error: '请提供要忽略的 version，或先检查更新' });
          return true;
        }
        const prefs = updater.dismissVersion(targetVer);
        sendJson(res, 200, {
          ok: true,
          dismissedVersion: prefs.dismissedVersion,
          prefs,
        });
        return true;
      }
    } catch (err) {
      const status = Number.isInteger(err?.statusCode) ? err.statusCode : 500;
      sendJson(res, status, {
        ok: false,
        code: err?.code || 'INTERNAL_ERROR',
        error: String(err?.message || err),
      });
      return true;
    }

    return false;
  }

  handleUpdateRoute.handle = handleUpdateRoute;
  handleUpdateRoute.isUpdatePath = isDualChannelUpdatePath;
  handleUpdateRoute.updater = updater;
  return handleUpdateRoute;
}
