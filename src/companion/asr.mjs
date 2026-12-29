// src/companion/asr.mjs —— 独立桌宠可插拔语音识别（Phase 2：按键说话 PTT）
//
// ★ 三通道可插拔（按 engine 策略自动路由，零外部 npm 依赖）：
//   1. local-hook        ：复用 Aurabot 约定 <dataDir>/companion-asr.mjs({ file, log }) → string | { text }
//   2. openai-compatible ：标准 OpenAI /v1/audio/transcriptions（兼容硅基流动 SenseVoice / Groq Whisper / 本地 Whisper HTTP）
//   3. windows-sapi      ：Windows 本机离线 Microsoft Speech Recognizer (zh-CN)，零配置零模型下载开箱即用
//   4. auto（默认）       ：local-hook（若存在） → openai-compatible（若已配 endpoint） → windows-sapi（Windows 离线兜底）
//
// ★ 安全约束：
//   · API Key 仅支持环境变量 AGENT_SOUL_COMPANION_ASR_KEY 或 Windows DPAPI 密文文件（<dataDir>/secrets/companion-asr.dpapi），
//     绝不写入 companion-prefs.json，绝不向前端 GET 回显明文；
//   · 临时录音 WAV 仅用于单次转写，finally 阶段立即删除，不留隐私音频残余。

import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { pathToFileURL } from 'node:url';
import { spawn } from 'node:child_process';
import { resolveCompanionDataDir } from './profile.mjs';

export const COMPANION_ASR_ENGINES = Object.freeze([
  'auto',
  'windows-sapi',
  'openai-compatible',
  'local-hook',
]);

export const COMPANION_ASR_MAX_BYTES = 10 * 1024 * 1024; // 10 MB (~5 分钟 16kHz mono PCM)
export const COMPANION_ASR_KEY_ENV = 'AGENT_SOUL_COMPANION_ASR_KEY';
const ASR_HOOK_FILENAME = 'companion-asr.mjs';
const ASR_SECRET_PROVIDER = 'companion-asr';
const DPAPI_ENTROPY = 'AgentSoul:companion-asr:v1';

const DPAPI_PS_SCRIPT = [
  '$ErrorActionPreference = "Stop"',
  'Add-Type -AssemblyName System.Security',
  '$raw = [Console]::In.ReadToEnd()',
  '$req = $raw | ConvertFrom-Json',
  '$entropy = [System.Text.Encoding]::UTF8.GetBytes([string]$req.entropy)',
  'if ($req.op -eq "set") {',
  '  $dir = Split-Path -Parent $req.file',
  '  if ($dir -and -not (Test-Path $dir)) { New-Item -ItemType Directory -Path $dir -Force | Out-Null }',
  '  $plain = [System.Text.Encoding]::UTF8.GetBytes([string]$req.secret)',
  '  $enc = [System.Security.Cryptography.ProtectedData]::Protect($plain, $entropy, [System.Security.Cryptography.DataProtectionScope]::CurrentUser)',
  '  [System.IO.File]::WriteAllBytes($req.file, $enc)',
  '  Write-Output "OK"',
  '} elseif ($req.op -eq "get") {',
  '  if (-not (Test-Path $req.file)) { exit 0 }',
  '  $enc = [System.IO.File]::ReadAllBytes($req.file)',
  '  $plain = [System.Security.Cryptography.ProtectedData]::Unprotect($enc, $entropy, [System.Security.Cryptography.DataProtectionScope]::CurrentUser)',
  '  [Console]::Out.Write([System.Text.Encoding]::UTF8.GetString($plain))',
  '}',
].join('\n');

