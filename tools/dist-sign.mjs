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

/** 签一组文件并逐个验签。任何一步失败都抛错（不吞）。 */
export function signFiles(files, cfg, { signtool = findSigntool(), log = () => {} } = {}) {
  if (!cfg || !cfg.enabled) throw new Error('signing not configured');
  if (!signtool) throw new Error('找不到 signtool.exe（装 Windows SDK，或设 SIGNTOOL）');
  for (const f of files) {
    execFileSync(signtool, [...signArgs(cfg), f], { stdio: ['ignore', 'ignore', 'inherit'], windowsHide: true });
    execFileSync(signtool, ['verify', '/pa', '/q', f], { stdio: ['ignore', 'ignore', 'inherit'], windowsHide: true });
    log('  ✓ 已签名并验签：' + path.basename(f));
  }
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
