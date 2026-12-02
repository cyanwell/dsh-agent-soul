#!/usr/bin/env node
import fs from 'node:fs'
import os from 'node:os'
import path from 'node:path'
import { execFileSync } from 'node:child_process'
import { fileURLToPath } from 'node:url'
import { isDevelopmentResidualName } from '../tools/payload-policy.mjs'

const HERE = path.dirname(fileURLToPath(import.meta.url))
const REPO_ROOT = path.resolve(HERE, '..')

const BINARY_EXT = /\.(exe|dll|zip|7z|gz|png|jpg|jpeg|gif|webp|ico|nupkg|woff2?|ttf|otf|mp4|mp3|wav|sqlite|db|onnx|node|lib|rlib|a|o)$/i

const SECRET_PATTERNS = [
  { name: 'OpenAI/DeepSeek API key (sk-)', re: /\bsk-[A-Za-z0-9_-]{20,}/ },
  { name: 'Anthropic key (sk-ant-)', re: /\bsk-ant-[A-Za-z0-9_-]{20,}/ },
  { name: 'GitHub token', re: /\bgh[pousr]_[A-Za-z0-9]{30,}/ },
  { name: 'GitHub fine-grained PAT', re: /\bgithub_pat_[A-Za-z0-9_]{50,}/ },
  { name: 'AWS Access Key', re: /\bAKIA[0-9A-Z]{16}/ },
  { name: 'Google API key', re: /\bAIza[0-9A-Za-z_-]{35}/ },
  { name: 'Slack token', re: /\bxox[baprs]-[0-9A-Za-z-]{10,}/ },
  { name: 'Private key block', re: /-----BEGIN (?:RSA |EC |OPENSSH |PGP )?PRIVATE KEY-----/ },
  {
    name: 'Hardcoded secret/token literal',
    re: /["']?(?:api[_-]?key|secret[_-]?key|access[_-]?token|auth[_-]?token|client[_-]?secret|password|passwd)["']?\s*[:=]\s*["'][^"'\s]{10,}["']/i,
  },
]

const SECRET_ALLOW = [
  /\bxxx+\b/i, /your[_-]?/i, /<[^>]*>/, /example/i, /placeholder/i, /changeme/i,
  /\bdpapi:/i, /\benv:/i, /\$\{/, /redacted/i, /\*{3,}/, /mock/i, /dummy/i, /test/i,
  /canary/i, /overwrite[-_]?attempt/i, /:\s*["'][A-Z][A-Z0-9_]{3,}["']/,
]

const SAFE_TEST_IDS = new Set([
  '123456', '1234567', '12345678', '123456789', '1234567890',
  '111111', '222222', '333333', '444444', '555555', '666666', '777777', '888888', '999999',
  '10000001', '10000002', '10000003', '10000004', '10000005', '10000006', '10000007', '10000008', '10000009',
  '90000001', '90000002', '90000003',
])

const GENERIC_RULES = [
  {
    name: 'Windows user home directory',
    re: /([A-Za-z]:(?:\\\\|[\\/])|\/)Users(\\\\|[\\/])(?!(?:<[^>]+>|%[^%]+%|your|example|user|public|default|All Users|name|PRIVATE-[A-Za-z0-9-]+)\b)[A-Za-z0-9._-]+(?=(?:\\\\|[\\/]))/gi,
    replace: '$1Users$2<USER>',
  },
  {
    name: 'Personal OneBot config filename',
    re: /\bonebot_(\d{5,})\.json\b/gi,
    replace: (m, id) => (SAFE_TEST_IDS.has(String(id)) ? m : 'onebot_<botQQ>.json'),
  },
]

const UNSAFE_QQ_CTX = /(?:group_id|user_id|self_id|group:|private:|<at:|<reply:|qq:\s*群?)\D{0,16}\b(\d{6,11})\b/gi

function escapeRe(s) {
  return s.replace(/[.*+?^${}()|[\]\\]/g, '\\$&')
}

export function loadLocalPrivacyRules() {
  const rulesPath = process.env.AGENT_SOUL_PRIVACY_RULES
    || path.join(os.homedir(), '.config', 'agent-soul', 'privacy-rules.json')
  try {
    if (!rulesPath || !fs.existsSync(rulesPath)) return { literals: [] }
    const raw = JSON.parse(fs.readFileSync(rulesPath, 'utf8').replace(/^\uFEFF/, ''))
    const literals = Array.isArray(raw?.literals) ? raw.literals : []
    // Longest match first to prevent partial substring truncation.
    const compiled = literals
      .filter((x) => x && typeof x.match === 'string' && x.match.length > 0 && typeof x.replace === 'string')
      .sort((a, b) => b.match.length - a.match.length)
      .map((x) => ({
        name: x.name || 'Local privacy rule',
        re: new RegExp(escapeRe(x.match), x.flags || 'g'),
        replace: x.replace,
      }))
    return { literals: compiled }
  } catch {
    return { literals: [] }
  }
}

export function isForbiddenRepoPath(relPath) {
  const norm = relPath.replace(/\\/g, '/')
  const parts = norm.split('/')
  const base = parts[parts.length - 1]
  if (isDevelopmentResidualName(base)) return 'development residual / temporary file'
  if (/^(?:data|dist|node_modules|_deploy|_runtime|_verify|_selftest_logs|_forensics)\//.test(norm)) {
    return 'local runtime/build directory'
  }
  if (/^native\/_tc_/i.test(norm)) return 'temporary Rust toolchain copy'
  if (/^tools\/_?tmp/i.test(norm)) return 'temporary tools script'
  return null
}

export function checkSelfTemplateContract(relPath, content) {
  const norm = relPath.replace(/\\/g, '/')
  if (norm !== 'seed/SELF.src.md') return []
  const errs = []
  if (Buffer.byteLength(content, 'utf8') > 8192) errs.push('seed/SELF.src.md exceeds 8KB template limit')
  if (!content.includes('{助手名称}') || !content.includes('{用户称呼}')) {
    errs.push('seed/SELF.src.md must keep {助手名称} and {用户称呼} placeholders')
  }
  if (/[A-Za-z]:\\/.test(content)) errs.push('seed/SELF.src.md contains Windows drive path')
  return errs
}

export function scanAndSanitizeText(relPath, content, localRules, opts = {}) {
  const secretHits = []
  const privacyHits = []
  const unknownIdHits = []
  const skipSanitizeSelf = relPath.replace(/\\/g, '/') === '.githooks/privacy-guard.mjs'
    || relPath.replace(/\\/g, '/') === '.githooks/secret-scan.mjs'

  const lines = content.split(/\r?\n/)
  lines.forEach((line, i) => {
    const ln = i + 1
    for (const p of SECRET_PATTERNS) {
      if (p.re.test(line) && !SECRET_ALLOW.some((a) => a.test(line))) {
        secretHits.push({ file: relPath, line: ln, kind: p.name })
      }
    }
    if (!skipSanitizeSelf) {
      for (const r of [...(localRules?.literals || []), ...GENERIC_RULES]) {
        r.re.lastIndex = 0
        if (r.re.test(line)) {
          privacyHits.push({ file: relPath, line: ln, kind: r.name })
        }
      }
      if (!opts.skipUnknownQqCheck) {
        UNSAFE_QQ_CTX.lastIndex = 0
        let m
        while ((m = UNSAFE_QQ_CTX.exec(line)) !== null) {
          const id = m[1]
          const isRepeated = /^(\d)\1+$/.test(id)
          const isSafe = SAFE_TEST_IDS.has(id) || isRepeated || (Number(id) >= 10000000 && Number(id) <= 10000100) || (Number(id) >= 90000000 && Number(id) <= 90000100)
          if (!isSafe) {
            unknownIdHits.push({ file: relPath, line: ln, kind: 'Non-placeholder numeric ID in chat/QQ context' })
          }
        }
      }
    }
  })

  const contractErrors = checkSelfTemplateContract(relPath, content)

  let sanitized = content
  if (opts.autoFix && !skipSanitizeSelf) {
    for (const r of [...(localRules?.literals || []), ...GENERIC_RULES]) {
      r.re.lastIndex = 0
      sanitized = sanitized.replace(r.re, r.replace)
    }
  }

  return {
    secretHits,
    privacyHits,
    unknownIdHits,
    contractErrors,
    changed: sanitized !== content,
    sanitized,
  }
}

function resolveGitBin() {
  const cands = [
    process.env.GIT_BIN,
    'git',
    path.join(process.env.ProgramFiles || 'C:\\Program Files', 'Git', 'cmd', 'git.exe'),
    path.join(process.env.LOCALAPPDATA || '', 'Programs', 'Git', 'cmd', 'git.exe'),
  ].filter(Boolean)
  for (const c of cands) {
    if (c === 'git') {
      try { execFileSync('git', ['--version'], { stdio: 'ignore' }); return 'git' } catch {}
    } else if (fs.existsSync(c)) {
      return c
    }
  }
  return 'git'
}
const GIT_BIN = resolveGitBin()

function git(args, root = REPO_ROOT) {
  return execFileSync(GIT_BIN, args, { cwd: root, encoding: 'utf8', maxBuffer: 64 * 1024 * 1024 })
}

/**
 * 列出 git 给的路径（ls-files / diff --name-only 等），**一律用 -z**。
 *
 * ★ 为什么必须 -z：git 默认 core.quotepath=true，含非 ASCII 的路径会被输出成
 *   `"docs/\344\272\244..."`（带引号的八进制转义）。旧写法按行切分后直接
 *   path.join(REPO_ROOT, rel) → fs.existsSync 恒为 false → `continue` ——
 *   **所有中文文件名的文件都被静默跳过**（docs/ 下 14 个、aurabot 模板 1 个），
 *   --check-repo 却报「passed」。这是放行型失败：检查没做，看起来却和「做了且干净」一样。
 *   -z 输出不做任何转义、以 NUL 分隔，和文件系统上的名字逐字节一致。
 */
export function listGitPaths(args, root = REPO_ROOT) {
  return git([...args, '-z'], root).split('\0').filter(Boolean)
}

function runStaged({ autoFix }) {
  const localRules = loadLocalPrivacyRules()
  const staged = listGitPaths(['diff', '--cached', '--name-only', '--diff-filter=ACMR'])
  if (!staged.length) return 0

  const unstagedSet = new Set(listGitPaths(['diff', '--name-only']))

  const blockers = []
  const fixedFiles = []

  for (const rel of staged) {
    const forbidden = isForbiddenRepoPath(rel)
    if (forbidden) {
      blockers.push({ file: rel, line: 0, kind: `Forbidden path (${forbidden})` })
      continue
    }
    if (BINARY_EXT.test(rel)) continue
    const abs = path.join(REPO_ROOT, rel)
    if (fs.existsSync(abs) && fs.statSync(abs).isDirectory()) continue

    // Read staged blob via git show :rel so partially-staged commits are inspected accurately.
    // ★ 读不到暂存内容 = 没检查。旧写法 `continue` 是静默放行；这里改成拦下（fail-closed）。
    let stagedText
    try {
      const buf = execFileSync(GIT_BIN, ['show', `:${rel}`], { cwd: REPO_ROOT, maxBuffer: 64 * 1024 * 1024 })
      if (buf.includes(0)) continue
      stagedText = buf.toString('utf8')
    } catch (e) {
      blockers.push({ file: rel, line: 0, kind: 'Cannot read staged content (not inspected): ' + String((e && e.message) || e).split(/\r?\n/)[0].slice(0, 120) })
      continue
    }

    const res = scanAndSanitizeText(rel, stagedText, localRules, { autoFix })
    for (const h of res.secretHits) blockers.push(h)
    for (const c of res.contractErrors) blockers.push({ file: rel, line: 1, kind: c })

    if (res.privacyHits.length) {
      if (autoFix && !unstagedSet.has(rel)) {
        const recheck = scanAndSanitizeText(rel, res.sanitized, localRules, { autoFix: false })
        if (recheck.privacyHits.length === 0 && recheck.contractErrors.length === 0 && recheck.secretHits.length === 0) {
          fs.writeFileSync(abs, res.sanitized, 'utf8')
          git(['add', '--', rel])
          fixedFiles.push({ file: rel, count: res.privacyHits.length })
          for (const u of recheck.unknownIdHits) blockers.push(u)
          continue
        }
      }
      for (const h of res.privacyHits) {
        blockers.push({
          ...h,
          kind: unstagedSet.has(rel)
            ? `${h.kind} (partially staged: sanitize & git add manually)`
            : h.kind,
        })
      }
    } else {
      for (const u of res.unknownIdHits) blockers.push(u)
    }
  }

  if (fixedFiles.length) {
    console.log('')
    console.log('  [privacy-guard] Auto-sanitized & re-staged files:')
    for (const f of fixedFiles) console.log(`    ✓ ${f.file} (${f.count} hit(s))`)
  }

  if (blockers.length) {
    console.error('')
    console.error('  ⛔ Commit blocked by privacy/secret guard (raw matched values omitted):')
    for (const b of blockers.slice(0, 25)) {
      console.error(`    ${b.file}:${b.line}   ${b.kind}`)
    }
    if (blockers.length > 25) console.error(`    ... and ${blockers.length - 25} more`)
    console.error('')
    console.error('  Run `node .githooks/privacy-guard.mjs --fix-repo` or remove secrets/forbidden files before committing.')
    return 1
  }
  return 0
}

function walkDir(dir, base, out = []) {
  for (const ent of fs.readdirSync(dir, { withFileTypes: true })) {
    const abs = path.join(dir, ent.name)
    const rel = base ? `${base}/${ent.name}` : ent.name
    if (ent.name === '.git' || ent.name === 'node_modules' || ent.name === 'target') continue
    if (ent.isDirectory()) {
      walkDir(abs, rel, out)
    } else {
      out.push({ abs, rel })
    }
  }
  return out
}

// ★ checkIds（--check-ids）：发布载荷也查「聊天语境里的非占位数字 ID」（QQ 号 / 群号）。
//   旧行为在 --check-dir 下一律跳过这一项 —— 而 1.2.5 发布包里泄露的恰恰是 QQ 号与群号。
//   make-dist.mjs 现在总是带这个开关；手动跑 --check-dir 不带时行为不变。
function runCheckDir(targetDir, { autoFix = false, checkIds = false } = {}) {
  const localRules = loadLocalPrivacyRules()
  const absRoot = path.resolve(targetDir)
  const files = walkDir(absRoot, '', [])
  const blockers = []
  let fixedCount = 0

  for (const { abs, rel } of files) {
    const base = path.basename(rel)
    if (isDevelopmentResidualName(base)) {
      blockers.push({ file: rel, line: 0, kind: 'Development residual file in payload' })
      continue
    }
    if (BINARY_EXT.test(rel)) continue
    const buf = fs.readFileSync(abs)
    if (buf.includes(0)) continue
    const text = buf.toString('utf8')
    const res = scanAndSanitizeText(rel, text, localRules, { autoFix, skipUnknownQqCheck: !checkIds })
    for (const h of res.secretHits) blockers.push(h)
    for (const c of res.contractErrors) blockers.push({ file: rel, line: 1, kind: c })
    for (const u of res.unknownIdHits) blockers.push(u)
    if (res.privacyHits.length) {
      if (autoFix && res.changed) {
        fs.writeFileSync(abs, res.sanitized, 'utf8')
        fixedCount++
      } else {
        for (const h of res.privacyHits) blockers.push(h)
      }
    }
  }

  if (autoFix && fixedCount > 0) console.log(`[privacy-guard] Sanitized ${fixedCount} file(s) in ${targetDir}`)
  if (blockers.length) {
    console.error(`⛔ Payload privacy/secret check failed (${blockers.length} finding(s)):`)
    for (const b of blockers.slice(0, 25)) console.error(`  ${b.file}:${b.line}  ${b.kind}`)
    if (blockers.length > 25) console.error(`  ... +${blockers.length - 25} more`)
    return 1
  }
  console.log(`✓ Privacy & payload check passed (${files.length} files inspected)`)
  return 0
}

function runRepo({ autoFix = false }) {
  const localRules = loadLocalPrivacyRules()
  const files = listGitPaths(['ls-files'])
  const blockers = []
  const missing = []
  let changedFiles = 0
  let inspected = 0

  for (const rel of files) {
    if (BINARY_EXT.test(rel)) continue
    const abs = path.join(REPO_ROOT, rel)
    if (!fs.existsSync(abs)) { missing.push(rel); continue }
    if (fs.statSync(abs).isDirectory()) continue
    inspected++
    const buf = fs.readFileSync(abs)
    if (buf.includes(0)) continue
    const text = buf.toString('utf8')
    const res = scanAndSanitizeText(rel, text, localRules, { autoFix })
    for (const h of res.secretHits) blockers.push(h)
    for (const c of res.contractErrors) blockers.push({ file: rel, line: 1, kind: c })
    if (autoFix && res.changed) {
      fs.writeFileSync(abs, res.sanitized, 'utf8')
      changedFiles++
      console.log(`  SANITIZED: ${rel} (${res.privacyHits.length} hits)`)
    } else {
      for (const h of res.privacyHits) blockers.push(h)
    }
  }

  if (autoFix) console.log(`Repo auto-sanitize complete: ${changedFiles} file(s) updated.`)
  // ★ 「列出来却没检查」必须说出来 —— 否则数字看着对（N tracked files），实际只验了一部分。
  if (missing.length) {
    console.error(`⚠ ${missing.length} tracked file(s) missing from the working tree were NOT inspected:`)
    for (const m of missing.slice(0, 10)) console.error(`  ${m}`)
  }
  if (blockers.length) {
    console.error(`⛔ Remaining blockers (${blockers.length}):`)
    for (const b of blockers.slice(0, 25)) console.error(`  ${b.file}:${b.line}  ${b.kind}`)
    return 1
  }
  console.log(`✓ Repo privacy/secret check passed (${files.length} tracked files, ${inspected} text files inspected).`)
  return 0
}

const args = process.argv.slice(2)
if (process.argv[1] && path.resolve(process.argv[1]) === fileURLToPath(import.meta.url)) {
  const isStaged = args.includes('--staged')
  const autoFix = args.includes('--auto-fix') || args.includes('--fix-repo')
  const dirIdx = args.indexOf('--check-dir')
  let code = 0
  if (isStaged) code = runStaged({ autoFix: autoFix && process.env.SOUL_PRIVACY_NO_AUTOFIX !== '1' })
  else if (dirIdx >= 0 && args[dirIdx + 1]) code = runCheckDir(args[dirIdx + 1], { autoFix, checkIds: args.includes('--check-ids') })
  else if (args.includes('--fix-repo') || args.includes('--check-repo')) code = runRepo({ autoFix: args.includes('--fix-repo') })
  else code = runStaged({ autoFix: true })
  process.exit(code)
}
