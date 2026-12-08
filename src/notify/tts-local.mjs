// src/notify/tts-local.mjs —— 本机语音合成：Windows 自带的 System.Speech（SAPI），输出 WAV。
//
// ★ 和 src/voice/tts.mjs 的区别（那个是 QQ 语音条用的，这里不改它）：
//   · 这里连输出路径都不进命令行 —— 语音名、语速、文字全在 stdin 的 JSON 里，
//     合成结果直接写进内存流，以 base64 从 stdout 回来，不落临时文件、不留残余；
//   · 要能选语音、调语速、列出本机语音，设置页要用。
// ★ 非 Windows：available() = false，合成直接报「不可用」，不假装能用。
// ★ 语音名留空 = 系统默认；但要念的文字里有中文、而默认语音不是中文时，
//   自动换成本机装着的第一个中文语音 —— 英文语音念中文基本是在跳字，那不叫「默认」，叫坏了。

import { runPowerShell, parseEnvelope } from './powershell.mjs';
import { normalizeWav } from './wav.mjs';

// ★ 固定脚本：不含任何用户数据。用字符串数组拼，避免 JS 模板串与 PowerShell 的 $ / 反引号互相干扰。
export const SAPI_SCRIPT = [
  "$ErrorActionPreference = 'Stop'",
  "$ProgressPreference = 'SilentlyContinue'",
  'try {',
  '  $stdin = [Console]::OpenStandardInput()',
  '  $raw = New-Object System.IO.MemoryStream',
  '  $stdin.CopyTo($raw)',
  '  $req = [System.Text.Encoding]::UTF8.GetString($raw.ToArray()) | ConvertFrom-Json',
  '  Add-Type -AssemblyName System.Speech',
  '  $synth = New-Object System.Speech.Synthesis.SpeechSynthesizer',
  '  try {',
  "    if ([string]$req.op -eq 'voices') {",
  '      $list = @($synth.GetInstalledVoices() | Where-Object { $_.Enabled } | ForEach-Object {',
  '        $vi = $_.VoiceInfo',
  '        [pscustomobject]@{ name = [string]$vi.Name; culture = [string]$vi.Culture.Name; gender = [string]$vi.Gender; age = [string]$vi.Age }',
  '      })',
  '      $json = ConvertTo-Json -InputObject $list -Compress -Depth 3',
  "      [Console]::Out.Write('OK:' + [Convert]::ToBase64String([System.Text.Encoding]::UTF8.GetBytes([string]$json)))",
  '    } else {',
  '      $voice = [string]$req.voice',
  '      if ($voice) {',
  '        $synth.SelectVoice($voice)',
  "      } elseif ($req.preferZh -and ([string]$synth.Voice.Culture.Name -notlike 'zh*')) {",
  "        $zh = $synth.GetInstalledVoices() | Where-Object { $_.Enabled -and ([string]$_.VoiceInfo.Culture.Name -like 'zh*') } | Select-Object -First 1",
  '        if ($zh) { $synth.SelectVoice($zh.VoiceInfo.Name) }',
  '      }',
  '      $synth.Rate = [int]$req.rate',
  '      if ($null -ne $req.volume) { $synth.Volume = [Math]::Max(0, [Math]::Min(100, [int]$req.volume)) }',
  '      $wav = New-Object System.IO.MemoryStream',
  '      $synth.SetOutputToWaveStream($wav)',
  '      $synth.Speak([string]$req.text)',
  '      $synth.SetOutputToNull()',
  "      if ($wav.Length -gt [int64]$req.maxBytes) { throw 'AS_TOO_LONG' }",
  "      [Console]::Out.Write('OK:' + [Convert]::ToBase64String($wav.ToArray()))",
  '    }',
  '  } finally { $synth.Dispose() }',
  '} catch {',
  "  [Console]::Out.Write('ERR:' + [Convert]::ToBase64String([System.Text.Encoding]::UTF8.GetBytes([string]$_.Exception.Message)))",
  '  exit 1',
  '}',
].join('\n');

const CJK_RE = /[\u3400-\u9fff\uf900-\ufaff]/;
// ★ 合成结果的上限（原始 WAV 字节）：在 PowerShell 里、转 base64 之前就判。
//   500 字 + 最慢语速大约 7 分钟、18 MB；全是表情符号的 500 字能到 90 MB —— 不在这里拦的话，
//   PowerShell 要先攒出上百 MB 的 base64 字符串，才被 stdout 的 32 MB 上限掐掉，最后只报一句「输出过大」。
export const LOCAL_WAV_MAX_BYTES = 20 * 1024 * 1024;

function codeErr(code, message) {
  const e = new Error(message);
  e.code = code;
  return e;
}

