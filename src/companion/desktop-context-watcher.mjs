// src/companion/desktop-context-watcher.mjs —— 宿主静默 P3 电脑状态感知与伪随机休闲陪伴引擎
//
// ★ 核心设计（严格遵守以下全部边界）：
//   1. 宿主绝对优先：只在所有宿主会话（Antigravity / DSH / 主会话）完全静默满缓冲期（默认 30s）后接管 P3；
//      任意宿主一开工，P3 立刻交回焦点并冻结伪随机唤醒倒计时，绝不挤占宿主监听；
//   2. 三层叠加快照（让 DeepSeek v4.1f 等纯文本底模一眼看懂混合进程场景）：
//      · 主视焦层：Rust 原生 Win32 采集的脱敏前台窗口（跳过桌宠自身，容忍 <=40s 短暂切窗漂移）；
//      · 听觉伴随层：Windows 原生 GSMTC 媒体会话总线（歌名/歌手/B 站视频/B 站直播间/进度/循环次数）；
//      · 副屏可见层：可选次要非最小化大内容窗口（如主屏画画 + 副屏挂 B 站）；
//   3. 进程稳定度保护：滚动窗检测高频切窗（120s 内真实切换 >=4 次或当前态未稳满 minStableSec），
//      切窗期间直接冻结倒计时，绝不瞎搭话；隐私与纯专注工作态默认绝对静默；
//   4. 伪随机时间间隔唤醒：按安静 / 适中 / 健谈三档做三角分布伪随机抽样，只在稳态下推进倒计时，
//      且附带最近搭话摘要防车轱辘话，保留模型主动静默权，绝不用生硬模板硬弹休闲搭话；
//   5. 内置 B 站纯文本一起看：复用 bili-builtin.mjs，仅在稳定观看同一 B 站投稿视频满阈值且命中唤醒窗口时按需轻查。

import { spawn } from 'node:child_process';
import {
  createBiliCompanionClient,
  parseBiliMediaDescriptor,
} from './bili-builtin.mjs';
import {
  loadCompanionPrefs,
  readCompanionPersona,
  resolveCompanionDataDir,
  resolveCompanionLlmParams,
} from './profile.mjs';
import { parseLlmReminderDecision } from './session-watcher.mjs';

export const DESKTOP_PACE_PRESETS = Object.freeze({
  quiet: { id: 'quiet', label: '安静', minSec: 25 * 60, maxSec: 45 * 60, hint: '25~45 分钟' },
  normal: { id: 'normal', label: '适中', minSec: 12 * 60, maxSec: 28 * 60, hint: '12~28 分钟' },
  chatty: { id: 'chatty', label: '健谈', minSec: 6 * 60, maxSec: 14 * 60, hint: '6~14 分钟' },
});

const BRIEF_DRIFT_GRACE_MS = 40_000; // 回一句聊天/查一下文件 <=40s 不打断主场景稳态
const SWITCH_WINDOW_MS = 120_000;    // 2 分钟内真实切换 >=4 次判定为切窗忙碌态
const SWITCH_BUSY_THRESHOLD = 4;
const AWAY_IDLE_SEC = 300;           // 5 分钟未动键鼠判定为离开电脑（0 Token 切困倦打盹）
const BILI_ENRICH_MIN_STABLE_SEC = 90;
const TICK_MS = 3_000;
const GSMTC_POLL_MS = 4_000;
const LLM_CHATTER_TIMEOUT_MS = 15_000;
const MAX_RECENT_CHATTER = 5;

function clipText(s, max) {
  const t = String(s == null ? '' : s).replace(/\s+/g, ' ').trim();
  if (!t) return '';
  return t.length <= max ? t : t.slice(0, Math.max(1, max - 1)) + '…';
}

export function sampleTriangularSeconds(minSec, maxSec, randFn = Math.random) {
  const lo = Math.max(30, Math.round(Number(minSec) || 720));
  const hi = Math.max(lo + 10, Math.round(Number(maxSec) || 1680));
  const r1 = Math.max(0, Math.min(1, Number(randFn()) || 0));
  const r2 = Math.max(0, Math.min(1, Number(randFn()) || 0));
  const u = (r1 + r2) * 0.5; // 三角分布：自然偏向中段，既不死板也不极端连发
  return Math.round(lo + (hi - lo) * u);
}

function getTimeOfDayLabel(date) {
  const h = date.getHours();
  if (h >= 0 && h < 5) return `深夜 ${String(h).padStart(2, '0')}:${String(date.getMinutes()).padStart(2, '0')}`;
  if (h < 9) return `清晨 ${String(h).padStart(2, '0')}:${String(date.getMinutes()).padStart(2, '0')}`;
  if (h < 12) return `上午 ${String(h).padStart(2, '0')}:${String(date.getMinutes()).padStart(2, '0')}`;
  if (h < 14) return `中午 ${String(h).padStart(2, '0')}:${String(date.getMinutes()).padStart(2, '0')}`;
  if (h < 18) return `下午 ${String(h).padStart(2, '0')}:${String(date.getMinutes()).padStart(2, '0')}`;
  if (h < 23) return `晚上 ${String(h).padStart(2, '0')}:${String(date.getMinutes()).padStart(2, '0')}`;
  return `深夜 ${String(h).padStart(2, '0')}:${String(date.getMinutes()).padStart(2, '0')}`;
}

function buildWindowKey(w) {
  if (!w || !w.category) return 'none';
  if (w.category === 'game') return `game:${w.safeTitle || w.processName || w.appLabel}`;
  if (w.category === 'video' || w.category === 'music') {
    return `${w.category}:${w.platform || w.processName}`;
  }
  return `${w.category}:${w.processName || w.appLabel}`;
}

function isBrowserAppId(app) {
  const s = String(app || '').trim().toLowerCase();
  return /chrome|msedge|\bedge\b|firefox|brave|opera|vivaldi|\barc\b|360chrome|qqbrowser|quark|waterfox|\bzen\b/.test(s);
}

function isDedicatedMusicAppId(app) {
  const s = String(app || '').trim().toLowerCase();
  return /cloudmusic|qqmusic|spotify|kugou|kwmusic|foobar|applemusic|itunes|yesplay|lx-music|musicbee|aimp|tidal|qishui|soda/.test(s);
}

function normHintKey(s) {
  return String(s || '')
    .toLowerCase()
    .replace(/[\s\p{P}\p{S}]+/gu, '');
}

