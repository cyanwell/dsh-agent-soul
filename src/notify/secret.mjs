// src/notify/secret.mjs —— 语音接口的 API 密钥：和模型密钥同一种存法，绝不明文落盘。
//
// ★ 内核现有的存法（server.mjs 的 runSecretStore + config.mjs 的 resolveApiKeyRef）：
//   <安装根>/runtime/SecretStore.exe 用 Windows DPAPI（CurrentUser）加密，
//   密文放在 <安装根>/data/secrets/<providerId>.dpapi，熵 = "AgentSoul/SecretStore/v1/" + providerId；
//   秘密只走 stdin / stdout，命令行里没有它。
//   这里用同一个程序、同一个目录，provider 固定为 notify-tts。
// ★ 开发目录里没有编译好的 SecretStore.exe 时，退到 PowerShell 直接调 DPAPI ——
//   **同一种算法、同一个熵、同一个文件位置**，写出来的密文 SecretStore.exe 也解得开（反之亦然）。
//   密钥照样只走 stdin，命令行里只有固定脚本的 base64。
// ★ 都不行（非 Windows）：拒绝保存并说明，**不退回明文**。可以改用环境变量 AGENT_SOUL_TTS_KEY。
// ★ 解开的密钥只留在内存里；任何接口都只回「有没有」「从哪来」。

import fs from 'node:fs';
import path from 'node:path';
import { spawn } from 'node:child_process';
import { secretStorePath } from '../config.mjs';
import { runPowerShell, parseEnvelope } from './powershell.mjs';

export const TTS_KEY_PROVIDER = 'notify-tts';
export const TTS_KEY_ENV = 'AGENT_SOUL_TTS_KEY';
export const BREEZEBLUE_KEY_PROVIDER = 'notify-tts-breezeblue';
export const BREEZEBLUE_KEY_ENV = 'AGENT_SOUL_BREEZEBLUE_KEY';
const ENTROPY_PREFIX = 'AgentSoul/SecretStore/v1/';

// ★ 固定脚本：密钥、文件路径都从 stdin 的 JSON 里来。
export const DPAPI_SCRIPT = [
  "$ErrorActionPreference = 'Stop'",
  "$ProgressPreference = 'SilentlyContinue'",
  'try {',
  '  $stdin = [Console]::OpenStandardInput()',
  '  $raw = New-Object System.IO.MemoryStream',
  '  $stdin.CopyTo($raw)',
  '  $req = [System.Text.Encoding]::UTF8.GetString($raw.ToArray()) | ConvertFrom-Json',
  '  Add-Type -AssemblyName System.Security',
  '  $entropy = [System.Text.Encoding]::UTF8.GetBytes([string]$req.entropy)',
  '  $scope = [System.Security.Cryptography.DataProtectionScope]::CurrentUser',
  "  if ([string]$req.op -eq 'set') {",
  '    $plain = [System.Text.Encoding]::UTF8.GetBytes([string]$req.secret)',
  '    $blob = [System.Security.Cryptography.ProtectedData]::Protect($plain, $entropy, $scope)',
  '    [void][System.IO.Directory]::CreateDirectory([System.IO.Path]::GetDirectoryName([string]$req.file))',
  '    [System.IO.File]::WriteAllBytes([string]$req.file, $blob)',
  "    [Console]::Out.Write('OK:')",
  "  } elseif ([string]$req.op -eq 'get') {",
  '    $plain = [System.Security.Cryptography.ProtectedData]::Unprotect([System.IO.File]::ReadAllBytes([string]$req.file), $entropy, $scope)',
  "    [Console]::Out.Write('OK:' + [Convert]::ToBase64String($plain))",
  '  } else {',
  "    throw 'unknown op'",
  '  }',
  '} catch {',
  "  [Console]::Out.Write('ERR:' + [Convert]::ToBase64String([System.Text.Encoding]::UTF8.GetBytes([string]$_.Exception.Message)))",
  '  exit 1',
  '}',
].join('\n');

/** 密文文件的位置 —— 与 SecretStore.exe 的 SecretPath(root, provider) 一致。 */
export function secretFileOf(root, provider = TTS_KEY_PROVIDER) {
  return path.join(root, 'data', 'secrets', provider + '.dpapi');
}

