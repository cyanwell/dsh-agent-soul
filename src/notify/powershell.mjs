// src/notify/powershell.mjs —— 跑一段**固定的** PowerShell 脚本，数据只走标准输入。
//
// ★ 防注入的写法只有一条：命令行里没有任何一个来自用户的字符。
//   · 脚本本身是代码里写死的常量（只用单引号、不含双引号与反斜杠），作为 -Command 的参数传入；
//   · 要念的文字、语音名、文件路径、密钥，一律打成 JSON 从 stdin 送进去，脚本里按字节读、按 UTF-8 解。
// ★ 为什么不用 -EncodedCommand、也不加 -ExecutionPolicy Bypass：
//   2026-12-03 本机实测，`-ExecutionPolicy Bypass -EncodedCommand …` 这一组合会被安全软件挂住
//   （进程不退出、无输出，15 秒超时才被杀掉）；去掉其中任一项都在 0.2 秒内正常返回。
//   这正是恶意脚本最常见的启动姿势，用户机器上的杀毒 / EDR 拦它天经地义 —— 不去碰这个形状。
//   执行策略只管 .ps1 文件，对 -Command 字符串本来就不生效，Bypass 是多余的。
// ★ 结果也不靠控制台编码：脚本只往 stdout 写一行 ASCII —— `OK:<base64>` 或 `ERR:<base64 的 UTF-8 报错>`。
//   中文系统上 PowerShell 5.1 的控制台编码是 GBK，直接写中文回来会乱码；base64 不会。

import { spawn } from 'node:child_process';
import fs from 'node:fs';
import path from 'node:path';

/** 优先用系统目录里的 powershell.exe 绝对路径：不让 PATH 里一个同名程序顶替它。 */
export function powershellExe(env = process.env) {
  const root = env.SystemRoot || env.SYSTEMROOT || env.windir || 'C:\\Windows';
  const p = path.join(root, 'System32', 'WindowsPowerShell', 'v1.0', 'powershell.exe');
  try { if (fs.statSync(p).isFile()) return p; } catch { /* 退回 PATH */ }
  return 'powershell.exe';
}

/**
 * 命令行参数：全部是常量 + 固定脚本。
 * ★ 脚本里出现双引号或反斜杠就拒绝：Windows 命令行转义规则下它们会被改写，固定脚本也不例外。
 */
export function powershellArgs(script) {
  const s = String(script);
  if (/["\\]/.test(s)) throw new Error('PowerShell 固定脚本里不许有双引号或反斜杠（会被命令行转义改写）');
  return ['-NoProfile', '-NonInteractive', '-Command', s];
}

/**
 * @returns {Promise<{ code:number, stdout:Buffer, stderr:string, timedOut:boolean, overflow:boolean, notFound:boolean }>}
 *   从不 reject：起不来 / 超时 / 输出过大都折成结果，由调用方决定怎么报。
 *   notFound：powershell.exe 根本不存在（ENOENT）——报一句人话，别让用户去猜 spawn 是什么。
 */
export function runPowerShell({ script, stdin = '', timeoutMs = 30000, maxBytes = 32 * 1024 * 1024, spawnImpl = spawn, exe } = {}) {
  return new Promise((resolve) => {
    const chunks = [];
    let outLen = 0;
    let errText = '';
    let finished = false;
    let timedOut = false;
    let overflow = false;
    let notFound = false;
    let child;
    let timer = null;
    const finish = (code) => {
      if (finished) return;
      finished = true;
      if (timer) clearTimeout(timer);
      resolve({ code, stdout: Buffer.concat(chunks), stderr: errText.slice(-4000), timedOut, overflow, notFound });
    };
    const onSpawnError = (e) => {
      if (e && e.code === 'ENOENT') notFound = true;
      errText += String((e && e.message) || e);
      finish(-1);
    };
    try {
      child = spawnImpl(exe || powershellExe(), powershellArgs(script), { windowsHide: true, stdio: ['pipe', 'pipe', 'pipe'] });
    } catch (e) {
      onSpawnError(e);
      return;
    }
    timer = setTimeout(() => { timedOut = true; try { child.kill(); } catch { /* ignore */ } finish(-1); }, timeoutMs);
    if (timer.unref) timer.unref();
    child.stdout.on('data', (d) => {
      if (overflow) return;
      outLen += d.length;
      if (outLen > maxBytes) { overflow = true; try { child.kill(); } catch { /* ignore */ } return; }
      chunks.push(d);
    });
    child.stderr.on('data', (d) => { if (errText.length < 16000) errText += d; });
    child.on('error', onSpawnError);
    child.on('close', (code) => finish(code == null ? -1 : code));
    try {
      child.stdin.on('error', () => { /* 子进程先退出时写管道会 EPIPE，结果以退出码为准 */ });
      child.stdin.end(Buffer.from(String(stdin), 'utf8'));
    } catch { /* 同上 */ }
  });
}

/** stderr 里第一句人话（去掉 PowerShell 5.1 偶尔吐出来的 CLIXML 序列化噪声）。 */
function firstStderrLine(s) {
  const line = String(s || '').split(/\r?\n/).map((x) => x.trim())
    .find((x) => x && !x.startsWith('#< CLIXML') && !x.startsWith('<Objs'));
  return line ? line.slice(0, 200) : '';
}

/** 解析脚本的单行信封。 */
export function parseEnvelope(r) {
  if (!r) return { ok: false, error: '没有结果' };
  if (r.notFound) return { ok: false, error: '找不到 PowerShell（本机语音合成要用 Windows 自带的 powershell.exe；可改用「接口」引擎）' };
  if (r.timedOut) return { ok: false, error: '超时（PowerShell 没在限定时间内返回）' };
  if (r.overflow) return { ok: false, error: '输出过大' };
  const text = Buffer.isBuffer(r.stdout) ? r.stdout.toString('latin1') : String(r.stdout || '');
  const line = text.split(/\r?\n/).map((x) => x.trim()).reverse().find((x) => x.startsWith('OK:') || x.startsWith('ERR:'));
  if (!line) {
    const why = firstStderrLine(r.stderr);
    return { ok: false, error: 'PowerShell 没有返回结果' + (why ? '：' + why : '（退出码 ' + r.code + '）') };
  }
  if (line.startsWith('ERR:')) {
    let msg = '';
    try { msg = Buffer.from(line.slice(4), 'base64').toString('utf8').trim(); } catch { msg = ''; }
    return { ok: false, error: (msg || '未知错误').slice(0, 300) };
  }
  return { ok: true, data: Buffer.from(line.slice(3), 'base64') };
}
