#!/usr/bin/env node
// make-dist.mjs —— 产出完整单包可发布产物（2026-12-02 重构）
//
//   dist/AgentSoul-<ver>-portable.zip   完整便携单包（壳 + runtime + models + plugins + app/<ver>（含 Aurabot Native 与随包 Rust 内核）+ LICENSE + THIRD-PARTY-NOTICES.txt + README.md + config + workspace）
//   dist/AgentSoul-<ver>-htmlpatch.zip  界面轻量补丁
//   dist/AgentSoul-Setup-<ver>.exe      图形/静默安装器（含 Authenticode 签名兼容）
//   dist/SHA256SUMS.txt                 校验和清单（同步产出 SHA256SUMS-<ver>.txt）
//
// 用法：
//   node tools/make-dist.mjs                    # 构建并自检
//   node tools/make-dist.mjs --verify           # 构建后跑安装→运行→卸载的端到端验证
//   node tools/make-dist.mjs --require-signing  # 没配签名证书就失败（正式发版用）
//
// ★ 2026-12-02 关键改造：
//   ① 白名单载荷核对（listPayloadFiles），绝不带测试/夹具/开发残留；
//   ② 完整单包：保留内建 Aurabot Native、随包 Rust 内核、plugins/、models/、runtime/、LICENSE、THIRD-PARTY-NOTICES.txt、README.md；
//   ③ 废弃 PowerShell Compress-Archive：统一使用 .NET ZipFile::Open 写入严格 POSIX `/` 条目，并在自检中直接解析 Central Directory 断言零 `\` 条目；
//   ④ 整包隐私检查（app + plugins + 根目录文档，含 --check-ids）+ 自家二进制路径泄露扫描 + SHA256SUMS.txt。
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { execFileSync } from 'node:child_process';
import {
  isDevelopmentResidualName,
  isPayloadNote,
  isTestArtifact,
  listPayloadFiles,
  gitTrackedSet,
  trackedMatcher,
  P3R_WALLPAPER_FILES,
  OPTIONAL_CURATED_WALLPAPER_FILES,
  OPTIONAL_V22_ASSET_FILES,
  shouldSkipModelAsset,
  writeTextOnlySharpStub,
  copyModelTreeFiltered,
} from './payload-policy.mjs';
import { signingConfig, signFiles, writeChecksums, createPosixZip, assertPosixZipEntries, findUserPathsInBinary } from './dist-sign.mjs';
import { scanAndSanitizeText, loadLocalPrivacyRules } from '../.githooks/privacy-guard.mjs';

export { shouldSkipModelAsset, writeTextOnlySharpStub, copyModelTreeFiltered, pruneOldDistBuildStages };

function dirSizeBytes(root) {
  let total = 0;
  const stack = [root];
  while (stack.length) {
    const cur = stack.pop();
    let entries;
    try { entries = fs.readdirSync(cur, { withFileTypes: true }); } catch { continue; }
    for (const e of entries) {
      const full = path.join(cur, e.name);
      try {
        const st = fs.lstatSync(full);
        if (st.isSymbolicLink()) continue;
        if (st.isDirectory()) stack.push(full);
        else total += st.size;
      } catch {}
    }
  }
  return total;
}

/**
 * 打包成功后自动清理 dist/build 下旧版 AgentSoul-* staging 目录，默认只保留当前刚打出的版本。
 * 安全护栏：仅匹配直接子目录 /^AgentSoul-.+$/，跳过符号链接，绝不触碰非 staging 目录或 dist 根安装包。
 */
function pruneOldDistBuildStages(buildDir, keepVersion, { keepCount = 1, dryRun = false } = {}) {
  if (!buildDir || !fs.existsSync(buildDir)) return { removed: [], kept: [], freedBytes: 0 };
  const keepName = 'AgentSoul-' + String(keepVersion || '').trim();
  const candidates = [];
  for (const e of fs.readdirSync(buildDir, { withFileTypes: true })) {
    if (!/^AgentSoul-.+$/.test(e.name)) continue;
    const full = path.join(buildDir, e.name);
    let st;
    try { st = fs.lstatSync(full); } catch { continue; }
    if (st.isSymbolicLink() || !st.isDirectory()) continue;
    candidates.push({ name: e.name, full, mtimeMs: st.mtimeMs });
  }
  candidates.sort((a, b) => b.mtimeMs - a.mtimeMs);

  const keepSet = new Set();
  if (keepVersion) keepSet.add(keepName);
  for (const c of candidates) {
    if (keepSet.size >= Math.max(1, keepCount)) break;
    keepSet.add(c.name);
  }

  const removed = [];
  const kept = [];
  let freedBytes = 0;
  for (const c of candidates) {
    if (keepSet.has(c.name)) {
      kept.push(c.name);
      continue;
    }
    const bytes = dirSizeBytes(c.full);
    if (!dryRun) {
      fs.rmSync(c.full, { recursive: true, force: true });
    }
    removed.push({ name: c.name, bytes });
    freedBytes += bytes;
  }
  return { removed, kept, freedBytes };
}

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

