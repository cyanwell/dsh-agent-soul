// 端到端验证安装包：静默安装 → 检查文件 → 启动 → HTTP → 卸载 → 检查清理
// 支持全隔离沙盒 E2E：当宿主机已有安装、快捷方式或 :7310 在运行时自动切入沙盒模式，绝不触碰宿主机实例与注册表/快捷方式。
import fs from 'node:fs';
import os from 'node:os';
import net from 'node:net';
import path from 'node:path';
import http from 'node:http';
import crypto from 'node:crypto';
import { fileURLToPath } from 'node:url';
import { spawn, execFileSync, spawnSync } from 'node:child_process';

const __filename = fileURLToPath(import.meta.url);
const __dirname = path.dirname(__filename);

// ★★★ 2026-11-21：版本号**不再硬编码**。
//
//   实测事故：这一行写着 1.0.65，而 make-dist 打的是 1.0.71 ——
//   于是 `make-dist --verify` **验的是一年前的包**，还把 1.0.65 的 current.txt 当成
//   本次产物报了 PASS。**假绿灯比红灯更坏**：红灯你会去查，绿灯你会信。
//
//   现在：版本唯一真相 = package.json，安装包名与 app 目录名都从它推。
// ★★ 2026-11-21：**版本唯一真相 = package.json，而且路径也得跟着仓库走。**
//   原来两处都写死 '<RepoRoot>' —— 子会话第一次只把"文件名"改成动态的，
//   路径那一半原样留着，于是**换台机器照样跑不了**（报告 #2 说的就是这一条）。
//   ★ 判据：**"改成动态"要连路径一起想，只改一半等于没改。**
const PKG_ROOT = path.resolve(__dirname, '..');
const VER = JSON.parse(fs.readFileSync(path.join(PKG_ROOT, 'package.json'), 'utf8')).version;
const SETUP = path.join(PKG_ROOT, 'dist', 'AgentSoul-Setup-' + VER + '.exe');
if (!fs.existsSync(SETUP)) {
  console.error('✗ 找不到安装包：' + SETUP);
  console.error('  先跑 node tools/make-dist.mjs（当前 package.json 版本 = ' + VER + '）');
  process.exit(1);
}

const TARGET = path.join(os.tmpdir(), 'as-setup-verify-' + Date.now());
const HOST_UNINSTALL_KEY = String.raw`HKCU\Software\Microsoft\Windows\CurrentVersion\Uninstall\AgentSoul`;
const HOST_START_MENU_LINK = path.join(process.env.APPDATA || '', 'Microsoft/Windows/Start Menu/Programs/AgentSoul/AgentSoul.lnk');
const HOST_START_MENU_DIR = path.dirname(HOST_START_MENU_LINK);
const HOST_DESKTOP_LINK = path.join(process.env.USERPROFILE || '', 'Desktop/AgentSoul.lnk');
const PRODUCTION_ROOT = process.env.AGENT_SOUL_PROD || '';

const existingInstallResult = spawnSync('reg', ['query', HOST_UNINSTALL_KEY], { stdio: 'ignore' });
const coreCheck = PRODUCTION_ROOT
  ? spawnSync('powershell.exe', ['-NoProfile', '-NonInteractive', '-Command',
    `$root=${JSON.stringify(PRODUCTION_ROOT)}; Get-CimInstance Win32_Process -ErrorAction Stop | Where-Object { ($_.ExecutablePath -eq (Join-Path $root 'runtime\\node.exe') -or $_.ExecutablePath -eq (Join-Path $root 'AgentSoul.exe')) -and $_.CommandLine -like '*src\\index.mjs*' } | Select-Object -ExpandProperty ExecutablePath`], { encoding: 'utf8' })
  : { status: 0, stdout: '' };
const portCheck = spawnSync('powershell.exe', ['-NoProfile', '-NonInteractive', '-Command',
  "$c=New-Object System.Net.Sockets.TcpClient; try { $a=$c.BeginConnect('127.0.0.1',7310,$null,$null); if(-not $a.AsyncWaitHandle.WaitOne(1500)){exit 2}; $c.EndConnect($a); exit 0 } catch { exit 1 } finally { $c.Dispose() }"], { encoding: 'utf8' });

