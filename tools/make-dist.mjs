#!/usr/bin/env node
// make-dist.mjs —— 产出可发布的两个东西（1.0.65 起）
//
//   dist/AgentSoul-<ver>-portable.zip   解压即用（壳 + runtime + app/<ver> + config + workspace）
//   dist/AgentSoul-Setup-<ver>.exe      安装器（装到 %LOCALAPPDATA%\Programs\AgentSoul，建快捷方式、写卸载项）
//
// ★★★ 为什么要有这个脚本（2026-11-18）
//   1.0.63 的那两个产物**生成脚本在仓库里不存在了** —— publish-release.ps1 和 README
//   都还在引用它们，但没有任何工具能产出。那次只能靠手工拼，而「手工拼四次就有四次漏」。
//   这个脚本把整条链路固化下来，并且**每一步都验**。
//
// ★ 载荷从哪来：**生产 app/<ver>**（release.mjs 已逐文件校验过 ALL PASS）。
//   ★ 不要抄 dist/AgentSoul/app/<旧版本> —— 那个目录是残缺的（实测只有几个文件）。
//
// ★ 与 1.0.63 的包的一个有意差别：**不再把 app/1.0.0 … app/1.0.63 全部 63 个版本目录塞进去**
//   （那个包 1657 条、43.9 MB，大半是历史版本，还带 index.mjs.bak-before-search 这种备份文件）。
//   现在只装当前版本：570 条、36 MB。
//
// 用法：
//   node tools/make-dist.mjs                    # 构建并自检
//   node tools/make-dist.mjs --verify           # 构建后跑安装→运行→卸载的端到端验证
//   node tools/make-dist.mjs --require-signing  # 没配签名证书就失败（正式发版用）
//
// ★ 2026-12-02 审阅补的四件事：
//   ① DSH / Antigravity 插件随包走（README 要求装，旧包里却没有 plugins/）；
//   ② 隐私检查覆盖**整个**便携目录（app + plugins + 根目录文档），并检查 QQ/群号；
//   ③ 每次都生成 dist/SHA256SUMS-<ver>.txt；
//   ④ 配了证书就对自家二进制与最终 Setup 签名并验签（见 tools/dist-sign.mjs）。
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { execFileSync } from 'node:child_process';
import { isDevelopmentResidualName, isPayloadNote, isTestArtifact, listPayloadFiles, gitTrackedSet, trackedMatcher } from './payload-policy.mjs';
import { signingConfig, signFiles, writeChecksums, zipEntryNames, findUserPathsInBinary } from './dist-sign.mjs';
import { scanAndSanitizeText, loadLocalPrivacyRules } from '../.githooks/privacy-guard.mjs';

function loadLocalProdRoot() {
  try {
    const p = path.join(os.homedir(), '.config', 'agent-soul', 'dev-paths.json');
    if (fs.existsSync(p)) {
      const j = JSON.parse(fs.readFileSync(p, 'utf8').replace(/^\uFEFF/, ''));
      if (j && j.prodRoot) return String(j.prodRoot);
    }
  } catch {}
  return '';
}

const VER = JSON.parse(fs.readFileSync(path.join(process.cwd(), 'package.json'), 'utf8')).version;
const DEV = process.cwd();
const PROD = process.env.AGENT_SOUL_PROD || loadLocalProdRoot();
if (!PROD) { console.error('✗ 请设置环境变量 AGENT_SOUL_PROD 或配置 ~/.config/agent-soul/dev-paths.json'); process.exit(1); }
const SHELL = path.join(DEV, 'dist/AgentSoul');          // 壳 + WebView2 dll + runtime
const STAGE = path.join(DEV, 'dist/build', 'AgentSoul-' + VER);
const ZIP = path.join(DEV, 'dist', 'AgentSoul-' + VER + '-portable.zip');
const HTMLPATCH = path.join(DEV, 'dist', 'AgentSoul-' + VER + '-htmlpatch.zip');
const SETUP = path.join(DEV, 'dist', 'AgentSoul-Setup-' + VER + '.exe');
// ★ 2026-12-02：Aurabot 拆成可选扩展后的两个额外产物
const CORE_ZIP = path.join(DEV, 'dist', 'AgentSoul-' + VER + '-core-portable.zip');   // 不含 src/aurabot/
const ADDON_ZIP = path.join(DEV, 'dist', 'AgentSoul-' + VER + '-aurabot-addon.zip');  // 只含 app/<ver>/src/aurabot/
const STUB = path.join(DEV, 'build/setup-stub.exe');
const MAGIC = Buffer.from('AGENTSOULPKG01', 'ascii');