function runMakeDist() {
const VER = JSON.parse(fs.readFileSync(path.join(process.cwd(), 'package.json'), 'utf8')).version;
const DEV = process.cwd();

const PROD = process.env.AGENT_SOUL_PROD || loadLocalProdRoot();
if (!PROD) { console.error('✗ 请设置环境变量 AGENT_SOUL_PROD 或配置 ~/.config/agent-soul/dev-paths.json'); process.exit(1); }
const SHELL = path.join(DEV, 'dist/AgentSoul');          // 壳 + WebView2 dll + runtime
const STAGE = path.join(DEV, 'dist/build', 'AgentSoul-' + VER);
const ZIP = path.join(DEV, 'dist', 'AgentSoul-' + VER + '-portable.zip');
const HTMLPATCH = path.join(DEV, 'dist', 'AgentSoul-' + VER + '-htmlpatch.zip');
const SETUP = path.join(DEV, 'dist', 'AgentSoul-Setup-' + VER + '.exe');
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
log('[' + VER + '] 1/5 构建完整便携目录');
rmrf(STAGE);
fs.mkdirSync(STAGE, { recursive: true });

for (const f of ['AgentSoul.exe', 'AgentSoul.exe.config', 'Microsoft.Web.WebView2.Core.dll', 'Microsoft.Web.WebView2.WinForms.dll', 'WebView2Loader.dll']) {
  const s = path.join(SHELL, f);
  if (!fs.existsSync(s)) die('壳缺文件: ' + f);
  fs.copyFileSync(s, path.join(STAGE, f));
}
// 原生 Rust GPU 桌面主程序（零 WebView2 依赖）：必选主程序打入安装根目录；AgentSoul.exe 保留为可选 WebView2 兼容回退
// ★ v3.2.0 版本一致性硬门禁：源码 Cargo.toml 与编译产物 --self-check 版本号必须严格等于 package.json，杜绝“Core 更新却误报旧版”乌龙
const DESKTOP_CARGO_TOML = path.join(DEV, 'native', 'agent-soul-desktop', 'Cargo.toml');
if (fs.existsSync(DESKTOP_CARGO_TOML)) {
  const cargoRaw = fs.readFileSync(DESKTOP_CARGO_TOML, 'utf8');
  const pkgMatch = /\[package\][\s\S]*?^\s*version\s*=\s*"([^"]+)"/m.exec(cargoRaw);
  const cargoVer = pkgMatch ? pkgMatch[1].trim() : '';
  if (!cargoVer || cargoVer !== VER) {
    die('桌面端 Cargo.toml 版本 (' + (cargoVer || '未解析') + ') 与 package.json (' + VER + ') 不一致，请先同步版本号再重新编译 AgentSoulNative.exe');
  }
}
const NATIVE_DESKTOP_BIN = path.join(DEV, 'bin', 'AgentSoulNative.exe');
if (!fs.existsSync(NATIVE_DESKTOP_BIN)) {
  die('缺少原生 Rust GPU 主程序: ' + NATIVE_DESKTOP_BIN + '（请先编译 native/agent-soul-desktop 并复制到 bin/AgentSoulNative.exe）');
}
{
  let selfCheckVer = '';
  try {
    const out = execFileSync(NATIVE_DESKTOP_BIN, ['--self-check'], { encoding: 'utf8', timeout: 20000, windowsHide: true });
    const parsed = JSON.parse(String(out || '').trim());
    selfCheckVer = String(parsed?.version || '').replace(/^v/i, '').trim();
  } catch (e) {
    die('AgentSoulNative.exe --self-check 执行或解析失败：' + String(e?.message || e));
  }
  if (!selfCheckVer || selfCheckVer !== VER) {
    die('bin/AgentSoulNative.exe --self-check 版本 (' + (selfCheckVer || '空') + ') 与 package.json (' + VER + ') 不一致，请重编并覆盖 bin/AgentSoulNative.exe');
  }
  log('  ✓ 桌面端双版本一致性门禁通过：Cargo.toml = AgentSoulNative.exe --self-check = package.json (' + VER + ')');
}
fs.copyFileSync(NATIVE_DESKTOP_BIN, path.join(STAGE, 'AgentSoulNative.exe'));
log('  + 主程序（原生 Rust GPU 桌面端）：AgentSoulNative.exe（' + (fs.statSync(NATIVE_DESKTOP_BIN).size / 1048576).toFixed(2) + ' MB）');
// 法律声明与许可证：优先从仓库根复制，其次回退到 SHELL
for (const legal of ['LICENSE', 'THIRD-PARTY-NOTICES.txt']) {
  const sDev = path.join(DEV, legal);
  const sShell = path.join(SHELL, legal);
  const picked = fs.existsSync(sDev) ? sDev : (fs.existsSync(sShell) ? sShell : null);
  if (!picked) die('缺少法律文档: ' + legal);
  fs.copyFileSync(picked, path.join(STAGE, legal));
}
log('  壳 5 个文件（含 exe.config）+ LICENSE + THIRD-PARTY-NOTICES.txt');
log('  runtime ' + copyDir(path.join(SHELL, 'runtime'), path.join(STAGE, 'runtime')) + ' 个文件');