const preflightFailed = Boolean(existingInstallResult.error || coreCheck.error || coreCheck.status !== 0 || portCheck.error || portCheck.status === 2);
const existingInstall = existingInstallResult.status === 0;
const existingCorePaths = String(coreCheck.stdout || '').split(/\r?\n/).map((x) => x.trim()).filter(Boolean);
const portInUse = portCheck.status === 0;
const hasHostShortcuts = fs.existsSync(HOST_START_MENU_LINK) || fs.existsSync(HOST_START_MENU_DIR) || fs.existsSync(HOST_DESKTOP_LINK);
const sandboxMode = Boolean(preflightFailed || existingInstall || existingCorePaths.length > 0 || portInUse || hasHostShortcuts);

function getFreePort() {
  return new Promise((resolve, reject) => {
    const srv = net.createServer();
    srv.unref();
    srv.on('error', reject);
    srv.listen(0, '127.0.0.1', () => {
      const addr = srv.address();
      const port = addr && typeof addr === 'object' ? addr.port : 0;
      srv.close((err) => {
        if (err) reject(err);
        else if (!port) reject(new Error('无法获取空闲本地端口'));
        else resolve(port);
      });
    });
  });
}

function run(exe, args, opts) {
  const o = opts || {};
  const r = spawnSync(exe, args, {
    encoding: 'utf8',
    timeout: o.timeout || 180000,
    env: o.env || process.env,
    stdio: ['ignore', 'pipe', 'pipe'],
  });
  return { code: r.status, out: (r.stdout || '').trim(), err: (r.stderr || '').trim() };
}

const probe = (port) => new Promise((resolve) => {
  const req = http.request({ host: '127.0.0.1', port, path: '/api/status', timeout: 3000 }, (res) => {
    let b = '';
    res.on('data', (d) => { b += d; });
    res.on('end', () => resolve({ ok: true, code: res.statusCode, len: b.length }));
  });
  req.on('error', (e) => resolve({ ok: false, err: e.code || e.message }));
  req.on('timeout', () => { req.destroy(); resolve({ ok: false, err: 'timeout' }); });
  req.end();
});

let child = null;