function matchWindowMediaHint(cleanTitle, hintMap) {
  const key = normHintKey(cleanTitle);
  if (!key || key.length < 3 || !hintMap || !hintMap.size) return null;
  for (const hint of hintMap.values()) {
    if (!hint || !hint.normTitle) continue;
    if (
      hint.normTitle === key ||
      hint.normTitle.includes(key) ||
      key.includes(hint.normTitle)
    ) {
      return hint;
    }
  }
  return null;
}

function normalizeMediaSession(raw, hintMap = null) {
  if (!raw || typeof raw !== 'object') return null;
  const title = clipText(raw.title || '', 110);
  const artist = clipText(raw.artist || '', 60);
  const albumTitle = clipText(raw.albumTitle || '', 60);
  const app = clipText(raw.app || '', 64);
  const status = String(raw.status || '').trim();
  const type = String(raw.type || '').trim();
  const positionSec = Math.max(0, Math.round(Number(raw.positionSec) || 0));
  const durationSec = Math.max(0, Math.round(Number(raw.durationSec) || 0));
  if (!title && !artist) return null;

  const bili = parseBiliMediaDescriptor(title, artist);
  let kind = 'media';
  let platform = 'system';
  let cleanTitle = title;
  let author = artist;
  let bvid = bili.bvid || '';
  let mayBeBilibili = false;

  if (bili.kind === 'bilibili_live') {
    kind = 'bilibili_live';
    platform = 'bilibili';
    cleanTitle = bili.cleanTitle;
    author = bili.author;
  } else if (bili.kind === 'bilibili_video') {
    kind = 'bilibili_video';
    platform = 'bilibili';
    cleanTitle = bili.cleanTitle;
    author = bili.author;
  } else {
    const appLower = app.toLowerCase();
    const titleLower = title.toLowerCase();
    const albumLower = albumTitle.toLowerCase();
    const fromBrowser = isBrowserAppId(appLower);
    const fromMusicApp = isDedicatedMusicAppId(appLower);
    const winHint = fromBrowser ? matchWindowMediaHint(title, hintMap) : null;

    if (fromMusicApp) {
      kind = 'music';
      platform = appLower.includes('cloudmusic')
        ? 'netease'
        : appLower.includes('qqmusic')
          ? 'qqmusic'
          : appLower.includes('spotify')
            ? 'spotify'
            : 'music';
    } else if (winHint && (winHint.kind === 'bilibili_live' || winHint.kind === 'bilibili_video')) {
      // 交叉印证成功：Chrome/Edge 把 _哔哩哔哩_bilibili 后缀剥掉了，靠后台/历史窗口线索精准还原！
      kind = winHint.kind;
      platform = 'bilibili';
      cleanTitle = winHint.cleanTitle || title;
      author = author || winHint.author || '';
      bvid = bvid || winHint.bvid || '';
    } else if (winHint && winHint.kind === 'music') {
      kind = 'music';
      platform = winHint.platform || 'web_music';
    } else if (winHint && winHint.kind === 'video') {
      kind = 'video';
      platform = winHint.platform || 'web_video';
    } else if (
      /网易云音乐|qq音乐|spotify|apple music|soundcloud|酷狗音乐|汽水音乐/.test(titleLower) ||
      /网易云音乐|qq音乐|spotify/.test(albumLower)
    ) {
      kind = 'music';
      platform = 'web_music';
    } else if (titleLower.includes('youtube')) {
      kind = 'video';
      platform = 'youtube';
    } else if (fromBrowser) {
      // ★ Chromium 对网页所有 <video>/<audio> 一律乱报 PlaybackType="Music"，绝不能盲信！
      // 只有带歌手/专辑元信息且时长在典型单曲区间（40s~450s）才判为网页听歌，其余均判为网页视频
      const looksLikeWebSong =
        Boolean(artist || albumTitle) &&
        durationSec >= 40 &&
        durationSec <= 450 &&
        !/演示|攻略|教程|实况|解说|测评|流程|直播|番剧|第\d+[集话期]|pvp|vs\b/i.test(title);
      if (looksLikeWebSong) {
        kind = 'music';
        platform = 'web_music';
      } else {
        kind = 'video';
        platform = 'web_video';
        // 浏览器中文长视频未带后缀时，允许按需走内置 B 站高匹配度查询（严格匹配分 >=46，非 B 站视频自动跳过）
        if (/[\u4e00-\u9fff]/.test(title) && durationSec >= 30) {
          mayBeBilibili = true;
        }
      }
    } else if (type.toLowerCase() === 'video') {
      kind = 'video';
      platform = 'video';
    } else if (type.toLowerCase() === 'music') {
      kind = 'music';
      platform = 'music';
    } else {
      kind = 'video';
      platform = 'system';
    }
  }

  return {
    app,
    status, // Playing | Paused | Stopped
    playing: status.toLowerCase() === 'playing',
    kind,   // bilibili_live | bilibili_video | music | video | media
    platform,
    title: cleanTitle,
    rawTitle: title,
    author,
    bvid,
    mayBeBilibili,
    positionSec,
    durationSec,
    mediaKey: `${kind}:${cleanTitle}:${author}`.toLowerCase(),
  };
}

/**
 * Windows 常驻无黑框 GSMTC 媒体伴随探针（仅在 Windows + 开启桌面感知时懒启动，单实例低开销）。
 */
