// release.mjs —— 本地安装。先组装和校验，再同步插件与切换指针。
// ============================================================================
// 用法：
//   node tools/release.mjs               # 默认选择下一预览号，校验后在本机切换
//   node tools/release.mjs --dry         # 只报告要做什么
//   node tools/release.mjs --restart     # 打包 + 校验 + 切 + 重启 core
//   node tools/release.mjs --to=1.0.8    # 指定版本号
// ============================================================================
import fs from 'node:fs'
import os from 'node:os'
import path from 'node:path'
import { fileURLToPath } from 'node:url'
import { execFileSync, spawn } from 'node:child_process'
import { payloadReport } from './preview-workbench.mjs'
import { activateLocalPreview } from './workbench/local-activation.mjs'
import {
  listPayloadFiles,
  PAYLOAD_TREES,
  gitTrackedSet,
  trackedMatcher,
  isDevelopmentResidualName,
  isPayloadNote,
  isTestArtifact,
} from './payload-policy.mjs'

const HERE = path.dirname(fileURLToPath(import.meta.url))
function loadLocalProdRoot () {
  try {
    const p = path.join(os.homedir(), '.config', 'agent-soul', 'dev-paths.json')
    if (fs.existsSync(p)) {
      const j = JSON.parse(fs.readFileSync(p, 'utf8').replace(/^\uFEFF/, ''))
      if (j && j.prodRoot) return String(j.prodRoot)
    }
  } catch {}
  return ''
}

const DEV = process.env.AGENT_SOUL_DEV || path.resolve(HERE, '..')
const ROOT = process.env.AGENT_SOUL_PROD || loadLocalProdRoot()
if (!ROOT) { console.error('✗ 请设置环境变量 AGENT_SOUL_PROD 或配置 ~/.config/agent-soul/dev-paths.json'); process.exit(1) }
const APP = path.join(ROOT, 'app')
const PARTS = [...PAYLOAD_TREES, 'tools']
const args = process.argv.slice(2)
const DRY = args.includes('--dry')
const RESTART = args.includes('--restart')
const TO = (args.find((a) => a.startsWith('--to=')) || '').split('=')[1] || ''
const log = (m) => console.log(m)
const NL = String.fromCharCode(10)

function nextVersion (cur) {
  const match = /^(\d+\.\d+)\.(\d+)(?:-preview\.(\d+))?$/.exec(cur)
  if (!match) return ''
  const [, minor, patch, build] = match
  return build == null
    ? minor + '.' + (Number(patch) + 1) + '-preview.1'
    : minor + '.' + patch + '-preview.' + (Number(build) + 1)
}

// ---------- ① 定版本号 ----------
const cur = fs.readFileSync(path.join(APP, 'current.txt'), 'utf8').trim()
const target = TO || nextVersion(cur)
if (!/^(?:0|[1-9]\d*)\.(?:0|[1-9]\d*)\.(?:0|[1-9]\d*)(?:-[a-z0-9-]+(?:\.[a-z0-9-]+)*)?$/i.test(target)) {
  log('✗ 需要有效的版本号，无法推断时请显式指定 --to=X.Y.Z-preview.N')
  process.exit(1)
}
const verDir = path.join(APP, target)
log('当前版本 = ' + cur)
log('目标版本 = ' + target)
log('版本目录 = ' + verDir)
if (DRY) { log(''); log('[dry] 会做：白名单复制 ' + PARTS.join('/') + ' → 写 VERSION.txt → 校验 → 切 current.txt' + (RESTART ? ' → 重启' : '')); process.exit(0) }
if (fs.existsSync(verDir)) {
  log('✗ ' + target + ' 已存在 —— 不覆盖（先删掉或换版本号）')
  process.exit(1)
}

// ---------- ② 复制载荷 ----------
log('')
log('[1/4] 复制载荷')
// The copy list alone cannot detect modules absent from the Git index.
const delivery = payloadReport(DEV)
if (delivery.missing.length || delivery.developmentOnly.length) {
  log('✗ 候选输入缺失或含开发工具，未切换版本')
  for (const p of [...delivery.missing, ...delivery.developmentOnly]) log('  ' + p)
  process.exit(1)
}
for (const name of ['src/core-entry.mjs', 'src/index.mjs']) {
  if (!fs.existsSync(path.join(DEV, name))) throw Error('缺少运行入口 ' + name)
}
if (fs.lstatSync(APP).isSymbolicLink()) throw Error('拒绝写入重定向的 app 目录')
fs.mkdirSync(verDir)
let fileCount = 0
for (const rel of listPayloadFiles(DEV)) {
  const dst = path.join(verDir, rel)
  fs.mkdirSync(path.dirname(dst), { recursive: true })
  fs.copyFileSync(path.join(DEV, rel), dst)
  fileCount++
}
const originalPackage = fs.readFileSync(path.join(DEV, 'package.json'))
const pkg = JSON.parse(originalPackage.toString('utf8'))
const nextPackage = pkg.version === target ? originalPackage
  : Buffer.from(JSON.stringify({ ...pkg, version: target }, null, 2) + NL)
fs.writeFileSync(path.join(verDir, 'package.json'), nextPackage, { flag: 'wx' })
log('  ' + fileCount + ' 个文件（白名单清单：' + PARTS.join('/') + '）')

