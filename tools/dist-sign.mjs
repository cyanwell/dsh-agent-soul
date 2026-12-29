// dist-sign.mjs —— 发布产物的 POSIX ZIP 打包、中央目录自检、代码签名（可选）与 SHA256 校验和（必做）
//
// 配置（只读环境变量，不进 config.json、不进仓库）：
//   AGENT_SOUL_SIGN_THUMBPRINT     证书库里代码签名证书的 SHA1 指纹（推荐：私钥不落盘）
//   AGENT_SOUL_SIGN_PFX            或：.pfx 路径
//   AGENT_SOUL_SIGN_PFX_PASSWORD   .pfx 的密码（只传给 signtool，绝不打印）
//   AGENT_SOUL_SIGN_TIMESTAMP      RFC3161 时间戳服务，默认 http://timestamp.digicert.com
//   SIGNTOOL                       signtool.exe 路径（默认在 Windows Kits 里找最新版）
import fs from 'node:fs';
import path from 'node:path';
import crypto from 'node:crypto';
import { execFileSync } from 'node:child_process';

export function signingConfig(env = process.env) {
  const thumbprint = String(env.AGENT_SOUL_SIGN_THUMBPRINT || '').replace(/\s+/g, '');
  const pfx = String(env.AGENT_SOUL_SIGN_PFX || '');
  const timestampUrl = String(env.AGENT_SOUL_SIGN_TIMESTAMP || 'http://timestamp.digicert.com');
  if (thumbprint) return { enabled: true, mode: 'thumbprint', thumbprint, timestampUrl };
  if (pfx) return { enabled: true, mode: 'pfx', pfx, password: String(env.AGENT_SOUL_SIGN_PFX_PASSWORD || ''), timestampUrl };
  return { enabled: false, mode: null, timestampUrl, reason: '未配置 AGENT_SOUL_SIGN_THUMBPRINT / AGENT_SOUL_SIGN_PFX' };
}

/** 找 signtool：显式 SIGNTOOL > Windows Kits 里版本号最大的 x64 版。找不到返回 ''。 */
export function findSigntool(env = process.env) {
  if (env.SIGNTOOL && fs.existsSync(env.SIGNTOOL)) return env.SIGNTOOL;
  const kits = path.join(env['ProgramFiles(x86)'] || 'C:\\Program Files (x86)', 'Windows Kits', '10', 'bin');
  try {
    const vers = fs.readdirSync(kits).filter((d) => /^\d+\.\d+\.\d+\.\d+$/.test(d))
      .sort((a, b) => b.localeCompare(a, undefined, { numeric: true }));
    for (const v of vers) {
      const p = path.join(kits, v, 'x64', 'signtool.exe');
      if (fs.existsSync(p)) return p;
    }
  } catch {}
  return '';
}

/** signtool 的参数（不含文件名）。密码只出现在参数里，调用方不得打印这个数组。 */
export function signArgs(cfg) {
  const base = ['sign', '/fd', 'SHA256', '/tr', cfg.timestampUrl, '/td', 'SHA256'];
  if (cfg.mode === 'thumbprint') return [...base, '/sha1', cfg.thumbprint];
  if (cfg.mode === 'pfx') return [...base, '/f', cfg.pfx, ...(cfg.password ? ['/p', cfg.password] : [])];
  throw new Error('signing not configured');
}