function createWindowsGsmtcProbe({ onSessions, pollMs = GSMTC_POLL_MS } = {}) {
  let child = null;
  let stopped = false;
  let buf = '';

  const psScript = [
    '$OutputEncoding = [System.Text.Encoding]::UTF8',
    '[Console]::OutputEncoding = [System.Text.Encoding]::UTF8',
    'Add-Type -AssemblyName System.Runtime.WindowsRuntime',
    '$asTaskGeneric = ([System.WindowsRuntimeSystemExtensions].GetMethods() | Where-Object { $_.Name -eq \'AsTask\' -and $_.GetParameters().Count -eq 1 -and $_.GetParameters()[0].ParameterType.Name -eq \'IAsyncOperation`1\' })[0]',
    'function AwaitWinRt($WinRtTask, $ResultType) {',
    '  if ($null -eq $WinRtTask -or $null -eq $asTaskGeneric) { return $null }',
    '  $asTask = $asTaskGeneric.MakeGenericMethod($ResultType)',
    '  $netTask = $asTask.Invoke($null, @($WinRtTask))',
    '  if (-not $netTask.Wait(1800)) { return $null }',
    '  return $netTask.Result',
    '}',
    '[Windows.Media.Control.GlobalSystemMediaTransportControlsSessionManager, Windows.Media.Control, ContentType=WindowsRuntime] | Out-Null',
    '$mgr = AwaitWinRt ([Windows.Media.Control.GlobalSystemMediaTransportControlsSessionManager]::RequestAsync()) ([Windows.Media.Control.GlobalSystemMediaTransportControlsSessionManager])',
    'if ($null -eq $mgr) { exit 0 }',
    'while ($true) {',
    '  try {',
    '    $list = @()',
    '    foreach ($s in $mgr.GetSessions()) {',
    '      try {',
    '        $pb = $s.GetPlaybackInfo()',
    '        $mp = AwaitWinRt ($s.TryGetMediaPropertiesAsync()) ([Windows.Media.Control.GlobalSystemMediaTransportControlsSessionMediaProperties])',
    '        $tl = $s.GetTimelineProperties()',
    '        $list += [ordered]@{',
    '          app = [string]$s.SourceAppUserModelId',
    '          status = [string]$pb.PlaybackStatus',
    '          type = [string]$pb.PlaybackType',
    '          title = if ($mp) { [string]$mp.Title } else { \'\' }',
    '          artist = if ($mp) { [string]$mp.Artist } else { \'\' }',
    '          albumTitle = if ($mp) { [string]$mp.AlbumTitle } else { \'\' }',
    '          positionSec = if ($tl) { [int]$tl.Position.TotalSeconds } else { 0 }',
    '          durationSec = if ($tl) { [int]$tl.EndTime.TotalSeconds } else { 0 }',
    '        }',
    '      } catch {}',
    '    }',
    '    if ($list.Count -eq 0) {',
    '      [Console]::Out.WriteLine(\'[]\')',
    '    } else {',
    '      $json = ConvertTo-Json -InputObject @($list) -Compress -Depth 3',
    '      if ($list.Count -eq 1 -and -not $json.StartsWith(\'[\')) { $json = \'[\' + $json + \']\' }',
    '      [Console]::Out.WriteLine($json)',
    '    }',
    '    [Console]::Out.Flush()',
    '  } catch {}',
    `  Start-Sleep -Milliseconds ${Math.max(2000, Math.round(pollMs))}`,
    '}',
  ].join('\n');

  function start() {
    if (stopped || child || process.platform !== 'win32') return;
    try {
      const encoded = Buffer.from(psScript, 'utf16le').toString('base64');
      child = spawn(
        'powershell.exe',
        ['-NoProfile', '-NonInteractive', '-WindowStyle', 'Hidden', '-EncodedCommand', encoded],
        { windowsHide: true, stdio: ['ignore', 'pipe', 'ignore'] },
      );
      child.stdout.setEncoding('utf8');
      child.stdout.on('data', (chunk) => {
        buf += chunk;
        let idx;
        while ((idx = buf.indexOf('\n')) >= 0) {
          const line = buf.slice(0, idx).trim();
          buf = buf.slice(idx + 1);
          if (!line) continue;
          try {
            const parsed = JSON.parse(line);
            const arr = Array.isArray(parsed) ? parsed : (parsed ? [parsed] : []);
            if (typeof onSessions === 'function') onSessions(arr);
          } catch {}
        }
      });
      child.on('exit', () => {
        child = null;
      });
      child.on('error', () => {
        child = null;
      });
    } catch {
      child = null;
    }
  }

  function stop() {
    stopped = true;
    if (child) {
      try { child.kill(); } catch {}
      child = null;
    }
  }

  return { start, stop, isRunning: () => Boolean(child) };
}