function findForbiddenPayloadEntries(root) {
  const found = [];
  function visit(dir, rel = '') {
    for (const entry of fs.readdirSync(dir, { withFileTypes: true })) {
      const abs = path.join(dir, entry.name);
      const child = rel ? rel + '/' + entry.name : entry.name;
      const info = fs.lstatSync(abs);
      if (info.isSymbolicLink()) { found.push(child + ' (symlink)'); continue; }
      if (isDevelopmentResidualName(entry.name)) { found.push(child + ' (development backup/residual)'); continue; }
      if (entry.isDirectory()) {
        if (entry.name.toLowerCase() === 'data') { found.push(child + '/ (runtime data directory)'); continue; }
        visit(abs, child);
      } else if (/^(token\.txt|config\.local\.json|\.env(?:\..*)?)$/i.test(entry.name)) {
        found.push(child);
      }
    }
  }
  visit(root);
  return found;
}

const log = (m) => console.log(m);
const die = (m) => { console.error('✗ ' + m); process.exit(1); };

function rmrf(p) { if (fs.existsSync(p)) fs.rmSync(p, { recursive: true, force: true }); }
function copyDir(from, to) {
  fs.mkdirSync(to, { recursive: true });
  let n = 0;
  for (const e of fs.readdirSync(from, { withFileTypes: true })) {
    const a = path.join(from, e.name);
    const b = path.join(to, e.name);
    if (e.isDirectory()) n += copyDir(a, b);
    else { fs.copyFileSync(a, b); n += 1; }
  }
  return n;
}

function walk(d, base = '') {
  const out = [];
  for (const e of fs.readdirSync(d, { withFileTypes: true })) {
    const a = path.join(d, e.name);
    const r = base ? base + '/' + e.name : e.name;
    if (e.isDirectory()) out.push(...walk(a, r));
    else out.push({ r, size: fs.statSync(a).size, abs: a });
  }
  return out;
}

// Refuse unsafe payloads before deleting or creating staging files.
const PROD_VER = path.join(PROD, 'app', VER);
if (!fs.existsSync(PROD_VER)) die('生产载荷不存在，先跑 tools/release.mjs --to=' + VER);
const payloadStat = fs.lstatSync(PROD_VER);
if (payloadStat.isSymbolicLink() || !payloadStat.isDirectory()) die('生产载荷根必须是真实目录，拒绝符号链接/非目录');
const forbidden = findForbiddenPayloadEntries(PROD_VER);
if (forbidden.length) die('生产载荷包含运行时数据/凭据、符号链接或开发残留，拒绝打包：' + forbidden.slice(0, 20).join(', '));
const GUARD = path.join(DEV, '.githooks/privacy-guard.mjs');
execFileSync(process.execPath, [GUARD, '--check-dir', PROD_VER, '--check-ids'], { stdio: 'inherit' });

// 签名配置在动任何文件之前就判：要求签名却没配证书 → 直接停，不留半成品。
const SIGN = signingConfig();
if (process.argv.includes('--require-signing') && !SIGN.enabled) die('--require-signing：' + SIGN.reason);

// ── ① 装载 ────────────────────────────────────────────────────────────
log('[' + VER + '] 1/5 构建便携目录');
rmrf(STAGE);
fs.mkdirSync(STAGE, { recursive: true });

