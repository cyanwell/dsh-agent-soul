/**
 * Drop-in Sensor #3: Foreground Steam Store Browse (No Game Running) (`steam_store_browse`).
 *
 * Detects when the user keeps the Steam client in the foreground (>= 300s, e.g. browsing store,
 * wishlist, discounts, or library) while NO actual game executable is running.
 * Emits `appCategory: "browser_general"` (NOT `"game"`) so it never collides with fullscreen-game DND.
 */

import { execFile } from 'node:child_process';

const STEAM_UI_RE = /^(steam|steamwebhelper)$/i;
const KNOWN_GAME_PROC_RE = /^(eldenring|genshinimpact|starrail|zenlesszonezero|dota2|cs2|valorant|league of legends|minecraft|palworld|blackmyth|b1-win64-shipping|wutheringwaves|naraka|apex|cyberpunk2077|bg3|bg3_dx11|ffxiv_dx11|ff7remake|ff7rebirth|helldivers2|monsterhunter|mhwilds|phantomblade|pbzero|dawnofwar|dow4|granblue_fantasy_relink|gbfr|sekiro|armoredcore6|witcher3|rdr2|gta5|stardew valley|hades|hades2|hollow_knight|silksong|expedition33)/i;

const MIN_DWELL_SEC = 300;
const REEMIT_COOLDOWN_MS = 20 * 60 * 1000;
const GAME_CHECK_CACHE_MS = 20_000;

export const meta = {
  sensorKey: 'steam_store_browse',
  label: 'Steam 商店空逛探针（前台开 Steam 且未运行游戏）',
  domain: 'life',
  privacyNote: '仅检测前台为 Steam 窗口且当前未启动游戏进程，区别于全屏打游戏勿扰场景',
  supportedTriggerKinds: ['sensor:steam_store_browse'],
  supportedTags: ['steam_store', 'no_game_running', 'life_companion'],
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

function checkAnyGameProcessRunning() {
  if (process.platform !== 'win32') return Promise.resolve(false);
  return new Promise((resolve) => {
    try {
      execFile(
        'powershell.exe',
        [
          '-NoProfile',
          '-NonInteractive',
          '-Command',
          'Get-Process | ForEach-Object { $p = $_.ProcessName; $path = ""; try { $path = $_.Path } catch {}; "$p|$path" }',
        ],
        { timeout: 3500, windowsHide: true, maxBuffer: 512 * 1024 },
        (err, stdout) => {
          if (err || !stdout) return resolve(false);
          const lines = String(stdout).split(/\r?\n/);
          for (const line of lines) {
            const [pname = '', ppath = ''] = line.split('|');
            const name = pname.trim().toLowerCase();
            const lowPath = ppath.trim().toLowerCase();
            if (!name || STEAM_UI_RE.test(name)) continue;
            if (KNOWN_GAME_PROC_RE.test(name)) return resolve(true);
            if (lowPath.includes('\\steamapps\\common\\') && !lowPath.includes('redist')) {
              return resolve(true);
            }
          }
          resolve(false);
        }
      );
    } catch {
      resolve(false);
    }
  });
}

export async function probe({ runningProcs = new Set(), installedApps = new Set() }) {
  const hasSteam =
    runningProcs.has('steam') ||
    runningProcs.has('steamwebhelper') ||
    [...installedApps].some((x) => x.includes('steam'));
  return {
    available: Boolean(hasSteam),
    liveSample: hasSteam
      ? `检测到 Steam 环境（运行中=${runningProcs.has('steam') || runningProcs.has('steamwebhelper') ? '是' : '否'}，已与全屏游戏勿扰隔离）`
      : '未检测到 Steam 客户端',
  };
}

let steamEnteredAtMs = 0;
let lastEmitMs = 0;
let lastGameCheckMs = 0;
let cachedGameRunning = false;

export async function onDesktopSample(sample, ctx) {
  const proc = String(sample?.processName || '').trim().toLowerCase().replace(/\.exe$/i, '');
  const now = Number(sample?.ts) || Date.now();
  const idleSec = Math.max(0, Number(sample?.idleSec) || 0);

  if (!STEAM_UI_RE.test(proc) || idleSec >= 300) {
    steamEnteredAtMs = 0;
    return;
  }

  if (!steamEnteredAtMs) {
    steamEnteredAtMs = now;
    return;
  }

  const dwellSec = Math.round((now - steamEnteredAtMs) / 1000);
  if (dwellSec < MIN_DWELL_SEC) return;
  if (now - lastEmitMs < REEMIT_COOLDOWN_MS) return;

  if (now - lastGameCheckMs >= GAME_CHECK_CACHE_MS) {
    cachedGameRunning = await checkAnyGameProcessRunning();
    lastGameCheckMs = now;
  }
  if (cachedGameRunning) return;

  lastEmitMs = now;
  ctx.emit({
    triggerKind: 'sensor:steam_store_browse',
    appName: 'steam',
    appCategory: 'browser_general',
    domain: 'life',
    signalTags: ['steam_store', 'no_game_running', 'life_companion'],
    rhythm: 'scrolling_review',
    dwellSec,
    timeBucket: computeTimeBucket(new Date(now)),
    untrustedTitle: String(sample?.title || 'Steam Store'),
    nowMs: now,
  });
}