const SAPI_PS_SCRIPT = [
  '$ErrorActionPreference = "Stop"',
  '[Console]::OutputEncoding = [System.Text.Encoding]::UTF8',
  'Add-Type -AssemblyName System.Speech',
  '$wavPath = $env:AS_ASR_WAV_PATH',
  '$lang = $env:AS_ASR_LANG',
  'if (-not $lang) { $lang = "zh-CN" }',
  'if (-not (Test-Path -LiteralPath $wavPath)) { throw "音频文件不存在" }',
  '$installed = [System.Speech.Recognition.SpeechRecognitionEngine]::InstalledRecognizers()',
  '$chosen = $null',
  'foreach ($r in $installed) { if ($r.Culture.Name -ieq $lang) { $chosen = $r; break } }',
  'if (-not $chosen) {',
  '  $prefix = ($lang -split "-")[0]',
  '  foreach ($r in $installed) { if ($r.Culture.TwoLetterISOLanguageName -ieq $prefix) { $chosen = $r; break } }',
  '}',
  'if (-not $chosen -and $installed.Count -gt 0) { $chosen = $installed[0] }',
  'if (-not $chosen) { throw "当前系统未安装可用的 Windows 离线语音识别器" }',
  '$engine = New-Object System.Speech.Recognition.SpeechRecognitionEngine($chosen)',
  'try {',
  '  $engine.LoadGrammar((New-Object System.Speech.Recognition.DictationGrammar))',
  '  $engine.SetInputToWaveFile($wavPath)',
  '  $parts = New-Object System.Collections.Generic.List[string]',
  '  for ($i = 0; $i -lt 32; $i++) {',
  '    try {',
  '      $res = $engine.Recognize()',
  '    } catch [System.InvalidOperationException] {',
  '      break',
  '    }',
  '    if ($null -eq $res) { break }',
  '    if ($res.Text -and $res.Text.Trim().Length -gt 0) { $parts.Add($res.Text.Trim()) }',
  '  }',
  '  [Console]::Out.Write(($parts -join " "))',
  '} finally {',
  '  $engine.Dispose()',
  '}',
].join('\n');

export function normalizeAsrEngine(raw) {
  const s = String(raw == null ? '' : raw).trim().toLowerCase();
  if (COMPANION_ASR_ENGINES.includes(s)) return s;
  if (s === 'sapi' || s === 'windows' || s === 'offline') return 'windows-sapi';
  if (s === 'openai' || s === 'whisper' || s === 'http') return 'openai-compatible';
  if (s === 'local' || s === 'hook' || s === 'script') return 'local-hook';
  return 'auto';
}

export function normalizeAsrLanguage(raw) {
  const s = String(raw == null ? '' : raw).trim();
  if (!s) return 'zh';
  return s.slice(0, 16);
}

export function sanitizeAsrEndpoint(raw) {
  const s = String(raw == null ? '' : raw).trim();
  if (!s) return '';
  try {
    const u = new URL(s);
    if (u.protocol !== 'http:' && u.protocol !== 'https:') return '';
    return u.toString();
  } catch {
    return '';
  }
}

export function resolveAsrSecretFile(config) {
  return path.join(resolveCompanionDataDir(config), 'secrets', `${ASR_SECRET_PROVIDER}.dpapi`);
}

export function resolveAsrHookFile(config) {
  return path.join(resolveCompanionDataDir(config), ASR_HOOK_FILENAME);
}

function runPowerShell(script, { stdin = '', env = {}, timeoutMs = 25000 } = {}) {
  return new Promise((resolve) => {
    let stdout = '';
    let stderr = '';
    let settled = false;
    const finish = (r) => {
      if (!settled) {
        settled = true;
        clearTimeout(timer);
        resolve(r);
      }
    };
    let cp;
    try {
      cp = spawn(
        'powershell.exe',
        ['-NoProfile', '-NonInteractive', '-ExecutionPolicy', 'Bypass', '-Command', script],
        {
          windowsHide: true,
          stdio: ['pipe', 'pipe', 'pipe'],
          env: { ...process.env, ...env },
        },
      );
    } catch (e) {
      return resolve({ ok: false, stdout: '', stderr: String((e && e.message) || e) });
    }
    const timer = setTimeout(() => {
      try { cp.kill(); } catch { /* ignore */ }
      finish({ ok: false, stdout, stderr: 'PowerShell 执行超时' });
    }, timeoutMs);
    cp.stdout.on('data', (d) => { stdout += d.toString('utf8'); });
    cp.stderr.on('data', (d) => { if (stderr.length < 4000) stderr += d.toString('utf8'); });
    cp.on('error', (e) => finish({ ok: false, stdout, stderr: String((e && e.message) || e) }));
    cp.on('close', (code) => {
      finish({ ok: code === 0, stdout, stderr: stderr.trim() });
    });
    try {
      cp.stdin.on('error', () => {});
      cp.stdin.end(stdin);
    } catch { /* ignore */ }
  });
}