// 仅收集路径。两个校验都通过之前不写系统插件和版本指针。
const plugins = []
{
  const pluginSrc = path.join(DEV, 'plugins')
  if (fs.existsSync(pluginSrc)) {
    const isTracked = trackedMatcher(gitTrackedSet(DEV))
    const planPlugins = (from, rel = '') => {
      let n = 0
      for (const e of fs.readdirSync(from, { withFileTypes: true })) {
        const r = rel ? rel + '/' + e.name : e.name
        if (isDevelopmentResidualName(e.name) || isPayloadNote(r) || isTestArtifact(r)) continue
        const abs = path.join(from, e.name)
        if (fs.lstatSync(abs).isSymbolicLink()) continue
        if (e.isDirectory()) {
          if (e.name === 'node_modules' || e.name.startsWith('_')) continue
          n += planPlugins(abs, r)
        } else {
          if (!isTracked('plugins/' + r)) continue
          plugins.push({ rel: r, source: abs })
          n++
        }
      }
      return n
    }
    log('  plugins/ 待同步 ' + planPlugins(pluginSrc) + ' 个跟踪文件')
  }
}
log('  ★ 不复制 data/ —— 那是运行时目录，不是载荷')

// ---------- ③ VERSION.txt ----------
const ver = [
  'AgentSoul payload ' + target + ' built: ' + new Date().toISOString().replace('T', ' ').slice(0, 19),
  'source: ./ (release payload)',
  'changes: （由 release.mjs 生成 —— 手写的地方在下面一行）',
  '  ' + (args.find((a) => a.startsWith('--changes=')) || '').replace('--changes=', ''),
  '',
  'This directory is the business payload only. The shell that starts it lives two levels up.',
  'Rollback: edit ..\\current.txt back to ' + cur + '.',
].join(NL)
fs.writeFileSync(path.join(verDir, 'VERSION.txt'), ver + NL, 'utf8')
log('[2/4] VERSION.txt 写好')

// ---------- ④ 校验（切之前）----------
log('[3/4] 校验载荷')
try {
  const verifyOpts = { stdio: 'inherit', windowsHide: true, cwd: DEV,
    env: { ...process.env, AGENT_SOUL_DEV: path.resolve(DEV), AGENT_SOUL_PROD: path.resolve(ROOT) } }
  execFileSync(process.execPath, [path.resolve(DEV, 'tools/verify-payload.mjs'), '--candidate=' + target], verifyOpts)
  execFileSync(process.execPath, [path.resolve(DEV, '.githooks/privacy-guard.mjs'), '--check-dir', path.resolve(verDir), '--check-ids'], verifyOpts)
  activateLocalPreview({ dev: DEV, root: ROOT, before: cur, target, plugins, originalPackage, nextPackage })
} catch (error) {
  log('✗ 候选校验或激活失败，已保留目录供检查。' + error.message)
  process.exit(1)
}
log('  ✓ 完成载荷校验和共享文件切换')

// ---------- ⑤ 重启（可选）----------
log('[4/4] 已切到 ' + target)
if (RESTART) {
  log('  重启 core...')
  try {
    if (!process.env.SOUL_ONEBOT_WS_TOKEN && process.env.SOUL_ONEBOT_CONFIG) {
      const cfg = JSON.parse(fs.readFileSync(process.env.SOUL_ONEBOT_CONFIG, 'utf8'))
      process.env.SOUL_ONEBOT_WS_TOKEN = String(cfg.networks?.wsServers?.[0]?.accessToken || '')
    }
  } catch (e) { log('  ✗ 读不到 token：' + e.message) }
  // The install path, not the image name alone, identifies this instance.
  // Never force an application to exit or relaunch over a live process.
  const launcher = path.resolve(ROOT, 'AgentSoul.exe')
  const env = { ...process.env, AGENT_SOUL_SELECTED_LAUNCHER: launcher }
  try {
    if (process.platform !== 'win32' || !fs.lstatSync(launcher).isFile()) throw Error('No local Windows launcher')
    execFileSync('powershell.exe', ['-NoLogo', '-NoProfile', '-NonInteractive', '-Command', [
      "$ErrorActionPreference = 'Stop'",
      "$apps = @(Get-Process -Name AgentSoul -ErrorAction SilentlyContinue)",
      'foreach ($application in $apps) {',
      '  if (-not $application.Path) { exit 2 }',
      '  if ($application.Path -ine $env:AGENT_SOUL_SELECTED_LAUNCHER) { continue }',
      '  if (-not $application.CloseMainWindow() -or -not $application.WaitForExit(15000)) { exit 3 }',
      '}',
    ].join(NL)], { env, windowsHide: true, stdio: 'ignore', timeout: 20000 })
  } catch {
    log('  未能确认选中实例已正常退出，保留现场，本次不会强制重启。')
    process.exit(2)
  }
  const child = spawn(launcher, [], { cwd: ROOT, detached: true, stdio: 'ignore', windowsHide: true, env })
  await new Promise((resolve, reject) => { child.once('error', reject); child.once('spawn', resolve) })
  child.unref()
  log('  ✓ 已拉起（等约 30 秒让它连上）')
} else {
  log('  （没有 --restart，core 还在跑旧内存；要生效请重启）')
}

log('')
log('完成：' + cur + ' → ' + target)
