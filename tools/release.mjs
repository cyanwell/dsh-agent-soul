// release.mjs —— 一键发布：白名单打包 → 切版本 → 校验 → （可选）重启
// ============================================================================
// 用法：
//   node tools/release.mjs               # 打包到下一个版本号，校验，切过去
//   node tools/release.mjs --dry         # 只报告要做什么
//   node tools/release.mjs --restart     # 打包 + 校验 + 切 + 重启 core
//   node tools/release.mjs --to=1.0.8    # 指定版本号
// ============================================================================
import fs from 'node:fs'
import os from 'node:os'
import path from 'node:path'
import { fileURLToPath } from 'node:url'
import { execFileSync, spawn } from 'node:child_process'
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
  const m = /^(\d+)\.(\d+)\.(\d+)$/.exec(cur)
  if (!m) return ''
  return m[1] + '.' + m[2] + '.' + (Number(m[3]) + 1)
}

// ---------- ① 定版本号 ----------
const cur = fs.readFileSync(path.join(APP, 'current.txt'), 'utf8').trim()
const target = TO || nextVersion(cur)
if (!target) { log('✗ 版本号读不出来：' + cur); process.exit(1) }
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
fs.mkdirSync(verDir, { recursive: true })
let fileCount = 0
for (const rel of listPayloadFiles(DEV)) {
  const dst = path.join(verDir, rel)
  fs.mkdirSync(path.dirname(dst), { recursive: true })
  fs.copyFileSync(path.join(DEV, rel), dst)
  fileCount++
}
try {
  const pkgPath = path.join(DEV, 'package.json')
  const pkg = JSON.parse(fs.readFileSync(pkgPath, 'utf8'))
  if (pkg.version !== target) {
    pkg.version = target
    fs.writeFileSync(pkgPath, JSON.stringify(pkg, null, 2) + NL, 'utf8')
    log('        package.json version -> ' + target)
  }
} catch (e) { log('        (package.json version 没同步上：' + (e && e.message) + ')') }
fs.copyFileSync(path.join(DEV, 'package.json'), path.join(verDir, 'package.json'))
log('  ' + fileCount + ' 个文件（白名单清单：' + PARTS.join('/') + '）')

// 同步仓库跟踪的一等插件（plugins/ -> <ROOT>/plugins/，与 make-dist.mjs 一致）
{
  const pluginSrc = path.join(DEV, 'plugins')
  const pluginDst = path.join(ROOT, 'plugins')
  if (fs.existsSync(pluginSrc)) {
    const isTracked = trackedMatcher(gitTrackedSet(DEV))
    const copyPlugins = (from, to, rel = '') => {
      let n = 0
      for (const e of fs.readdirSync(from, { withFileTypes: true })) {
        const r = rel ? rel + '/' + e.name : e.name
        if (isDevelopmentResidualName(e.name) || isPayloadNote(r) || isTestArtifact(r)) continue
        const abs = path.join(from, e.name)
        if (fs.lstatSync(abs).isSymbolicLink()) continue
        if (e.isDirectory()) {
          if (e.name === 'node_modules' || e.name.startsWith('_')) continue
          n += copyPlugins(abs, path.join(to, e.name), r)
        } else {
          if (!isTracked('plugins/' + r)) continue
          fs.mkdirSync(to, { recursive: true })
          fs.copyFileSync(abs, path.join(to, e.name))
          n++
        }
      }
      return n
    }
    const pn = copyPlugins(pluginSrc, pluginDst)
    log('  plugins/ 同步 ' + pn + ' 个跟踪文件 -> ' + pluginDst)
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
const curTxt = path.join(APP, 'current.txt')
fs.writeFileSync(curTxt, target + NL, 'utf8')
let verifyOk = false
try {
  execFileSync(process.execPath, [path.join(DEV, 'tools/verify-payload.mjs')], { stdio: 'inherit' })
  execFileSync(process.execPath, [path.join(DEV, '.githooks/privacy-guard.mjs'), '--check-dir', verDir, '--check-ids'], { stdio: 'inherit' })
  verifyOk = true
} catch {
  verifyOk = false
}
if (!verifyOk) {
  log('')
  log('✗ 校验失败 —— 回滚 current.txt 到 ' + cur)
  fs.writeFileSync(curTxt, cur + NL, 'utf8')
  log('  （' + target + ' 目录保留，没激活）')
  process.exit(1)
}
log('  ✓ 载荷和 dev 源逐文件一致')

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
  try { execFileSync('taskkill', ['/IM', 'AgentSoul.exe', '/F'], { stdio: 'ignore' }) } catch {}
  await new Promise((r) => setTimeout(r, 2500))
  const env = { ...process.env }
  spawn(path.join(ROOT, 'AgentSoul.exe'), [], { cwd: ROOT, detached: true, stdio: 'ignore', windowsHide: true, env }).unref()
  log('  ✓ 已拉起（等约 30 秒让它连上）')
} else {
  log('  （没有 --restart，core 还在跑旧内存；要生效请重启）')
}

log('')
log('完成：' + cur + ' → ' + target)
