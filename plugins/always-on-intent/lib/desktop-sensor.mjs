/**
 * Low-power Windows foreground window + idle-seconds desktop sensor (v2.4).
 *
 * Security & privacy invariants:
 * - Zero screenshots, zero keystroke logging, zero clipboard reading.
 * - Single hidden PowerShell probe on Windows polling every 5s (`GetForegroundWindow` + `GetLastInputInfo`).
 * - On non-Windows hosts, gracefully idles and accepts manual/external signals via `/desktop-sample` or `/signal`.
 */

import { spawn } from 'node:child_process';

const POLL_MS = 5000;
const SWITCH_WINDOW_MS = 120_000;
const STUCK_DWELL_SEC = 180;
const LEISURE_DWELL_SEC = 300;
const PUBLIC_ERROR_RE = /\b(?:E\d{4}|TS\d{4}|CS\d{4}|ERR_[A-Z0-9_]{3,}|panic|fatal error|exception)\b/i;

const SELF_PROCESS_RE = /^(agentsoulnative|agentsoul|always-on-engine|powershell|pwsh|conhost)$/i;
const IDE_RE = /^(code|cursor|devenv|idea64|clion64|pycharm64|webstorm64|rider64|zed|sublime_text|notepad\+\+|windsurf|antigravity)$/i;
const TERMINAL_RE = /^(windowsterminal|wt|cmd|wezterm-gui|alacritty|mintty|warp)$/i;
const BROWSER_RE = /^(msedge|chrome|firefox|brave|arc|vivaldi|opera|zen|waterfox)$/i;
const GAME_RE = /^(eldenring|genshinimpact|starrail|zenlesszonezero|dota2|cs2|valorant|league of legends|minecraft|palworld|blackmyth|b1-win64-shipping|wutheringwaves|naraka|apex|cyberpunk2077|baldursgate3|bg3|ffxiv|ff7remake|ff7rebirth|helldivers2|monsterhunter|mhwilds|phantomblade|pbzero|dawnofwar|dow4|gbfr)/i;
const STORE_CLIENT_RE = /^(steam|steamwebhelper|epicgameslauncher|eadesktop|gog galaxy)$/i;
const VIDEO_RE = /^(vlc|mpv|potplayermini64|potplayer|bilibili|iina|kodi)$/i;
const MUSIC_RE = /^(cloudmusic|qqmusic|spotify|foobar2000|lx-music|yesplaymusic|musicbee|applemusic|kugou|kwmusic|qishui)$/i;
const CREATIVE_RE = /^(blender|photoshop|illustrator|premiere|afterfx|clipstudiopaint|sai2|krita|figma|aseprite|davinci|resolve|obs64|live2d|cubism)/i;
const FILES_RE = /^(explorer|everything|totalcmd64|dopus|onecommander)$/i;

