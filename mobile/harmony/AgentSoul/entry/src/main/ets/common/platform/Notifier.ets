// 提示音与语音播报的播放端（V-13，照安卓 engine/Notifier.kt；契约 §1.7a）。
// - 该不该响由引擎判（notifyTurnEnded / notifyAttention：开关、回合时长、冷却、去重都在 Rust 里），这里只把事实交进去，拿到 cue 就放。
//   事实来自 EngineBus：onTurnEnded（任何回合结束恰好一次，时长由总线自己计）、onAttention（提问 / 审批 / 收件箱超时）。
// - 怎么放：cue 没有文字 → 默认提示音（notifyChimeWav 现算的 WAV）；在线引擎（BreezeBlue / 在线 API）→ notifySynthesize 拿音频放；
//   本机朗读：OpenHarmony 12 的 SDK 里没有系统朗读（TextToSpeech）接口，退回默认提示音（设置页写明了）；
//   合成失败、超时（20 秒，同电脑端）也一律退回默认提示音。
// - 音频先写进缓存文件，再用 AVPlayer 放：声音走系统「通知」音量（STREAM_USAGE_NOTIFICATION），静音模式下不出声；放完删掉文件。
//   同一时刻只放一条（串行），新的一条等上一条放完；一条最多放 90 秒，播放器不回调也不会把队列卡死。
// - App 在后台时另发一条系统通知（静音，见 SystemNotice.ets），声音只由这里放，免得响两声。
// - 任何异常都在这里吞掉、只记日志：提示音坏了不许影响回合。
import fs from '@ohos.file.fs';
import media from '@ohos.multimedia.media';
import audio from '@ohos.multimedia.audio';
import { BusinessError } from '@ohos.base';
import {
  ActiveTurn,
  AttentionEvent,
  NoticeKind,
  NotifyCueView,
  TtsEngineKind,
  TurnEndedEvent,
  TurnOriginKind,
  describeError
} from '../../engine/EngineApi';
import { appVisible, onAttention, onTurnEnded, onTurnStarted } from '../../engine/EngineBus';
import { getEngine } from '../../engine/EngineHolder';
import { askNotificationPermissionOnce, postAttentionNotice, postCueNotice } from './SystemNotice';

/** 本机朗读能不能用：OpenHarmony 12（API 12）的 SDK 里没有系统朗读接口（CoreSpeechKit 是 HarmonyOS 商业版才有的）。 */
export const LOCAL_TTS_AVAILABLE: boolean = false;
/** 本机朗读不可用时给人看的话（设置页和试听都用它）。 */
export const LOCAL_TTS_NOTE: string = '这台设备不支持本机朗读，请用在线朗读或提示音';

/** 在线合成最多等多久（同电脑端 20 秒），超了就放默认提示音。 */
const SYNTH_TIMEOUT_MS: number = 20 * 1000;
/** 一段音频最长放多久（防播放器不回调把串行队列占死）。 */
const PLAY_TIMEOUT_MS: number = 90 * 1000;
/** 试听整体超时（合成 + 播放）。 */
const PREVIEW_TIMEOUT_MS: number = 45 * 1000;

let audioDir: string = '';
let fileSeq: number = 0;
let chain: Promise<void> = Promise.resolve();
let offEnded: (() => void) | null = null;
let offAttention: (() => void) | null = null;
let offStarted: (() => void) | null = null;

// —— 起停 ——

/** EntryAbility 起来后调一次：记下缓存目录、清掉上次没删的临时音频、订阅总线（重复调会先退订旧的）。 */
export function initNotifier(cacheDir: string): void {
  stopNotifier();
  audioDir = `${cacheDir}/notify-audio`;
  cleanAudioDir();
  offEnded = onTurnEnded((e: TurnEndedEvent) => {
    guard('turnEnded', async (): Promise<void> => {
      const cue = await getEngine().notifyTurnEnded(e);
      if (cue === null) {
        return;
      }
      if (!appVisible()) {
        postCueNotice(cue);
      }
      await enqueuePlay(cue);
    });
  });
  offAttention = onAttention((e: AttentionEvent) => {
    if (!appVisible()) {
      postAttentionNotice(e);
    }
    guard('attention', async (): Promise<void> => {
      const cue = await getEngine().notifyAttention(e);
      if (cue !== null) {
        await enqueuePlay(cue);
      }
    });
  });
  offStarted = onTurnStarted((t: ActiveTurn) => {
    // 第一次需要通知（人在前台开了回合）时申请一次权限（同安卓「第一次发消息时申请」）
    if (appVisible() && t.origin !== TurnOriginKind.Autonomy) {
      askNotificationPermissionOnce();
    }
  });
}

