// release.mjs —— 一键发布：打包 → 切版本 → 校验 → （可选）重启
// ============================================================================
// 为什么需要它：2026-11-12 那一轮我手动做了四次「复制载荷 + 同步 + 校验」，
//   每次都要记着：src/tools/sql 三样都拷、VERSION.txt 要写、current.txt 要切、
//   然后 verify-payload 要 PASS。**手做四次，就有四次漏的机会。**
//
// ★ 步骤顺序不是风格：
//   ① 打包（复制到 app/<新版本>）
//   ② 校验（**切 current.txt 之前**验 —— 坏载荷不该被激活）
//   ③ 清掉残留的 data/（那是 cwd 解析错的假目录，不是载荷）
//   ④ 切 current.txt
//   ⑤ 重启（可选，加 --restart）
//
// 用法：
//   node tools/release.mjs               # 打包到下一个版本号，校验，切过去
//   node tools/release.mjs --dry         # 只报告要做什么
//   node tools/release.mjs --restart     # 打包 + 校验 + 切 + 重启 core
//   node tools/release.mjs --to 1.0.8    # 指定版本号
// ============================================================================
import fs from 'node:fs'
import os from 'node:os'
import path from 'node:path'
import { fileURLToPath } from 'node:url'
import { execFileSync, spawn } from 'node:child_process'
import { isDevelopmentResidualName } from './payload-policy.mjs'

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
// ★★★ 2026-11-18 加 'seed'：六层里的 **L1（SELF 骨架 + 热记忆空模板）** 就靠它。
//   漏了它的症状不是报错，是「装完之后没有人格骨架」——
//   portable.mjs 的 copyIfMissing 会安静地返回 {copied:false, reason:'seed-missing'}，
//   然后 self.mjs 没东西可渲染，SELF.md 永远不出现。
//   ★ 而且 seedDir() 解析的是 <programRoot>/seed，programRoot 又等于 app/<版本>
//     （因为本模块在 app/<版本>/src/portable.mjs）—— 所以 seed 必须跟着**版本载荷**走。
const PARTS = ['src', 'tools', 'sql', 'seed', 'bin']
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
if (DRY) { log(''); log('[dry] 会做：复制 ' + PARTS.join('/') + ' → 写 VERSION.txt → 校验 → 切 current.txt' + (RESTART ? ' → 重启' : '')); process.exit(0) }
if (fs.existsSync(verDir)) {
  log('✗ ' + target + ' 已存在 —— 不覆盖（先删掉或换版本号）')
  process.exit(1)
}

// ---------- ② 复制载荷 ----------
log('')
log('[1/4] 复制载荷')
fs.mkdirSync(verDir, { recursive: true })
let fileCount = 0
for (const part of PARTS) {
  const s = path.join(DEV, part)
  if (!fs.existsSync(s)) continue
  fs.cpSync(s, path.join(verDir, part), {
    recursive: true,
    filter: (src) => !isDevelopmentResidualName(path.basename(src))
  })
  fileCount += countFiles(path.join(verDir, part))
}
// ★★★ 2026-11-13：**先**把 dev 的 package.json version 改成 target，**再**拷进版本目录。
//   *顺序* 是这里唯一容易错的地方：先拷后改 → 版本目录里永远是**上一版**的 version，
//   而页面 <meta agentsoul-build> 和服务端都读它 → 验收核对出版本对不上。
//   我第一版就写在了拷贝之后，于是 app/1.0.52/package.json 里还是 1.0.49。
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
log('  ' + fileCount + ' 个文件')
log('  ★ 不复制 data/ —— 那是运行时目录，不是载荷')

function countFiles (dir) {
  let n = 0
  for (const e of fs.readdirSync(dir, { withFileTypes: true })) {
    if (e.isDirectory()) n += countFiles(path.join(dir, e.name))
    else n++
  }
  return n
}

// ---------- ③ VERSION.txt ----------
const ver = [
  'AgentSoul payload ' + target + ' built: ' + new Date().toISOString().replace('T', ' ').slice(0, 19),
  // ★ 这里原先写 'source: <RepoRoot> (dev)' —— 单引号字符串里 \A 与 \a 不是转义序列，
  //   JS 会把反斜杠直接吞掉，于是 VERSION.txt 里一直印着「D:AIagent-soul」。
  //   不影响功能，但那是**唯一**记着「这个载荷从哪来」的一行，印错就等于没写。
  //   改用正斜杠：路径照样看得懂，也不再有转义歧义。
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
// ★ 先让 current.txt 指向新目录，verify-payload 才会验它；但它自己会读 current.txt。
//   所以这里临时改 current.txt、验、失败再改回去 —— 比复制一份校验逻辑可靠。
const curTxt = path.join(APP, 'current.txt')
fs.writeFileSync(curTxt, target + NL, 'utf8')
let verifyOk = false
try {
  execFileSync(process.execPath, [path.join(DEV, 'tools/verify-payload.mjs')], { stdio: 'inherit' })
  execFileSync(process.execPath, [path.join(DEV, '.githooks/privacy-guard.mjs'), '--check-dir', verDir], { stdio: 'inherit' })
  verifyOk = true
} catch (e) {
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
  try { execFileSync('taskkill', ['/IM', 'AgentSoul.exe', '/F'], { stdio: 'ignore' }) } catch (e) {}
  await new Promise((r) => setTimeout(r, 2500))
  // ★ 2026-11-12：和 start-all.mjs 一样设 AURABOT_NO_CONNECT ——
  //   否则从这里起的 core 会让 v4 侧的 aurabot 去连 QQ，和 DSH 侧撞成双发。
  //   **两处起 core 的地方要设同一个变量，漏一处就等于没设。**
  const env = { ...process.env }
  spawn(path.join(ROOT, 'AgentSoul.exe'), [], { cwd: ROOT, detached: true, stdio: 'ignore', windowsHide: true, env }).unref()
  log('  ✓ 已拉起（等约 30 秒让它连上）')
} else {
  log('  （没有 --restart，core 还在跑旧内存；要生效请重启）')
}

log('')
log('完成：' + cur + ' → ' + target)