// 根目录壁纸供安装根下的原生 P3R 目录发现器直接读取（含 18 张必备双画风壁纸 + 可选终末纪元 · P3R 专属壁纸）。
{
  const wallpaperRoot = path.join(DEV, 'wallpapers', 'p3r-4k');
  const requiredSet = new Set(P3R_WALLPAPER_FILES.map((rel) => rel.replace(/\\/g, '/')));
  const optionalSet = new Set(OPTIONAL_CURATED_WALLPAPER_FILES.map((rel) => rel.replace(/\\/g, '/')));
  const actual = walk(wallpaperRoot).map((item) => 'wallpapers/p3r-4k/' + item.r.replace(/\\/g, '/'));
  const actualSet = new Set(actual);
  const missingReq = [...requiredSet].filter((rel) => !actualSet.has(rel));
  const unexpected = actual.filter((rel) => !requiredSet.has(rel) && !optionalSet.has(rel));
  if (missingReq.length || unexpected.length) {
    die(
      'wallpapers/p3r-4k 文件清单异常（必备 18 张 + 可选专属壁纸）：'
      + (missingReq.length ? '缺失=' + missingReq.slice(0, 6).join(',') + ' ' : '')
      + (unexpected.length ? '多余=' + unexpected.slice(0, 6).join(',') : ''),
    );
  }
  const toCopy = [
    ...P3R_WALLPAPER_FILES,
    ...OPTIONAL_CURATED_WALLPAPER_FILES.filter((rel) => actualSet.has(rel)),
  ];
  for (const rel of toCopy) {
    const src = path.join(DEV, ...rel.split('/'));
    if (!fs.statSync(src).isFile()) die('P3R 壁纸缺失: ' + rel);
    const dst = path.join(STAGE, ...rel.split('/'));
    fs.mkdirSync(path.dirname(dst), { recursive: true });
    fs.copyFileSync(src, dst);
  }
  log('  wallpapers/p3r-4k/ ' + toCopy.length + ' 张高清壁纸复制到安装根');
}

const MODEL_SRC = path.join(DEV, 'models');
if (!fs.existsSync(path.join(MODEL_SRC, 'bge-small-zh', 'onnx', 'model_quantized.onnx'))) {
  die('向量模型不在 ' + MODEL_SRC + ' —— 装出来的包会没有语义检索');
}
const modelStats = copyModelTreeFiltered(MODEL_SRC, path.join(STAGE, 'models'));
log('  models/ ' + modelStats.copied + ' 个文件（含 onnx 模型本体与 onnxruntime 原生库；过滤死肉 ' + modelStats.skipped + ' 个 / 瘦身 ' + (modelStats.savedBytes / 1048576).toFixed(1) + ' MB）');

// 白名单逐文件核对 app/<ver>（含完整 src/aurabot/ 与随包 Rust 内核 bin/agent-soul-kernel.exe）
{
  const expected = new Set([...listPayloadFiles(DEV), 'package.json', 'VERSION.txt']);
  const actual = walk(PROD_VER).map((x) => x.r);
  const extra = actual.filter((r) => !expected.has(r));
  const missing = [...expected].filter((r) => !actual.includes(r) && r !== 'VERSION.txt');
  if (missing.length) die('生产载荷缺清单里的文件（先跑 tools/release.mjs）：' + missing.slice(0, 10).join(', '));
  if (extra.length) die('生产载荷里有清单之外的 ' + extra.length + ' 个文件（重跑 release.mjs 生成干净载荷）：' + extra.slice(0, 10).join(', '));
  let n = 0;
  for (const r of actual) {
    const dst = path.join(STAGE, 'app', VER, r);
    fs.mkdirSync(path.dirname(dst), { recursive: true });
    fs.copyFileSync(path.join(PROD_VER, r), dst);
    n += 1;
  }
  log('  app/' + VER + ' ' + n + ' 个文件（白名单完整载荷，含 Aurabot Native 与随包内核）');
}
fs.writeFileSync(path.join(STAGE, 'app', 'current.txt'), VER + '\n', 'utf8');

