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

// ★ 2026-12-02：放行判据从「整行」收窄到「命中的那一段」。
//   旧写法是整行里出现 test / mock / <...> / example 就放行 —— 一行真 key 后面跟一句「latest」或
//   任何 <tag>，真 key 就被放过（实测）。现在只看命中的那段值像不像假的。
const SECRET_VALUE_ALLOW = [
  /x{3,}/i, /your[_-]?/i, /<[^>]*>/, /example/i, /placeholder/i, /changeme/i, /redacted/i, /\*{3,}/,
  /mock/i, /dummy/i, /fake/i, /sample/i, /test/i, /canary/i, /overwrite[-_]?attempt/i, /\$\{/,
  /[:=]\s*["'][A-Z][A-Z0-9_]{3,}["']$/,   // 值是环境变量名（apiKeyEnv: 'DEEPSEEK_API_KEY'）
]
// 整行是「引用」而不是「值」：dpapi:<id> / env:<NAME>
const SECRET_LINE_ALLOW = [/\bdpapi:/i, /\benv:/i]

const SAFE_TEST_IDS = new Set([
  '10001', '10002', '10003', '12345',
  '123456', '1234567', '12345678', '123456789', '1234567890',
  '111111', '222222', '333333', '444444', '555555', '666666', '777777', '888888', '999999',
  '10000001', '10000002', '10000003', '10000004', '10000005', '10000006', '10000007', '10000008', '10000009',
  '90000001', '90000002', '90000003',
])

// 旁边不是路径的一部分（行首 / 空白 / 引号 / 括号 / 等号）才算「一条以 /home 或 /Users 开头的绝对路径」，
// 免得把 <DshHome>/home/sessions 这种相对片段里的 home 当成用户目录。
const HOME_EXCLUDE = '(?!(?:<[^>]+>|%[^%]+%|…|\\.\\.\\.|your|example|user|users|public|default|All Users|name|runner|runneradmin|PRIVATE-[A-Za-z0-9-]+)(?:\\\\\\\\|[\\\\/]))'
const GENERIC_RULES = [
  {
    // ★ 2026-12-02：用户名不再限定 [A-Za-z0-9._-] —— 中文用户名、带空格的用户名（C:\Users\张三\、C:\Users\Bob Smith\）以前都漏掉了。
    name: 'Windows user home directory',
    re: new RegExp('([A-Za-z]:(?:\\\\\\\\|[\\\\/]))(Users)(\\\\\\\\|[\\\\/])' + HOME_EXCLUDE + '([^\\\\/:*?"\'`<>|\\r\\n\\t]{1,64}?)(?=\\\\\\\\|[\\\\/])', 'gi'),
    replace: '$1$2$3<USER>',
  },
  {
    name: 'POSIX user home directory',
    re: new RegExp('((?:^|[\\s"\'`(=]))(/(?:home|Users))(/)' + HOME_EXCLUDE + '([^/\\\\:*?"\'`<>|\\r\\n\\t]{1,64}?)(?=/)', 'gm'),
    replace: '$1$2$3<USER>',
  },
  {
    name: 'Personal OneBot config filename',
    re: /\bonebot_(\d{5,})\.json\b/gi,
    replace: (m, id) => (SAFE_TEST_IDS.has(String(id)) ? m : 'onebot_<botQQ>.json'),
  },
]

// ★ 2026-12-02：QQ / 群号检测重写。
//   旧正则 `(?:group_id|...)\D{0,16}\b(\d{6,11})\b` 一方面会跨过一段无关文字去抓数字（self_id: SELF, time: 1733011200
//   里抓到了时间戳），另一方面认不出 [CQ:at,qq=N]、"qq": N、userId / groupId、QQ号 N、全角冒号这些写法 ——
//   拿 1.2.5 的真实载荷测，已知的真实号码只抓到一半。
//   现在：数字必须紧跟在键与分隔符后面；明确是 QQ 的写法放宽到 5 位起。
const QQ_ID_PATTERNS = [
  /(?:\[CQ:at,qq=|\bqq\b["']?\s*[=:：]\s*["']?|QQ号\s*[:：]?\s*|<at:|<reply:)(\d{5,11})(?!\d)/gi,
  /\b(?:group_id|user_id|self_id|target_id|operator_id|groupId|userId|selfId|targetId|uin)\b["']?\s*[:=]\s*["']?(\d{6,11})(?!\d)/gi,
  /\b(?:group|private):(\d{6,11})(?!\d)/gi,
]

function isPlaceholderId(id) {
  const n = Number(id)
  return SAFE_TEST_IDS.has(id) || /^(\d)\1+$/.test(id)
    || /^[1-9]0{2,}\d{0,3}$/.test(id)          // 10001 / 20003 / 300000 这类一看就是编的
    || (n >= 10000000 && n <= 10000100) || (n >= 90000000 && n <= 90000100)
}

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

/**
 * 把文件字节解成可扫描的文本。返回 { text, encoding } 或 null（真二进制）。
 * ★ 2026-12-02：以前见到 NUL 就当二进制跳过 —— 而 PowerShell 5.1 的 `>` / Out-File 默认写 UTF-16，
 *   这类文本文件里的路径和 key 一个都查不到（实测）。现在按 BOM 解 UTF-16；无 BOM 时用
 *   「偶数位可打印、奇数位多为 0」的形状判断 UTF-16LE。
 */
export function decodeForScan(buf) {
  if (buf.length >= 2 && buf[0] === 0xff && buf[1] === 0xfe) return { text: buf.subarray(2).toString('utf16le'), encoding: 'utf16le' }
  if (buf.length >= 2 && buf[0] === 0xfe && buf[1] === 0xff) {
    const sw = Buffer.from(buf.subarray(2))
    for (let i = 0; i + 1 < sw.length; i += 2) { const t = sw[i]; sw[i] = sw[i + 1]; sw[i + 1] = t }
    return { text: sw.toString('utf16le'), encoding: 'utf16be' }
  }
  if (!buf.includes(0)) return { text: buf.toString('utf8'), encoding: 'utf8' }
  const n = Math.min(buf.length, 4096) & ~1
  let zeroOdd = 0, printableEven = 0
  for (let i = 0; i < n; i += 2) {
    if (buf[i + 1] === 0) zeroOdd++
    if (buf[i] >= 0x09 && buf[i] < 0x7f) printableEven++
  }
  if (n >= 8 && zeroOdd / (n / 2) > 0.6 && printableEven / (n / 2) > 0.6) return { text: buf.toString('utf16le'), encoding: 'utf16le' }
  return null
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
    if (!SECRET_LINE_ALLOW.some((a) => a.test(line))) {
      for (const p of SECRET_PATTERNS) {
        const m = line.match(p.re)
        if (m && !SECRET_VALUE_ALLOW.some((a) => a.test(m[0]))) {
          secretHits.push({ file: relPath, line: ln, kind: p.name })
        }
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
        for (const re of QQ_ID_PATTERNS) {
          re.lastIndex = 0
          let m
          while ((m = re.exec(line)) !== null) {
            if (!isPlaceholderId(m[1])) {
              unknownIdHits.push({ file: relPath, line: ln, kind: 'Non-placeholder numeric ID in chat/QQ context' })
            }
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
function gitBuf(args, root = REPO_ROOT) {
  return execFileSync(GIT_BIN, args, { cwd: root, maxBuffer: 64 * 1024 * 1024 })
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
 * ★ -z 紧跟在子命令后面：调用方以后传 `--` 时，放在末尾的 -z 会被当成路径。
 */
export function listGitPaths(args, root = REPO_ROOT) {
  return git([args[0], '-z', ...args.slice(1)], root).split('\0').filter(Boolean)
}

/** 索引里每个路径的 mode（用来跳过子模块 160000 —— 不靠工作区里「是不是目录」来判断）。 */
function indexModes(root) {
  const out = new Map()
  for (const rec of git(['ls-files', '-s', '-z'], root).split('\0').filter(Boolean)) {
    const tab = rec.indexOf('\t')
    if (tab < 0) continue
    out.set(rec.slice(tab + 1), rec.slice(0, rec.indexOf(' ')))
  }
  return out
}

function isValidUtf8Roundtrip(buf, text) {
  try { return Buffer.from(text, 'utf8').equals(buf) } catch { return false }
}

export function runStaged({ autoFix, root = REPO_ROOT } = {}) {
  const localRules = loadLocalPrivacyRules()
  // ★ 2026-12-02：ACMR → ACMRT。T（类型变更，例如符号链接换成普通文件）以前不在过滤里，直接放行（实测）。
  const staged = listGitPaths(['diff', '--cached', '--name-only', '--diff-filter=ACMRT'], root)
  if (!staged.length) return 0

  const unstagedSet = new Set(listGitPaths(['diff', '--name-only'], root))
  const modes = indexModes(root)

  const blockers = []
  const fixedFiles = []

  for (const rel of staged) {
    const forbidden = isForbiddenRepoPath(rel)
    if (forbidden) {
      blockers.push({ file: rel, line: 0, kind: `Forbidden path (${forbidden})` })
      continue
    }
    if (BINARY_EXT.test(rel)) continue
    if (modes.get(rel) === '160000') continue   // 子模块：没有文件内容可查
    const abs = path.join(root, rel)

    // Read staged blob via git show :rel so partially-staged commits are inspected accurately.
    // ★ 读不到暂存内容 = 没检查。旧写法 `continue` 是静默放行；这里改成拦下（fail-closed）。
    // ★ 2026-12-02：也不再因为「工作区里同名的是个目录」就跳过 —— 查的是暂存内容，不是工作区。
    let buf
    try {
      buf = gitBuf(['show', `:${rel}`], root)
    } catch (e) {
      blockers.push({ file: rel, line: 0, kind: 'Cannot read staged content (not inspected): ' + String((e && e.message) || e).split(/\r?\n/)[0].slice(0, 120) })
      continue
    }
    const decoded = decodeForScan(buf)
    if (!decoded) continue
    const stagedText = decoded.text

    const res = scanAndSanitizeText(rel, stagedText, localRules, { autoFix })
    for (const h of res.secretHits) blockers.push(h)
    for (const c of res.contractErrors) blockers.push({ file: rel, line: 1, kind: c })

    if (res.privacyHits.length) {
      // ★ 2026-12-02：只对「按 UTF-8 能原样往返」的文件自动修复。GBK 的 .bat、UTF-16 文件按 UTF-8 写回会把
      //   中文写成 U+FFFD 并被重新暂存（实测）—— 这类文件拦下来让人手改。
      const canAutoFix = autoFix && !unstagedSet.has(rel) && decoded.encoding === 'utf8' && isValidUtf8Roundtrip(buf, stagedText)
      if (canAutoFix) {
        const recheck = scanAndSanitizeText(rel, res.sanitized, localRules, { autoFix: false })
        if (recheck.privacyHits.length === 0 && recheck.contractErrors.length === 0 && recheck.secretHits.length === 0) {
          fs.writeFileSync(abs, res.sanitized, 'utf8')
          git(['add', '--', rel], root)
          // 重新读一次暂存内容核对 —— 写回与 git add 之间被别的进程改过，也要发现
          const after = gitBuf(['show', `:${rel}`], root).toString('utf8')
          const final = scanAndSanitizeText(rel, after, localRules, { autoFix: false })
          if (final.privacyHits.length || final.secretHits.length) {
            for (const h of [...final.privacyHits, ...final.secretHits]) blockers.push(h)
            continue
          }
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
            : (autoFix && decoded.encoding !== 'utf8' ? `${h.kind} (${decoded.encoding} file: sanitize manually)` : h.kind),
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
export function runCheckDir(targetDir, { autoFix = false, checkIds = false } = {}) {
  const localRules = loadLocalPrivacyRules()
  const absRoot = path.resolve(targetDir)
  if (!fs.existsSync(absRoot) || !fs.statSync(absRoot).isDirectory()) {
    console.error(`⛔ --check-dir: not a directory: ${targetDir}`)
    return 2
  }
  const files = walkDir(absRoot, '', [])
  const blockers = []
  let fixedCount = 0
  let inspected = 0
  let binaries = 0

  for (const { abs, rel } of files) {
    const base = path.basename(rel)
    if (isDevelopmentResidualName(base)) {
      blockers.push({ file: rel, line: 0, kind: 'Development residual file in payload' })
      continue
    }
    if (BINARY_EXT.test(rel)) { binaries++; continue }
    const buf = fs.readFileSync(abs)
    const decoded = decodeForScan(buf)
    if (!decoded) { binaries++; continue }
    inspected++
    const res = scanAndSanitizeText(rel, decoded.text, localRules, { autoFix, skipUnknownQqCheck: !checkIds })
    for (const h of res.secretHits) blockers.push(h)
    for (const c of res.contractErrors) blockers.push({ file: rel, line: 1, kind: c })
    for (const u of res.unknownIdHits) blockers.push(u)
    if (res.privacyHits.length) {
      if (autoFix && res.changed && decoded.encoding === 'utf8' && isValidUtf8Roundtrip(buf, decoded.text)) {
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
  console.log(`✓ Privacy & payload check passed (${inspected} text files inspected, ${binaries} binary skipped)`)
  return 0
}

export function runRepo({ autoFix = false, root = REPO_ROOT } = {}) {
  const localRules = loadLocalPrivacyRules()
  const files = listGitPaths(['ls-files'], root)
  const modes = indexModes(root)
  const blockers = []
  const fromIndex = []
  let changedFiles = 0
  let inspected = 0
  let binaries = 0

  for (const rel of files) {
    if (BINARY_EXT.test(rel)) { binaries++; continue }
    if (modes.get(rel) === '160000') continue
    const abs = path.join(root, rel)
    // ★ 2026-12-02：工作区里缺了的 tracked 文件以前只打警告然后报 passed —— 现在改查索引里的那一份。
    const onDisk = fs.existsSync(abs) && fs.statSync(abs).isFile()
    let buf
    try {
      buf = onDisk ? fs.readFileSync(abs) : gitBuf(['show', `:${rel}`], root)
    } catch (e) {
      blockers.push({ file: rel, line: 0, kind: 'Cannot read (not inspected): ' + String((e && e.message) || e).split(/\r?\n/)[0].slice(0, 120) })
      continue
    }
    if (!onDisk) fromIndex.push(rel)
    const decoded = decodeForScan(buf)
    if (!decoded) { binaries++; continue }
    inspected++
    const res = scanAndSanitizeText(rel, decoded.text, localRules, { autoFix })
    for (const h of res.secretHits) blockers.push(h)
    for (const c of res.contractErrors) blockers.push({ file: rel, line: 1, kind: c })
    // ★ 2026-12-02：--check-repo 以前从不收 ID 命中（--staged 会拦的东西，全仓检查反而放行）
    for (const u of res.unknownIdHits) blockers.push(u)
    if (autoFix && res.changed && onDisk && decoded.encoding === 'utf8' && isValidUtf8Roundtrip(buf, decoded.text)) {
      fs.writeFileSync(abs, res.sanitized, 'utf8')
      changedFiles++
      console.log(`  SANITIZED: ${rel} (${res.privacyHits.length} hits)`)
    } else {
      for (const h of res.privacyHits) blockers.push(h)
    }
  }

  if (autoFix) console.log(`Repo auto-sanitize complete: ${changedFiles} file(s) updated.`)
  if (fromIndex.length) {
    console.log(`ℹ ${fromIndex.length} tracked file(s) missing from the working tree were inspected from the index:`)
    for (const m of fromIndex.slice(0, 10)) console.log(`  ${m}`)
  }
  if (blockers.length) {
    console.error(`⛔ Remaining blockers (${blockers.length}):`)
    for (const b of blockers.slice(0, 25)) console.error(`  ${b.file}:${b.line}  ${b.kind}`)
    return 1
  }
  console.log(`✓ Repo privacy/secret check passed (${files.length} tracked files, ${inspected} text files inspected, ${binaries} binary skipped).`)
  return 0
}

const USAGE = 'usage: privacy-guard.mjs [--staged [--auto-fix]] | --check-repo | --fix-repo | --check-dir <dir> [--check-ids] [--auto-fix]'

const args = process.argv.slice(2)
if (process.argv[1] && path.resolve(process.argv[1]) === fileURLToPath(import.meta.url)) {
  const isStaged = args.includes('--staged')
  const autoFix = args.includes('--auto-fix') || args.includes('--fix-repo')
  const dirIdx = args.indexOf('--check-dir')
  let code = 0
  // ★ 2026-12-02：`--check-dir` 没给目录、或只给了 `--check-ids` 时，以前会落到默认分支
  //   runStaged({autoFix:true}) —— 一个打错的检查命令会去改写并重新暂存文件（实测）。现在报用法错误。
  if (dirIdx >= 0 && (!args[dirIdx + 1] || args[dirIdx + 1].startsWith('--'))) {
    console.error(USAGE)
    process.exit(2)
  }
  if (args.includes('--check-ids') && dirIdx < 0) {
    console.error('--check-ids only applies to --check-dir\n' + USAGE)
    process.exit(2)
  }
  if (isStaged) code = runStaged({ autoFix: autoFix && process.env.SOUL_PRIVACY_NO_AUTOFIX !== '1' })
  else if (dirIdx >= 0) code = runCheckDir(args[dirIdx + 1], { autoFix, checkIds: args.includes('--check-ids') })
  else if (args.includes('--fix-repo') || args.includes('--check-repo')) code = runRepo({ autoFix: args.includes('--fix-repo') })
  else code = runStaged({ autoFix: true })
  process.exit(code)
}