// ★★★ 2026-11-21：`AgentSoul.exe.config` 必须跟着 exe 走。
//   它是壳的 DPI 与运行时配置（System.Windows.Forms.ApplicationConfigurationSection），
//   CLR 只按 `<exe 名>.config` 在旁边找 —— 不打进包，用户装的版本就回到「按 96 DPI 排版」，
//   在 125%/150% 缩放的机器上控件偏小、错位（用户实测报告 dpi-blur-report-20261114.md）。
//   ★ 判据：它和 exe 不是"可选附件"，是同一个运行单元的两半。
for (const f of ['AgentSoul.exe', 'AgentSoul.exe.config', 'Microsoft.Web.WebView2.Core.dll', 'Microsoft.Web.WebView2.WinForms.dll', 'WebView2Loader.dll', 'THIRD-PARTY-NOTICES.txt']) {
  const s = path.join(SHELL, f);
  if (!fs.existsSync(s)) die('壳缺文件: ' + f);
  fs.copyFileSync(s, path.join(STAGE, f));
}
log('  壳 6 个文件（含 exe.config）');
log('  runtime ' + copyDir(path.join(SHELL, 'runtime'), path.join(STAGE, 'runtime')) + ' 个文件');

// ★★★ 向量模型必须随包走（2026-11-18 补）。
//
//   开发者 2026-11-17 的原话：「向量层，包括向量模型也要嵌入程序，不然用户安装也是没有的」。
//   echo-embed.mjs 的默认目录就是 <程序根>/models/bge-small-zh，注释里写得很清楚。
//   **但打包器一直没带上它** —— 实测 1.0.63 的 portable.zip 里 models 0 条、.onnx 0 条，
//   也就是说那 160 个下载过 1.0.63 的用户，语义检索从一开始就是不可用的
//   （装着能跑，一问就 MODEL_UNAVAILABLE）。
//
//   为什么 122.7 MB 要整体带、不能只带 onnx：
//     echo-embed 用 createRequire(<modelDir>/package.json) 去 require('@huggingface/transformers')，
//     它再拉 onnxruntime-node 的 win32-x64 原生 .node。实测构成：
//       onnxruntime-node 64.0 MB / @img(sharp) 19.0 / @huggingface 10.3 / 其它 ~5 / 模型本体 22.9
//     少任何一块都是「装上但用不了」。
const MODEL_SRC = path.join(DEV, 'models');
if (!fs.existsSync(path.join(MODEL_SRC, 'bge-small-zh', 'onnx', 'model_quantized.onnx'))) {
  die('向量模型不在 ' + MODEL_SRC + ' —— 装出来的包会没有语义检索');
}
const modelN = copyDir(MODEL_SRC, path.join(STAGE, 'models'));
log('  models/ ' + modelN + ' 个文件（含 onnx 模型本体与 onnxruntime 原生库）');

// ★ 2026-12-02 复核修：不再整目录复制 PROD_VER —— 那个目录如果是旧版 release.mjs 生成的，
//   旧的自检 / 夹具 / _tmp-* 会照样进包。现在只认 listPayloadFiles(DEV) + package.json + VERSION.txt：
//   清单里缺的 → 停（载荷不完整）；清单外多出的 → 停（重跑 release.mjs 生成干净载荷）。
{
  const expected = new Set([...listPayloadFiles(DEV), 'package.json', 'VERSION.txt']);
  const actual = walk(PROD_VER).map((x) => x.r);
  const extra = actual.filter((r) => !expected.has(r));
  const missing = [...expected].filter((r) => !actual.includes(r) && r !== 'VERSION.txt');
  if (missing.length) die('生产载荷缺清单里的文件（先跑 tools/release.mjs）：' + missing.slice(0, 10).join(', '));
  if (extra.length) die('生产载荷里有清单之外的 ' + extra.length + ' 个文件（多半是旧版 release.mjs 留下的；重跑 release.mjs）：' + extra.slice(0, 10).join(', '));
  let n = 0;
  for (const r of actual) {
    const dst = path.join(STAGE, 'app', VER, r);
    fs.mkdirSync(path.dirname(dst), { recursive: true });
    fs.copyFileSync(path.join(PROD_VER, r), dst);
    n += 1;
  }
  log('  app/' + VER + ' ' + n + ' 个文件（来自生产载荷，已按白名单逐个核对）');
}
fs.writeFileSync(path.join(STAGE, 'app', 'current.txt'), VER + '\n', 'utf8');