export function createDesktopContextWatcher({
  config = {},
  llm = null,
  watcher = null,
  biliClient = null,
  nowFn = () => Date.now(),
  randFn = Math.random,
  decideWithLlm = null,
  enableSystemMediaProbe = process.platform === 'win32',
  tickMs = TICK_MS,
} = {}) {
  let cfgRef = config;
  let llmRef = llm;
  let watcherRef = watcher;
  let bili = biliClient || createBiliCompanionClient({
    dataDir: resolveCompanionDataDir(cfgRef),
    nowFn,
  });

  // 最新原始采集态
  let rawSample = null;        // 来自 Rust 的三层 Win32 快照
  let lastReportAt = 0;
  let rawMediaList = [];       // 最近一帧原始 GSMTC 列表（窗口线索更新后可实时重归一化）
  let mediaSessions = [];      // 归一化后的播放列表
  let lastMediaAt = 0;
  const knownMediaHints = new Map(); // normTitle -> { normTitle, kind, platform, cleanTitle, author, bvid, at }

  // 主视焦稳态与防短暂漂移状态机
  let committedPrimary = null; // DesktopWindowBrief
  let committedKey = 'none';
  let committedSince = 0;
  let pendingPrimary = null;
  let pendingKey = 'none';
  let pendingSince = 0;
  let switchTimestamps = [];   // 仅记录真实主应用切换时间戳

  // 活跃音频伴随追踪（含单曲循环次数与持续时长）
  let activeAudio = null;
  let activeAudioSince = 0;
  let activeAudioRepeatCount = 1;
  let activeAudioLastPos = 0;

  // 在线 / 久离打盹追踪
  let presence = 'active';     // 'active' | 'away'
  let awaySince = 0;
  let returnedNoticeUntil = 0;

  // 伪随机唤醒调度状态
  let accumulatedStableSec = 0;
  let nextWakeTargetSec = 0;
  let lastTickAt = 0;
  let lastChatterAt = 0;
  let chatterInFlight = false;
  let lastBiliBrief = null;    // { key, brief, at }
  const recentChatter = [];    // [{ ts, sceneKey, text }]

  let stats = {
    reportsReceived: 0,
    mediaTicks: 0,
    chatterCalls: 0,
    chatterSpoken: 0,
    chatterSilent: 0,
    biliEnrichHits: 0,
  };

  let tickTimer = null;
  let mediaProbe = null;
  let disposed = false;

  function getDesktopPrefs() {
    const prefs = loadCompanionPrefs(cfgRef);
    const watch = prefs.watch || {};
    const desktop = watch.desktop || {};
    const paceKey = DESKTOP_PACE_PRESETS[desktop.pace] ? desktop.pace : 'normal';
    return {
      watchEnabled: watch.enabled !== false,
      enabled: desktop.enabled !== false,
      chatterEnabled: desktop.chatterEnabled !== false,
      pace: paceKey,
      pacePreset: DESKTOP_PACE_PRESETS[paceKey],
      biliEnrich: desktop.biliEnrich !== false,
      mediaProbe: desktop.mediaProbe !== false,
      hostIdleGraceSec: Math.max(5, Math.min(300, Number(desktop.hostIdleGraceSec) || 30)),
      minStableSec: Math.max(15, Math.min(900, Number(desktop.minStableSec) || 120)),
    };
  }

  function rollNextTarget(dp) {
    const preset = dp.pacePreset || DESKTOP_PACE_PRESETS.normal;
    nextWakeTargetSec = sampleTriangularSeconds(preset.minSec, preset.maxSec, randFn);
  }

  function rememberWindowMediaHint(win, now) {
    if (!win || typeof win !== 'object' || !win.safeTitle) return;
    const plat = String(win.platform || '').toLowerCase();
    if (!plat) return;
    let entry = null;
    if (plat === 'bilibili') {
      const parsed = parseBiliMediaDescriptor(win.safeTitle, '');
      if (parsed.kind !== 'none' && parsed.cleanTitle) {
        entry = {
          normTitle: normHintKey(parsed.cleanTitle),
          kind: parsed.kind,
          platform: 'bilibili',
          cleanTitle: parsed.cleanTitle,
          author: parsed.author,
          bvid: parsed.bvid,
          at: now,
        };
      }
    } else if (plat === 'youtube' || plat === 'web_video') {
      const clean = clipText(win.safeTitle.replace(/\s*[-–—]\s*YouTube$/i, ''), 100);
      if (clean.length >= 3) {
        entry = {
          normTitle: normHintKey(clean),
          kind: 'video',
          platform: plat,
          cleanTitle: clean,
          author: '',
          bvid: '',
          at: now,
        };
      }
    } else if (plat === 'web_music') {
      const clean = clipText(win.safeTitle, 100);
      if (clean.length >= 2) {
        entry = {
          normTitle: normHintKey(clean),
          kind: 'music',
          platform: 'web_music',
          cleanTitle: clean,
          author: '',
          bvid: '',
          at: now,
        };
      }
    }
    if (!entry || !entry.normTitle) return;
    knownMediaHints.set(entry.normTitle, entry);
    // 清理 30 分钟前的旧线索，上限 24 条
    for (const [k, v] of knownMediaHints.entries()) {
      if (now - v.at > 30 * 60_000) knownMediaHints.delete(k);
    }
    while (knownMediaHints.size > 24) {
      const oldest = knownMediaHints.keys().next().value;
      if (oldest === undefined) break;
      knownMediaHints.delete(oldest);
    }
  }

  function applyNormalizedMedia(rawList, now) {
    const normalized = (Array.isArray(rawList) ? rawList : [])
      .map((item) => normalizeMediaSession(item, knownMediaHints))
      .filter(Boolean);
    mediaSessions = normalized;

    // 挑选当前正在播放的最高信息量音频源（优先 Playing；若全暂停则清空活跃听觉伴随）
    const playing = normalized.filter((m) => m.playing);
    const picked =
      playing.find((m) => m.kind === 'bilibili_live' || m.kind === 'bilibili_video') ||
      playing.find((m) => m.kind === 'video') ||
      playing.find((m) => m.kind === 'music') ||
      playing[0] ||
      null;

    if (!picked) {
      activeAudio = null;
      activeAudioSince = 0;
      activeAudioRepeatCount = 1;
      activeAudioLastPos = 0;
      return;
    }

    // 同一视频从泛 video 升级为精准 bilibili_video 时，保留原累计播放时长不归零
    const sameContent =
      activeAudio &&
      (activeAudio.mediaKey === picked.mediaKey ||
        (normHintKey(activeAudio.title) && normHintKey(activeAudio.title) === normHintKey(picked.title)));

    if (!sameContent) {
      activeAudio = picked;
      activeAudioSince = now;
      activeAudioRepeatCount = 1;
      activeAudioLastPos = picked.positionSec;
    } else {
      if (
        picked.kind === 'music' &&
        picked.durationSec >= 40 &&
        activeAudioLastPos >= Math.floor(picked.durationSec * 0.65) &&
        picked.positionSec <= 15
      ) {
        activeAudioRepeatCount++;
      }
      activeAudio = picked;
      activeAudioLastPos = picked.positionSec;
    }
  }

  function updateMediaSessions(rawList) {
    const now = nowFn();
    stats.mediaTicks++;
    lastMediaAt = now;
    rawMediaList = Array.isArray(rawList) ? rawList : [];
    applyNormalizedMedia(rawMediaList, now);
  }

  /**
   * 接收来自 Rust 桌宠的脱敏 Win32 快照，并推进主视焦稳态与切窗检测状态机。
   */
  function reportDesktopSample(sample) {
    if (!sample || typeof sample !== 'object') return;
    const now = nowFn();
    stats.reportsReceived++;
    const mediaWindows = Array.isArray(sample.mediaWindows) ? sample.mediaWindows : [];
    if (sample.primary) rememberWindowMediaHint(sample.primary, now);
    if (sample.secondary) rememberWindowMediaHint(sample.secondary, now);
    for (const mw of mediaWindows) rememberWindowMediaHint(mw, now);
    if (rawMediaList.length) applyNormalizedMedia(rawMediaList, now);
    rawSample = {
      primary: sample.primary && typeof sample.primary === 'object' ? sample.primary : null,
      secondary: sample.secondary && typeof sample.secondary === 'object' ? sample.secondary : null,
      mediaWindows,
      idleSec: Math.max(0, Math.round(Number(sample.idleSec) || 0)),
      isFullscreen: Boolean(sample.isFullscreen),
      sampledAtMs: Number(sample.sampledAtMs) || now,
    };
    lastReportAt = now;

    // 1. 在线 / 离开电脑打盹判定（看视频期间即使不动鼠标也不算离开打盹）
    const watchingVideo =
      (rawSample.primary && rawSample.primary.category === 'video') ||
      (activeAudio && (activeAudio.kind === 'bilibili_video' || activeAudio.kind === 'video'));
    if (!watchingVideo && rawSample.idleSec >= AWAY_IDLE_SEC) {
      if (presence !== 'away') {
        presence = 'away';
        awaySince = now;
      }
    } else {
      if (presence === 'away') {
        const awayDurSec = Math.round((now - awaySince) / 1000);
        presence = 'active';
        awaySince = 0;
        if (awayDurSec >= 600) {
          returnedNoticeUntil = now + 20_000;
        }
      }
    }

    // 2. 主视焦稳态与短漂移容忍
    const incoming = rawSample.primary;
    if (!incoming) {
      // 聚焦在桌宠自身或任务栏：保留原主视焦，不打断稳态
      return;
    }
    const incomingKey = buildWindowKey(incoming);

    if (!committedPrimary) {
      committedPrimary = incoming;
      committedKey = incomingKey;
      committedSince = now;
      pendingPrimary = null;
      pendingKey = 'none';
      pendingSince = 0;
      return;
    }

    if (incomingKey === committedKey) {
      // 回到原主视焦：更新元信息（例如 B 站切了新视频标题），并清除短漂移暂存
      committedPrimary = incoming;
      pendingPrimary = null;
      pendingKey = 'none';
      pendingSince = 0;
      return;
    }

    // 切到了别的应用：判断是否允许短漂移容忍（比如画画/打游戏时切出去回一句聊天或瞄一眼文件）
    const isTransientCategory =
      incoming.category === 'chat' ||
      incoming.category === 'other' ||
      incoming.category === 'browser';
    const committedIsDeep =
      committedPrimary.category === 'game' ||
      committedPrimary.category === 'creative' ||
      committedPrimary.category === 'video' ||
      committedPrimary.category === 'work';

    if (pendingKey !== incomingKey) {
      pendingPrimary = incoming;
      pendingKey = incomingKey;
      pendingSince = now;
      // 非短漂移切换（或已处于频繁切窗）记录切换痕迹
      if (!(committedIsDeep && isTransientCategory)) {
        switchTimestamps.push(now);
      }
    }

    const pendingDur = now - pendingSince;
    const commitThreshold = committedIsDeep && isTransientCategory ? BRIEF_DRIFT_GRACE_MS : 6_000;
    if (pendingDur >= commitThreshold) {
      // 正式确认切换到新主视焦
      committedPrimary = incoming;
      committedKey = incomingKey;
      committedSince = pendingSince;
      pendingPrimary = null;
      pendingKey = 'none';
      pendingSince = 0;
      switchTimestamps.push(now);
    }

    // 清理滚动切窗记录
    switchTimestamps = switchTimestamps.filter((ts) => now - ts <= SWITCH_WINDOW_MS);
  }

  /**
   * 合成三层叠加情境快照（同时服务于 P3 视觉状态、设置页透明展示和 LLM 搭话输入）。
   */
  function computeContextSnapshot() {
    const now = nowFn();
    const dp = getDesktopPrefs();
    if (!nextWakeTargetSec) rollNextTarget(dp);

    switchTimestamps = switchTimestamps.filter((ts) => now - ts <= SWITCH_WINDOW_MS);
    const recentSwitches = switchTimestamps.length;

    const primary = committedPrimary;
    const primaryStableSec = primary && committedSince ? Math.max(0, Math.round((now - committedSince) / 1000)) : 0;

    // 听觉伴随层（如果浏览器前台已经在看同一个 B 站视频，则不重复叠加，直接合并）
    let audio = activeAudio;
    // 若没开 GSMTC 探针但前台/副屏自身就是 B 站，也尽量解析出 B 站元信息
    if (!audio && primary && primary.platform === 'bilibili' && primary.safeTitle) {
      const parsed = parseBiliMediaDescriptor(primary.safeTitle, '');
      if (parsed.kind !== 'none') {
        audio = {
          app: primary.processName,
          status: 'Playing',
          playing: true,
          kind: parsed.kind,
          platform: 'bilibili',
          title: parsed.cleanTitle,
          rawTitle: primary.safeTitle,
          author: parsed.author,
          bvid: parsed.bvid,
          positionSec: 0,
          durationSec: 0,
          mediaKey: `${parsed.kind}:${parsed.cleanTitle}:${parsed.author}`.toLowerCase(),
        };
      }
    }

    const audioStableSec = audio
      ? (activeAudioSince ? Math.max(0, Math.round((now - activeAudioSince) / 1000)) : primaryStableSec)
      : 0;

    // 副屏可见内容（排除和主视焦或音频完全重叠的重复项）
    const secondary = rawSample && rawSample.secondary ? rawSample.secondary : null;

    // 稳定度判定
    let stability = 'idle';
    let stabilityReason = '暂无采集数据';
    const effectiveStableSec = primary ? primaryStableSec : audioStableSec;

    if (!primary && !audio) {
      stability = 'idle';
      stabilityReason = '等待桌面状态采样';
    } else if (recentSwitches >= SWITCH_BUSY_THRESHOLD) {
      stability = 'switching';
      stabilityReason = `近 2 分钟频繁切窗 (${recentSwitches} 次)，暂停打扰`;
    } else if (effectiveStableSec < dp.minStableSec) {
      stability = 'warming';
      stabilityReason = `当前状态刚持续 ${effectiveStableSec}s（稳满 ${dp.minStableSec}s 后开启）`;
    } else {
      stability = 'stable';
      stabilityReason = `状态稳定 (${Math.floor(effectiveStableSec / 60)}m)`;
    }

    // 合成人类可读的场景标签、场景键、推荐 0 Token 桌宠动作与是否允许搭话
    let sceneKey = 'idle';
    let sceneLabel = '静静陪着你';
    let action = 'idle';
    let chatterAllowed = false;
    let suppressReason = '';

    if (presence === 'away') {
      sceneKey = 'away';
      sceneLabel = '你离开电脑一会儿了，打个盹';
      action = 'sleepy';
      chatterAllowed = false;
      suppressReason = '用户暂时离开电脑';
    } else if (primary && primary.category === 'privacy') {
      sceneKey = 'privacy';
      sceneLabel = '隐私保护中（安静避嫌）';
      action = 'idle';
      chatterAllowed = false;
      suppressReason = '隐私应用中，绝不打扰';
    } else {
      const pCat = primary ? primary.category : '';
      const aKind = audio ? audio.kind : '';
      const sameBiliVideo = pCat === 'video' && primary.platform === 'bilibili' && (aKind === 'bilibili_video' || aKind === 'bilibili_live');

      if (pCat === 'game' && aKind) {
        sceneKey = `game+${aKind}`;
        sceneLabel = aKind === 'bilibili_live'
          ? `打游戏 · 黑听直播`
          : aKind === 'music'
            ? `打游戏 · 听歌`
            : `打游戏 · 后台听视频`;
        action = 'focus';
        chatterAllowed = true;
      } else if (pCat === 'game') {
        sceneKey = 'game';
        sceneLabel = primary.appLabel || '玩游戏中';
        action = 'focus';
        chatterAllowed = true;
      } else if (pCat === 'creative' && aKind) {
        sceneKey = `creative+${aKind}`;
        sceneLabel = aKind === 'music'
          ? `${primary.appLabel || '创作中'} · 听歌`
          : `${primary.appLabel || '创作中'} · 听着 B 站`;
        action = 'focus';
        chatterAllowed = true;
      } else if (pCat === 'creative') {
        sceneKey = 'creative';
        sceneLabel = primary.appLabel || '创作中';
        action = 'focus';
        chatterAllowed = true;
      } else if (sameBiliVideo || aKind === 'bilibili_live' || aKind === 'bilibili_video') {
        sceneKey = aKind;
        sceneLabel = aKind === 'bilibili_live'
          ? (pCat === 'work' ? '工作中 · 黑听直播' : '看/听 B 站直播')
          : (pCat === 'work' ? '工作中 · 听着 B 站' : '看 B 站视频');
        action = pCat === 'work' ? 'focus' : 'happy';
        // 专注写代码时默认静默保护心流，除非用户在健谈档
        chatterAllowed = pCat !== 'work' || dp.pace === 'chatty';
        if (!chatterAllowed) suppressReason = '专注工作态保护心流';
      } else if (aKind === 'music') {
        sceneKey = pCat ? `${pCat}+music` : 'music';
        sceneLabel = pCat === 'work'
          ? '专注工作 · 听歌'
          : `听歌中 · ${clipText(audio.title, 18)}`;
        action = pCat === 'work' ? 'focus' : 'happy';
        chatterAllowed = pCat !== 'work' || dp.pace === 'chatty';
        if (!chatterAllowed) suppressReason = '专注工作态保护心流';
      } else if (pCat === 'video' || aKind === 'video') {
        sceneKey = pCat === 'work' ? 'work+video' : 'video';
        sceneLabel = pCat === 'work'
          ? '工作中 · 后台听视频'
          : (pCat === 'video' && primary && primary.appLabel
              ? primary.appLabel
              : `看视频 · ${clipText((audio && audio.title) || '网页视频', 16)}`);
        action = pCat === 'work' ? 'focus' : 'happy';
        chatterAllowed = pCat !== 'work' || dp.pace === 'chatty';
        if (!chatterAllowed) suppressReason = '专注工作态保护心流';
      } else if (pCat === 'work') {
        sceneKey = 'work';
        sceneLabel = '专注工作中（保持安静）';
        action = 'focus';
        chatterAllowed = false;
        suppressReason = '专注工作中，不打断心流';
      } else if (secondary && (secondary.category === 'video' || secondary.category === 'music')) {
        sceneKey = `${pCat || 'desk'}+sec_${secondary.category}`;
        sceneLabel = `副屏挂着 ${secondary.appLabel || '影音'}`;
        action = 'idle';
        chatterAllowed = pCat !== 'chat';
      } else if (returnedNoticeUntil > now) {
        sceneKey = 'returned';
        sceneLabel = '欢迎回到电脑前';
        action = 'happy';
        chatterAllowed = false;
      } else {
        sceneKey = pCat || 'idle';
        sceneLabel = primary ? (primary.appLabel || '日常使用电脑') : '静静陪着你';
        action = 'idle';
        chatterAllowed = false;
        suppressReason = '普通桌面操作，保持安静';
      }
    }

    const hostIdle = watcherRef && typeof watcherRef.isHostIdleForDesktop === 'function'
      ? watcherRef.isHostIdleForDesktop(dp.hostIdleGraceSec)
      : true;

    return {
      ok: true,
      ts: now,
      enabled: dp.watchEnabled && dp.enabled,
      chatterEnabled: dp.chatterEnabled,
      pace: dp.pace,
      paceHint: dp.pacePreset.hint,
      biliEnrich: dp.biliEnrich,
      hostIdle,
      presence,
      isFullscreen: Boolean(rawSample && rawSample.isFullscreen),
      idleSec: rawSample ? rawSample.idleSec : 0,
      stability,
      stabilityReason,
      recentSwitches,
      sceneKey,
      sceneLabel,
      action,
      chatterAllowed,
      suppressReason,
      primary: primary
        ? {
            category: primary.category,
            appLabel: primary.appLabel,
            safeTitle: primary.safeTitle || '',
            platform: primary.platform || '',
            stableSec: primaryStableSec,
          }
        : null,
      audio: audio
        ? {
            kind: audio.kind,
            platform: audio.platform,
            title: audio.title,
            author: audio.author,
            playing: audio.playing,
            positionSec: audio.positionSec,
            durationSec: audio.durationSec,
            repeatCount: activeAudioRepeatCount,
            stableSec: audioStableSec,
            bvid: audio.bvid || '',
            mayBeBilibili: Boolean(audio.mayBeBilibili),
          }
        : null,
      secondary: secondary
        ? {
            category: secondary.category,
            appLabel: secondary.appLabel,
            safeTitle: secondary.safeTitle || '',
            platform: secondary.platform || '',
          }
        : null,
      scheduler: {
        accumulatedStableSec: Math.round(accumulatedStableSec),
        nextWakeTargetSec: Math.round(nextWakeTargetSec),
        remainingSec: Math.max(0, Math.round(nextWakeTargetSec - accumulatedStableSec)),
        lastChatterAt,
      },
      biliBrief: lastBiliBrief ? lastBiliBrief.brief : null,
      recentChatter: recentChatter.slice(-3),
      stats: { ...stats },
    };
  }

  /**
   * 为 session-watcher 提供 P3 降级焦点对象（仅在宿主静默满缓冲期时由总线采用）。
   */
  function getP3VisualFocus() {
    const snap = computeContextSnapshot();
    if (!snap.enabled || !snap.hostIdle) return null;
    // 只对有意义的休闲/离开状态输出柔和焦点胶囊；普通空闲返回 null，保持桌宠干净清爽
    if (snap.presence === 'away') {
      return {
        sessionId: 'desktop-p3-away',
        title: '电脑陪伴',
        active: false,
        phase: 'desktop_away',
        phaseLabel: '离开电脑 · 打盹中',
        action: 'sleepy',
        detail: `已离开 ${Math.floor(snap.idleSec / 60)} 分钟`,
        weight: 10,
        elapsedSec: snap.idleSec,
        step: 0,
        maxSteps: 0,
        recentTools: 0,
        totalTools: 0,
        consecutiveToolErrors: 0,
        isSubtask: false,
        origin: 'desktop',
        updatedAt: snap.ts,
        expiresAt: 0,
      };
    }
    if (snap.sceneKey === 'idle' || snap.sceneKey === 'privacy' || snap.sceneKey === 'work' || snap.sceneKey === 'browser' || snap.sceneKey === 'other' || snap.sceneKey === 'chat') {
      return null;
    }
    const detail = snap.audio && snap.audio.title
      ? clipText(`${snap.audio.title}${snap.audio.author ? ` - ${snap.audio.author}` : ''}`, 28)
      : (snap.primary && snap.primary.safeTitle ? clipText(snap.primary.safeTitle, 28) : snap.stabilityReason);
    return {
      sessionId: `desktop-p3-${snap.sceneKey}`,
      title: snap.sceneLabel,
      active: false,
      phase: 'desktop_leisure',
      phaseLabel: snap.sceneLabel,
      action: snap.action || 'idle',
      detail,
      weight: 15,
      elapsedSec: snap.primary ? snap.primary.stableSec : (snap.audio ? snap.audio.stableSec : 0),
      step: 0,
      maxSteps: 0,
      recentTools: 0,
      totalTools: 0,
      consecutiveToolErrors: 0,
      isSubtask: false,
      origin: 'desktop',
      updatedAt: snap.ts,
      expiresAt: 0,
    };
  }

  async function maybeEnrichBiliContext(snap, force = false) {
    const dp = getDesktopPrefs();
    if (!dp.biliEnrich) return null;
    const audio = snap.audio;
    const canTryBili =
      audio &&
      audio.title &&
      (audio.kind === 'bilibili_video' || (audio.kind === 'video' && audio.mayBeBilibili));
    if (!canTryBili) return null;
    if (!force && audio.stableSec < BILI_ENRICH_MIN_STABLE_SEC) return null;

    const key = audio.bvid || `${audio.title}:${audio.author}`;
    if (lastBiliBrief && lastBiliBrief.key === key && nowFn() - lastBiliBrief.at < 10 * 60_000) {
      return lastBiliBrief.brief;
    }
    try {
      const brief = await bili.fetchVideoBrief({
        bvid: audio.bvid,
        title: audio.title,
        author: audio.author,
      });
      if (brief && brief.ok) {
        stats.biliEnrichHits++;
        lastBiliBrief = { key, brief, at: nowFn() };
        return brief;
      }
    } catch {}
    return null;
  }

  async function defaultDecideChatter(snap, biliBrief, isTest = false) {
    if (!llmRef || typeof llmRef.chat !== 'function') return null;
    if (typeof llmRef.ready === 'function' && !llmRef.ready()) return null;

    const prefs = loadCompanionPrefs(cfgRef);
    const persona = readCompanionPersona(cfgRef);
    const llmParams = resolveCompanionLlmParams({
      config: cfgRef,
      prefs,
      lengthPreset: 'compact',
      explicitMaxOutputTokens: 160,
    });

    const systemPrompt = [
      '你是常驻在用户桌面角落的陪伴桌宠。',
      `你的身份与语气设定：${clipText(persona.effectiveText, 240)}`,
      '',
      '任务：现在所有 AI 工作会话都空闲着，你注意到用户电脑上稳定的日常休闲状态，请决定要不要自然地随口搭一句轻松陪伴的话。',
      '规则：',
      '1. 如果用户同时在做两件事（例如一边打游戏一边黑听直播，或一边画画一边听歌），可以很自然地把两件事结合起来聊，像朋友一样随口一说。',
      '2. 如果给了 B 站视频简介/热评/弹幕热词，可以顺着里面的真内容或梗轻聊一句，不要机械复读整段标题。',
      '3. 严禁说教、严禁报菜名式列举进程名、严禁重复 recentChatter 里刚说过的话。',
      isTest
        ? '4. 当前是用户手动点击试测，请务必 notify=true，用你的口吻说一句不超过 38 字的自然短句。'
        : '4. 如果当前状态和之前差不多、实在没自然的新梗可接，请主动返回 notify=false 保持安静，绝不硬凑话。',
      '5. 若 notify=true，输出不超过 38 字的口语短句，禁止 Markdown；action 从 idle, happy, think, focus, butterfly, sleepy 中选一个。',
      '6. 只输出一行合法 JSON：{"notify":true,"action":"happy","text":"..."}',
    ].join('\n');

    const payload = {
      timeOfDay: getTimeOfDayLabel(new Date(snap.ts)),
      scene: snap.sceneLabel,
      primaryFocus: snap.primary
        ? {
            category: snap.primary.category,
            app: snap.primary.appLabel,
            title: snap.primary.safeTitle || undefined,
            stableMinutes: Math.max(1, Math.round(snap.primary.stableSec / 60)),
          }
        : null,
      backgroundAudio: snap.audio
        ? {
            kind: snap.audio.kind,
            title: snap.audio.title,
            author: snap.audio.author || undefined,
            playingMinutes: Math.max(1, Math.round(snap.audio.stableSec / 60)),
            repeatCount: snap.audio.repeatCount > 1 ? snap.audio.repeatCount : undefined,
          }
        : null,
      secondaryWindow: snap.secondary
        ? {
            category: snap.secondary.category,
            app: snap.secondary.appLabel,
            title: snap.secondary.safeTitle || undefined,
          }
        : null,
      bilibiliContext: biliBrief ? biliBrief.compactPromptText : undefined,
      recentChatter: snap.recentChatter.map((x) => x.text),
    };

    const messages = [
      { role: 'system', content: systemPrompt },
      { role: 'user', content: JSON.stringify(payload) },
    ];

    const ac = new AbortController();
    const timer = setTimeout(() => {
      try { ac.abort('desktop_chatter_timeout'); } catch {}
    }, LLM_CHATTER_TIMEOUT_MS);
    if (timer.unref) timer.unref();

    try {
      const callOpts = {
        maxTokens: llmParams.maxTokens,
        temperature: 0.78,
        signal: ac.signal,
        ...(llmParams.reasoningEffort ? { reasoningEffort: llmParams.reasoningEffort } : {}),
        ...(prefs.modelOverride && prefs.modelOverride.provider ? { provider: prefs.modelOverride.provider } : {}),
        ...(prefs.modelOverride && prefs.modelOverride.model ? { model: prefs.modelOverride.model } : {}),
      };
      const res = await llmRef.chat(messages, [], null, callOpts);
      const raw = String((res && res.text) || '').trim();
      return parseLlmReminderDecision(raw, snap.action || 'happy');
    } finally {
      clearTimeout(timer);
    }
  }

  async function runChatterDecision({ isTest = false } = {}) {
    if (chatterInFlight) return { ok: false, skipped: 'in_flight' };
    const snap = computeContextSnapshot();
    const dp = getDesktopPrefs();

    if (!isTest) {
      if (!snap.enabled || !snap.chatterEnabled || !snap.hostIdle || !snap.chatterAllowed || snap.stability !== 'stable') {
        return { ok: false, skipped: 'gated' };
      }
    }

    chatterInFlight = true;
    try {
      const biliBrief = await maybeEnrichBiliContext(snap, isTest);
      stats.chatterCalls++;
      const decider = typeof decideWithLlm === 'function' ? decideWithLlm : defaultDecideChatter;
      let decision = null;
      try {
        decision = await decider(snap, biliBrief, isTest);
      } catch {
        decision = null;
      }

      // 正式休闲搭话绝不用生硬模板硬弹：模型没回或主动静默就安静等下一次伪随机窗口
      if (!decision || decision.notify !== true || !decision.text) {
        if (!isTest) {
          stats.chatterSilent++;
          accumulatedStableSec = 0;
          rollNextTarget(dp);
          return { ok: true, notified: false, via: 'llm_silent', biliBrief };
        }
        // 仅手动点击「试测休闲搭话」且模型未就绪时给一句友好展示
        const fallbackText = biliBrief
          ? `看你在刷「${clipText(biliBrief.title, 18)}」，我也在旁边悄悄一起看呢`
          : `看你现在${snap.sceneLabel}，我就安静在角落陪着你啦`;
        decision = { notify: true, action: snap.action || 'happy', text: fallbackText };
      }

      stats.chatterSpoken++;
      const now = nowFn();
      lastChatterAt = now;
      if (!isTest) {
        accumulatedStableSec = 0;
        rollNextTarget(dp);
      }

      recentChatter.push({ ts: now, sceneKey: snap.sceneKey, text: decision.text });
      while (recentChatter.length > MAX_RECENT_CHATTER) recentChatter.shift();

      const emitted = watcherRef && typeof watcherRef.emitDesktopChatter === 'function'
        ? watcherRef.emitDesktopChatter({
            action: decision.action || snap.action || 'happy',
            text: decision.text,
            sceneKey: snap.sceneKey,
            sceneLabel: snap.sceneLabel,
            via: isTest ? 'desktop_test' : 'desktop_llm',
          })
        : null;

      return { ok: true, notified: true, reminder: emitted, biliBrief, snapshot: snap };
    } finally {
      chatterInFlight = false;
    }
  }

  function tickOnce() {
    if (disposed) return;
    const now = nowFn();
    const dp = getDesktopPrefs();
    syncMediaProbeLifecycle(dp);

    const dtSec = lastTickAt > 0 ? Math.max(0, Math.min(30, (now - lastTickAt) / 1000)) : 0;
    lastTickAt = now;

    if (!nextWakeTargetSec) rollNextTarget(dp);

    const snap = computeContextSnapshot();
    if (
      dp.watchEnabled &&
      dp.enabled &&
      dp.chatterEnabled &&
      snap.hostIdle &&
      snap.presence === 'active' &&
      snap.stability === 'stable' &&
      snap.chatterAllowed
    ) {
      accumulatedStableSec += dtSec;
      if (accumulatedStableSec >= nextWakeTargetSec && !chatterInFlight) {
        void runChatterDecision({ isTest: false });
      }
    }

    if (watcherRef && typeof watcherRef.notifyDesktopContextChanged === 'function') {
      watcherRef.notifyDesktopContextChanged();
    }
  }

  function syncMediaProbeLifecycle(dp) {
    if (!enableSystemMediaProbe) return;
    const shouldRun = dp.watchEnabled && dp.enabled && dp.mediaProbe;
    if (shouldRun && !mediaProbe) {
      mediaProbe = createWindowsGsmtcProbe({
        onSessions: (arr) => updateMediaSessions(arr),
      });
      mediaProbe.start();
    } else if (!shouldRun && mediaProbe) {
      mediaProbe.stop();
      mediaProbe = null;
      mediaSessions = [];
      activeAudio = null;
    }
  }

  function start() {
    if (disposed || tickTimer) return;
    lastTickAt = nowFn();
    const dp = getDesktopPrefs();
    rollNextTarget(dp);
    syncMediaProbeLifecycle(dp);
    tickTimer = setInterval(tickOnce, Math.max(1000, tickMs));
    if (tickTimer.unref) tickTimer.unref();
  }

  function stop() {
    disposed = true;
    if (tickTimer) {
      clearInterval(tickTimer);
      tickTimer = null;
    }
    if (mediaProbe) {
      mediaProbe.stop();
      mediaProbe = null;
    }
  }

  function configure({ config: nextCfg, llm: nextLlm, watcher: nextWatcher } = {}) {
    if (nextCfg) {
      cfgRef = nextCfg;
      if (!biliClient) {
        bili = createBiliCompanionClient({
          dataDir: resolveCompanionDataDir(cfgRef),
          nowFn,
        });
      }
    }
    if (nextLlm) llmRef = nextLlm;
    if (nextWatcher) watcherRef = nextWatcher;
    const dp = getDesktopPrefs();
    // 切换节奏档位后，若当前目标超出新区间则重抽
    if (
      nextWakeTargetSec < dp.pacePreset.minSec ||
      nextWakeTargetSec > dp.pacePreset.maxSec
    ) {
      rollNextTarget(dp);
    }
    syncMediaProbeLifecycle(dp);
  }

  return {
    configure,
    start,
    stop,
    tickOnce,
    reportDesktopSample,
    updateMediaSessions,
    computeContextSnapshot,
    getP3VisualFocus,
    triggerTestChatter: () => runChatterDecision({ isTest: true }),
    getStats: () => ({ ...stats }),
  };
}