// config 必须是发布版（相对 dataDir）
const relCfgPath = path.join(DEV, 'config.release.json');
const cfg = JSON.parse(fs.readFileSync(relCfgPath, 'utf8'));
if (path.isAbsolute(String(cfg.dataDir || ''))) die('config.release.json 的 dataDir 是绝对路径 —— 发布版必须相对');
fs.copyFileSync(relCfgPath, path.join(STAGE, 'config.json'));
log('  config.json（相对 dataDir=' + cfg.dataDir + '）');

// README.md 必带（包含变更日志）；不强制要求独立 CHANGELOG.md
const readmeSrc = path.join(DEV, 'README.md');
if (!fs.existsSync(readmeSrc)) die('README.md 不在仓库根');
fs.copyFileSync(readmeSrc, path.join(STAGE, 'README.md'));
log('  README.md（' + (fs.statSync(readmeSrc).size / 1024).toFixed(0) + ' KB）');

// 宿主插件随包走（只收 git 跟踪文件、排除 _verify/ 与开发残留）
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
  log('  plugins/ ' + copyPluginTree(PLUGIN_SRC, path.join(STAGE, 'plugins')) + ' 个文件（只收 git 跟踪的；不含 _verify/）');
  const bad = findForbiddenPayloadEntries(path.join(STAGE, 'plugins'));
  if (bad.length) die('plugins/ 里有运行时数据 / 凭据 / 开发残留，拒绝打包：' + bad.slice(0, 10).join(', '));
}

// v2.2–v2.4 公开七曜主题 2K 底图与大肥鱼（DeepSeek Whale）.microrig 活体视觉资产包随桌面主程序进入根目录 assets/v22/（递归只收 git 跟踪文件）
const V22_ASSETS_SRC = path.join(DEV, 'native', 'agent-soul-desktop', 'assets', 'v22');
if (fs.existsSync(V22_ASSETS_SRC)) {
  const dstAssets = path.join(STAGE, 'assets', 'v22');
  fs.mkdirSync(dstAssets, { recursive: true });
  const copyAssetTree = (from, to, rel = '') => {
    let n = 0;
    for (const e of fs.readdirSync(from, { withFileTypes: true })) {
      const r = rel ? rel + '/' + e.name : e.name;
      const abs = path.join(from, e.name);
      if (fs.lstatSync(abs).isSymbolicLink()) continue;
      if (e.isDirectory()) {
        if (e.name.startsWith('_')) continue;
        n += copyAssetTree(abs, path.join(to, e.name), r);
      } else if (e.isFile()) {
        if (!TRACKED('native/agent-soul-desktop/assets/v22/' + r)) continue;
        fs.mkdirSync(to, { recursive: true });
        fs.copyFileSync(abs, path.join(to, e.name));
        n += 1;
      }
    }
    return n;
  };
  const assetN = copyAssetTree(V22_ASSETS_SRC, dstAssets);
  let extraV22 = 0;
  for (const rel of OPTIONAL_V22_ASSET_FILES) {
    const candidates = [
      path.join(DEV, 'assets', 'v22', ...rel.split('/')),
      path.join(V22_ASSETS_SRC, ...rel.split('/')),
    ];
    const picked = candidates.find((p) => fs.existsSync(p) && fs.statSync(p).isFile());
    if (!picked) continue;
    const dst = path.join(dstAssets, ...rel.split('/'));
    if (!fs.existsSync(dst)) {
      fs.mkdirSync(path.dirname(dst), { recursive: true });
      fs.copyFileSync(picked, dst);
      extraV22 += 1;
    }
  }
  log('  assets/v22/ ' + (assetN + extraV22) + ' 个文件（公开旗舰主题 2K 底图、终末纪元 · P3R 专属壁纸与大肥鱼 .microrig 活体资产包）');
  const badAssets = findForbiddenPayloadEntries(dstAssets);
  if (badAssets.length) die('assets/v22/ 包含禁用条目，拒绝打包：' + badAssets.slice(0, 10).join(', '));
}

