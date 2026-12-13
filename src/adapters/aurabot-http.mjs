// adapters · aurabot 状态的口（③ 面板的数据源）
// ============================================================================
// ★★ 这个文件的第一条纪律：**脱敏**。
//   aurabot 的 config.json 里有 snowluma.httpToken / wsToken / imageGen.apiKey ——
//   那是凭据。这个口只回**白名单字段**，其余一律不出。
//
//   ★ 判据不是「把 token 字段删掉」，而是「只给白名单里的键」——
//     因为以后 aurabot 加了新字段，黑名单会漏，白名单不会。
//
// ★ 只读。改配置是另一件事（要校验、要备份、要防半截写），不塞在这里。
// ============================================================================

import fs from 'node:fs'
import path from 'node:path'

const ABS_PATH_RE = /(?:[A-Za-z]:\\[^\s"'`]+|\/(?:Users|home|etc|var|opt|tmp|root|proc|sys)\/[^\s"'`]+)/gi

function redactAbsPaths (s) {
  if (typeof s !== 'string') return s
  return s.replace(ABS_PATH_RE, '<path>')
}

function maskIdentityId (raw) {
  const s = String(raw == null ? '' : raw).trim()
  if (!s) return ''
  if (s.length <= 4) return '****'
  return s.slice(0, 2) + '****' + s.slice(-2)
}

// ★ 路径来自实际环境（aurabot 是 DSH 插件，配置在 plugins-data 下）
// ★ 2026-11-21（#11 同类）：原来写死 D 盘。分发版上这是**一条不存在的路径**，
//   而它会被直接报给用户（"Cannot find module '.../D:/AI/...'"）。
//   ★ 判据与哨兵一致：**未配置就是未配置，不要假装健康，也不要报一条本机才有的路径。**
export const AURABOT_DIR = process.env.AGENT_SOUL_AURABOT_DIR || process.env.AURABOT_DATA_DIR || null

// 白名单：只有这些键会出现在 /api/aurabot 的返回里（同时兼容 camelCase botQq/ownerQq 与历史 botQQ/ownerQQ）
const WHITELIST = [
  'enabled', 'dryRun', 'setupDone', 'botQQ', 'botQq', 'ownerQQ', 'ownerQq', 'ownerName', 'ownerLevel',
  'longTasks', 'gateway', 'workspaceDir',
]

let reads = 0
let failures = 0

export const AURABOT_STATUS_PORT = Object.freeze({
  id: 'aurabot-status-core',
  v: 1,
  routes: ['GET /api/aurabot'],
  writes: 0,
  capabilities: { receive: false, send: false, sendRoutes: [], apiCalls: [] },
})

export function aurabotView () {
  return { port: AURABOT_STATUS_PORT.id, v: AURABOT_STATUS_PORT.v, reads, failures }
}

/** 数一个目录里的文件数（不存在返回 0，不抛） */
function countFiles (dir) {
  try { return fs.readdirSync(dir, { withFileTypes: true }).filter((e) => e.isFile()).length } catch { return 0 }
}

/** 只挑白名单里的键（并同步对齐 botQq/botQQ 与 ownerQq/ownerQQ） */
function pickWhitelisted (cfg) {
  const out = {}
  for (const k of WHITELIST) {
    if (Object.prototype.hasOwnProperty.call(cfg, k)) out[k] = cfg[k]
  }
  const botVal = out.botQq !== undefined ? out.botQq : out.botQQ
  if (botVal !== undefined) {
    out.botQq = botVal
    out.botQQ = botVal
  }
  const ownerVal = out.ownerQq !== undefined ? out.ownerQq : out.ownerQQ
  if (ownerVal !== undefined) {
    out.ownerQq = ownerVal
    out.ownerQQ = ownerVal
  }
  return out
}

/**
 * 拼 /api/aurabot 的 payload。
 * ★ 只读 + 脱敏 + 坏配置不抛（回 error 字段，让页面显示得出来）。
 */
export function aurabotStatus (opts = {}) {
  const dir = opts.dir || process.env.AGENT_SOUL_AURABOT_DIR || process.env.AURABOT_DATA_DIR || AURABOT_DIR
  // ★ 2026-11-21：**未配置就不去拼路径。** path.join(null, ...) 是 TypeError，
  //   而"回一条不存在的 D 盘路径"同样不可接受。判据同哨兵：未配置 → UNCONFIGURED。
  if (!dir) {
    return { ok: false, unconfigured: true, dir: null, dataDir: null, configPath: null, configExists: false, config: null,
      counts: { stickers: 0, personas: 0 }, error: '未配置 AURABOT_DATA_DIR / AGENT_SOUL_AURABOT_DIR' }
  }
  const cfgFile = path.join(dir, 'config.json')
  const out = {
    ok: true,
    dir,
    dataDir: dir,
    configPath: cfgFile,
    configExists: false,
    config: null,
    counts: { stickers: 0, personas: 0 },
    error: null,
  }
  try {
    if (fs.existsSync(cfgFile)) {
      out.configExists = true
      const raw = JSON.parse(fs.readFileSync(cfgFile, 'utf8'))
      out.config = pickWhitelisted(raw)
      // ★ 脱敏后的形状：只给「有没有配」不给值
      // ★ 键名也别带 token / key 字样 —— 值虽然是布尔，但一个叫 xxxTokens 的键
      //   会让人（和自动扫描）第一眼以为那里装着凭据。**看得懂和看着像，是两件事。**
      out.configured = {
        snowluma: Boolean(raw && raw.snowluma && (raw.snowluma.httpToken || raw.snowluma.wsToken)),
        imageGen: Boolean(raw && raw.imageGen && raw.imageGen.apiKey),
      }
    }
    out.counts.stickers = countFiles(path.join(dir, 'stickers'))
    try { out.counts.personas = fs.readdirSync(path.join(dir, 'personas')).length } catch { out.counts.personas = 0 }
    // ★★ 2026-11-12：补仪表盘要的几样（照 aurabot 真实面板的结构）。
    //   从「只有身份和开关」扩成「她现在什么样 + 有多少会话 + 心情」。
    //   ★ 每个文件独立包死：某一个坏了不该让整页变空（今天踩过一次：引号写错 → 整页白屏）。
    const safeJson = (n) => {
      try { return JSON.parse(fs.readFileSync(path.join(dir, n), 'utf8')) } catch { return null }
    }
    const mood = safeJson('mood.json')
    if (mood && Number.isFinite(Number(mood.value))) {
      out.mood = {
        value: Number(mood.value),
        at: Number(mood.at) || null,
        reason: String(mood.reason || '').slice(0, 80),
        historyLen: Array.isArray(mood.history) ? mood.history.length : 0,
      }
    }
    const sess = safeJson('sessions.json')
    const chats = (sess && sess.chats) || {}
    const chatKeys = Object.keys(chats)
    out.chats = {
      count: chatKeys.length,
      items: chatKeys.slice(0, 12).map((k) => ({
        key: k,
        title: String((chats[k] && chats[k].title) || k).slice(0, 40),
        preset: String((chats[k] && chats[k].preset) || '').slice(0, 40),
      })),
    }
    const diary = safeJson('diary.json')
    if (diary) {
      const arr = Array.isArray(diary) ? diary : (Array.isArray(diary.entries) ? diary.entries : null)
      out.diary = { count: arr ? arr.length : null }
    }
    out.counts.voiceCache = countFiles(path.join(dir, 'voice-cache'))
    try { out.counts.chatlog = fs.readdirSync(path.join(dir, 'chatlog')).length } catch { out.counts.chatlog = 0 }
  } catch (e) {
    failures++
    out.ok = false
    out.error = String((e && e.message) || e).slice(0, 200)
  }
  reads++
  return out
}

/**
 * P1-4：对 GET /api/aurabot HTTP 响应执行严格脱敏兼容收口：
 * - 剔除本机绝对路径（dir / dataDir / configPath / config.workspaceDir）；
 * - 掩码明文 QQ 账号，移除 chats.items 中的真实群号与群名自由文本、mood.reason 自由文本；
 * - 保留并对齐桌面端 AurabotStatusResponse 与旧版 Presence fallback 所需的安全兼容字段。
 */
export function sanitizeAurabotStatusForHttp (raw, runtimeStatus = null) {
  const src = raw && typeof raw === 'object' ? raw : {}
  const rt = typeof runtimeStatus === 'function'
    ? (() => { try { return runtimeStatus() } catch { return null } })()
    : (runtimeStatus && typeof runtimeStatus === 'object' ? runtimeStatus : null)

  const rawCfg = src.config && typeof src.config === 'object' ? src.config : null
  let safeConfig = null
  if (rawCfg) {
    const botRaw = rawCfg.botQq !== undefined ? rawCfg.botQq : rawCfg.botQQ
    const ownerRaw = rawCfg.ownerQq !== undefined ? rawCfg.ownerQq : rawCfg.ownerQQ
    const maskedBot = botRaw != null && String(botRaw).trim() ? maskIdentityId(botRaw) : undefined
    const maskedOwner = ownerRaw != null && String(ownerRaw).trim() ? maskIdentityId(ownerRaw) : undefined
    safeConfig = {
      ...(rawCfg.enabled !== undefined ? { enabled: Boolean(rawCfg.enabled) } : {}),
      ...(rawCfg.dryRun !== undefined ? { dryRun: Boolean(rawCfg.dryRun) } : {}),
      ...(rawCfg.setupDone !== undefined ? { setupDone: Boolean(rawCfg.setupDone) } : {}),
      ...(rawCfg.ownerName !== undefined ? { ownerName: redactAbsPaths(String(rawCfg.ownerName || '')).slice(0, 32) } : {}),
      ...(rawCfg.ownerLevel !== undefined ? { ownerLevel: rawCfg.ownerLevel } : {}),
      ...(rawCfg.gateway !== undefined ? { gateway: String(rawCfg.gateway || '').slice(0, 32) } : {}),
      ...(rawCfg.longTasks !== undefined ? { longTasks: Boolean(rawCfg.longTasks) } : {}),
      ...(maskedBot !== undefined ? { botQq: maskedBot, botQQ: maskedBot } : {}),
      ...(maskedOwner !== undefined ? { ownerQq: maskedOwner, ownerQQ: maskedOwner } : {}),
      botConfigured: Boolean(maskedBot),
      ownerConfigured: Boolean(maskedOwner),
      workspaceConfigured: Boolean(rawCfg.workspaceDir && String(rawCfg.workspaceDir).trim()),
    }
  }

  const unconfigured = Boolean(src.unconfigured || (!src.configExists && !src.error))
  const derivedState = (rt && typeof rt.state === 'string' && rt.state)
    ? rt.state
    : (unconfigured
      ? 'unconfigured'
      : (safeConfig && safeConfig.enabled === false ? 'disabled' : 'offline'))

  const out = {
    ok: Boolean(src.ok),
    deprecated: true,
    canonicalPath: '/api/presence/status',
    builtin: rt && rt.builtin !== undefined ? Boolean(rt.builtin) : true,
    state: derivedState,
    ready: Boolean(rt && rt.ready),
    ...(rt && rt.mode ? { mode: String(rt.mode) } : {}),
    unconfigured,
    configExists: Boolean(src.configExists),
    config: safeConfig,
    ...(src.configured ? { configured: { ...src.configured } } : {}),
    counts: src.counts && typeof src.counts === 'object'
      ? {
        stickers: Number(src.counts.stickers) || 0,
        personas: Number(src.counts.personas) || 0,
        ...(src.counts.voiceCache !== undefined ? { voiceCache: Number(src.counts.voiceCache) || 0 } : {}),
        ...(src.counts.chatlog !== undefined ? { chatlog: Number(src.counts.chatlog) || 0 } : {}),
      }
      : { stickers: 0, personas: 0 },
    ...(src.mood && typeof src.mood === 'object'
      ? {
        mood: {
          value: Number(src.mood.value),
          at: src.mood.at || null,
          historyLen: Number(src.mood.historyLen) || 0,
        },
      }
      : {}),
    ...(src.chats && typeof src.chats === 'object'
      ? { chats: { count: Number(src.chats.count) || 0 } }
      : {}),
    ...(src.diary && typeof src.diary === 'object'
      ? { diary: { count: src.diary.count == null ? null : Number(src.diary.count) } }
      : {}),
    error: src.error ? redactAbsPaths(String(src.error)).slice(0, 160) : null,
  }
  return out
}

/** 处理 GET /api/aurabot。命中返回 true。 */
export function handleAurabotStatus (req, res, opts = {}) {
  let p = ''
  try { p = new URL(req.url, 'http://x').pathname } catch { return false }
  if (p !== '/api/aurabot') return false

  const reply = (code, obj) => {
    const body = JSON.stringify(obj)
    try {
      res.writeHead(code, {
        'Content-Type': 'application/json; charset=utf-8',
        'Content-Length': Buffer.byteLength(body),
        'Cache-Control': 'no-store',
        Connection: 'close',
      })
      res.end(body)
    } catch { /* 回包失败不影响已算出的结果 */ }
  }

  if (req.method !== 'GET') { reply(405, { ok: false, error: '只接受 GET' }); return true }
  const rawStatus = aurabotStatus(opts)
  reply(200, sanitizeAurabotStatusForHttp(rawStatus, opts.runtimeStatus))
  return true
}