/**
 * 组一次调用（纯函数，测试直接看它）：脚本是常量，数据只在 stdin。
 * @returns {{ script: string, stdin: string }}
 */
export function buildSapiRequest({ op = 'speak', text = '', voice = '', rate = 0, volume = 100 } = {}) {
  if (op === 'voices') return { script: SAPI_SCRIPT, stdin: JSON.stringify({ op: 'voices' }) };
  const t = String(text);
  const vol = Math.max(0, Math.min(100, Math.trunc(Number(volume ?? 100))));
  return {
    script: SAPI_SCRIPT,
    stdin: JSON.stringify({ op: 'speak', text: t, voice: String(voice || ''), rate: Math.trunc(Number(rate) || 0), volume: vol, preferZh: CJK_RE.test(t), maxBytes: LOCAL_WAV_MAX_BYTES }),
  };
}

export function createLocalTts({
  platform = process.platform,
  run = runPowerShell,
  timeoutMs = 45000,
  voicesTtlMs = 5 * 60 * 1000,
  refreshFloorMs = 3000,
  now = Date.now,
} = {}) {
  let voicesMemo = null;      // { at, value }
  let voicesInflight = null;

  function available() {
    return platform === 'win32';
  }

  /** 文字 → 规整过的 16-bit PCM WAV。失败抛带 code 的错误（TTS_UNAVAILABLE / TTS_FAILED）。 */
  async function synth({ text, voice = '', rate = 0, volume = 100 } = {}) {
    if (!available()) throw codeErr('TTS_UNAVAILABLE', '本机语音合成只支持 Windows');
    const req = buildSapiRequest({ op: 'speak', text, voice, rate, volume });
    const r = await run({ script: req.script, stdin: req.stdin, timeoutMs });
    const env = parseEnvelope(r);
    if (!env.ok && env.error === 'AS_TOO_LONG') {
      throw codeErr('TTS_FAILED', '本机合成出来的语音太长（超过 ' + Math.round(LOCAL_WAV_MAX_BYTES / 1048576) + ' MB，约 8 分钟）：把文字写短一些，或把语速调快');
    }
    if (!env.ok) throw codeErr('TTS_FAILED', '本机语音合成失败：' + env.error);
    if (!env.data || !env.data.length) throw codeErr('TTS_FAILED', '本机语音合成失败：没有生成声音');
    try {
      return normalizeWav(env.data).buf;
    } catch (e) {
      // ★ 只有标点、符号的文字（「。。。」）SAPI 会交回一段没有样本的 WAV：说人话，别说「WAV 不对」
      if (e && e.code === 'WAV_EMPTY') throw codeErr('TTS_FAILED', '本机语音合成没念出任何声音：文字里可能只有标点或符号');
      throw codeErr('TTS_FAILED', '本机语音合成返回的 WAV 不对：' + String((e && e.message) || e));
    }
  }

  async function listVoices() {
    const r = await run({ ...buildSapiRequest({ op: 'voices' }), timeoutMs: Math.min(timeoutMs, 30000) });
    const env = parseEnvelope(r);
    if (!env.ok) return { available: false, local: [], error: '列不出本机语音：' + env.error };
    let arr;
    try { arr = JSON.parse(env.data.toString('utf8')); } catch { arr = null; }
    if (!Array.isArray(arr)) arr = arr && typeof arr === 'object' ? [arr] : [];
    const local = arr
      .filter((v) => v && typeof v.name === 'string' && v.name)
      .map((v) => ({ name: v.name, culture: String(v.culture || ''), gender: String(v.gender || '') }));
    return { available: true, local };
  }

  /**
   * 本机语音清单（5 分钟缓存：每次开设置页都起一个 PowerShell 不值得）。
   * ★ 强制刷新也至少隔 refreshFloorMs：GET 不要令牌，跨站页面一个 <img src=…?refresh=1> 循环
   *   就能让内核一个接一个地起 PowerShell。人点「刷新」不会快到这个程度。
   */
  async function voices({ refresh = false } = {}) {
    if (!available()) return { available: false, local: [], error: '本机语音合成只支持 Windows' };
    const fresh = voicesMemo && now() - voicesMemo.fetchedAt < refreshFloorMs;
    if (voicesMemo && (fresh || (!refresh && now() - voicesMemo.at < voicesTtlMs))) return voicesMemo.value;
    if (voicesInflight) return voicesInflight;
    voicesInflight = listVoices()
      .then((value) => {
        // 失败的结果只记 10 秒：装好语音包再点「刷新」就能看到，不用等 5 分钟
        voicesMemo = { at: value.available ? now() : now() - voicesTtlMs + 10000, fetchedAt: now(), value };
        return value;
      })
      .finally(() => { voicesInflight = null; });
    return voicesInflight;
  }

  return { available, synth, voices };
}
