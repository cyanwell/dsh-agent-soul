// plugins/tieba-soul/lib/secret-store.mjs
// 贴吧 BDUSS 加密凭据存储：仅使用 Windows DPAPI（CurrentUser）落盘密文，
// 绝不将明文 BDUSS 写入 state.json、日志、命令行参数或 HTTP 响应。

import fs from 'node:fs';
import path from 'node:path';
import { spawn } from 'node:child_process';

export const BDUSS_ENV_VAR = 'TIEBA_BDUSS';
const DPAPI_ENTROPY = 'AgentSoul/TiebaSoul/v1/bduss';

const DPAPI_PS_SCRIPT = [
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
  '    $dir = [System.IO.Path]::GetDirectoryName([string]$req.file)',
  '    if ($dir) { [void][System.IO.Directory]::CreateDirectory($dir) }',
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

const ENCODED_PS_SCRIPT = Buffer.from(DPAPI_PS_SCRIPT, 'utf16le').toString('base64');

function runDpapiPowerShell(payload, timeoutMs = 25000) {
  return new Promise((resolve) => {
    let out = '';
    let err = '';
    let done = false;
    const finish = (r) => {
      if (!done) {
        done = true;
        clearTimeout(timer);
        resolve(r);
      }
    };
    let cp;
    try {
      cp = spawn(
        'powershell.exe',
        ['-NoProfile', '-NonInteractive', '-ExecutionPolicy', 'Bypass', '-EncodedCommand', ENCODED_PS_SCRIPT],
        { windowsHide: true, stdio: ['pipe', 'pipe', 'pipe'] },
      );
    } catch (e) {
      resolve({ ok: false, error: String(e?.message || e) });
      return;
    }
    const timer = setTimeout(() => {
      try { cp.kill(); } catch {}
      finish({ ok: false, error: 'DPAPI 操作超时' });
    }, timeoutMs);

    cp.stdout.on('data', (d) => { out += d; });
    cp.stderr.on('data', (d) => { if (err.length < 4000) err += d; });
    cp.on('error', (e) => finish({ ok: false, error: String(e?.message || e) }));
    cp.on('close', (code) => {
      const trimmed = out.trim();
      if (trimmed.startsWith('OK:')) {
        const b64 = trimmed.slice(3);
        const data = b64 ? Buffer.from(b64, 'base64') : Buffer.alloc(0);
        finish({ ok: true, data });
        return;
      }
      if (trimmed.startsWith('ERR:')) {
        let msg = 'DPAPI 错误';
        try { msg = Buffer.from(trimmed.slice(4), 'base64').toString('utf8'); } catch {}
        finish({ ok: false, error: msg.slice(0, 240) });
        return;
      }
      finish({ ok: false, error: (err || `PowerShell 退出码 ${code}`).trim().split('\n')[0].slice(0, 240) });
    });
    try {
      cp.stdin.on('error', () => {});
      cp.stdin.end(JSON.stringify(payload));
    } catch (e) {
      finish({ ok: false, error: String(e?.message || e) });
    }
  });
}

/**
 * 创建贴吧 BDUSS 加密凭据仓库。
 * 优先级：本地 DPAPI 密文文件 > 环境变量 TIEBA_BDUSS > 无。
 */
export function createBdussStore({
  pluginDataDir,
  env = process.env,
  platform = process.platform,
} = {}) {
  const file = path.join(pluginDataDir, 'secrets', 'tieba_bduss.dpapi');
  let memo = null; // 仅驻留内存，绝不序列化

  const envValue = () => {
    const v = env && env[BDUSS_ENV_VAR];
    return typeof v === 'string' && v.trim() ? v.trim() : '';
  };

  const fileOk = () => {
    try { return fs.statSync(file).isFile(); } catch { return false; }
  };

  function source() {
    if (fileOk()) return 'dpapi';
    if (envValue()) return 'env';
    return 'none';
  }

  function has() {
    return source() !== 'none';
  }

  function hasEnvFallback() {
    return Boolean(envValue());
  }

  function backend() {
    return platform === 'win32' ? 'windows-dpapi' : 'env-only';
  }

  async function get() {
    if (fileOk()) {
      if (memo && memo.source === 'dpapi') return memo.value;
      if (platform !== 'win32') {
        throw new Error('当前非 Windows 环境，无法解密 DPAPI 凭据，请改用环境变量 ' + BDUSS_ENV_VAR);
      }
      const r = await runDpapiPowerShell({ op: 'get', file, entropy: DPAPI_ENTROPY });
      if (!r.ok) throw new Error('读取已加密的贴吧凭据失败：' + r.error);
      const val = r.data.toString('utf8').trim();
      memo = { source: 'dpapi', value: val };
      return val;
    }
    const e = envValue();
    if (e) return e;
    return '';
  }

  async function set(rawBduss) {
    const v = String(rawBduss == null ? '' : rawBduss).replace(/[\r\n]/g, '').trim();
    if (!v) throw new Error('BDUSS 不能为空');
    if (v.length < 16) throw new Error('BDUSS 格式长度异常，请检查后重试');
    if (platform !== 'win32') {
      throw new Error('当前非 Windows 环境，拒绝明文落盘；请改用环境变量 ' + BDUSS_ENV_VAR);
    }
    const r = await runDpapiPowerShell({ op: 'set', file, entropy: DPAPI_ENTROPY, secret: v });
    if (!r.ok) throw new Error('加密保存贴吧凭据失败：' + r.error);
    memo = { source: 'dpapi', value: v };
  }

  async function clear() {
    memo = null;
    try {
      fs.unlinkSync(file);
    } catch (e) {
      if (!e || e.code !== 'ENOENT') {
        throw new Error('删除贴吧加密凭据失败：' + String(e?.message || e));
      }
    }
  }

  return { file, source, has, hasEnvFallback, backend, get, set, clear };
}
