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
// ★ 第二轮复核修：
//   · 「x 占位」从 /x{3,}/ 收紧到 8 个以上连续的 x —— 随机 key 里碰巧有 xxx 就被放过；
//   · 去掉「整行出现 dpapi: / env: 就放行」：`{ env: 'prod', apiKey: 'sk-…' }` 这种单行配置里的真 key 以前一个都不报。
//     现在只有「值本身就是 dpapi:<id> / env:<NAME> 引用」才放行；
//   · 每条规则看一行里的**每一处**命中（以前只看第一处：前一个假 key 能掩护后一个真 key）。
const SECRET_VALUE_ALLOW = [
  /x{8,}/i, /your[_-]?/i, /<[^>]*>/, /example/i, /placeholder/i, /changeme/i, /redacted/i, /\*{3,}/,
  /mock/i, /dummy/i, /fake/i, /sample/i, /test/i, /canary/i, /overwrite[-_]?attempt/i, /\$\{/,
  /[:=]\s*["'][A-Z][A-Z0-9_]{3,}["']$/,   // 值是环境变量名（apiKeyEnv: 'DEEPSEEK_API_KEY'）
  /[:=]\s*["'](?:dpapi|env):[A-Za-z0-9_.-]+["']$/i,   // 值是引用（apiKeyRef: 'dpapi:deepseek-official' / 'env:DEEPSEEK_API_KEY'）
]
const SECRET_PATTERNS_G = SECRET_PATTERNS.map((p) => ({
  ...p,
  re: new RegExp(p.re.source, p.re.flags.includes('g') ? p.re.flags : p.re.flags + 'g'),
}))

const SAFE_TEST_IDS = new Set([
  '10001', '10002', '10003', '12345',
  '123456', '1234567', '12345678', '123456789', '1234567890',
  '111111', '222222', '333333', '444444', '555555', '666666', '777777', '888888', '999999',
  '10000001', '10000002', '10000003', '10000004', '10000005', '10000006', '10000007', '10000008', '10000009',
  '90000001', '90000002', '90000003',
])

// 旁边不是路径的一部分（行首 / 空白 / 引号 / 括号 / 等号 / 冒号 / file://）才算「一条以 /home 或 /Users 开头的绝对路径」，
// 免得把 <DshHome>/home/sessions 这种相对片段里的 home 当成用户目录。
const SEP = '(?:\\\\{1,4}|/)'
// 名字后面可以直接结束的字符（含中文全角标点：行文里常写「C:\Users\...）」）
const TERM_CHARS = '"\'`;,)\\s\\uFF09\\uFF0C\\u3002\\uFF1B\\uFF1A\\u3001\\u300D\\u300F\\u201D\\u2019'
const HOME_EXCLUDE = '(?!(?:<[^>]+>|%[^%]+%|…)|(?:your|example|user|users|public|default|All Users|name|runner|runneradmin|PRIVATE-[A-Za-z0-9-]+'
  + '|node|linuxbrew|Shared|ubuntu|vagrant|ec2-user|admin|guest|git|app|codespace|vscode|jovyan|root|nobody)(?:' + SEP + '|[' + TERM_CHARS + ']|$))'
// 名字：首字符不能是空白 / 变量符 / 点（... 省略号、.hidden）/ 模板与字符类的开头；带空格的名字只在后面跟着分隔符时才认
const NAME_HEAD = '[^\\\\/:*?"\'`<>|\\r\\n\\t\\s$%\\[{(.…]'
const NAME_SPACED = NAME_HEAD + '[^\\\\/:*?"\'`<>|\\r\\n\\t]{0,63}?(?=' + SEP + ')'
const NAME_TAIL = NAME_HEAD + '[^\\\\/:*?"\'`<>|\\r\\n\\t' + TERM_CHARS + ']{0,63}(?=[' + TERM_CHARS + ']|$)'
const homeReplace = (m, pre, root, sep) => pre + root + sep + '<USER>'

const GENERIC_RULES = [
  {
    // ★ 2026-12-02：用户名不再限定 [A-Za-z0-9._-] —— 支持中文用户名、带空格的用户名、1–4 反斜杠与无尾斜杠。
    name: 'Windows user home directory',
    re: new RegExp('([A-Za-z]:' + SEP + ')(Users)(' + SEP + ')' + HOME_EXCLUDE + '(?:(' + NAME_SPACED + ')|(' + NAME_TAIL + '))', 'gi'),
    replace: homeReplace,
  },
  {
    name: 'POSIX user home directory',
    re: new RegExp('((?:^|[\\s"\'`(=:]|file://|(?:/mnt)?/[A-Za-z](?=/Users/)))(/(?:home|Users))(/)' + HOME_EXCLUDE + '(?:(' + NAME_SPACED.replace('(?=' + SEP + ')', '(?=/)') + ')|(' + NAME_TAIL + '))', 'gm'),
    replace: homeReplace,
  },
  {
    name: 'Personal OneBot config filename',
    re: /\bonebot_(\d{5,})\.json\b/gi,
    replace: (m, id) => (SAFE_TEST_IDS.has(String(id)) ? m : 'onebot_<botQQ>.json'),
  },
]

// ★ 2026-12-02：QQ / 群号上下文检测重写，防时间戳误报并覆盖 [CQ:at,qq=N]、qq:群N、ownerQQ/botQQ、全角冒号与中文写法。
const QQ_ID_PATTERNS = [
  /(?:\[CQ:at,qq=|\bqq\b["']?\s*(?:={2,3}|[=:：])\s*["']?(?:群|私聊)?|Q\s*Q\s*号(?:码)?\s*[:：]?\s*|群\s*号(?:码)?\s*[:：]?\s*|<at:|<reply:)(\d{5,11})(?!\d)/gi,
  /\b(?:group_id|user_id|self_id|target_id|operator_id|groupId|userId|selfId|targetId|uin|ownerQQ|botQQ|masterQQ|adminQQ|selfQQ|qqId|qqNumber)\b["']?\s*(?:[!=]={1,2}|[:=：])\s*["']?(\d{6,11})(?!\d)/gi,
  /\b(?:group|private):(\d{6,11})(?!\d)/gi,
]

function isPlaceholderId(id) {
  const n = Number(id)
  return SAFE_TEST_IDS.has(id) || /^(\d)\1+$/.test(id)
    || /^[1-9]0{2,}\d{0,3}$/.test(id)          // 10001 / 20003 / 300000 这类明显占位号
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
 * 支持 UTF-8、UTF-16LE/BE（含无 BOM 与中文为主 UTF-16LE）、以及混入零星 NUL 的 UTF-8。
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
  // UTF-8 文本里混进零星 NUL：照样扫描（但不自动修复）。必须在「中文 UTF-16」判断之前。
  let nul = 0
  for (const b of buf) if (b === 0) nul++
  if (nul <= 64 && nul <= Math.max(4, buf.length / 100)) {
    const stripped = Buffer.from(buf.filter((b) => b !== 0))
    const text = stripped.toString('utf8')
    if (Buffer.from(text, 'utf8').equals(stripped)) return { text, encoding: 'utf8-with-nul' }
  }
  // 以中文为主、没有 BOM 的 UTF-16LE
  if ((buf.length & 1) === 0 && buf.length >= 8) {
    const t = buf.toString('utf16le')
    let plausible = 0, total = 0
    for (const ch of t.slice(0, 2048)) {
      const c = ch.codePointAt(0)
      total++
      if ((c >= 0x20 && c < 0x7f) || c === 0x09 || c === 0x0a || c === 0x0d
        || (c >= 0x4e00 && c <= 0x9fff) || (c >= 0x3000 && c <= 0x303f) || (c >= 0xff00 && c <= 0xffef)) plausible++
    }
    if (total >= 4 && plausible / total > 0.9) return { text: t, encoding: 'utf16le' }
  }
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
    for (const p of SECRET_PATTERNS_G) {
      p.re.lastIndex = 0
      for (const m of line.matchAll(p.re)) {
        if (!SECRET_VALUE_ALLOW.some((a) => a.test(m[0]))) {
          secretHits.push({ file: relPath, line: ln, kind: p.name })
          break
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

export function resolveGitBin() {
  const cands = [
    process.env.GIT_BIN,
    'git',
    path.join(process.env.ProgramFiles || 'C:\\Program Files', 'Git', 'cmd', 'git.exe'),
    path.join(process.env.LOCALAPPDATA || '', 'Programs', 'Git', 'cmd', 'git.exe'),
  ].filter(Boolean)
  for (const c of cands) {
    if (c === 'git') {
      try { execFileSync('git', ['--version'], { stdio: 'ignore', windowsHide: true }); return 'git' } catch {}
    } else if (fs.existsSync(c)) {
      return c
    }
  }
  return 'git'
}
const GIT_BIN = resolveGitBin()

function git(args, root = REPO_ROOT) {
  return execFileSync(GIT_BIN, args, { cwd: root, encoding: 'utf8', maxBuffer: 64 * 1024 * 1024, windowsHide: true })
}
/** 把一个确切路径加进暂存区（防 [id].js 之类被 pathspec 当通配）。 */
function gitAddLiteral(rel, root = REPO_ROOT) {
  return git(['add', '--', ':(literal)' + rel], root)
}
function gitBuf(args, root = REPO_ROOT) {
  return execFileSync(GIT_BIN, args, { cwd: root, maxBuffer: 64 * 1024 * 1024, windowsHide: true })
}

/**
 * 列出 git 给的路径（ls-files / diff --name-only 等），一律用 -z（NUL 分隔），
 * 避免 core.quotepath=true 导致中文文件名被八进制转义从而静默跳过。
 */
export function listGitPaths(args, root = REPO_ROOT) {
  return git([args[0], '-z', ...args.slice(1)], root).split('\0').filter(Boolean)
}

/** 索引里每个路径的 mode（用来跳过子模块 160000、识别符号链接 120000）。 */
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
/** 符号链接 / junction：自动修复绝不写它（会写穿到仓库外）。 */
function isLink(abs) {
  try { return fs.lstatSync(abs).isSymbolicLink() } catch { return false }
}

export function runStaged({ autoFix, root = REPO_ROOT } = {}) {
  const localRules = loadLocalPrivacyRules()
  // ACMR → ACMRT：类型变更（如 symlink 换普通文件）也纳入扫描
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
    if (modes.get(rel) === '160000') continue   // 子模块
    const isSymlink = modes.get(rel) === '120000'
    const abs = path.join(root, rel)

    // Read staged blob via git show :rel so partially-staged commits and deleted-from-worktree files are inspected accurately (fail-closed).
    let buf
    try {
      buf = gitBuf(['show', `:${rel}`], root)
    } catch (e) {
      blockers.push({
        file: rel,
        line: 0,
        kind: 'Cannot read staged content (not inspected): ' + String((e && e.message) || e).split(/\r?\n/)[0].slice(0, 120),
      })
      continue
    }
    const decoded = decodeForScan(buf)
    if (!decoded) continue
    const stagedText = decoded.text

    const res = scanAndSanitizeText(rel, stagedText, localRules, { autoFix })
    for (const h of res.secretHits) blockers.push(h)
    for (const c of res.contractErrors) blockers.push({ file: rel, line: 1, kind: c })

    if (res.privacyHits.length) {
      let worktreeIsLink = false
      try { worktreeIsLink = fs.lstatSync(abs).isSymbolicLink() } catch {}
      const canAutoFix = autoFix && !isSymlink && !worktreeIsLink && !unstagedSet.has(rel)
        && decoded.encoding === 'utf8' && isValidUtf8Roundtrip(buf, stagedText)
      let worktreeFixed = null
      if (canAutoFix) {
        try {
          const wtBuf = fs.readFileSync(abs)
          const wtText = wtBuf.toString('utf8')
          if (isValidUtf8Roundtrip(wtBuf, wtText)) {
            worktreeFixed = scanAndSanitizeText(rel, wtText, localRules, { autoFix: true }).sanitized
          }
        } catch {
          worktreeFixed = null
        }
      }
      if (canAutoFix && worktreeFixed !== null) {
        const recheck = scanAndSanitizeText(rel, worktreeFixed, localRules, { autoFix: false })
        if (recheck.privacyHits.length === 0 && recheck.contractErrors.length === 0 && recheck.secretHits.length === 0) {
          fs.writeFileSync(abs, worktreeFixed, 'utf8')
          gitAddLiteral(rel, root)
          // 重新读一次暂存内容核对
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
            : (isSymlink || worktreeIsLink) ? `${h.kind} (symlink: fix manually)`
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
      if (autoFix && res.changed && !isLink(abs) && decoded.encoding === 'utf8' && isValidUtf8Roundtrip(buf, decoded.text)) {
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
    const onDisk = fs.existsSync(abs) && fs.statSync(abs).isFile()
    let buf
    try {
      buf = onDisk ? fs.readFileSync(abs) : gitBuf(['show', `:${rel}`], root)
    } catch (e) {
      blockers.push({
        file: rel,
        line: 0,
        kind: 'Cannot read (not inspected): ' + String((e && e.message) || e).split(/\r?\n/)[0].slice(0, 120),
      })
      continue
    }
    if (!onDisk) fromIndex.push(rel)
    const decoded = decodeForScan(buf)
    if (!decoded) { binaries++; continue }
    inspected++
    const res = scanAndSanitizeText(rel, decoded.text, localRules, { autoFix })
    for (const h of res.secretHits) blockers.push(h)
    for (const c of res.contractErrors) blockers.push({ file: rel, line: 1, kind: c })
    for (const u of res.unknownIdHits) blockers.push(u)
    if (autoFix && res.changed && onDisk && !isLink(abs) && decoded.encoding === 'utf8' && isValidUtf8Roundtrip(buf, decoded.text)) {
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

export function parseGuardArgs(argv, env = process.env) {
  const known = new Set(['--staged', '--auto-fix', '--check-repo', '--fix-repo', '--check-dir', '--check-ids', '--help', '-h'])
  let dir = null
  for (let i = 0; i < argv.length; i++) {
    const a = argv[i]
    if (a === '--check-dir') {
      const v = argv[i + 1]
      if (!v || v.startsWith('-')) return { error: '--check-dir needs a directory' }
      dir = v
      i++
      continue
    }
    if (!known.has(a)) return { error: 'unknown argument: ' + a }
  }
  if (argv.includes('--help') || argv.includes('-h')) return { mode: 'help', autoFix: false, checkIds: false }
  const modes = [argv.includes('--staged'), argv.includes('--check-repo') || argv.includes('--fix-repo'), dir !== null].filter(Boolean).length
  if (modes > 1) return { error: 'choose one of --staged / --check-repo / --fix-repo / --check-dir' }
  if (argv.includes('--check-ids') && dir === null) return { error: '--check-ids only applies to --check-dir' }
  const noAutoFix = String(env.SOUL_PRIVACY_NO_AUTOFIX || '') === '1'
  if (dir !== null) return { mode: 'dir', dir, autoFix: argv.includes('--auto-fix'), checkIds: argv.includes('--check-ids') }
  if (argv.includes('--check-repo') || argv.includes('--fix-repo')) return { mode: 'repo', autoFix: argv.includes('--fix-repo'), checkIds: false }
  const wantFix = argv.length === 0 || argv.includes('--auto-fix')
  return { mode: 'staged', autoFix: wantFix && !noAutoFix, checkIds: false }
}

function isDirectRun() {
  if (!process.argv[1]) return false
  const self = fileURLToPath(import.meta.url)
  const norm = (p) => {
    let r = p
    try { r = fs.realpathSync.native(p) } catch {
      try { r = fs.realpathSync(p) } catch { r = path.resolve(p) }
    }
    return process.platform === 'win32' ? r.toLowerCase() : r
  }
  return norm(process.argv[1]) === norm(self)
}

if (isDirectRun()) {
  const opt = parseGuardArgs(process.argv.slice(2))
  if (opt.error) { console.error(opt.error + '\n' + USAGE); process.exit(2) }
  if (opt.mode === 'help') { console.log(USAGE); process.exit(0) }
  let code = 0
  if (opt.mode === 'staged') code = runStaged({ autoFix: opt.autoFix })
  else if (opt.mode === 'dir') code = runCheckDir(opt.dir, { autoFix: opt.autoFix, checkIds: opt.checkIds })
  else code = runRepo({ autoFix: opt.autoFix })
  process.exit(code)
}