// config 必须是发布版（相对 dataDir）
const relCfgPath = path.join(DEV, 'config.release.json');
const cfg = JSON.parse(fs.readFileSync(relCfgPath, 'utf8'));
if (path.isAbsolute(String(cfg.dataDir || ''))) die('config.release.json 的 dataDir 是绝对路径 —— 发布版必须相对');
fs.copyFileSync(relCfgPath, path.join(STAGE, 'config.json'));
log('  config.json（相对 dataDir=' + cfg.dataDir + '）');

// ★ README 要放在**便携目录根**上：用户解压后第一眼要能看到怎么用。
//   注意它不在 app/<ver>/ 里 —— release.mjs 的 PARTS 只有 src/tools/sql，
//   app/<ver>/ 从来没有 README（1.0.63 也没有）。这是既有设计，不改它。
// ★ 2026-12-02：README 只留给使用者看的部分；更新记录拆到 CHANGELOG.md 一起带上，
//   开发/发布手册（docs/DEVELOPMENT.md）留在仓库，不进包。
for (const doc of ['README.md', 'CHANGELOG.md']) {
  const src = path.join(DEV, doc);
  if (!fs.existsSync(src)) die(doc + ' 不在仓库根 —— README 承诺它随安装包分发');
  fs.copyFileSync(src, path.join(STAGE, doc));
  log('  ' + doc + '（' + (fs.statSync(src).size / 1024).toFixed(0) + ' KB）');
}

// ★ 2026-12-02：宿主插件随包走。README 的安装步骤要求装 dsh-agent-soul-bridge / dsh-mcp-hub，
//   而 1.2.5 的便携包里根本没有 plugins/ —— 使用者只能去 git 仓库自己找。
//   不带 _verify/（开发期验证脚本与审计记录）、node_modules/、测试与开发残留。
// ★ 第二轮复核修：插件也只收 **git 跟踪的文件**、不跟符号链接，复制完再过一遍与生产载荷同样的禁入检查 ——
//   以前是「整树复制 + 黑名单」，工作区 plugins/ 下没提交的 .env / config.local.json / data/ 会照样进包（实测）。
const TRACKED = (() => { try { return trackedMatcher(gitTrackedSet(DEV)); } catch (e) { die(String(e.message || e)); } })();
function copyPluginTree(from, to, rel = '') {
  let n = 0;
  for (const e of fs.readdirSync(from, { withFileTypes: true })) {
    const r = rel ? rel + '/' + e.name : e.name;
    if (isDevelopmentResidualName(e.name) || isPayloadNote(r) || isTestArtifact(r)) continue;
    const abs = path.join(from, e.name);
    if (fs.lstatSync(abs).isSymbolicLink()) continue;
    if (e.isDirectory()) {
      if (e.name === 'node_modules' || e.name.startsWith('_')) continue;
      n += copyPluginTree(abs, path.join(to, e.name), r);
    } else {
      if (!TRACKED('plugins/' + r)) continue;
      fs.mkdirSync(to, { recursive: true });
      fs.copyFileSync(abs, path.join(to, e.name));
      n += 1;
    }
  }
  return n;
}
const PLUGIN_SRC = path.join(DEV, 'plugins');
if (fs.existsSync(PLUGIN_SRC)) {
  log('  plugins/ ' + copyPluginTree(PLUGIN_SRC, path.join(STAGE, 'plugins')) + ' 个文件（只收 git 跟踪的；不含 _verify/ 开发验证）');
  const bad = findForbiddenPayloadEntries(path.join(STAGE, 'plugins'));
  if (bad.length) die('plugins/ 里有运行时数据 / 凭据 / 开发残留，拒绝打包：' + bad.slice(0, 10).join(', '));
}

fs.mkdirSync(path.join(STAGE, 'workspace'), { recursive: true });
const wsr = path.join(SHELL, 'workspace/README.txt');
fs.writeFileSync(path.join(STAGE, 'workspace/README.txt'), fs.existsSync(wsr) ? fs.readFileSync(wsr) : '这里是工作区。\n', 'utf8');
log('  workspace/README.txt');