const DOCS_TITLE_RE = /(docs\.|mdn|stackoverflow|github\.com|gitlab|rust-lang|crates\.io|arxiv|wikipedia|localhost|127\.0\.0\.1|api reference|documentation|error\[e\d{4}\]|ts\d{4}|issue #|pull request)/i;
const VIDEO_TITLE_RE = /(bilibili|哔哩哔哩|youtube|twitch|斗鱼|虎牙|爱奇艺|腾讯视频|优酷|netflix|番剧|直播)/i;
const MUSIC_TITLE_RE = /(网易云音乐|qq音乐|spotify|apple music|soundcloud|酷狗|汽水音乐)/i;

export function classifyAppCategory(processName, title) {
  const proc = String(processName || '').trim().toLowerCase().replace(/\.exe$/i, '');
  const t = String(title || '');
  if (IDE_RE.test(proc)) return 'ide';
  if (TERMINAL_RE.test(proc)) return 'terminal';
  if (GAME_RE.test(proc)) return 'game';
  if (STORE_CLIENT_RE.test(proc)) return 'browser_general';
  if (VIDEO_RE.test(proc)) return 'video';
  if (MUSIC_RE.test(proc)) return 'music';
  if (CREATIVE_RE.test(proc)) return 'creative';
  if (FILES_RE.test(proc)) return 'files';
  if (BROWSER_RE.test(proc)) {
    if (DOCS_TITLE_RE.test(t)) return 'browser_docs';
    if (VIDEO_TITLE_RE.test(t)) return 'video';
    if (MUSIC_TITLE_RE.test(t)) return 'music';
    return 'browser_general';
  }
  return 'other';
}

export function computeTimeBucket(date = new Date()) {
  const h = date.getHours();
  if (h < 6) return 'late_night';
  if (h < 12) return 'morning';
  if (h < 14) return 'noon';
  if (h < 18) return 'afternoon';
  if (h < 23) return 'evening';
  return 'late_night';
}

export function buildWindowsProbeScript(pollMs) {
  return [
    '$OutputEncoding = [System.Text.Encoding]::UTF8',
    '[Console]::OutputEncoding = [System.Text.Encoding]::UTF8',
    'Add-Type @"',
    'using System;',
    'using System.Runtime.InteropServices;',
    'using System.Text;',
    'public static class SoulDesktopProbe {',
    '  [StructLayout(LayoutKind.Sequential)]',
    '  public struct LASTINPUTINFO { public uint cbSize; public uint dwTime; }',
    '  [DllImport("user32.dll")] public static extern IntPtr GetForegroundWindow();',
    '  [DllImport("user32.dll", CharSet=CharSet.Unicode)] public static extern int GetWindowText(IntPtr hWnd, StringBuilder sb, int maxCount);',
    '  [DllImport("user32.dll")] public static extern uint GetWindowThreadProcessId(IntPtr hWnd, out uint pid);',
    '  [DllImport("user32.dll")] public static extern bool GetLastInputInfo(ref LASTINPUTINFO lii);',
    '  public static uint GetFgPid() {',
    '    IntPtr h = GetForegroundWindow();',
    '    if (h == IntPtr.Zero) return 0;',
    '    uint pid = 0;',
    '    GetWindowThreadProcessId(h, out pid);',
    '    return pid;',
    '  }',
    '  public static string GetFgTitle() {',
    '    IntPtr h = GetForegroundWindow();',
    '    if (h == IntPtr.Zero) return "";',
    '    StringBuilder sb = new StringBuilder(256);',
    '    GetWindowText(h, sb, 256);',
    '    return sb.ToString();',
    '  }',
    '  public static int GetIdleSec() {',
    '    LASTINPUTINFO lii = new LASTINPUTINFO();',
    '    lii.cbSize = (uint)Marshal.SizeOf(typeof(LASTINPUTINFO));',
    '    if (!GetLastInputInfo(ref lii)) return 0;',
    '    uint tick = (uint)Environment.TickCount;',
    '    uint diff = unchecked(tick - lii.dwTime);',
    '    return (int)(diff / 1000);',
    '  }',
    '}',
    '"@',
    'while ($true) {',
    '  try {',
    '    $fgPid = [SoulDesktopProbe]::GetFgPid()',
    '    $title = [SoulDesktopProbe]::GetFgTitle()',
    '    $pname = ""',
    '    if ($fgPid -gt 0) { $p = Get-Process -Id $fgPid -ErrorAction SilentlyContinue; if ($p) { $pname = $p.ProcessName } }',
    '    $idle = [SoulDesktopProbe]::GetIdleSec()',
    '    $obj = @{ processName = $pname; title = $title; idleSec = $idle; ts = [DateTimeOffset]::UtcNow.ToUnixTimeMilliseconds() }',
    '    [Console]::Out.WriteLine(($obj | ConvertTo-Json -Compress))',
    '    [Console]::Out.Flush()',
    '  } catch {}',
    `  Start-Sleep -Milliseconds ${Math.max(2000, pollMs)}`,
    '}',
  ].join('\n');
}

export function createDesktopSensor({
  enabled = true,
  pollMs = POLL_MS,
  onSignal = () => {},
  onTypingResumed = () => {},
  onRawSample = () => {},
  log = () => {},
}) {
  let child = null;
  let stopped = false;
  let paused = !enabled;
  let buf = '';
  let degraded = false;
  let lastError = '';

  let currentKey = '';
  let currentCategory = 'other';
  let categoryEnteredAtMs = Date.now();
  const lastEmitByKind = new Map();
  let switchHistory = [];
  let lastSnapshot = null;
  let emptyHwndSamples = 0;

  function emitStructuredSignal(triggerId, triggerKind, rawSample, rhythm, dwellSec) {
    const now = Date.now();
    const lastTs = lastEmitByKind.get(triggerKind) || 0;
    if (now - lastTs < 60_000) return;
    lastEmitByKind.set(triggerKind, now);
    onSignal({
      triggerId,
      triggerKind,
      appName: rawSample.processName || 'unknown',
      appCategory: currentCategory,
      rhythm,
      dwellSec,
      timeBucket: computeTimeBucket(new Date(now)),
      untrustedTitle: String(rawSample.title || '').slice(0, 140),
      nowMs: now,
    });
  }

  function handleSample(sample) {
    if (paused || stopped || !sample || typeof sample !== 'object') return;
    const pname = String(sample.processName || '').trim();
    if (!pname) {
      emptyHwndSamples += 1;
      return;
    }
    emptyHwndSamples = 0;
    if (SELF_PROCESS_RE.test(pname)) return;

    try { onRawSample(sample); } catch {}

    const now = Number(sample.ts) || Date.now();
    const idleSec = Math.max(0, Number(sample.idleSec) || 0);
    const title = String(sample.title || '');
    const cat = classifyAppCategory(pname, title);
    const winKey = `${cat}:${pname.toLowerCase()}`;

    if (winKey !== currentKey) {
      const prevDwellSec = Math.round((now - categoryEnteredAtMs) / 1000);
      if (
        (currentCategory === 'ide' || currentCategory === 'terminal' || currentCategory === 'creative') &&
        prevDwellSec >= 900 &&
        (cat === 'video' || cat === 'music' || cat === 'browser_general')
      ) {
        emitStructuredSignal('trg_sys_session_wrap', 'session_wrap', sample, 'steady', prevDwellSec);
      }
      switchHistory.push({ ts: now, category: cat });
      currentKey = winKey;
      if (cat !== currentCategory) {
        currentCategory = cat;
        categoryEnteredAtMs = now;
      }
    }

    switchHistory = switchHistory.filter((x) => now - x.ts <= SWITCH_WINDOW_MS);
    const switches2m = switchHistory.length;
    const dwellSec = Math.max(0, Math.round((now - categoryEnteredAtMs) / 1000));

    let rhythm = 'steady';
    if (idleSec >= 300) {
      rhythm = 'paused';
    } else if (idleSec <= 2 && switches2m <= 2 && (cat === 'ide' || cat === 'terminal' || cat === 'creative')) {
      rhythm = 'high_input_flow';
    } else if (switches2m >= 4 && idleSec >= 5) {
      rhythm = 'low_input_high_switch';
    } else if (idleSec >= 25 && idleSec < 300) {
      rhythm = 'paused';
    } else if (idleSec <= 10 && (cat === 'browser_docs' || cat === 'browser_general')) {
      rhythm = 'scrolling_review';
    }

    lastSnapshot = {
      appCategory: cat,
      processName: pname.toLowerCase(),
      rhythm,
      dwellSec,
      idleSec,
      switches2m,
      timeBucket: computeTimeBucket(new Date(now)),
      sampledAt: new Date(now).toISOString(),
    };

    if (idleSec <= 3 && (cat === 'ide' || cat === 'terminal' || cat === 'browser_docs' || cat === 'creative')) {
      onTypingResumed({ appCategory: cat, nowMs: now });
    }

    if (idleSec >= 300) return;

    if (
      (cat === 'ide' || cat === 'terminal' || cat === 'browser_docs') &&
      PUBLIC_ERROR_RE.test(title) &&
      dwellSec >= 60 &&
      rhythm !== 'high_input_flow'
    ) {
      emitStructuredSignal('trg_sys_error_dialog', 'error_dialog', sample, rhythm, dwellSec);
      return;
    }

    const ideDocsBounce =
      switchHistory.some((x) => x.category === 'ide') &&
      switchHistory.some((x) => x.category === 'browser_docs');
    if (
      (cat === 'ide' || cat === 'browser_docs' || cat === 'terminal') &&
      dwellSec >= STUCK_DWELL_SEC &&
      (rhythm === 'low_input_high_switch' || rhythm === 'paused' || ideDocsBounce)
    ) {
      emitStructuredSignal(
        'trg_sys_stuck_bounce',
        'stuck_bounce',
        sample,
        ideDocsBounce ? 'low_input_high_switch' : rhythm,
        dwellSec
      );
      return;
    }

    if ((cat === 'video' || cat === 'music' || cat === 'game') && dwellSec >= LEISURE_DWELL_SEC) {
      emitStructuredSignal('trg_sys_leisure_steady', 'leisure_steady', sample, 'steady', dwellSec);
    }
  }

  function startProbe() {
    if (stopped || paused || child || process.platform !== 'win32') return;
    try {
      const script = buildWindowsProbeScript(pollMs);
      const encoded = Buffer.from(script, 'utf16le').toString('base64');
      const proc = spawn(
        'powershell.exe',
        ['-NoProfile', '-NonInteractive', '-WindowStyle', 'Hidden', '-EncodedCommand', encoded],
        { windowsHide: true, stdio: ['ignore', 'pipe', 'pipe'] }
      );
      child = proc;
      // ★ 必须挂 'error'：powershell.exe 拉不起来（ENOENT / EACCES）或管道出错都以 'error' 事件抛出，
      //   没人接就是未捕获异常，直接把 Core 打崩。这里只记日志并标记降级（可继续手工注入样本）。
      const onProbeError = (where) => (e) => {
        degraded = true;
        lastError = `${where}: ${String((e && (e.code || e.message)) || e)}`.slice(0, 240);
        log(`桌面感知探针异常（${lastError}），已降级，可手工注入信号`, 'warn');
        try { proc.kill(); } catch {}
        if (child === proc) {
          child = null;
          buf = '';
        }
      };
      proc.on('error', onProbeError('process'));
      if (proc.stdout) proc.stdout.on('error', onProbeError('stdout'));
      if (proc.stderr) proc.stderr.on('error', onProbeError('stderr'));
      let errLogged = false;
      proc.stderr.on('data', (chunk) => {
        if (errLogged) return;
        const msg = chunk.toString('utf8').replace(/^#<\s*CLIXML\s*/i, '').trim();
        if (msg && !msg.startsWith('<Objs')) {
          errLogged = true;
          log(`桌面探针 stderr：${msg.slice(0, 220)}`, 'warn');
        }
      });
      proc.stdout.on('data', (chunk) => {
        buf += chunk.toString('utf8');
        let nl;
        while ((nl = buf.indexOf('\n')) >= 0) {
          const line = buf.slice(0, nl).trim();
          buf = buf.slice(nl + 1);
          if (!line) continue;
          try { handleSample(JSON.parse(line)); } catch {}
        }
      });
      proc.on('exit', () => { if (child === proc) child = null; });
    } catch (e) {
      degraded = true;
      lastError = `spawn: ${String(e?.message || e)}`.slice(0, 240);
      child = null;
      log(`桌面感知探针启动失败（已优雅降级，可手工注入信号）：${String(e?.message || e)}`, 'warn');
    }
  }

  function stopProbe() {
    if (!child) return;
    try { child.kill(); } catch {}
    child = null;
    buf = '';
  }

  function setPaused(nextPaused) {
    paused = Boolean(nextPaused);
    if (paused) stopProbe();
    else startProbe();
  }

  function dispose() {
    stopped = true;
    stopProbe();
  }

  if (!paused) startProbe();

  return {
    setPaused,
    isPaused: () => paused,
    getSnapshot: () => lastSnapshot,
    getNote: () => {
      if (degraded && !child) {
        return `桌面感知探针已降级（${lastError}）；可通过 /api/p/always-on-intent/desktop-sample 推送样本，重新开启实时感知会再次尝试拉起。`;
      }
      return !lastSnapshot && emptyHwndSamples >= 2
        ? '当前 Core 运行在非交互后台窗口站，无法读取桌面句柄；从本机桌面启动 AgentSoulNative.exe 或 start-core-headless.cmd 后自动恢复前台感知，也可通过 /api/p/always-on-intent/desktop-sample 推送样本。'
        : null;
    },
    getHealth: () => ({ degraded, lastError: lastError || null, running: Boolean(child) }),
    injectSample: handleSample,
    dispose,
  };
}