// gsv.cpp/ 本地 TTS 工具链与脚本随便携/安装包进入根目录 gsv.cpp/（只收 git 跟踪文件、遵循隐私门禁）
const GSV_SRC = path.join(DEV, 'gsv.cpp');
if (fs.existsSync(GSV_SRC)) {
  const dstGsv = path.join(STAGE, 'gsv.cpp');
  const copyGsvTree = (from, to, rel = '') => {
    let n = 0;
    for (const e of fs.readdirSync(from, { withFileTypes: true })) {
      const r = rel ? rel + '/' + e.name : e.name;
      if (isDevelopmentResidualName(e.name) || isPayloadNote(r) || isTestArtifact(r)) continue;
      const abs = path.join(from, e.name);
      if (fs.lstatSync(abs).isSymbolicLink()) continue;
      if (e.isDirectory()) {
        if (e.name === 'node_modules' || e.name.startsWith('_')) continue;
        n += copyGsvTree(abs, path.join(to, e.name), r);
      } else if (e.isFile()) {
        if (!TRACKED('gsv.cpp/' + r)) continue;
        fs.mkdirSync(to, { recursive: true });
        fs.copyFileSync(abs, path.join(to, e.name));
        n += 1;
      }
    }
    return n;
  };
  const gsvN = copyGsvTree(GSV_SRC, dstGsv);
  log('  gsv.cpp/ ' + gsvN + ' 个文件（只收 git 跟踪的本地语音代理与安装脚本）');
  if (fs.existsSync(dstGsv)) {
    const badGsv = findForbiddenPayloadEntries(dstGsv);
    if (badGsv.length) die('gsv.cpp/ 包含禁用条目，拒绝打包：' + badGsv.slice(0, 10).join(', '));
  }
}

fs.mkdirSync(path.join(STAGE, 'workspace'), { recursive: true });
const wsr = path.join(SHELL, 'workspace/README.txt');
fs.writeFileSync(path.join(STAGE, 'workspace/README.txt'), fs.existsSync(wsr) ? fs.readFileSync(wsr) : '这里是工作区。\n', 'utf8');
log('  workspace/README.txt');

// ── ①c 整包隐私检查：app + plugins + assets + gsv.cpp + 根目录文档 ──
for (const sub of ['app', 'plugins', 'assets', 'gsv.cpp']) {
  const dir = path.join(STAGE, sub);
  if (fs.existsSync(dir)) execFileSync(process.execPath, [GUARD, '--check-dir', dir, '--check-ids'], { stdio: 'inherit' });
}
{
  const rules = loadLocalPrivacyRules();
  const hits = [];
  for (const doc of ['README.md', 'LICENSE', 'THIRD-PARTY-NOTICES.txt', 'workspace/README.txt', 'config.json']) {
    const p = path.join(STAGE, doc);
    if (!fs.existsSync(p)) continue;
    const r = scanAndSanitizeText(doc, fs.readFileSync(p, 'utf8'), rules, {});
    for (const h of [...r.secretHits, ...r.privacyHits, ...r.unknownIdHits]) hits.push(h.file + ':' + h.line + ' ' + h.kind);
  }
  if (hits.length) die('根目录文档没过隐私检查：' + hits.slice(0, 10).join(' | '));
  log('  ✓ 整包隐私检查通过（app / plugins / 根目录文档）');
}

