// dist-sign.mjs —— 发布产物的代码签名（可选）与 SHA256 校验和（必做）
//
// ★ 为什么要有（2026-12-02 审阅）：
//   1.2.5 的 AgentSoul.exe、runtime/SecretStore.exe、AgentSoul-Setup-*.exe 全部未签名。
//   用户双击会被 SmartScreen 拦，也无从确认下载到的文件没被改过。
//   ① 校验和不需要任何证书 —— 每次发版都必须生成，并随 Release 一起贴出来；
//   ② 代码签名需要开发者自己的证书 —— 配了就签、签完就验；没配就**明说「未签名」**，
//      不静默跳过（--require-signing 时直接失败，正式发版建议加上）。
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

/**
 * 签一组文件并逐个验签。任何一步失败都抛错（不吞）。
 * ★ 2026-12-02 复核修：execFileSync 失败时的 Error.message 是「Command failed: <整条命令>」——
 *   PFX 模式下那条命令里有 /p <密码>，原样抛出去就进了控制台 / CI 日志。这里只报退出码与文件名。
 *   （密码出现在 signtool 的命令行参数里，本机其他进程仍能看到 —— 能用证书库指纹模式就别用 PFX。）
 */
export function signFiles(files, cfg, { signtool = findSigntool(), log = () => {}, exec = execFileSync } = {}) {
  if (!cfg || !cfg.enabled) throw new Error('signing not configured');
  if (!signtool) throw new Error('找不到 signtool.exe（装 Windows SDK，或设 SIGNTOOL）');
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
    log('  ✓ 已签名并验签：' + path.basename(f));
  }
}

/**
 * zip 里的条目名（读中央目录；不依赖 PowerShell）。分隔符统一成 /（PS 5.1 的 Compress-Archive 会写 \）。
 * 只支持非 ZIP64 的包 —— 本项目的产物都在 4 GB 以内；遇到 ZIP64 标记就抛错，不猜。
 */
export function zipEntryNames(file) {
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
    names.push(buf.toString('utf8', p + 46, p + 46 + nameLen).replace(/\\/g, '/'));
    p += 46 + nameLen + extraLen + commentLen;
  }
  return names;
}

/**
 * 二进制里有没有「某个人的用户目录」这种路径（ASCII 与 UTF-16LE 两种编码都扫）。
 * 典型来源：Rust 的 panic 位置字符串会带 C:\Users\<编译者>\.cargo\registry\...（strip=symbols 去不掉），
 * .NET 的 PDB 路径、node 原生模块的构建路径。返回去重后的命中（最多 20 条）。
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
 * 写 SHA256SUMS（与 `sha256sum -c` 兼容的「<hash> *<文件名>」格式），返回写入的行。
 * ★ 头部注释写明签名状态 —— 「没签名」要让下载的人看得见，不是只有打包的人知道。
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