/** 签一组文件并逐个验签（优先 signtool.exe；Windows 无 SDK 时自动回退 Set-AuthenticodeSignature）。任何一步失败都抛错，且绝不泄露命令行/密码。 */
export function signFiles(files, cfg, { signtool = findSigntool(), log = () => {}, exec = execFileSync } = {}) {
  if (!cfg || !cfg.enabled) throw new Error('signing not configured');
  if (signtool) {
    const run = (args, what, f) => {
      try {
        exec(signtool, args, { stdio: ['ignore', 'ignore', 'ignore'], windowsHide: true });
      } catch (e) {
        const code = e && (e.status != null ? e.status : e.code);
        throw new Error('signtool ' + what + ' 失败：' + path.basename(f) + '（退出码 ' + code + '；为避免泄露凭据，不打印命令行）');
      }
    };
    for (const f of files) {
      run([...signArgs(cfg), f], 'sign', f);
      run(['verify', '/pa', '/q', f], 'verify', f);
      log('  ✓ 已签名并验签（signtool）：' + path.basename(f));
    }
    return;
  }

  if (process.platform !== 'win32') {
    throw new Error('找不到 signtool.exe（装 Windows SDK，或设 SIGNTOOL）');
  }

  // Windows 无 SDK 兜底：使用系统内置 PowerShell Set-AuthenticodeSignature（凭据走环境变量，不落命令行）
  const psScript = [
    "$ErrorActionPreference = 'Stop'",
    "$cert = $null",
    "if ($env:AS_SIGN_MODE -eq 'thumbprint') {",
    // Search each certificate provider scope in order, preferring a
    // user certificate that has the requested thumbprint and a private key.
    "  foreach ($store in @('Cert:\\CurrentUser\\My', 'Cert:\\LocalMachine\\My')) {",
    "    $cert = Get-ChildItem -Path $store -CodeSigningCert -ErrorAction SilentlyContinue | Where-Object { $_.HasPrivateKey -and $_.Thumbprint -ieq $env:AS_SIGN_THUMB } | Select-Object -First 1",
    "    if ($cert) { break }",
    "  }",
    "} elseif ($env:AS_SIGN_MODE -eq 'pfx') {",
    "  $sec = if ($env:AS_SIGN_PASS) { ConvertTo-SecureString -String $env:AS_SIGN_PASS -AsPlainText -Force } else { $null }",
    "  $cert = New-Object System.Security.Cryptography.X509Certificates.X509Certificate2($env:AS_SIGN_PFX, $sec)",
    "}",
    "if (-not $cert) { throw '找不到匹配的代码签名证书' }",
    "$target = $env:AS_SIGN_FILE",
    "$sig = if ($env:AS_SIGN_TS) { Set-AuthenticodeSignature -FilePath $target -Certificate $cert -HashAlgorithm SHA256 -TimestampServer $env:AS_SIGN_TS } else { Set-AuthenticodeSignature -FilePath $target -Certificate $cert -HashAlgorithm SHA256 }",
    "if ($sig.Status -eq 'HashMismatch' -or $sig.Status -eq 'NotSigned') { throw ('签名状态异常: ' + $sig.Status) }",
  ].join('\n');

  // PowerShell 7 exports its PSModulePath to Node. Inheriting that value
  // in Windows PowerShell 5.1 can hide its Security module, including the
  // Cert: drive and Set-AuthenticodeSignature. Restore child defaults only.
  const windowsEnv = Object.fromEntries(
    Object.entries(process.env).filter(([key]) => key.toLowerCase() !== 'psmodulepath')
  );
  for (const f of files) {
    try {
      exec('powershell', ['-NoProfile', '-ExecutionPolicy', 'Bypass', '-Command', psScript], {
        env: {
          ...windowsEnv,
          AS_SIGN_MODE: cfg.mode,
          AS_SIGN_THUMB: cfg.thumbprint || '',
          AS_SIGN_PFX: cfg.pfx || '',
          AS_SIGN_PASS: cfg.password || '',
          AS_SIGN_TS: cfg.timestampUrl || '',
          AS_SIGN_FILE: path.resolve(f),
        },
        stdio: ['ignore', 'ignore', 'ignore'],
        windowsHide: true,
      });
    } catch (e) {
      const code = e && (e.status != null ? e.status : e.code);
      throw new Error('Authenticode 签名失败：' + path.basename(f) + '（退出码 ' + code + '；为避免泄露凭据，不打印命令行）');
    }
    log('  ✓ 已签名（Authenticode PowerShell）：' + path.basename(f));
  }
}

/**
 * 读取 ZIP Central Directory 的原始条目名（不做反斜杠替换 —— 用于硬断言零 `\` 条目）。
 * 只支持非 ZIP64（4 GB 以内）。
 */
export function zipRawEntryNames(file) {
  const buf = fs.readFileSync(file);
  let eocd = -1;
  for (let i = buf.length - 22; i >= Math.max(0, buf.length - 65557); i--) {
    if (buf.readUInt32LE(i) === 0x06054b50) { eocd = i; break; }
  }
  if (eocd < 0) throw new Error('不是 zip（找不到中央目录结尾）：' + file);
  const count = buf.readUInt16LE(eocd + 10);
  let p = buf.readUInt32LE(eocd + 16);
  if (count === 0xffff || p === 0xffffffff) throw new Error('ZIP64 不支持：' + file);
  const names = [];
  for (let k = 0; k < count; k++) {
    if (buf.readUInt32LE(p) !== 0x02014b50) throw new Error('中央目录损坏：' + file);
    const nameLen = buf.readUInt16LE(p + 28);
    const extraLen = buf.readUInt16LE(p + 30);
    const commentLen = buf.readUInt16LE(p + 32);
    names.push(buf.toString('utf8', p + 46, p + 46 + nameLen));
    p += 46 + nameLen + extraLen + commentLen;
  }
  return names;
}

/**
 * zip 里的条目名（分隔符归一化成 /）。
 */
export function zipEntryNames(file) {
  return zipRawEntryNames(file).map((n) => n.replace(/\\/g, '/'));
}

/**
 * 断言 ZIP Central Directory 中 0 条含反斜杠 `\` 的条目（彻底杜绝 Windows Compress-Archive Bug）。
 */
export function assertPosixZipEntries(file) {
  const raw = zipRawEntryNames(file);
  const bad = raw.filter((n) => n.includes('\\'));
  if (bad.length > 0) {
    throw new Error('ZIP 包含非 POSIX 反斜杠条目（' + bad.length + ' 条）：' + bad.slice(0, 5).join(', '));
  }
  return raw;
}

