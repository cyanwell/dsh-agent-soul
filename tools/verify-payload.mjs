// verify-payload —— 验「app/<版本>/ 里的载荷真的等于 dev 源白名单清单」
// ============================================================================
import fs from 'node:fs'
import os from 'node:os'
import path from 'node:path'
import crypto from 'node:crypto'
import { fileURLToPath } from 'node:url'
import { listPayloadFiles, PAYLOAD_TREES } from './payload-policy.mjs'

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

const hashOf = (p) => crypto.createHash('sha256').update(fs.readFileSync(p)).digest('hex')

function walkAll (dir, base, out) {
  for (const e of fs.readdirSync(dir, { withFileTypes: true })) {
    const full = path.join(dir, e.name)
    if (e.isDirectory()) walkAll(full, base, out)
    else out.push(path.relative(base, full).replace(/\\/g, '/'))
  }
  return out
}

const flag = process.argv.slice(2).find(arg => arg.startsWith('--candidate='))
const cur = flag ? flag.slice('--candidate='.length) : fs.readFileSync(path.join(APP, 'current.txt'), 'utf8').trim()
if (!/^\d+\.\d+\.\d+(?:-[a-z0-9-]+(?:\.[a-z0-9-]+)*)?$/i.test(cur)) throw Error('候选版本号无效')
const verDir = path.join(APP, cur)
console.log((flag ? 'candidate = ' : 'current.txt = ') + cur)
console.log('版本目录    = ' + verDir)
if (!fs.existsSync(verDir)) {
  console.log('✗ 版本目录不存在')
  process.exit(1)
}

let total = 0, missing = 0, diff = 0, extra = 0
const missList = [], diffList = [], extraList = []

if (flag) {
  const readPackage = root => JSON.parse(fs.readFileSync(path.join(root, 'package.json'), 'utf8'))
  const manifest = { ...readPackage(DEV), version: cur }
  if (JSON.stringify(readPackage(verDir)) !== JSON.stringify(manifest)) throw Error('候选 package.json 与预期不符')
}
const expected = listPayloadFiles(DEV)
if (flag && !['src/core-entry.mjs', 'src/index.mjs'].every(name => expected.includes(name))) {
  throw Error('缺少必需的已跟踪入口')
}
const expectedSet = new Set(expected)
for (const rel of expected) {
  total++
  const d = path.join(verDir, rel)
  if (!fs.existsSync(d)) { missing++; if (missList.length < 10) missList.push(rel); continue }
  if (hashOf(path.join(DEV, rel)) !== hashOf(d)) { diff++; if (diffList.length < 10) diffList.push(rel) }
}
for (const part of PARTS) {
  const verPartDir = path.join(verDir, part)
  if (!fs.existsSync(verPartDir)) continue
  for (const rel of walkAll(verPartDir, verDir, [])) {
    if (!expectedSet.has(rel)) { extra++; if (extraList.length < 10) extraList.push(rel) }
  }
}

console.log('')
console.log('比对 ' + total + ' 个文件')
console.log('  缺失 ' + missing)
for (const x of missList) console.log('    - ' + x)
console.log('  不同 ' + diff)
for (const x of diffList) console.log('    ≠ ' + x)
console.log('  多出 ' + extra)
for (const x of extraList) console.log('    + ' + x)
console.log('')
const ok = missing === 0 && diff === 0 && extra === 0
console.log(ok ? 'ALL PASS · 载荷和 dev 源逐文件一致' : 'FAILED · 载荷和 dev 源不一致（重打包）')
process.exit(ok ? 0 : 1)