/** 退订总线（App 退出时）。正在放的那条放完为止。 */
export function stopNotifier(): void {
  const a = offEnded;
  const b = offAttention;
  const c = offStarted;
  offEnded = null;
  offAttention = null;
  offStarted = null;
  if (a !== null) {
    a();
  }
  if (b !== null) {
    b();
  }
  if (c !== null) {
    c();
  }
}

// —— 设置页用 ——

/**
 * 设置页的「测试」：不受总开关、冷却约束（引擎标了 test），用的是已保存的设置。
 * 放完返回空串；没放出来返回给人看的原因。
 */
export function testNotice(kind: NoticeKind): Promise<string> {
  return new Promise<string>((resolve: (why: string) => void) => {
    enqueue(async (): Promise<void> => {
      try {
        const cue = await getEngine().notifyTest(kind);
        resolve(await playCue(cue));
      } catch (e) {
        resolve(describeError(e as Error));
      }
    });
  });
}

/**
 * 设置页的「立即试听」：用已保存的引擎念一句。返回空串表示放了；否则是给人看的失败原因。
 * 和提示音共用一个串行队列；整体最多 45 秒。
 */
export function previewSpeech(text: string): Promise<string> {
  return new Promise<string>((resolve: (why: string) => void) => {
    enqueue(async (): Promise<void> => {
      try {
        const r = await withTimeout<string>(previewNow(text), PREVIEW_TIMEOUT_MS);
        resolve(r !== null ? r : `试听超时（${PREVIEW_TIMEOUT_MS / 1000} 秒内没有完成）`);
      } catch (e) {
        resolve(`试听没成功：${describeError(e as Error)}`);
      }
    });
  });
}

async function previewNow(text: string): Promise<string> {
  const e = getEngine();
  const s = await e.notifySettings();
  if (s.tts.engine === TtsEngineKind.Local) {
    return LOCAL_TTS_NOTE;
  }
  const bytes = await e.notifySynthesize(text);
  const ok = await playBytes(bytes, s.volume);
  return ok ? '' : '音频放不出来（格式不认得或播放器出错）';
}

// —— 播放 ——

function guard(what: string, f: () => Promise<void>): void {
  f().catch((err: Error) => {
    console.warn(`AgentSoul 提示音（${what}）出错：${err.message}`);
  });
}

/** 串行执行：上一件做完（不论成败）才做下一件。 */
function enqueue(task: () => Promise<void>): Promise<void> {
  const next = chain.then(() => task()).catch((err: Error) => {
    console.warn(`AgentSoul 提示音队列出错：${err.message}`);
  });
  chain = next;
  return next;
}

function enqueuePlay(cue: NotifyCueView): Promise<void> {
  return enqueue(async (): Promise<void> => {
    await playCue(cue);
  });
}

/**
 * 放一条 cue：有文字且是在线引擎 → 合成后放；本机朗读不可用、合成失败或超时 → 默认提示音。
 * 放出来了返回空串，否则返回原因。
 */
async function playCue(cue: NotifyCueView): Promise<string> {
  const e = getEngine();
  const speak = cue.speak;
  if (speak !== undefined && speak.trim().length > 0 && cue.engine !== TtsEngineKind.Local) {
    try {
      const bytes = await withTimeout<Uint8Array>(e.notifySynthesize(speak), SYNTH_TIMEOUT_MS);
      if (bytes !== null && await playBytes(bytes, cue.volume)) {
        return '';
      }
    } catch (err) {
      console.warn(`AgentSoul 语音合成失败，改用默认提示音：${(err as Error).message}`);
    }
  }
  const wav = await e.notifyChimeWav(cue.kind);
  const ok = await playBytes(wav, cue.volume);
  return ok ? '' : '提示音放不出来（播放器出错）';
}

/** 等一个 Promise，超时返回 null（不取消它，只是不再等）。 */
function withTimeout<T>(p: Promise<T>, ms: number): Promise<T | null> {
  return new Promise<T | null>((resolve: (v: T | null) => void, reject: (e: Error) => void) => {
    const timer = setTimeout(() => {
      resolve(null);
    }, ms);
    p.then((v: T) => {
      clearTimeout(timer);
      resolve(v);
    }, (err: Error) => {
      clearTimeout(timer);
      reject(err);
    });
  });
}

function ensureAudioDir(): boolean {
  if (audioDir.length === 0) {
    return false;
  }
  try {
    if (!fs.accessSync(audioDir)) {
      fs.mkdirSync(audioDir, true);
    }
    return true;
  } catch (e) {
    console.warn(`AgentSoul 提示音缓存目录建不了：${(e as Error).message}`);
    return false;
  }
}

/** 清掉上次没删的临时音频（进程被杀时可能留下）。 */
function cleanAudioDir(): void {
  try {
    if (audioDir.length === 0 || !fs.accessSync(audioDir)) {
      return;
    }
    const names = fs.listFileSync(audioDir);
    for (const n of names) {
      removeQuietly(`${audioDir}/${n}`);
    }
  } catch (e) {
    console.warn(`AgentSoul 清理提示音缓存出错：${(e as Error).message}`);
  }
}