// ── ①d 自家二进制路径泄露检查 + 可选 Authenticode 签名 ──
const OWN_BINARIES = ['AgentSoulNative.exe', 'AgentSoul.exe', 'runtime/SecretStore.exe', 'app/' + VER + '/bin/agent-soul-kernel.exe']
  .map((r) => path.join(STAGE, r)).filter((p) => fs.existsSync(p));
{
  const leaks = [];
  for (const b of OWN_BINARIES) for (const h of findUserPathsInBinary(b)) leaks.push(path.basename(b) + ': ' + h);
  if (leaks.length) die('自家二进制里带着本机用户目录路径（重新构建时重映射路径）：' + leaks.slice(0, 5).join(' | '));
  log('  ✓ 自家二进制 ' + OWN_BINARIES.length + ' 个：没有用户目录路径');
}
// ★ 真 ESM 模块导入闭环自检：确保 STAGE/app/<ver>/src/core-entry.mjs 递归引用的所有本地模块 100% 随包打包，彻底杜绝 Core 启动报 ERR_MODULE_NOT_FOUND
{
  const appVerRoot = path.join(STAGE, 'app', VER);
  const entryFile = path.join(appVerRoot, 'src', 'core-entry.mjs');
  if (!fs.existsSync(entryFile)) die('缺 Core 入口文件: ' + entryFile);
  const seen = new Set();
  const queue = [entryFile];
  const missingImports = [];
  const IMPORT_RE = /(?:^|\n)\s*(?:import|export)\s+(?:[^'"\n]*?\s+from\s+)?['"](\.[^'"]+)['"]/g;
  while (queue.length) {
    const cur = queue.pop();
    if (seen.has(cur)) continue;
    seen.add(cur);
    const code = fs.readFileSync(cur, 'utf8');
    IMPORT_RE.lastIndex = 0;
    let m;
    while ((m = IMPORT_RE.exec(code)) !== null) {
      const spec = m[1];
      if (!spec.startsWith('./') && !spec.startsWith('../')) continue;
      const target = path.resolve(path.dirname(cur), spec);
      if (!fs.existsSync(target)) {
        missingImports.push(path.relative(appVerRoot, cur) + ' -> ' + spec);
      } else if (fs.statSync(target).isFile() && /\.(mjs|js)$/.test(target)) {
        queue.push(target);
      }
    }
  }
  if (missingImports.length) {
    die('Core ESM 静态导入依赖缺失（极可能是新增文件未 git add 或漏进白名单）：' + missingImports.slice(0, 8).join(' | '));
  }
  log('  ✓ Core ESM 模块导入图闭环校验通过（已递归核验 ' + seen.size + ' 个模块，0 缺失）');
}
if (SIGN.enabled) {
  log('[' + VER + '] 签名自家二进制（' + SIGN.mode + '）');
  signFiles(OWN_BINARIES, SIGN, { log });
} else {
  log('  ⚠ 未签名：' + SIGN.reason + '（SHA256SUMS 里会写明）');
}

const files = walk(STAGE);
const total = files.reduce((a, f) => a + f.size, 0);
log('  合计 ' + files.length + ' 个文件 / ' + (total / 1048576).toFixed(1) + ' MB');

// ── ② 打 portable.zip（.NET ZipFile::Open，严格 POSIX `/` 分隔符）──
log('[' + VER + '] 2/5 打 portable.zip（POSIX `/` 分隔符）');
rmrf(ZIP);
const zipRawNames = createPosixZip(STAGE, ZIP);
log('  ' + (fs.statSync(ZIP).size / 1048576).toFixed(1) + ' MB（' + zipRawNames.length + ' 条，0 条反斜杠）');

// ── ②b htmlpatch：只换界面（含 src/web 顶层 + 递归 src/web/shared/ 与 src/web/themes/）──
log('[' + VER + '] 2b/5 htmlpatch（POSIX `/` 分隔符）');
const WEB = path.join(STAGE, 'app', VER, 'src', 'web');
const patchStage = path.join(DEV, 'dist/build/_htmlpatch');
rmrf(patchStage);
const patchFiles = [];
let patchBytes = 0;
const copyPatchFile = (srcAbs, relWebPath) => {
  const dstAbs = path.join(patchStage, 'app', VER, 'src', 'web', relWebPath);
  fs.mkdirSync(path.dirname(dstAbs), { recursive: true });
  fs.copyFileSync(srcAbs, dstAbs);
  patchFiles.push(relWebPath);
  patchBytes += fs.statSync(srcAbs).size;
};
const copyWebSubtree = (subName) => {
  const subRoot = path.join(WEB, subName);
  if (!fs.existsSync(subRoot)) return;
  const visit = (dir, rel = subName) => {
    for (const e of fs.readdirSync(dir, { withFileTypes: true })) {
      if (isDevelopmentResidualName(e.name) || e.name.includes('.bak-')) continue;
      const abs = path.join(dir, e.name);
      const r = rel + '/' + e.name;
      if (isPayloadNote(r) || isTestArtifact(r)) continue;
      if (e.isDirectory()) {
        if (e.name === 'node_modules') continue;
        visit(abs, r);
      } else if (e.isFile() && !/\.mjs$/i.test(e.name)) {
        copyPatchFile(abs, r);
      }
    }
  };
  visit(subRoot, subName);
};
for (const e of fs.readdirSync(WEB, { withFileTypes: true })) {
  if (e.isFile() && /\.(html|css|js)$/i.test(e.name) && !e.name.includes('.bak-') && !isDevelopmentResidualName(e.name)) {
    copyPatchFile(path.join(WEB, e.name), e.name);
  }
}
copyWebSubtree('shared');
copyWebSubtree('themes');
log('  ' + patchFiles.length + ' 个界面文件 / ' + (patchBytes / 1024).toFixed(0) + ' KB（含 shared/ 与 themes/，排除 .mjs 与 .bak-*）');
rmrf(HTMLPATCH);
const patchRawNames = createPosixZip(patchStage, HTMLPATCH);
log('  ' + (fs.statSync(HTMLPATCH).size / 1024).toFixed(0) + ' KB（' + patchRawNames.length + ' 条，0 条反斜杠）');
rmrf(patchStage);

// ── ③ 安装器 stub ──
log('[' + VER + '] 3/5 安装器 stub');
const csPath = path.join(DEV, 'build/Setup.cs');
const stampFile = STUB + '.ver';
const wantVer = VER;
const lastVer = fs.existsSync(stampFile) ? fs.readFileSync(stampFile, 'utf8').trim() : '';
const needBuild = !fs.existsSync(STUB)
  || fs.statSync(csPath).mtimeMs > fs.statSync(STUB).mtimeMs
  || lastVer !== wantVer;
if (needBuild) {
  log('  版本变了或源码更新 —— 走 build-aux.ps1 重编译');
  execFileSync('powershell', ['-NoProfile', '-ExecutionPolicy', 'Bypass', '-File', path.join(DEV, 'build/build-aux.ps1')],
    { stdio: 'inherit', windowsHide: true });
} else log('  stub 是最新的（跳过编译）');
if (!fs.existsSync(STUB)) die('stub 不存在');
try { fs.writeFileSync(stampFile, wantVer, 'utf8'); } catch {}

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

// ── ⑤ 自检（含 ZIP Central Directory 零 `\` 条目硬断言）──────────────────
log('[' + VER + '] 5/5 自检');
const idx = exe.lastIndexOf(MAGIC);
if (idx < 0) die('Setup 里找不到魔法尾标');
const back = Number(exe.readBigUInt64LE(idx + MAGIC.length));
if (idx + MAGIC.length + 8 + back !== exe.length) die('Setup 尾标自检失败');
log('  ✓ Setup 尾标一致（魔法@' + idx + '，zipLen=' + back + '）');

const verifiedZipEntries = assertPosixZipEntries(ZIP);
const verifiedPatchEntries = assertPosixZipEntries(HTMLPATCH);
log('  ✓ ZIP Central Directory 校验通过：portable.zip ' + verifiedZipEntries.length + ' 条 / htmlpatch.zip ' + verifiedPatchEntries.length + ' 条，均 0 条反斜杠');

const inZip = [
  'AgentSoulNative.exe',
  'AgentSoul.exe',
  'AgentSoul.exe.config',
  'LICENSE',
  'THIRD-PARTY-NOTICES.txt',
  'README.md',
  'runtime/node.exe',
  'app/current.txt',
  'app/' + VER + '/src/core-entry.mjs',
  'app/' + VER + '/src/db/echo-vector-cache.mjs',
  'app/' + VER + '/src/db/model-downloader.mjs',
  'app/' + VER + '/src/db/echo-tool-compact.mjs',
  'app/' + VER + '/src/harness/ptc-worker.cjs',
  'app/' + VER + '/src/harness/ptc-runtime.mjs',
  'app/' + VER + '/src/harness/ptc-tool.mjs',
  'app/' + VER + '/src/harness/presets.mjs',
  'app/' + VER + '/src/web/server.mjs',
  'app/' + VER + '/src/web/theme-store-http.mjs',
  'app/' + VER + '/src/web/github-collab-http.mjs',
  'app/' + VER + '/src/aurabot/qq-connect.mjs',
  'app/' + VER + '/src/aurabot/adapter/mount.mjs',
  'app/' + VER + '/bin/agent-soul-kernel.exe',
  'assets/v22/bg-astral-study-v22.webp',
  'assets/v22/hero-welcome-whale-night-v22.webp',
  'assets/v22/atlas-badges-whale-v22.png',
  'assets/v22/themes/agentsoul-ion/backdrop-2k.webp',
  'assets/v22/themes/agentsoul-ion/stage-mascot.webp',
  'assets/v22/themes/agentsoul-ion/stage-sea-wide.webp',
  'assets/v22/themes/agentsoul-ion/stage-sea-portrait.webp',
  'assets/v22/themes/abyssal-biolume/abyssal-biolume.microrig',
  'assets/v22/themes/abyssal-biolume/backdrop-2k.webp',
  'assets/v22/themes/abyssal-biolume/stage-mascot.png',
  'assets/v22/themes/obsidian-prism/backdrop-2k.webp',
  'assets/v22/themes/spatial-astral-study/backdrop-2k.webp',
  'assets/v22/themes/neo-celadon-editorial/backdrop-2k.webp',
  'assets/v22/themes/sunlit-conservatory/backdrop-2k.webp',
  'assets/v22/themes/astrolabe-lattice/backdrop-2k.webp',
  'assets/v22/themes/golden-dusk-study/backdrop-2k.webp',
  'assets/v22/themes/gemini-starcat/backdrop-2k.webp',
  'assets/v22/themes/gemini-starcat/stage-mascot.png',
  'assets/v22/themes/gemini-starcat/gemini-starcat.microrig',
];
for (const f of inZip) if (!verifiedZipEntries.includes(f)) die('便携包缺关键文件: ' + f);
log('  ✓ 默认主程序已入包：AgentSoulNative.exe（保留 AgentSoul.exe 作为 WebView2 兼容回退）');
if (fs.existsSync(path.join(DEV, 'bin', 'agent-soul-kernel.exe'))) {
  const kernelEntry = 'app/' + VER + '/bin/agent-soul-kernel.exe';
  if (!verifiedZipEntries.includes(kernelEntry)) die('便携包缺随包 Rust 内核: ' + kernelEntry);
  log('  ✓ 随包 Rust 内核已入包：' + kernelEntry);
}
log('  ✓ 关键文件都在（完整单包，含 Aurabot Native、plugins/、models/、LICENSE、THIRD-PARTY-NOTICES.txt）');

// ── ⑥ 最终 Setup 签名（Authenticode 证书表追加在文件尾；Setup.cs 按 PayloadLength 精确取载荷）──
if (SIGN.enabled) {
  signFiles([SETUP], SIGN, { log });
  const signed = fs.readFileSync(SETUP);
  const at = signed.lastIndexOf(MAGIC);
  const len = at < 0 ? -1 : Number(signed.readBigUInt64LE(at + MAGIC.length));
  if (at < 0 || at + MAGIC.length + 8 + len > signed.length) die('签名后 Setup 里找不到完整载荷');
  log('  ✓ 签名后载荷仍完整（魔法@' + at + '，尾部签名 ' + (signed.length - (at + MAGIC.length + 8 + len)) + ' B）');
}

// ── ⑦ 校验和：同步输出 dist/SHA256SUMS.txt 与 dist/SHA256SUMS-<ver>.txt ──
const SUMS_LATEST = path.join(DEV, 'dist', 'SHA256SUMS.txt');
const SUMS_VER = path.join(DEV, 'dist', 'SHA256SUMS-' + VER + '.txt');
const SUM_FILES = [ZIP, SETUP, HTMLPATCH].filter((f) => fs.existsSync(f));
const sumLines = writeChecksums(SUMS_LATEST, SUM_FILES, { signed: SIGN.enabled, note: SIGN.reason });
writeChecksums(SUMS_VER, SUM_FILES, { signed: SIGN.enabled, note: SIGN.reason });
for (const line of sumLines) log('  ' + line);

log('');
log('完成：');
log('  ' + ZIP + '  ' + (fs.statSync(ZIP).size / 1048576).toFixed(1) + ' MB');
log('  ' + SETUP + '  ' + (fs.statSync(SETUP).size / 1048576).toFixed(1) + ' MB');
log('  ' + HTMLPATCH + '  ' + (fs.statSync(HTMLPATCH).size / 1024).toFixed(0) + ' KB');
log('  ' + SUMS_LATEST + (SIGN.enabled ? '' : '  （未签名）'));
log('  ' + SUMS_VER + (SIGN.enabled ? '' : '  （未签名）'));
if (process.argv.includes('--verify')) {
  log('');
  log('── 端到端验证 ──');
  execFileSync(process.execPath, [path.join(DEV, 'tools/verify-setup.mjs')], { stdio: 'inherit', cwd: DEV });
}

// ── ⑧ 打包后自动清理旧版 dist/build/AgentSoul-* staging（只保留当前刚打出的版本，防止重度迭代撑爆磁盘）──
const keepOldStaging =
  process.argv.includes('--keep-old-staging') || process.env.AGENT_SOUL_KEEP_OLD_STAGING === '1';
if (!keepOldStaging) {
  const buildDir = path.join(DEV, 'dist', 'build');
  const pruned = pruneOldDistBuildStages(buildDir, VER, { keepCount: 1 });
  if (pruned.removed.length > 0) {
    log('');
    log(
      '── 自动清理旧 staging ── 已删除 '
      + pruned.removed.length
      + ' 个旧目录（释放 '
      + (pruned.freedBytes / 1048576).toFixed(1)
      + ' MB），保留：'
      + pruned.kept.join(', '),
    );
  }
}
}

if (process.argv[1] && path.resolve(process.argv[1]) === path.resolve(fileURLToPath(import.meta.url))) {
  runMakeDist();
}