/** 调 SecretStore.exe：秘密只走 stdin；失败原因里不带秘密。 */
function runSecretStoreExe(exe, argv, stdinText, timeoutMs = 15000) {
  return new Promise((resolve) => {
    let out = '';
    let err = '';
    let done = false;
    const finish = (r) => { if (!done) { done = true; clearTimeout(timer); resolve(r); } };
    let cp;
    try {
      cp = spawn(exe, argv, { windowsHide: true, stdio: ['pipe', 'pipe', 'pipe'] });
    } catch (e) {
      resolve({ ok: false, error: String((e && e.message) || e) });
      return;
    }
    const timer = setTimeout(() => { try { cp.kill(); } catch { /* ignore */ } finish({ ok: false, error: '超时' }); }, timeoutMs);
    cp.stdout.on('data', (d) => { out += d; });
    cp.stderr.on('data', (d) => { if (err.length < 4000) err += d; });
    cp.on('error', (e) => finish({ ok: false, error: String((e && e.message) || e) }));
    cp.on('close', (code) => {
      if (code === 0) finish({ ok: true, out });
      else finish({ ok: false, error: (err || ('退出码 ' + code)).trim().split('\n')[0].slice(0, 200) });
    });
    try { cp.stdin.on('error', () => {}); cp.stdin.end(stdinText == null ? '' : String(stdinText)); } catch { /* ignore */ }
  });
}

/**
 * @param {object} o
 * @param {string} o.root        安装根（appRoot()）—— SecretStore 的 --root
 * @param {string} [o.exePath]   SecretStore.exe 路径（默认 secretStorePath(root)；测试可指定）
 * @param {object} [o.env]       环境变量表（测试可注入）
 */
export function createKeyStore({
  root,
  provider = TTS_KEY_PROVIDER,
  envVar = TTS_KEY_ENV,
  env = process.env,
  platform = process.platform,
  exePath,
  runExe = runSecretStoreExe,
  runPs = runPowerShell,
} = {}) {
  const file = secretFileOf(root, provider);
  const exe = exePath !== undefined ? exePath : secretStorePath(root);
  let memo = null;   // { value }：解开过一次就记在内存里（只在内存）

  const envValue = () => {
    const v = env && envVar && env[envVar];
    return typeof v === 'string' && v.trim() ? v.trim() : '';
  };
  const exeOk = () => { try { return Boolean(exe) && fs.statSync(exe).isFile(); } catch { return false; } };
  const fileOk = () => { try { return fs.statSync(file).isFile(); } catch { return false; } };

  /** 'env' | 'dpapi' | 'none' —— 只是来源标签，不含秘密。 */
  function source() {
    if (envValue()) return 'env';
    if (fileOk()) return 'dpapi';
    return 'none';
  }
  function has() { return source() !== 'none'; }
  /** 现在用哪条路加解密（给状态页看）。 */
  function backend() { return exeOk() ? 'secretstore' : (platform === 'win32' ? 'powershell-dpapi' : 'none'); }

  async function viaPs(op, extra) {
    const r = await runPs({
      script: DPAPI_SCRIPT,
      stdin: JSON.stringify({ op, file, entropy: ENTROPY_PREFIX + provider, ...extra }),
      timeoutMs: 35000,
    });
    return parseEnvelope(r);
  }

  /** 取明文（只给要真的发请求的那一处用）。没有就回 ''。 */
  async function get() {
    const e = envValue();
    if (e) return e;
    if (memo) return memo.value;
    if (!fileOk()) return '';
    if (exeOk()) {
      const r = await runExe(exe, ['get', '--provider', provider, '--root', root], null);
      if (!r.ok) throw new Error('读不出语音接口密钥（SecretStore）：' + r.error);
      memo = { value: String(r.out || '').replace(/\r?\n$/, '') };
      return memo.value;
    }
    if (platform !== 'win32') throw new Error('这台机器没有 DPAPI，解不开已保存的密钥（可改用环境变量 ' + envVar + '）');
    const env2 = await viaPs('get');
    if (!env2.ok) throw new Error('读不出语音接口密钥（DPAPI）：' + env2.error);
    memo = { value: env2.data.toString('utf8') };
    return memo.value;
  }

  async function set(value) {
    const v = String(value == null ? '' : value).trim();
    if (!v) throw new Error('密钥是空的');
    if (exeOk()) {
      const r = await runExe(exe, ['set', '--provider', provider, '--root', root], v);
      if (!r.ok) throw new Error('密钥没存进去（SecretStore）：' + r.error);
    } else if (platform === 'win32') {
      const r = await viaPs('set', { secret: v });
      if (!r.ok) throw new Error('密钥没存进去（DPAPI）：' + r.error);
    } else {
      throw new Error('这台机器没有 DPAPI，不能加密保存密钥（不会退回明文）；可以改用环境变量 ' + envVar);
    }
    memo = { value: v };
  }

  async function clear() {
    memo = null;
    if (exeOk()) {
      const r = await runExe(exe, ['delete', '--provider', provider, '--root', root], null);
      if (!r.ok) throw new Error('删不掉已保存的密钥（SecretStore）：' + r.error);
      return;
    }
    try { fs.unlinkSync(file); }
    catch (e) { if (!e || e.code !== 'ENOENT') throw new Error('删不掉已保存的密钥：' + String((e && e.message) || e)); }
  }

  return { has, source, backend, get, set, clear, file };
}