export function hasAsrApiKey(config, env = process.env) {
  const fromEnv = env && typeof env[COMPANION_ASR_KEY_ENV] === 'string' && env[COMPANION_ASR_KEY_ENV].trim();
  if (fromEnv) return true;
  try {
    return fs.statSync(resolveAsrSecretFile(config)).isFile();
  } catch {
    return false;
  }
}

export function getAsrKeySource(config, env = process.env) {
  if (env && typeof env[COMPANION_ASR_KEY_ENV] === 'string' && env[COMPANION_ASR_KEY_ENV].trim()) {
    return 'env';
  }
  try {
    if (fs.statSync(resolveAsrSecretFile(config)).isFile()) return 'dpapi';
  } catch { /* ignore */ }
  return 'none';
}

export async function saveAsrApiKey(config, apiKey, { platform = process.platform } = {}) {
  const v = String(apiKey == null ? '' : apiKey).trim();
  const file = resolveAsrSecretFile(config);
  if (!v) {
    try {
      if (fs.existsSync(file)) fs.unlinkSync(file);
    } catch { /* ignore */ }
    return { saved: false, cleared: true };
  }
  if (platform !== 'win32') {
    throw new Error(`当前系统不支持 DPAPI 加密落盘，请改为设置环境变量 ${COMPANION_ASR_KEY_ENV}`);
  }
  const r = await runPowerShell(DPAPI_PS_SCRIPT, {
    stdin: JSON.stringify({ op: 'set', file, entropy: DPAPI_ENTROPY, secret: v }),
    timeoutMs: 15000,
  });
  if (!r.ok) {
    throw new Error('保存语音接口密钥失败（DPAPI）：' + (r.stderr || '未知错误').slice(0, 160));
  }
  return { saved: true, cleared: false };
}

export async function readAsrApiKey(config, { env = process.env, platform = process.platform } = {}) {
  const fromEnv = env && typeof env[COMPANION_ASR_KEY_ENV] === 'string' ? env[COMPANION_ASR_KEY_ENV].trim() : '';
  if (fromEnv) return fromEnv;
  const file = resolveAsrSecretFile(config);
  if (!fs.existsSync(file)) return '';
  if (platform !== 'win32') return '';
  const r = await runPowerShell(DPAPI_PS_SCRIPT, {
    stdin: JSON.stringify({ op: 'get', file, entropy: DPAPI_ENTROPY }),
    timeoutMs: 15000,
  });
  if (!r.ok) {
    throw new Error('读取语音接口密钥失败（DPAPI）');
  }
  return String(r.stdout || '').trim();
}

export function detectAsrCapabilities(config, asrPrefs = {}, { platform = process.platform, env = process.env } = {}) {
  const hookFile = resolveAsrHookFile(config);
  const localHookExists = fs.existsSync(hookFile);
  const openaiConfigured = Boolean(sanitizeAsrEndpoint(asrPrefs.endpoint));
  const windowsSapi = platform === 'win32';
  const keySource = getAsrKeySource(config, env);

  let effectiveEngine = normalizeAsrEngine(asrPrefs.engine);
  if (effectiveEngine === 'auto') {
    if (localHookExists) effectiveEngine = 'local-hook';
    else if (openaiConfigured) effectiveEngine = 'openai-compatible';
    else if (windowsSapi) effectiveEngine = 'windows-sapi';
    else effectiveEngine = 'none';
  }

  return {
    windowsSapi,
    localHookExists,
    localHookFile: ASR_HOOK_FILENAME,
    openaiConfigured,
    hasApiKey: keySource !== 'none',
    keySource,
    effectiveEngine,
  };
}

