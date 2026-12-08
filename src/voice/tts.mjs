// voice · tts —— 文字转语音（优先复用统一 Notify 多引擎：BreezeBlue / Edge 神经语音 / 在线 API / 本机 SAPI，失败自动降级 Windows SAPI）
// ============================================================================
// ★ 保留的对外契约：
//   createTts({ outDir, log, notifyService, engine, voice, rate, pitch }) → { speak(text), available(), view() }
//   · 输出必须是真文件、大小 > 1000 字节，否则算失败（空 wav 会被通道吞掉）
//   · 自动清理 24 小时前过期语音文件
// ============================================================================

import { spawn } from 'node:child_process';
import { existsSync, mkdirSync, statSync, unlinkSync, readdirSync, writeFileSync } from 'node:fs';
import { join } from 'node:path';
import { randomUUID } from 'node:crypto';
import { getNotifyService } from '../notify/hooks.mjs';

const WIN = process.platform === 'win32';

function run(cmd, args, { timeoutMs = 60000, input } = {}) {
  return new Promise((resolve) => {
    let out = '';
    let err = '';
    let child;
    try {
      child = spawn(cmd, args, { windowsHide: true });
    } catch (error) {
      resolve({ code: -1, out, err: error.message });
      return;
    }
    const t = setTimeout(() => { try { child.kill(); } catch { /* ignore */ } err += '\n超时'; }, timeoutMs);
    child.stdout.on('data', (d) => { out += d; });
    child.stderr.on('data', (d) => { err += d; });
    child.on('error', (e) => { err += e.message; });
    child.on('close', (code) => { clearTimeout(t); resolve({ code, out, err }); });
    if (input != null) { try { child.stdin.end(input, 'utf8'); } catch { /* ignore */ } }
  });
}

/**
 * createTts({ outDir, log, notifyService, engine, voice, rate, pitch }) → { speak(text), available(), view() }
 */
