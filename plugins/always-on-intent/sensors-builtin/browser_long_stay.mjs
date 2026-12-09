/**
 * Drop-in Sensor #2: Browser Long-Stay Specialized for Bilibili & GitHub (`browser_long_stay`).
 *
 * Piggybacks on the single foreground window probe via `onDesktopSample(sample, ctx)` (zero extra OS polling):
 * - B站 (bilibili / 哔哩哔哩) dwell >= 600s  -> `sensor:browser_bilibili_long` (video / life)
 * - GitHub (github.com / PR / Issue) dwell >= 600s -> `sensor:browser_github_long` (browser_docs / task)
 * - Other sites dwell >= 900s -> `sensor:browser_general_long` (browser_general / mixed)
 */

const BROWSER_RE = /^(msedge|chrome|firefox|brave|arc|vivaldi|opera|zen|waterfox)$/i;
const BILIBILI_RE = /(bilibili|哔哩哔哩|b站|_哔哩哔哩_)/i;
const GITHUB_RE = /(github\.com|\bgithub\b|pull request|issues ·|commit ·|releases ·)/i;

const BILIBILI_MIN_DWELL_SEC = 600;
const GITHUB_MIN_DWELL_SEC = 600;
const GENERAL_MIN_DWELL_SEC = 900;
const REEMIT_COOLDOWN_MS = 15 * 60 * 1000;

export const meta = {
  sensorKey: 'browser_long_stay',
  label: '浏览器长停留特化探针（B站 vs GitHub）',
  domain: 'mixed',
  privacyNote: '仅依据当前浏览器进程与窗口标题关键词区分 B站（休闲）与 GitHub（研发）长停留，不保存浏览历史',
  supportedTriggerKinds: [
    'sensor:browser_bilibili_long',
    'sensor:browser_github_long',
    'sensor:browser_general_long',
  ],
  supportedTags: ['bilibili_long', 'github_research', 'browser_long_stay', 'leisure_media', 'dev_work', 'life_companion'],
  enabledByDefault: true,
};

function computeTimeBucket(d = new Date()) {
  const h = d.getHours();
  if (h < 6) return 'late_night';
  if (h < 12) return 'morning';
  if (h < 14) return 'noon';
  if (h < 18) return 'afternoon';
  if (h < 23) return 'evening';
  return 'late_night';
}

function classifyBrowserSite(title) {
  const t = String(title || '');
  if (BILIBILI_RE.test(t)) return 'bilibili';
  if (GITHUB_RE.test(t)) return 'github';
  return 'general';
}

export async function probe({ runningProcs = new Set() }) {
  const browsers = [...runningProcs].filter((p) => BROWSER_RE.test(p));
  return {
    available: true,
    liveSample: browsers.length
      ? `检测到运行中浏览器：${browsers.join(', ')}（已启用 B站 / GitHub 特化分流）`
      : '浏览器监控就绪（支持 Edge / Chrome / Firefox 等，B站与 GitHub 特化分流）',
  };
}

let activeSite = null;
let siteEnteredAtMs = 0;
const lastEmitBySite = new Map();

export function onDesktopSample(sample, ctx) {
  const proc = String(sample?.processName || '').trim().toLowerCase().replace(/\.exe$/i, '');
  const now = Number(sample?.ts) || Date.now();
  const idleSec = Math.max(0, Number(sample?.idleSec) || 0);

  if (!BROWSER_RE.test(proc) || idleSec >= 300) {
    activeSite = null;
    siteEnteredAtMs = 0;
    return;
  }

  const site = classifyBrowserSite(sample?.title || '');
  if (site !== activeSite) {
    activeSite = site;
    siteEnteredAtMs = now;
    return;
  }

  const dwellSec = Math.round((now - siteEnteredAtMs) / 1000);
  const lastEmit = lastEmitBySite.get(site) || 0;
  if (now - lastEmit < REEMIT_COOLDOWN_MS) return;

  if (site === 'bilibili' && dwellSec >= BILIBILI_MIN_DWELL_SEC) {
    lastEmitBySite.set(site, now);
    ctx.emit({
      triggerKind: 'sensor:browser_bilibili_long',
      appName: proc,
      appCategory: 'video',
      domain: 'life',
      signalTags: ['bilibili_long', 'leisure_media', 'life_companion'],
      rhythm: 'steady',
      dwellSec,
      timeBucket: computeTimeBucket(new Date(now)),
      untrustedTitle: String(sample?.title || 'Bilibili'),
      nowMs: now,
    });
  } else if (site === 'github' && dwellSec >= GITHUB_MIN_DWELL_SEC) {
    lastEmitBySite.set(site, now);
    ctx.emit({
      triggerKind: 'sensor:browser_github_long',
      appName: proc,
      appCategory: 'browser_docs',
      domain: 'task',
      signalTags: ['github_research', 'dev_work'],
      rhythm: idleSec >= 20 ? 'paused' : 'scrolling_review',
      dwellSec,
      timeBucket: computeTimeBucket(new Date(now)),
      untrustedTitle: String(sample?.title || 'GitHub'),
      nowMs: now,
    });
  } else if (site === 'general' && dwellSec >= GENERAL_MIN_DWELL_SEC) {
    lastEmitBySite.set(site, now);
    ctx.emit({
      triggerKind: 'sensor:browser_general_long',
      appName: proc,
      appCategory: 'browser_general',
      domain: 'mixed',
      signalTags: ['browser_long_stay'],
      rhythm: 'scrolling_review',
      dwellSec,
      timeBucket: computeTimeBucket(new Date(now)),
      untrustedTitle: String(sample?.title || 'Browser'),
      nowMs: now,
    });
  }
}