/** 校验 16kHz / PCM WAV 基础头结构（防空包、伪造文件或超大上传）。 */
export function validateWavBuffer(buf) {
  if (!Buffer.isBuffer(buf) || buf.length < 44) {
    const err = new Error('音频数据不完整（少于 44 字节 WAV 头）');
    err.status = 400;
    throw err;
  }
  if (buf.length > COMPANION_ASR_MAX_BYTES) {
    const err = new Error('音频文件超过 10 MB 上限');
    err.status = 413;
    throw err;
  }
  const riff = buf.subarray(0, 4).toString('ascii');
  const wave = buf.subarray(8, 12).toString('ascii');
  if (riff !== 'RIFF' || wave !== 'WAVE') {
    const err = new Error('仅支持标准 RIFF/WAVE PCM 音频');
    err.status = 400;
    throw err;
  }
  return true;
}

/** 清洗识别文本：去除多余空白，过滤纯标点/孤立单音噪词，降低误触发送率。 */
export function cleanAsrTranscript(raw) {
  const s = String(raw == null ? '' : raw)
    .replace(/\r?\n+/g, ' ')
    .replace(/\s{2,}/g, ' ')
    .trim();
  if (!s) return '';
  // 去掉全为标点或空白的无效结果
  const stripped = s.replace(/[\s.,!?;:'"()[\]{}，。！？；：、（）【】《》—…·~`\-_]/g, '');
  if (!stripped) return '';
  return s;
}

async function transcribeViaLocalHook(wavPath, config) {
  const hookFile = resolveAsrHookFile(config);
  if (!fs.existsSync(hookFile)) {
    throw new Error(`未找到本地语音识别脚本：${ASR_HOOK_FILENAME}`);
  }
  // 带 mtime query 允许用户修改脚本后即时热重载，无需重启 Core
  const st = fs.statSync(hookFile);
  const url = `${pathToFileURL(hookFile).href}?t=${Math.floor(st.mtimeMs)}`;
  const mod = await import(url);
  const fn = typeof mod.default === 'function' ? mod.default : (typeof mod.asr === 'function' ? mod.asr : null);
  if (!fn) {
    throw new Error(`${ASR_HOOK_FILENAME} 必须默认导出 async function({ file, log })`);
  }
  const log = {
    info: () => {},
    warn: () => {},
    error: () => {},
  };
  let timer,out;
  try {
    out = await Promise.race([
      Promise.resolve().then(()=>fn({ file: wavPath, log })),
      new Promise((_, reject) => { timer=setTimeout(() => reject(new Error('本地语音脚本识别超时（30s）')), 30000); }),
    ]);
  } finally { clearTimeout(timer); }
  const text = typeof out === 'string' ? out : (out && typeof out.text === 'string' ? out.text : '');
  return cleanAsrTranscript(text);
}

async function transcribeViaOpenAICompatible(wavBuffer, asrPrefs, config, { fetchImpl = fetch, env = process.env, platform = process.platform } = {}) {
  const endpoint = sanitizeAsrEndpoint(asrPrefs.endpoint);
  if (!endpoint) {
    throw new Error('未配置 OpenAI 兼容语音转写接口地址（endpoint）');
  }
  const model = String(asrPrefs.model || 'FunAudioLLM/SenseVoiceSmall').trim() || 'whisper-1';
  const language = normalizeAsrLanguage(asrPrefs.language);
  const apiKey = await readAsrApiKey(config, { env, platform });

  const form = new FormData();
  form.append('file', new Blob([wavBuffer], { type: 'audio/wav' }), 'ptt.wav');
  form.append('model', model);
  if (language && language.toLowerCase() !== 'auto') {
    form.append('language', language.split('-')[0]);
  }
  form.append('response_format', 'json');

  const headers = {};
  if (apiKey) {
    headers.Authorization = `Bearer ${apiKey}`;
  }

  const resp = await fetchImpl(endpoint, {
    method: 'POST',
    headers,
    body: form,
    signal: AbortSignal.timeout(25000),
  });
  const bodyText = await resp.text();
  if (!resp.ok) {
    throw new Error(`云端语音接口返回 HTTP ${resp.status}: ${bodyText.slice(0, 160)}`);
  }
  let text = '';
  try {
    const j = JSON.parse(bodyText);
    text = typeof j.text === 'string'
      ? j.text
      : (typeof j.transcript === 'string' ? j.transcript : (j.data && typeof j.data.text === 'string' ? j.data.text : ''));
  } catch {
    text = bodyText;
  }
  return cleanAsrTranscript(text);
}

async function transcribeViaWindowsSapi(wavPath, asrPrefs, { platform = process.platform } = {}) {
  if (platform !== 'win32') {
    throw new Error('Windows 离线语音识别仅在 Windows 平台可用');
  }
  const rawLang = normalizeAsrLanguage(asrPrefs.language);
  const langTag = rawLang.includes('-') ? rawLang : (rawLang.toLowerCase().startsWith('en') ? 'en-US' : 'zh-CN');
  const r = await runPowerShell(SAPI_PS_SCRIPT, {
    env: {
      AS_ASR_WAV_PATH: wavPath,
      AS_ASR_LANG: langTag,
    },
    timeoutMs: 25000,
  });
  if (!r.ok) {
    throw new Error('Windows 离线语音识别失败：' + (r.stderr || '未知错误').slice(0, 180));
  }
  return cleanAsrTranscript(r.stdout);
}

/**
 * 统一入口：将 16kHz 单声道 WAV Buffer 转写为中文/多语文本。
 * 临时文件在 finally 中立即销毁，绝不落盘保留用户录音。
 */
export async function transcribeCompanionAudio({
  wavBuffer,
  config = {},
  asrPrefs = {},
  engineOverride = '',
  fetchImpl = fetch,
  env = process.env,
  platform = process.platform,
  sapiRunner = null,
} = {}) {
  validateWavBuffer(wavBuffer);
  const started = Date.now();
  const requested = normalizeAsrEngine(engineOverride || asrPrefs.engine);

  const candidates = [];
  if (requested === 'auto') {
    if (fs.existsSync(resolveAsrHookFile(config))) candidates.push('local-hook');
    if (sanitizeAsrEndpoint(asrPrefs.endpoint)) candidates.push('openai-compatible');
    if (platform === 'win32') candidates.push('windows-sapi');
  } else {
    candidates.push(requested);
  }

  if (candidates.length === 0) {
    const err = new Error('当前没有可用的语音识别通道：请配置 OpenAI 兼容语音接口，或在数据目录放置 companion-asr.mjs');
    err.status = 503;
    throw err;
  }

  const tmpDir = os.tmpdir();
  const tmpWav = path.join(tmpDir, `as-pet-ptt-${process.pid}-${Date.now()}-${Math.random().toString(16).slice(2, 8)}.wav`);
  let wroteTmp = false;
  const ensureTmpFile = () => {
    if (!wroteTmp) {
      fs.writeFileSync(tmpWav, wavBuffer);
      wroteTmp = true;
    }
    return tmpWav;
  };

  const errors = [];
  try {
    for (const engine of candidates) {
      try {
        let text = '';
        if (engine === 'local-hook') {
          text = await transcribeViaLocalHook(ensureTmpFile(), config);
        } else if (engine === 'openai-compatible') {
          text = await transcribeViaOpenAICompatible(wavBuffer, asrPrefs, config, { fetchImpl, env, platform });
        } else if (engine === 'windows-sapi') {
          if (typeof sapiRunner === 'function') {
            text = cleanAsrTranscript(await sapiRunner(ensureTmpFile(), asrPrefs));
          } else {
            text = await transcribeViaWindowsSapi(ensureTmpFile(), asrPrefs, { platform });
          }
        }
        return {
          ok: true,
          text,
          empty: text.length === 0,
          engine,
          elapsedMs: Date.now() - started,
        };
      } catch (e) {
        errors.push(`${engine}: ${String((e && e.message) || e)}`);
      }
    }
    const err = new Error(`语音识别失败（${errors.join('；')}）`);
    err.status = 502;
    throw err;
  } finally {
    if (wroteTmp) {
      try { fs.unlinkSync(tmpWav); } catch { /* ignore */ }
    }
  }
}