export function createTts(opts = {}) {
  const outDir = String(opts.outDir || '').trim();
  const log = typeof opts.log === 'function' ? opts.log : () => {};
  const counters = { ok: 0, failed: 0, lastAt: null, lastError: null, lastEngine: null, lastChars: 0 };

  function ensureDir() {
    if (!outDir) throw new Error('没有配置语音输出目录');
    if (!existsSync(outDir)) mkdirSync(outDir, { recursive: true });
    return outDir;
  }

  function pruneOld(ttlMs) {
    const ttl = Number(ttlMs) > 0 ? Number(ttlMs) : 24 * 60 * 60 * 1000;
    let removed = 0;
    try {
      for (const name of readdirSync(outDir)) {
        if (!/\.(wav|mp3|txt)$/i.test(name)) continue;
        const p = join(outDir, name);
        try {
          if (Date.now() - statSync(p).mtimeMs > ttl) { unlinkSync(p); removed += 1; }
        } catch { /* ignore */ }
      }
    } catch { /* ignore */ }
    if (removed) { counters.pruned = (counters.pruned || 0) + removed; log('[tts] 清掉 ' + removed + ' 个过期语音'); }
    return removed;
  }

  async function windowsSynth(text) {
    ensureDir();
    const file = join(outDir, randomUUID() + '.wav');
    const script =
      'Add-Type -AssemblyName System.Speech;' +
      '$t=[Console]::In.ReadToEnd();' +
      '$s=New-Object System.Speech.Synthesis.SpeechSynthesizer;' +
      "$zh=$s.GetInstalledVoices()|Where-Object{$_.VoiceInfo.Culture.Name -eq 'zh-CN'}|Select-Object -First 1;" +
      'if($zh){$s.SelectVoice($zh.VoiceInfo.Name)};' +
      "$s.SetOutputToWaveFile('" + file.replace(/'/g, "''") + "');$s.Speak($t);$s.Dispose()";
    const r = await run('powershell.exe', ['-NoProfile', '-NonInteractive', '-Command', '[Console]::InputEncoding=[Text.Encoding]::UTF8;' + script], { timeoutMs: 60000, input: text });
    if (!existsSync(file) || statSync(file).size < 1000) {
      try { unlinkSync(file); } catch { /* ignore */ }
      throw new Error('Windows 语音失败：' + String(r.err || '').replace(/\s+/g, ' ').slice(-200));
    }
    return file;
  }

  function activeNotifyService() {
    if (opts.notifyService) return opts.notifyService;
    try { return getNotifyService(); } catch { return null; }
  }

  /** 文字 → { ok, file, engine, chars } 或 { ok:false, code, error } */
  async function speak(text, callOpts = {}) {
    const clean = String(text == null ? '' : text).trim();
    if (!clean) return { ok: false, code: 'TTS_EMPTY', error: '没有要念的文字' };
    counters.lastAt = new Date().toISOString();
    counters.lastChars = clean.length;

    const svc = activeNotifyService();
    const wantEngine = callOpts.engine || opts.engine;
    const wantVoice = callOpts.voice !== undefined ? callOpts.voice : opts.voice;
    const wantRate = callOpts.rate !== undefined ? callOpts.rate : opts.rate;
    const wantPitch = callOpts.pitch !== undefined ? callOpts.pitch : opts.pitch;

    // 1. 优先复用统一 Notify 多引擎（BreezeBlue / Edge / 在线 API / 本机 SAPI）
    if (svc && typeof svc.tts === 'function' && typeof svc.audio === 'function') {
      try {
        ensureDir();
        pruneOld(opts.pruneTtlMs);
        const res = await svc.tts({
          text: clean,
          ...(wantEngine ? { engine: wantEngine } : {}),
          ...(wantVoice !== undefined ? { voice: wantVoice } : {}),
          ...(wantRate !== undefined ? { rate: wantRate } : {}),
          ...(wantPitch !== undefined ? { pitch: wantPitch } : {}),
        });
        const buf = svc.audio(res.id, { count: true });
        if (buf && buf.length >= 1000) {
          const file = join(outDir, randomUUID() + '.wav');
          writeFileSync(file, buf);
          counters.ok += 1;
          counters.lastEngine = res.engine || wantEngine || 'notify';
          counters.lastError = null;
          return { ok: true, file, engine: counters.lastEngine, chars: clean.length };
        }
      } catch (e) {
        log('[tts] 统一引擎合成失败，降级 Windows SAPI：' + String((e && e.message) || e).slice(0, 160));
      }
    }

    // 2. 兜底 Windows SAPI
    if (!WIN) return { ok: false, code: 'TTS_NO_ENGINE', error: '当前平台没有可用的兜底本机 TTS（请配置 BreezeBlue / Edge / 在线 API）' };
    try {
      pruneOld(opts.pruneTtlMs);
      const file = await windowsSynth(clean);
      counters.ok += 1;
      counters.lastEngine = 'windows';
      counters.lastError = null;
      return { ok: true, file, engine: 'windows', chars: clean.length };
    } catch (e) {
      counters.failed += 1;
      counters.lastError = String((e && e.message) || e).slice(0, 200);
      log('[tts] 合成失败：' + counters.lastError);
      return { ok: false, code: 'TTS_FAILED', error: counters.lastError };
    }
  }

  return {
    speak,
    available() { return WIN || Boolean(activeNotifyService()); },
    view() {
      const svc = activeNotifyService();
      const activeEng = svc && svc.settings && svc.settings.tts ? svc.settings.tts.engine : 'windows';
      return {
        platform: process.platform,
        available: WIN || Boolean(svc),
        outDir,
        engine: counters.lastEngine || activeEng,
        ok: counters.ok,
        failed: counters.failed,
        pruned: counters.pruned || 0,
        lastAt: counters.lastAt,
        lastError: counters.lastError,
        lastChars: counters.lastChars,
      };
    },
  };
}