(async () => {
  let sandboxPort = null;
  let sandboxRegKey = null;
  let sandboxShortcutRoot = null;
  let activeUninstallKey = HOST_UNINSTALL_KEY;
  let activeStartMenuLink = HOST_START_MENU_LINK;
  let activeStartMenuDir = HOST_START_MENU_DIR;
  let activeDesktopLink = HOST_DESKTOP_LINK;
  let childEnv = {
    ...process.env,
    AGENT_SOUL_START_HIDDEN: '1',
    AGENT_SOUL_NO_UPDATE_CHECK: '1',
  };

  if (sandboxMode) {
    sandboxPort = await getFreePort();
    const runId = Date.now().toString(36) + '-' + process.pid + '-' + crypto.randomBytes(3).toString('hex');
    sandboxRegKey = 'Software\\Microsoft\\Windows\\CurrentVersion\\Uninstall\\AgentSoul_VerifySandbox_' + runId;
    sandboxShortcutRoot = path.join(os.tmpdir(), 'as-setup-shortcuts-' + runId);
    activeUninstallKey = 'HKCU\\' + sandboxRegKey;
    activeStartMenuLink = path.join(sandboxShortcutRoot, 'Programs', 'AgentSoul', 'AgentSoul.lnk');
    activeStartMenuDir = path.dirname(activeStartMenuLink);
    activeDesktopLink = path.join(sandboxShortcutRoot, 'Desktop', 'AgentSoul.lnk');
    childEnv = {
      ...process.env,
      AGENT_SOUL_SETUP_UNINSTALL_KEY: sandboxRegKey,
      AGENT_SOUL_SETUP_SHORTCUT_ROOT: sandboxShortcutRoot,
      AGENT_SOUL_INSTANCE_SUFFIX: 'verify-' + runId,
      AGENT_SOUL_HUB_PORT: String(sandboxPort),
      AGENT_SOUL_START_HIDDEN: '1',
      AGENT_SOUL_NO_UPDATE_CHECK: '1',
    };
    console.log('检测到宿主机已有安装/快捷方式或 :7310 在运行 → 自动切换全隔离沙盒 E2E 模式');
    console.log('  沙盒端口   = 127.0.0.1:' + sandboxPort);
    console.log('  沙盒注册表 = ' + activeUninstallKey);
    console.log('  沙盒快捷方式根 = ' + sandboxShortcutRoot);
  }

  console.log('安装目标 = ' + TARGET);
  let pass = false;

  try {
    console.log('');
    console.log('=== 1. 静默安装 ===');
    const t0 = Date.now();
    const inst = run(SETUP, ['/S', '/D=' + TARGET], { timeout: 300000, env: childEnv });
    console.log('  exit=' + inst.code + '  耗时 ' + ((Date.now() - t0) / 1000).toFixed(1) + ' 秒');
    for (const l of inst.out.split(/\r?\n/).filter(Boolean)) console.log('    ' + l);
    if (inst.err) inst.err.split(/\r?\n/).filter(Boolean).forEach((l) => console.log('    [err] ' + l));

    console.log('');
    console.log('=== 2. 安装结果核查 ===');
    const checks = [
      ['AgentSoulNative.exe', path.join(TARGET, 'AgentSoulNative.exe')],
      ['AgentSoul.exe', path.join(TARGET, 'AgentSoul.exe')],
      ['uninstall.exe', path.join(TARGET, 'uninstall.exe')],
      ['config.json', path.join(TARGET, 'config.json')],
      ['app/current.txt', path.join(TARGET, 'app', 'current.txt')],
      ['runtime/node.exe', path.join(TARGET, 'runtime', 'node.exe')],
      ['src/db/echo-vector-cache.mjs', path.join(TARGET, 'app', VER, 'src', 'db', 'echo-vector-cache.mjs')],
      ['src/db/echo-vector-snapshot.mjs', path.join(TARGET, 'app', VER, 'src', 'db', 'echo-vector-snapshot.mjs')],
      ['workspace/README.txt', path.join(TARGET, 'workspace', 'README.txt')],
      ['WebView2 三件套', path.join(TARGET, 'WebView2Loader.dll')],
      // ★ 2026-11-21：DPI 那一半必须是 exe 的邻居。缺它 = 150% 缩放下界面糊/错位。
      ['AgentSoul.exe.config', path.join(TARGET, 'AgentSoul.exe.config')],
    ];
    let allOk = inst.code === 0;
    for (const c of checks) {
      const ok = fs.existsSync(c[1]);
      if (!ok) allOk = false;
      console.log('  ' + (ok ? '✓' : '✗') + ' ' + c[0]);
    }
    const currentTxt = path.join(TARGET, 'app', 'current.txt');
    if (fs.existsSync(currentTxt)) console.log('    current.txt = ' + fs.readFileSync(currentTxt, 'utf8').trim());

    console.log('');
    console.log('=== 3. 注册表卸载项 ===');
    const reg = run('reg', ['query', activeUninstallKey]);
    const regCreated = reg.code === 0;
    console.log('  ' + (regCreated ? '✓ 存在' : '✗ 不存在') + ' (' + activeUninstallKey + ')');
    for (const l of reg.out.split(/\r?\n/).filter((x) => /DisplayName|DisplayVersion|InstallLocation|UninstallString/i.test(x))) console.log('    ' + l.trim());

    console.log('');
    console.log('=== 4. 快捷方式 ===');
    const smCreated = fs.existsSync(activeStartMenuLink);
    const dtCreated = fs.existsSync(activeDesktopLink);
    console.log('  开始菜单: ' + smCreated + ' (' + activeStartMenuLink + ')');
    console.log('  桌面    : ' + dtCreated + ' (' + activeDesktopLink + ')');

    console.log('');
    console.log('=== 5. 启动已安装的程序 ===');
    const cfg = JSON.parse(fs.readFileSync(path.join(TARGET, 'config.json'), 'utf8'));
    const port = sandboxMode ? sandboxPort : (cfg.port || 7310);
    child = spawn(path.join(TARGET, 'AgentSoul.exe'), [], {
      cwd: TARGET,
      env: childEnv,
      stdio: 'ignore',
      windowsHide: true,
    });
    let childExit = null;
    child.once('exit', (code, signal) => { childExit = { code, signal }; });
    let got = null;
    for (let i = 0; i < 40; i += 1) {
      await new Promise((r) => setTimeout(r, 1500));
      got = await probe(port);
      if (got.ok && got.code === 200) break;
      if (childExit) break;
      process.stdout.write('.');
    }
    console.log('');
    const httpOk = Boolean(got && got.ok && got.code === 200);
    if (!httpOk && child && child.pid && child.exitCode === null) {
      try { execFileSync('taskkill', ['/PID', String(child.pid), '/T', '/F'], { stdio: 'ignore' }); } catch {}
      await new Promise((r) => setTimeout(r, 1000));
    }
    console.log('  ' + (httpOk ? '✓ HTTP ' + got.code + ' on 127.0.0.1:' + port + '  ' + got.len + ' 字节' : '✗ 未返回 HTTP 200 ' + JSON.stringify(got)));

    console.log('');
    console.log('=== 6. 卸载 ===');
    if (child && child.pid && child.exitCode === null) {
      try { execFileSync('taskkill', ['/PID', String(child.pid), '/T', '/F'], { stdio: 'ignore' }); } catch {}
    }
    await new Promise((r) => setTimeout(r, 1500));
    const un = run(path.join(TARGET, 'uninstall.exe'), ['/uninstall', '/S'], { timeout: 120000, env: childEnv });
    console.log('  exit=' + un.code);
    for (const l of un.out.split(/\r?\n/).filter(Boolean)) console.log('    ' + l);
    if (un.err) un.err.split(/\r?\n/).filter(Boolean).forEach((l) => console.log('    [err] ' + l));

    // 等待 uninstall.exe 的自删脚本完成（最多 8 秒）
    const uninstExe = path.join(TARGET, 'uninstall.exe');
    for (let i = 0; i < 16; i += 1) {
      if (!fs.existsSync(uninstExe)) break;
      await new Promise((r) => setTimeout(r, 500));
    }

    console.log('');
    console.log('=== 7. 卸载后核查 ===');
    console.log('  安装目录还在: ' + fs.existsSync(TARGET));
    const reg2 = run('reg', ['query', activeUninstallKey]);
    console.log('  注册表项还在: ' + (reg2.code === 0));
    console.log('  桌面快捷方式还在: ' + fs.existsSync(activeDesktopLink));
    console.log('  开始菜单还在: ' + fs.existsSync(activeStartMenuDir));

    console.log('');
    console.log('=== 判定 ===');
    // ★ 判据不能是「安装目录必须消失」：卸载**故意**保留用户的 config.json 与 data。
    //   正确判据分三层：
    //     ① 程序文件必须删干净（AgentSoulNative.exe / AgentSoul.exe / uninstall.exe / app / runtime / WebView2Loader.dll 都不在）
    //     ② 用户数据必须**还在**（config.json 与 data 留着）
    //     ③ 注册表项与两个快捷方式必须先建成功、卸载后清掉
    const dirGone = !fs.existsSync(TARGET);
    const progGone = !fs.existsSync(path.join(TARGET, 'AgentSoulNative.exe'))
      && !fs.existsSync(path.join(TARGET, 'AgentSoul.exe'))
      && !fs.existsSync(path.join(TARGET, 'uninstall.exe'))
      && !fs.existsSync(path.join(TARGET, 'app'))
      && !fs.existsSync(path.join(TARGET, 'runtime'))
      && !fs.existsSync(path.join(TARGET, 'WebView2Loader.dll'));
    const userKept = fs.existsSync(path.join(TARGET, 'config.json')) || fs.existsSync(path.join(TARGET, 'data'));
    const regGone = reg2.code !== 0;
    const shortcutsGone = !fs.existsSync(activeDesktopLink) && !fs.existsSync(activeStartMenuDir);

    console.log('  安装文件与注册项/快捷方式齐备: ' + (allOk && regCreated && smCreated && dtCreated));
    console.log('  HTTP 200 健康探活通过: ' + httpOk);
    console.log('  程序文件已清干净: ' + progGone + (dirGone ? '（目录也整个没了）' : ''));
    console.log('  用户数据留在原位: ' + userKept + (userKept ? '  ← 这是**有意**的，卸载不该删人的 key 和会话' : ''));
    console.log('  注册表项已清: ' + regGone);
    console.log('  快捷方式已清: ' + shortcutsGone);

    pass = allOk
      && regCreated
      && smCreated
      && dtCreated
      && httpOk
      && un.code === 0
      && progGone
      && userKept
      && regGone
      && shortcutsGone;

    console.log('');
    console.log('  ' + (pass ? 'PASS 安装 → 运行 → 卸载 全链路可用' : 'FAIL 见上面各项'));
  } finally {
    if (child && child.pid && child.exitCode === null) {
      try { execFileSync('taskkill', ['/PID', String(child.pid), '/T', '/F'], { stdio: 'ignore' }); } catch {}
      await new Promise((r) => setTimeout(r, 1000));
    }
    try { fs.rmSync(TARGET, { recursive: true, force: true }); } catch {}
    if (sandboxMode) {
      if (sandboxShortcutRoot) {
        try { fs.rmSync(sandboxShortcutRoot, { recursive: true, force: true }); } catch {}
      }
      if (activeUninstallKey) {
        try { spawnSync('reg', ['delete', activeUninstallKey, '/f'], { stdio: 'ignore' }); } catch {}
      }
    }
  }

  process.exit(pass ? 0 : 1);
})().catch((err) => {
  console.error('✗ verify-setup 异常：', err && err.stack ? err.stack : err);
  process.exit(1);
});