// ── ①c 整包隐私检查：app + plugins 走 privacy-guard（含 QQ/群号），根目录文档逐个扫 ──
//   ★ 以前只检查 PROD_VER（app/<ver>）—— README、插件、workspace 说明都不在检查范围里。
//   models/ 与 runtime/ 是第三方构件（onnxruntime / node），不在这里扫。
for (const sub of ['app', 'plugins']) {
  const dir = path.join(STAGE, sub);
  if (fs.existsSync(dir)) execFileSync(process.execPath, [GUARD, '--check-dir', dir, '--check-ids'], { stdio: 'inherit' });
}
{
  const rules = loadLocalPrivacyRules();
  const hits = [];
  // ★ 第二轮复核补：根目录的 config.json（从 config.release.json 复制、未提交的改动也会进包）一起扫 ——
  //   临时填进去的 apiKey 或个人路径以前不会被发现。
  for (const doc of ['README.md', 'CHANGELOG.md', 'workspace/README.txt', 'config.json']) {
    const p = path.join(STAGE, doc);
    if (!fs.existsSync(p)) continue;
    const r = scanAndSanitizeText(doc, fs.readFileSync(p, 'utf8'), rules, {});
    for (const h of [...r.secretHits, ...r.privacyHits, ...r.unknownIdHits]) hits.push(h.file + ':' + h.line + ' ' + h.kind);
  }
  if (hits.length) die('根目录文档没过隐私检查：' + hits.slice(0, 10).join(' | '));
  log('  ✓ 整包隐私检查通过（app / plugins / 根目录文档）');
}

// ── ①d 自家二进制：先查有没有编译者的用户目录路径，再签名（配了证书才签；第三方的 node.exe / WebView2 / onnxruntime 不碰）──
//   ★ Rust 的 panic 位置字符串会带 C:\Users\<编译者>\.cargo\registry\...，strip="symbols" 去不掉；
//     构建内核时用 RUSTFLAGS="--remap-path-prefix=%USERPROFILE%=~" 之类重映射，否则这里会拦下。
const OWN_BINARIES = ['AgentSoul.exe', 'runtime/SecretStore.exe', 'app/' + VER + '/bin/agent-soul-kernel.exe']
  .map((r) => path.join(STAGE, r)).filter((p) => fs.existsSync(p));
{
  const leaks = [];
  for (const b of OWN_BINARIES) for (const h of findUserPathsInBinary(b)) leaks.push(path.basename(b) + ': ' + h);
  if (leaks.length) die('自家二进制里带着本机用户目录路径（重新构建时重映射路径）：' + leaks.slice(0, 5).join(' | '));
  log('  ✓ 自家二进制 ' + OWN_BINARIES.length + ' 个：没有用户目录路径');
}
if (SIGN.enabled) {
  const own = OWN_BINARIES;
  log('[' + VER + '] 签名自家二进制（' + SIGN.mode + '）');
  signFiles(own, SIGN, { log });
} else {
  log('  ⚠ 未签名：' + SIGN.reason + '（SHA256SUMS 里会写明）');
}

const files = walk(STAGE);
const total = files.reduce((a, f) => a + f.size, 0);
log('  合计 ' + files.length + ' 个文件 / ' + (total / 1048576).toFixed(1) + ' MB');

// ── ② 打 zip（用系统 Compress-Archive —— 自己写的 zip 被 .NET ZipArchive 判过不合法）──
log('[' + VER + '] 2/5 打 portable.zip');
rmrf(ZIP);
execFileSync('powershell', ['-NoProfile', '-ExecutionPolicy', 'Bypass', '-Command',
  'Compress-Archive -Path ' + JSON.stringify(path.join(STAGE, '*')) + ' -DestinationPath ' + JSON.stringify(ZIP) + ' -CompressionLevel Optimal -Force'],
  { stdio: 'inherit', windowsHide: true });
if (!fs.existsSync(ZIP)) die('zip 没打出来');
log('  ' + (fs.statSync(ZIP).size / 1048576).toFixed(1) + ' MB');