function removeQuietly(path: string): void {
  try {
    fs.unlinkSync(path);
  } catch (e) {
    // 已经没了就算了
  }
}

/** 音频字节写进缓存文件，返回路径；写不了返回空串。 */
function writeTemp(bytes: Uint8Array): string {
  if (!ensureAudioDir()) {
    return '';
  }
  fileSeq += 1;
  const path = `${audioDir}/cue-${Date.now()}-${fileSeq}.audio`;
  try {
    const file = fs.openSync(path, fs.OpenMode.CREATE | fs.OpenMode.WRITE_ONLY | fs.OpenMode.TRUNC);
    try {
      // 拷进一块独立的 ArrayBuffer：传进来的 Uint8Array 可能只是大缓冲里的一段
      const buf = new ArrayBuffer(bytes.length);
      new Uint8Array(buf).set(bytes);
      fs.writeSync(file.fd, buf);
    } finally {
      fs.closeSync(file);
    }
    return path;
  } catch (e) {
    console.warn(`AgentSoul 提示音写不进缓存：${(e as Error).message}`);
    removeQuietly(path);
    return '';
  }
}

/** 放一段音频（WAV / MP3 / OGG / FLAC 字节），放完才返回。放成了返回 true。volume 是 0..100。 */
async function playBytes(bytes: Uint8Array, volume: number): Promise<boolean> {
  if (bytes.length === 0) {
    return false;
  }
  const path = writeTemp(bytes);
  if (path.length === 0) {
    return false;
  }
  const v = Math.min(100, Math.max(0, volume)) / 100;
  return playFile(path, bytes.length, v);
}

/** 用 AVPlayer 放一个文件，放完（或出错、超时）释放播放器、关文件、删文件。 */
function playFile(path: string, size: number, volume: number): Promise<boolean> {
  return new Promise<boolean>((resolve: (ok: boolean) => void) => {
    let finished: boolean = false;
    let player: media.AVPlayer | null = null;
    let fd: number = -1;
    let timer: number = -1;
    const cleanup = (): void => {
      const f = fd;
      fd = -1;
      if (f >= 0) {
        try {
          fs.closeSync(f);
        } catch (e) {
          // 关不了就算了
        }
      }
      removeQuietly(path);
    };
    const finish = (ok: boolean): void => {
      if (finished) {
        return;
      }
      finished = true;
      if (timer >= 0) {
        clearTimeout(timer);
      }
      const p = player;
      player = null;
      if (p !== null) {
        p.release().then(() => {
          cleanup();
        }, (err: BusinessError) => {
          cleanup();
        });
      } else {
        cleanup();
      }
      resolve(ok);
    };
    timer = setTimeout(() => {
      finish(false);
    }, PLAY_TIMEOUT_MS);
    media.createAVPlayer().then((p: media.AVPlayer) => {
      if (finished) {
        p.release().catch((err: BusinessError) => {
          console.warn(`AgentSoul 释放播放器出错：${err.code}`);
        });
        return;
      }
      player = p;
      p.on('error', (err: BusinessError) => {
        console.warn(`AgentSoul 提示音播放出错：${err.code} ${err.message}`);
        finish(false);
      });
      p.on('stateChange', (state: media.AVPlayerState, reason: media.StateChangeReason) => {
        if (state === 'initialized') {
          // 走「通知」音量：跟系统通知一起受静音 / 音量键控制
          const info: audio.AudioRendererInfo = {
            usage: audio.StreamUsage.STREAM_USAGE_NOTIFICATION,
            rendererFlags: 0
          };
          p.audioRendererInfo = info;
          p.prepare().catch((err: BusinessError) => {
            console.warn(`AgentSoul 提示音准备失败：${err.code}`);
            finish(false);
          });
        } else if (state === 'prepared') {
          p.setVolume(volume);
          p.play().catch((err: BusinessError) => {
            console.warn(`AgentSoul 提示音播放失败：${err.code}`);
            finish(false);
          });
        } else if (state === 'completed') {
          finish(true);
        } else if (state === 'error') {
          finish(false);
        }
      });
      try {
        const file = fs.openSync(path, fs.OpenMode.READ_ONLY);
        fd = file.fd;
        const src: media.AVFileDescriptor = { fd: file.fd, offset: 0, length: size };
        p.fdSrc = src;
      } catch (e) {
        console.warn(`AgentSoul 提示音文件打不开：${(e as Error).message}`);
        finish(false);
      }
    }).catch((err: BusinessError) => {
      console.warn(`AgentSoul 播放器建不了：${err.code}`);
      finish(false);
    });
  });
}