/**
 * 使用 .NET System.IO.Compression.ZipFile::Open 生成严格符合 ZIP 规范（全 POSIX `/` 分隔符）的归档。
 * 彻底替代 PowerShell 5.1 Compress-Archive（其会写入 `\` 分隔符导致跨平台解压与校验出错）。
 */
export function createPosixZip(sourceDir, outZipPath) {
  const absSrc = path.resolve(sourceDir);
  const absOut = path.resolve(outZipPath);
  if (!fs.existsSync(absSrc) || !fs.statSync(absSrc).isDirectory()) {
    throw new Error('createPosixZip: 源目录不存在：' + absSrc);
  }
  fs.mkdirSync(path.dirname(absOut), { recursive: true });
  if (fs.existsSync(absOut)) fs.rmSync(absOut, { force: true });

  const psScript = [
    "$ErrorActionPreference = 'Stop'",
    'Add-Type -AssemblyName System.IO.Compression',
    'Add-Type -AssemblyName System.IO.Compression.FileSystem',
    '$src = [System.IO.Path]::GetFullPath($env:AS_ZIP_SRC).TrimEnd("\\", "/")',
    '$out = [System.IO.Path]::GetFullPath($env:AS_ZIP_OUT)',
    'if (Test-Path -LiteralPath $out) { Remove-Item -LiteralPath $out -Force }',
    '$zip = [System.IO.Compression.ZipFile]::Open($out, [System.IO.Compression.ZipArchiveMode]::Create)',
    'try {',
    '  $prefixLen = $src.Length + 1',
    '  $files = [System.IO.Directory]::GetFiles($src, "*", [System.IO.SearchOption]::AllDirectories)',
    '  [Array]::Sort($files, [System.StringComparer]::Ordinal)',
    '  foreach ($f in $files) {',
    '    $rel = $f.Substring($prefixLen).Replace("\\", "/")',
    '    [void][System.IO.Compression.ZipFileExtensions]::CreateEntryFromFile($zip, $f, $rel, [System.IO.Compression.CompressionLevel]::Optimal)',
    '  }',
    '} finally {',
    '  $zip.Dispose()',
    '}',
  ].join('\n');

  execFileSync('powershell', ['-NoProfile', '-ExecutionPolicy', 'Bypass', '-Command', psScript], {
    env: { ...process.env, AS_ZIP_SRC: absSrc, AS_ZIP_OUT: absOut },
    stdio: ['ignore', 'pipe', 'pipe'],
    windowsHide: true,
  });

  if (!fs.existsSync(absOut)) throw new Error('createPosixZip: 未能产出 zip：' + absOut);
  return assertPosixZipEntries(absOut);
}

/**
 * 二进制里有没有「某个人的用户目录」这种路径（ASCII 与 UTF-16LE 两种编码都扫）。
 */
export function findUserPathsInBinary(file, { allow = /^(?:<[^>]+>|%[^%]+%|Public|Default|All Users|runneradmin|runner|VssAdministrator|cloudtest)$/i } = {}) {
  const buf = fs.readFileSync(file);
  const texts = [buf.toString('latin1'), buf.toString('utf16le'), buf.subarray(1).toString('utf16le')];
  const re = /(?:[A-Za-z]:[\\/]{1,2}Users[\\/]{1,2}|\/home\/|\/Users\/)([^\\/:*?"<>|\x00-\x1f]{1,64})[\\/]/g;
  const hits = new Set();
  for (const t of texts) {
    re.lastIndex = 0;
    let m;
    while ((m = re.exec(t)) !== null && hits.size < 20) {
      const name = m[1].trim();
      if (!name || allow.test(name)) continue;
      hits.add(m[0].slice(0, 120));
    }
  }
  return [...hits];
}

export function sha256File(p) {
  const h = crypto.createHash('sha256');
  const fd = fs.openSync(p, 'r');
  try {
    const buf = Buffer.allocUnsafe(1 << 20);
    let n;
    while ((n = fs.readSync(fd, buf, 0, buf.length, null)) > 0) h.update(buf.subarray(0, n));
  } finally { fs.closeSync(fd); }
  return h.digest('hex');
}

/**
 * 写 SHA256SUMS（与 `sha256sum -c` 兼容的 `<hash> *<文件名>` 格式），头部注明签名状态。
 */
export function writeChecksums(outFile, files, { signed = false, note = '' } = {}) {
  const lines = files.map((f) => sha256File(f) + ' *' + path.basename(f));
  const head = [
    '# SHA256 checksums — verify on Windows: Get-FileHash <file> -Algorithm SHA256',
    '# code signing: ' + (signed ? 'signed (Authenticode, SHA256 + RFC3161 timestamp)' : 'NOT signed' + (note ? ' — ' + note : '')),
  ];
  fs.writeFileSync(outFile, [...head, ...lines].join('\n') + '\n', 'utf8');
  return lines;
}