// ── ②a 核心包 + Aurabot 扩展包（2026-12-02）──
//   core 不再静态依赖 src/aurabot/（见 core-entry 的 AURABOT_MOUNT）：没有它也能完整起来，
//   /aurabot 页会说明「未安装」。扩展包解压到安装根即可补上（路径与完整包一致）。
//   做法：把 aurabot 目录临时挪出暂存区 → **两个包都在挪出期间打完** → 挪回。
//   ★ 2026-12-02 复核修：第一版在 finally 里先挪回、后打扩展包 —— 扩展包里只剩两个空目录条目，
//     而下面只检查「文件在不在」，于是一个空包照样进了 SHA256SUMS。现在打完逐条核对 zip 目录。
{
  // 旧产物无条件先删：这一轮不该出的包（载荷里没有 aurabot）不能带着上一轮的文件进校验和
  rmrf(CORE_ZIP);
  rmrf(ADDON_ZIP);
  const abDir = path.join(STAGE, 'app', VER, 'src', 'aurabot');
  const addonRoot = path.join(DEV, 'dist/build/_aurabot-addon');
  rmrf(addonRoot);
  if (fs.existsSync(abDir)) {
    const abParked = path.join(addonRoot, 'app', VER, 'src', 'aurabot');
    fs.mkdirSync(path.dirname(abParked), { recursive: true });
    fs.renameSync(abDir, abParked);
    const zipDir = (from, to) => execFileSync('powershell', ['-NoProfile', '-ExecutionPolicy', 'Bypass', '-Command',
      'Compress-Archive -Path ' + JSON.stringify(path.join(from, '*')) + ' -DestinationPath ' + JSON.stringify(to) + ' -CompressionLevel Optimal -Force'],
      { stdio: 'inherit', windowsHide: true });
    try {
      zipDir(STAGE, CORE_ZIP);
      zipDir(addonRoot, ADDON_ZIP);
    } finally {
      fs.renameSync(abParked, abDir);
      rmrf(addonRoot);
    }
    if (!fs.existsSync(CORE_ZIP) || !fs.existsSync(ADDON_ZIP)) die('核心包 / Aurabot 扩展包没打出来');
    const abPrefix = 'app/' + VER + '/src/aurabot/';
    const coreNames = zipEntryNames(CORE_ZIP);
    const addonNames = zipEntryNames(ADDON_ZIP);
    if (coreNames.some((n) => n.startsWith(abPrefix))) die('核心包里混进了 ' + abPrefix);
    if (!coreNames.includes('app/' + VER + '/src/core-entry.mjs')) die('核心包里缺 core-entry.mjs');
    if (!addonNames.includes(abPrefix + 'adapter/mount.mjs')) die('Aurabot 扩展包里没有 adapter/mount.mjs（' + addonNames.length + ' 个条目）');
    const stray = addonNames.filter((n) => !n.startsWith(abPrefix) && !abPrefix.startsWith(n));
    if (stray.length) die('Aurabot 扩展包里有 aurabot 目录之外的条目：' + stray.slice(0, 5).join(', '));
    log('  核心包 ' + (fs.statSync(CORE_ZIP).size / 1048576).toFixed(1) + ' MB（' + coreNames.length + ' 条）· Aurabot 扩展包 '
      + (fs.statSync(ADDON_ZIP).size / 1048576).toFixed(1) + ' MB（' + addonNames.filter((n) => !n.endsWith('/')).length + ' 个文件）');
  } else {
    log('  （载荷里没有 src/aurabot/ —— 跳过核心包 / 扩展包）');
  }
}

// ── ②b htmlpatch：只换界面（老用户升级界面时用，几 MB）──
// ★ 1.0.63 那个 htmlpatch 是 21 条、129 KB，只含 app/<ver>/src/web 下的界面资源。
//   这里照同样的口径做，但**排除 .mjs 与 .bak-***：
//     - .mjs 是服务端代码，只换 html 却换掉服务端会版本错配；
//     - .bak-* 是开发时的备份，绝对不该发给用户（生产载荷里现在有 5 个）。
log('[' + VER + '] 2b/5 htmlpatch');
const WEB = path.join(STAGE, 'app', VER, 'src', 'web');
const patchStage = path.join(DEV, 'dist/build/_htmlpatch');
rmrf(patchStage);
const patchFiles = fs.readdirSync(WEB, { withFileTypes: true })
  .filter((e) => e.isFile() && /\.(html|css|js)$/i.test(e.name) && !e.name.includes('.bak-'));
let patchBytes = 0;
for (const e of patchFiles) {
  const dst = path.join(patchStage, 'app', VER, 'src', 'web');
  fs.mkdirSync(dst, { recursive: true });
  fs.copyFileSync(path.join(WEB, e.name), path.join(dst, e.name));
  patchBytes += fs.statSync(path.join(WEB, e.name)).size;
}
log('  ' + patchFiles.length + ' 个界面文件 / ' + (patchBytes / 1024).toFixed(0) + ' KB（排除 .mjs 与 .bak-*）');
rmrf(HTMLPATCH);
execFileSync('powershell', ['-NoProfile', '-ExecutionPolicy', 'Bypass', '-Command',
  'Compress-Archive -Path ' + JSON.stringify(path.join(patchStage, '*')) + ' -DestinationPath ' + JSON.stringify(HTMLPATCH) + ' -CompressionLevel Optimal -Force'],
  { stdio: 'inherit', windowsHide: true });
if (!fs.existsSync(HTMLPATCH)) die('htmlpatch 没打出来');
log('  ' + (fs.statSync(HTMLPATCH).size / 1024).toFixed(0) + ' KB');
rmrf(patchStage);

// ── ③ 编安装器（如果 stub 比源码旧就重编）──
log('[' + VER + '] 3/5 安装器 stub');
const csPath = path.join(DEV, 'build/Setup.cs');
// ★★★ 2026-11-21：mtime 判据**不够**，补一条「版本变了也必须重编」。
//
//   实测事故：AgentSoul-Setup-1.0.70.exe 里 UTF-16 扫出来是 "1.0.65" ——
//   因为版本号原本硬编码在 Setup.cs（1.0.65），而 make-dist 只在
//   「Setup.cs 比 stub 新」时重编；版本号变化不改 Setup.cs 的 mtime，于是一直复用旧 stub。
//   现在版本改从**安装包自己的文件名**推（Setup.cs 的 AppVer()），
//   所以真正该盯的是「这次要打的版本」有没有变 → 上次打的是哪个版本（记在 .stub-ver 里）。
const stampFile = STUB + '.ver';
const wantVer = VER;
const lastVer = fs.existsSync(stampFile) ? fs.readFileSync(stampFile, 'utf8').trim() : '';
const needBuild = !fs.existsSync(STUB)
  || fs.statSync(csPath).mtimeMs > fs.statSync(STUB).mtimeMs
  || lastVer !== wantVer;
if (needBuild) {
  // ★ 2026-11-21：不再在这里手写 csc 参数 —— 走 build/build-aux.ps1。
  //   理由：csc 的参数清单（引用哪一个 dll、langversion、target）
  //   原来分散在 build.ps1 / make-dist.mjs / 手工命令三处，改一处另两处就漂。
  //   现在只有一处真源：build-aux.ps1。
  log('  版本变了或源码更新 —— 走 build-aux.ps1 重编译');
  execFileSync('powershell', ['-NoProfile', '-ExecutionPolicy', 'Bypass', '-File', path.join(DEV, 'build/build-aux.ps1')],
    { stdio: 'inherit', windowsHide: true });
} else log('  stub 是最新的（跳过编译）');
if (!fs.existsSync(STUB)) die('stub 不存在');
// 记下这次编的是哪个版本（下次据此判断要不要重编）
try { fs.writeFileSync(stampFile, wantVer, 'utf8'); } catch { }

// ── ④ 组装 Setup = stub + MAGIC + u64 + zip ───────────────────────────
log('[' + VER + '] 4/5 组装 Setup');
const stub = fs.readFileSync(STUB);
const zip = fs.readFileSync(ZIP);
const sizeBuf = Buffer.alloc(8);
sizeBuf.writeBigUInt64LE(BigInt(zip.length), 0);
const exe = Buffer.concat([stub, MAGIC, sizeBuf, zip]);
rmrf(SETUP);
fs.writeFileSync(SETUP, exe);
log('  ' + (exe.length / 1048576).toFixed(1) + ' MB');

// ── ⑤ 自检 ────────────────────────────────────────────────────────────
log('[' + VER + '] 5/5 自检');
const idx = exe.lastIndexOf(MAGIC);
if (idx < 0) die('Setup 里找不到魔法尾标');
const back = Number(exe.readBigUInt64LE(idx + MAGIC.length));
if (idx + MAGIC.length + 8 + back !== exe.length) die('Setup 尾标自检失败');
log('  ✓ Setup 尾标一致（魔法@' + idx + '，zipLen=' + back + '）');
const zipEntries = (() => { let p = 0, n = 0; while (p < zip.length - 4 && zip.readUInt32LE(p) === 0x04034b50) { const nl = zip.readUInt16LE(p + 26); const el = zip.readUInt16LE(p + 28); const cs = zip.readUInt32LE(p + 18); n += 1; p += 30 + nl + el + cs; } return n; })();
log('  ✓ zip 条目 ' + zipEntries + ' 个');
const inZip = ['AgentSoul.exe', 'AgentSoul.exe.config', 'runtime/node.exe', 'app/current.txt', 'app/' + VER + '/src/db/echo-vector-cache.mjs'];
for (const f of inZip) if (!files.some((x) => x.r === f)) die('便携目录缺: ' + f);
log('  ✓ 关键文件都在');

// ── ⑥ 最终 Setup 签名（Authenticode 证书表追加在文件尾；Setup.cs 按 zipLen 精确取载荷，不受影响）──
if (SIGN.enabled) {
  signFiles([SETUP], SIGN, { log });
  const signed = fs.readFileSync(SETUP);
  const at = signed.lastIndexOf(MAGIC);
  const len = at < 0 ? -1 : Number(signed.readBigUInt64LE(at + MAGIC.length));
  if (at < 0 || at + MAGIC.length + 8 + len > signed.length) die('签名后 Setup 里找不到完整载荷');
  log('  ✓ 签名后载荷仍完整（魔法@' + at + '，尾部签名 ' + (signed.length - (at + MAGIC.length + 8 + len)) + ' B）');
}

// ── ⑦ 校验和：不管签没签都生成，随 Release 一起贴出来 ──
const SUMS = path.join(DEV, 'dist', 'SHA256SUMS-' + VER + '.txt');
const SUM_FILES = [ZIP, SETUP, HTMLPATCH, CORE_ZIP, ADDON_ZIP].filter((f) => fs.existsSync(f));
for (const line of writeChecksums(SUMS, SUM_FILES, { signed: SIGN.enabled, note: SIGN.reason })) log('  ' + line);

log('');
log('完成：');
log('  ' + ZIP + '  ' + (fs.statSync(ZIP).size / 1048576).toFixed(1) + ' MB');
log('  ' + SETUP + '  ' + (fs.statSync(SETUP).size / 1048576).toFixed(1) + ' MB');
log('  ' + HTMLPATCH + '  ' + (fs.statSync(HTMLPATCH).size / 1024).toFixed(0) + ' KB');
for (const f of [CORE_ZIP, ADDON_ZIP]) if (fs.existsSync(f)) log('  ' + f + '  ' + (fs.statSync(f).size / 1048576).toFixed(1) + ' MB');
log('  ' + SUMS + (SIGN.enabled ? '' : '  （未签名）'));
if (process.argv.includes('--verify')) {
  log('');
  log('── 端到端验证 ──');
  // ★ 路径跟着改名走：_verify_setup.mjs 已转正为 verify-setup.mjs（2026-11-18）。
  //   改名时漏改这个调用方 → --verify 直接 ENOENT。
  //   教训：搜旧口径必须连**调用方**一起搜，只搜文件名不够。
  execFileSync(process.execPath, [path.join(DEV, 'tools/verify-setup.mjs')], { stdio: 'inherit', cwd: DEV });
}
