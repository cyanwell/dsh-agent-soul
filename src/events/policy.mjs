// ============================================================================
// 从 dsh-aurabot-qq 的 src/chat/group-policy.js **原样搬来**（2026-11-12）。
// 一个字没改 —— 因为它本来就是纯函数，没有依赖、没有副作用、没有 IO。
//
// ★ 为什么要搬：这才是「事件层是核心」里的那一层。
//   收帧、算窗口、拼正文都是管道；**「这条消息该不该回」才是判断**。
//   在它搬过来之前，v4 只是个转发的，决定权还在插件手里。
//
// ★ 为什么原样搬而不是重写：这套阈值（插话概率 0.15、冷却 90s、每小时 6 次、
//   静默 1–8 点、burst 8 次 / 120s）是调出来的，不是想出来的。
//   重写一遍等于把这些数重新瞎猜一次，然后拿线上行为去试。
//
// ★ 唯一的取舍：v4 第一版**只认 must（被@ / 叫到名字 / 引用了她）**，
//   插话一律关（policy.interjectChance = 0）。理由是插话要用到
//   interjectTimes / botReplyTimes / engagedUntil 三份状态，v4 现在还没有 ——
//   拿空数组去跑冷却检查等于「永远不冷却」，那不是保守，是失控。
// ============================================================================

// 群聊回复策略：什么时候必回、什么时候插话、什么时候闭嘴。纯函数，便于测试。

import { coalesce } from './coalesce.mjs'
import { readFileSync } from 'node:fs'

export const GROUP_POLICY_CONTRACT = JSON.parse(readFileSync(new URL('../../contracts/group-policy.v1.json', import.meta.url), 'utf8'))
export const GROUP_POLICY_SCHEMA_VERSION = GROUP_POLICY_CONTRACT.schemaVersion
export const GROUP_POLICY_VERSION = GROUP_POLICY_CONTRACT.policyVersion
const CONTRACT_DEFAULTS = GROUP_POLICY_CONTRACT.profiles['legacy-node-v1'].policy
const POLICY_BOUNDS = GROUP_POLICY_CONTRACT.bounds

export const DEFAULT_GROUP_POLICY = {
  ...CONTRACT_DEFAULTS,
}

/**
 * 群里最近在聊的内容和她有多相关（0~1）。
 * @param {string[]} recentTexts 最近几条群消息
 * @param {string[]} interests 她感兴趣的话题词
 * @param {number} [memoryScore] 记忆库对这段话题的命中强度（0~1，可选）
 */
export function topicRelevance(recentTexts, interests, memoryScore = 0) {
  const txt = (recentTexts || []).join(' ')
  let hits = 0
  for (const w of interests || []) if (w && txt.includes(w)) hits++
  return Math.min(1, hits * 0.3 + Math.max(0, Math.min(1, memoryScore)) * 0.5)
}

/** 合并全局策略和单群覆盖。 */
function clampNumber(value, fallback, bounds, integer = false) {
  const n = Number(value)
  if (!Number.isFinite(n)) return fallback
  const normalized = Math.max(bounds[0], Math.min(bounds[1], n))
  return integer ? Math.trunc(normalized) : normalized
}

function cleanWords(value, fallback, bound) {
  const source = Array.isArray(value) ? value : fallback
  return source.filter((item) => typeof item === 'string').map((item) => item.trim()).filter(Boolean).slice(0, bound.maxItems)
}

export function normalizeGroupPolicy(input = {}) {
  const source = input && typeof input === 'object' && !Array.isArray(input) ? input : {}
  const merged = { ...DEFAULT_GROUP_POLICY, ...source }
  const defaults = DEFAULT_GROUP_POLICY
  const numeric = (key, fallback, integer = true) => clampNumber(merged[key], fallback, POLICY_BOUNDS[key], integer)
  const rawQuiet = merged.quietHours
  const quietHours = Array.isArray(rawQuiet) && rawQuiet.length === 2 && rawQuiet.every((v) => typeof v === 'number' && Number.isInteger(v) && v >= 0 && v <= 23)
    ? rawQuiet.map(Number) : [...defaults.quietHours]
  return {
    ...merged, schemaVersion: GROUP_POLICY_SCHEMA_VERSION, policyVersion: GROUP_POLICY_VERSION,
    wakeWords: cleanWords(merged.wakeWords, defaults.wakeWords, POLICY_BOUNDS.wakeWords),
    interjectChance: numeric('interjectChance', defaults.interjectChance, false),
    cooldownSec: numeric('cooldownSec', defaults.cooldownSec),
    maxPerHour: numeric('maxPerHour', defaults.maxPerHour),
    quietHours,
    minRecentMessages: numeric('minRecentMessages', defaults.minRecentMessages),
    activeWindowSec: numeric('activeWindowSec', defaults.activeWindowSec),
    interests: cleanWords(merged.interests, defaults.interests, POLICY_BOUNDS.interests),
    minRelevance: numeric('minRelevance', defaults.minRelevance, false),
    burstMax: numeric('burstMax', defaults.burstMax),
    burstWindowSec: numeric('burstWindowSec', defaults.burstWindowSec),
    engageSec: numeric('engageSec', defaults.engageSec),
  }
}

/** 合并全局策略和单群覆盖，并按共享契约归一化。 */
export function policyFor(global, overrides, groupId) {
  const g = { ...DEFAULT_GROUP_POLICY, ...(global || {}) }
  const o = overrides && overrides[String(groupId)]
  return normalizeGroupPolicy(o ? { ...g, ...o } : g)
}

export function inQuietHours(hour, quiet) {
  if (!Array.isArray(quiet) || quiet.length !== 2) return false
  const [a, b] = quiet.map(Number)
  if (a === b) return false
  return a < b ? hour >= a && hour < b : hour >= a || hour < b
}

/**
 * 决定这段群消息要不要回。
 * @param {object} p
 * @param {object} p.policy  policyFor() 的结果
 * @param {boolean} p.mentioned  被 @
 * @param {boolean} p.repliedToBot  引用了机器人的消息
 * @param {boolean} [p.fromOwner]  是主人说的
 * @param {string} p.text  消息正文
 * @param {number} p.now  毫秒时间戳
 * @param {number[]} p.recentTimes  本群最近消息的时间戳（毫秒）
 * @param {number[]} p.interjectTimes  本群最近插话的时间戳（毫秒）
 * @param {number[]} [p.botReplyTimes]  她在本群最近每次说话的时间戳（毫秒）
 * @param {number} p.hour  当前小时
 * @param {() => number} [p.rand]
 * @returns {{reply: boolean, mode: 'must'|'interject'|'engaged'|'none', reason: string}}
 */
export function decideGroupReply(p) {
  const pol = p.policy || DEFAULT_GROUP_POLICY
  const text = String(p.text || '')
  const rand = p.rand || Math.random
  const said = p.botReplyTimes || []
  // 刹车：短时间里说太多了就歇一会儿，只有主人 @ 能叫动
  const burst = said.filter((t) => p.now - t < (pol.burstWindowSec ?? 120) * 1000).length
  if (burst >= (pol.burstMax ?? 8) && !(p.fromOwner && (p.mentioned || p.repliedToBot))) {
    return { reply: false, mode: 'none', reason: `刚说了太多（${burst} 次），歇一会儿` }
  }
  if (p.mentioned) return { reply: true, mode: 'must', reason: '被 @' }
  if (p.repliedToBot) return { reply: true, mode: 'must', reason: '引用了她的消息' }
  const hit = (pol.wakeWords || []).find((w) => w && text.includes(w))
  if (hit) return { reply: true, mode: 'must', reason: `叫到了「${hit}」` }
  const rel = typeof p.relevance === 'number' ? p.relevance : 1

  if (!(pol.interjectChance > 0)) return { reply: false, mode: 'none', reason: '插话关着' }
  if (inQuietHours(p.hour, pol.quietHours)) return { reply: false, mode: 'none', reason: '静默时段' }
  const minRel = Number(pol.minRelevance) || 0
  // 已经加入了这个话题：接着聊（每段看完再回，不受冷却和每小时上限限制）
  if (pol.engageSec !== 0 && p.engagedUntil && p.now < p.engagedUntil && rel >= minRel) {
    return { reply: true, mode: 'engaged', reason: `正聊得起劲，接着说（相关度 ${rel.toFixed(2)}）` }
  }
  const times = p.interjectTimes || []
  const lastHour = times.filter((t) => p.now - t < 3600_000).length
  if (lastHour >= pol.maxPerHour) return { reply: false, mode: 'none', reason: '这小时插话够多了' }
  const last = times.length ? Math.max(...times) : 0
  if (p.now - last < pol.cooldownSec * 1000) return { reply: false, mode: 'none', reason: '插话冷却中' }
  const recent = (p.recentTimes || []).filter((t) => p.now - t < pol.activeWindowSec * 1000).length
  if (recent < pol.minRecentMessages) return { reply: false, mode: 'none', reason: '群里没在聊' }
  // 话题和她有关才插，越相关越容易插（不传 relevance 时按「不看话题」处理，兼容旧调用）
  if (minRel > 0 && rel < minRel) return { reply: false, mode: 'none', reason: `话题和她关系不大（相关度 ${rel.toFixed(2)}）` }
  const chance = minRel > 0 ? Math.min(0.8, pol.interjectChance * (1 + 4 * rel)) : pol.interjectChance
  if (rand() < chance) return { reply: true, mode: 'interject', reason: `话题相关，插一句（相关度 ${rel.toFixed(2)}）` }
  return { reply: false, mode: 'none', reason: '这次不插话' }
}

// ============================================================================
// 0-Token Attention Funnel (deterministic pre-LLM gating & loop prevention)
// ============================================================================

export const ATTENTION_TIERS = Object.freeze(['direct', 'mention', 'poke', 'ambient', 'noise'])
export const TIER_PRIORITY = Object.freeze({
  direct: 4,
  mention: 3,
  poke: 2,
  ambient: 1,
  noise: 0,
})

const LEADING_HASH_CMD_RE = /^[#＃][\p{L}\p{N}_/-]{1,36}(?:\s|$)/u
const HASHTAG_TOKEN_RE = /(?:^|\s)[#＃][\p{L}\p{N}_-]{1,32}/gu

/**
 * Detect leading `#` bot-command or hashtag spam bursts in group chat.
 * Pure deterministic 0-token filter.
 */
export function isHashCommandSpam(text, opts = {}) {
  const raw = String(text == null ? '' : text).trim()
  if (!raw) return { matched: false, kind: null, reason: null, hashtagCount: 0 }
  const o = opts && typeof opts === 'object' ? opts : {}
  const minHashtags = Number.isFinite(Number(o.minHashtags)) ? Math.max(2, Math.floor(Number(o.minHashtags))) : 3
  const burstThreshold = Number.isFinite(Number(o.burstThreshold)) ? Math.max(1, Math.floor(Number(o.burstThreshold))) : 2
  const recentTexts = Array.isArray(o.recentTexts) ? o.recentTexts : []

  const startsWithHash = raw.startsWith('#') || raw.startsWith('＃')
  const isLeadingCmd = LEADING_HASH_CMD_RE.test(raw)
  const tags = raw.match(HASHTAG_TOKEN_RE) || []

  if (startsWithHash && recentTexts.length > 0) {
    let recentHashCount = 0
    for (const t of recentTexts) {
      const s = String(t == null ? '' : t).trim()
      if (s.startsWith('#') || s.startsWith('＃')) recentHashCount += 1
    }
    if (recentHashCount >= burstThreshold) {
      return {
        matched: true,
        kind: 'burst',
        reason: `leading # command burst (${recentHashCount + 1} in window)`,
        hashtagCount: tags.length,
      }
    }
  }

  if (isLeadingCmd) {
    return { matched: true, kind: 'command', reason: 'leading # bot command in group chat', hashtagCount: tags.length }
  }
  if (tags.length >= minHashtags) {
    return {
      matched: true,
      kind: 'hashtag-spam',
      reason: `hashtag spam (${tags.length} tags >= ${minHashtags})`,
      hashtagCount: tags.length,
    }
  }
  return { matched: false, kind: null, reason: null, hashtagCount: tags.length }
}

/**
 * Explicitly identify empty-text pokes and pure @mentions so they are NEVER
 * dropped as empty-text spam by downstream filters.
 */
export function isEmptyPokeOrMention(event) {
  if (!event || typeof event !== 'object') return false
  const kind = String(event.kind || event.subType || event.sub_type || '').toLowerCase()
  const isPoke = kind === 'poke' || event.isPoke === true
  const isMention = event.isMention === true || event.mentioned === true || event.repliedToBot === true
  const text = String(event.text == null ? '' : event.text).trim()
  if (isPoke) return true
  if (isMention && text === '') return true
  return false
}

/**
 * Deterministic 0-token inbound event priority classifier.
 *
 * Returns one of: `'direct' | 'mention' | 'poke' | 'ambient' | 'noise'`.
 */
export function tierOf(event, opts = {}) {
  if (!event || typeof event !== 'object') return 'noise'
  if (event.isSelf === true || event.fromSelf === true) return 'noise'

  const o = opts && typeof opts === 'object' ? opts : {}
  const kind = String(event.kind || event.subType || event.sub_type || '').toLowerCase()
  const chatId = String(event.chatId || '')
  const chatKind = String(
    event.chatKind
    || (chatId.startsWith('private:') ? 'private' : (chatId.startsWith('group:') ? 'group' : '')),
  ).toLowerCase()
  const text = String(event.text == null ? '' : event.text).trim()
  const isPoke = kind === 'poke' || event.isPoke === true
  const isDirect = event.isDirect === true || chatKind === 'private'
  const isMention = event.isMention === true || event.mentioned === true || event.repliedToBot === true

  // 1. Pokes always pass through as 'poke' even when text is empty.
  if (isPoke) return 'poke'

  // 2. Direct / private chat: empty non-poke message is noise; otherwise directly addressed.
  if (isDirect) {
    if (text === '' && !isMention) return 'noise'
    return 'direct'
  }

  // 3. Directly addressed in group (@mention or reply to bot): pass through even if text is empty or starts with #.
  if (isMention) return 'mention'

  // 4. Non-addressed empty or system messages in group chat -> noise.
  if (event.isSystem === true || text === '') return 'noise'

  // 5. Group chat leading `#` bot-command / hashtag spam -> demote to 'noise' (since not directly addressed).
  const hashCheck = isHashCommandSpam(text, o)
  if (hashCheck.matched) return 'noise'

  // 6. Optional wake-word hit in group chat -> 'mention'.
  const wakeWords = Array.isArray(o.wakeWords)
    ? o.wakeWords
    : (o.policy && Array.isArray(o.policy.wakeWords) ? o.policy.wakeWords : [])
  if (wakeWords.some((w) => w && text.includes(w))) return 'mention'

  return 'ambient'
}

function isBotMessage(msg, botIdSet) {
  if (!msg || typeof msg !== 'object') return false
  if (msg.isBot === true || msg.fromBot === true || msg.automated === true) return true
  const role = String(msg.role || '').toLowerCase()
  if (role === 'assistant' || role === 'bot') return true
  if (botIdSet && botIdSet.size > 0) {
    const sid = msg.senderId != null ? String(msg.senderId) : (msg.userId != null ? String(msg.userId) : '')
    if (sid && botIdSet.has(sid)) return true
  }
  return false
}

/**
 * Pure sliding-window multi-bot density calculator (`fishDensity`).
 * Trips when `total >= minMessages` and `botCount / total >= threshold`.
 */
export function computeFishDensity(messages, opts = {}) {
  const o = opts && typeof opts === 'object' ? opts : {}
  const windowSize = Number.isFinite(Number(o.windowSize)) ? Math.max(1, Math.floor(Number(o.windowSize))) : 10
  const windowMs = Number.isFinite(Number(o.windowMs)) ? Math.max(1000, Math.floor(Number(o.windowMs))) : 60_000
  const minMessages = Number.isFinite(Number(o.minMessages)) ? Math.max(1, Math.floor(Number(o.minMessages))) : 5
  const threshold = Number.isFinite(Number(o.threshold)) ? Math.max(0, Math.min(1, Number(o.threshold))) : 0.7
  const now = Number.isFinite(Number(o.now)) ? Number(o.now) : null
  const botIdSet = new Set((Array.isArray(o.botIds) ? o.botIds : []).map(String))

  const raw = Array.isArray(messages) ? messages : []
  let scoped = raw
  if (now !== null) {
    scoped = scoped.filter((m) => !Number.isFinite(m?.at) || (now - m.at) <= windowMs)
  }
  if (scoped.length > windowSize) {
    scoped = scoped.slice(scoped.length - windowSize)
  }

  let botCount = 0
  for (const m of scoped) {
    if (isBotMessage(m, botIdSet)) botCount += 1
  }
  const total = scoped.length
  const density = total > 0 ? Number((botCount / total).toFixed(4)) : 0
  const tripped = total >= minMessages && density >= threshold
  return { total, botCount, density, minMessages, threshold, tripped }
}

/**
 * Per-channel sliding-window multi-bot loop circuit breaker (`fishDensity`).
 * Prevents bots from ping-ponging and burning tokens in group chats.
 */
export function createFishDensityBreaker(opts = {}) {
  const o = opts && typeof opts === 'object' ? opts : {}
  const windowSize = Number.isFinite(Number(o.windowSize)) ? Math.max(1, Math.floor(Number(o.windowSize))) : 10
  const windowMs = Number.isFinite(Number(o.windowMs)) ? Math.max(1000, Math.floor(Number(o.windowMs))) : 60_000
  const minMessages = Number.isFinite(Number(o.minMessages)) ? Math.max(1, Math.floor(Number(o.minMessages))) : 5
  const threshold = Number.isFinite(Number(o.threshold)) ? Math.max(0, Math.min(1, Number(o.threshold))) : 0.7
  const cooldownMs = Number.isFinite(Number(o.cooldownMs)) ? Math.max(1000, Math.floor(Number(o.cooldownMs))) : 120_000
  const botIds = Array.isArray(o.botIds) ? o.botIds.map(String) : []
  const nowFn = typeof o.now === 'function' ? o.now : () => Date.now()

  const channels = new Map() // chatId -> { messages: [], openUntil: 0, trips: 0 }

  function ensureChannel(chatId) {
    const key = String(chatId || 'default')
    let ch = channels.get(key)
    if (!ch) {
      ch = { messages: [], openUntil: 0, trips: 0 }
      channels.set(key, ch)
    }
    return ch
  }

  function prune(ch, t) {
    ch.messages = ch.messages.filter((m) => (t - m.at) <= windowMs)
    if (ch.messages.length > windowSize) {
      ch.messages.splice(0, ch.messages.length - windowSize)
    }
  }

  function record(chatId, msg = {}, nowOverride) {
    const t = Number.isFinite(Number(nowOverride)) ? Number(nowOverride) : nowFn()
    const ch = ensureChannel(chatId)
    const entry = {
      at: Number.isFinite(Number(msg?.at)) ? Number(msg.at) : t,
      isBot: Boolean(msg?.isBot || msg?.fromBot || msg?.automated),
      role: msg?.role || null,
      senderId: msg?.senderId ?? msg?.userId ?? null,
    }
    ch.messages.push(entry)
    prune(ch, t)
    const stats = computeFishDensity(ch.messages, { windowSize, windowMs, minMessages, threshold, now: t, botIds })
    if (stats.tripped) {
      const nextUntil = t + cooldownMs
      if (nextUntil > ch.openUntil) ch.openUntil = nextUntil
      ch.trips += 1
    }
    const open = t < ch.openUntil
    return {
      ...stats,
      open,
      openUntil: open ? ch.openUntil : null,
      remainingMs: open ? Math.max(0, ch.openUntil - t) : 0,
      trips: ch.trips,
    }
  }

  function check(chatId, nowOverride) {
    const t = Number.isFinite(Number(nowOverride)) ? Number(nowOverride) : nowFn()
    const key = String(chatId || 'default')
    const ch = channels.get(key)
    if (!ch) {
      return {
        open: false,
        openUntil: null,
        remainingMs: 0,
        total: 0,
        botCount: 0,
        density: 0,
        minMessages,
        threshold,
        tripped: false,
        trips: 0,
      }
    }
    prune(ch, t)
    const stats = computeFishDensity(ch.messages, { windowSize, windowMs, minMessages, threshold, now: t, botIds })
    const open = t < ch.openUntil
    return {
      ...stats,
      open,
      openUntil: open ? ch.openUntil : null,
      remainingMs: open ? Math.max(0, ch.openUntil - t) : 0,
      trips: ch.trips,
    }
  }

  function isOpen(chatId, nowOverride) {
    return check(chatId, nowOverride).open
  }

  function reset(chatId) {
    if (chatId === undefined) channels.clear()
    else channels.delete(String(chatId))
  }

  return { record, check, isOpen, reset, snapshot: check }
}

/**
 * Per-channel/session in-flight re-entrancy guard (`turnGuard`).
 * Prevents overlapping duplicate wakeups while a turn is already executing.
 */
export function createTurnGuard(opts = {}) {
  const o = opts && typeof opts === 'object' ? opts : {}
  const ttlMs = Number.isFinite(Number(o.ttlMs)) ? Math.max(100, Math.floor(Number(o.ttlMs))) : 120_000
  const nowFn = typeof o.now === 'function' ? o.now : () => Date.now()
  const active = new Map() // key -> { token, acquiredAt, expiresAt, meta }
  let seq = 0

  function evictExpired(t) {
    for (const [k, entry] of active.entries()) {
      if (t >= entry.expiresAt) active.delete(k)
    }
  }

  function tryAcquire(key, meta = {}, nowOverride) {
    const k = String(key || '').trim()
    if (!k) throw new TypeError('turnGuard.tryAcquire requires a non-empty channel/session key')
    const t = Number.isFinite(Number(nowOverride)) ? Number(nowOverride) : nowFn()
    evictExpired(t)
    const existing = active.get(k)
    if (existing) {
      return {
        ok: false,
        blocked: true,
        reason: 'TURN_IN_FLIGHT',
        key: k,
        holder: { token: existing.token, acquiredAt: existing.acquiredAt, expiresAt: existing.expiresAt, meta: existing.meta },
        release() { return false },
      }
    }
    const token = 'turn_' + (++seq) + '_' + t
    const entry = { token, acquiredAt: t, expiresAt: t + ttlMs, meta: meta && typeof meta === 'object' ? { ...meta } : {} }
    active.set(k, entry)
    let released = false
    const release = () => {
      if (released) return false
      released = true
      const cur = active.get(k)
      if (cur && cur.token === token) {
        active.delete(k)
        return true
      }
      return false
    }
    return {
      ok: true,
      blocked: false,
      reason: null,
      key: k,
      token,
      acquiredAt: t,
      expiresAt: entry.expiresAt,
      release,
    }
  }

  function release(key, token) {
    const k = String(key || '').trim()
    const cur = active.get(k)
    if (!cur) return false
    if (token !== undefined && cur.token !== token) return false
    active.delete(k)
    return true
  }

  function isInFlight(key, nowOverride) {
    const k = String(key || '').trim()
    if (!k) return false
    const t = Number.isFinite(Number(nowOverride)) ? Number(nowOverride) : nowFn()
    evictExpired(t)
    return active.has(k)
  }

  async function run(key, fn, runOpts = {}) {
    if (typeof fn !== 'function') throw new TypeError('turnGuard.run requires a callback function')
    const guard = tryAcquire(key, runOpts.meta, runOpts.now)
    if (!guard.ok) {
      return { ok: false, skipped: 'TURN_IN_FLIGHT', key: guard.key, holder: guard.holder }
    }
    try {
      const value = await fn(guard)
      return { ok: true, value, key: guard.key, token: guard.token }
    } finally {
      guard.release()
    }
  }

  function activeKeys(nowOverride) {
    const t = Number.isFinite(Number(nowOverride)) ? Number(nowOverride) : nowFn()
    evictExpired(t)
    return [...active.keys()]
  }

  function clear() {
    active.clear()
  }

  return { tryAcquire, release, isInFlight, run, activeKeys, clear }
}

/**
 * End-to-end deterministic 0-token Attention Funnel decision.
 */
export function evaluateAttentionFunnel(event, ctx = {}) {
  const c = ctx && typeof ctx === 'object' ? ctx : {}
  const now = Number.isFinite(Number(c.now)) ? Number(c.now) : Date.now()
  const tier = tierOf(event, c)
  const emptyPassThrough = isEmptyPokeOrMention(event)
  const hashSpam = isHashCommandSpam(event?.text, c)
  const chatId = String(event?.chatId || c.chatId || '')
  const channelKey = String(c.channelKey || event?.sessionId || chatId || '')

  if (tier === 'noise') {
    return {
      pass: false,
      tier,
      action: 'drop',
      reason: hashSpam.matched ? hashSpam.reason : 'noise-event',
      emptyPassThrough: false,
      hashSpam,
      fishDensity: null,
      inFlight: false,
    }
  }

  let fishStatus = null
  if (c.fishBreaker && typeof c.fishBreaker.check === 'function' && chatId) {
    fishStatus = c.fishBreaker.check(chatId, now)
  } else if (Array.isArray(c.recentMessages)) {
    const stats = computeFishDensity(c.recentMessages, { ...c, now })
    fishStatus = { ...stats, open: stats.tripped }
  }

  if (fishStatus && fishStatus.open) {
    const ownerOverride = Boolean(event?.fromOwner && (tier === 'direct' || tier === 'mention'))
    if (!ownerOverride) {
      return {
        pass: false,
        tier,
        action: 'cooldown',
        reason: 'FISH_DENSITY_CIRCUIT_OPEN',
        emptyPassThrough,
        hashSpam,
        fishDensity: fishStatus,
        inFlight: false,
      }
    }
  }

  if (c.turnGuard && typeof c.turnGuard.isInFlight === 'function' && channelKey) {
    if (c.turnGuard.isInFlight(channelKey, now)) {
      return {
        pass: false,
        tier,
        action: 'defer',
        reason: 'TURN_IN_FLIGHT',
        emptyPassThrough,
        hashSpam,
        fishDensity: fishStatus,
        inFlight: true,
      }
    }
  }

  return {
    pass: true,
    tier,
    action: 'wake',
    reason: emptyPassThrough ? `empty-${tier}-passthrough` : `tier:${tier}`,
    emptyPassThrough,
    hashSpam,
    fishDensity: fishStatus,
    inFlight: false,
  }
}

/**
 * Filter inbound frames through the deterministic 0-token Attention Funnel.
 */
export function filterFramesByFunnel(frames, opts = {}) {
  const o = opts && typeof opts === 'object' ? opts : {}
  if (!Array.isArray(frames)) {
    return { ok: false, code: 'BAD_FRAME', message: 'frames 必须是数组', kept: [], dropped: [], droppedByReason: {} }
  }
  const kept = []
  const dropped = []
  const droppedByReason = {}
  const recentTextsByChat = new Map()
  const recentWindow = Number.isFinite(Number(o.recentTextWindow)) ? Math.max(1, Math.floor(Number(o.recentTextWindow))) : 8

  for (let i = 0; i < frames.length; i++) {
    const f = frames[i]
    if (!f || typeof f !== 'object') {
      dropped.push({ index: i, frame: f, tier: 'noise', reason: 'invalid-frame' })
      droppedByReason['invalid-frame'] = (droppedByReason['invalid-frame'] || 0) + 1
      continue
    }
    const chatId = String(f.chatId || '')
    const recentTexts = recentTextsByChat.get(chatId) || []

    if (o.fishBreaker && typeof o.fishBreaker.record === 'function' && chatId) {
      o.fishBreaker.record(chatId, f, Number.isFinite(f.at) ? f.at : o.now)
    }

    const decision = evaluateAttentionFunnel(f, {
      ...o,
      now: Number.isFinite(f.at) ? f.at : o.now,
      chatId,
      recentTexts,
    })

    const txt = String(f.text == null ? '' : f.text).trim()
    if (chatId && txt) {
      recentTexts.push(txt)
      if (recentTexts.length > recentWindow) recentTexts.splice(0, recentTexts.length - recentWindow)
      recentTextsByChat.set(chatId, recentTexts)
    }

    if (!decision.pass) {
      dropped.push({ index: i, id: f.id || null, chatId, tier: decision.tier, action: decision.action, reason: decision.reason })
      droppedByReason[decision.reason] = (droppedByReason[decision.reason] || 0) + 1
      continue
    }

    kept.push({ ...f, _funnelTier: decision.tier, _emptyPassThrough: decision.emptyPassThrough })
  }

  return { ok: true, kept, dropped, droppedByReason }
}

/**
 * Filter frames via the 0-token Attention Funnel and coalesce surviving frames with tier annotations.
 */
export function coalesceWithFunnel(frames, opts = {}) {
  const filtered = filterFramesByFunnel(frames, opts)
  if (!filtered.ok) return filtered

  const byId = new Map()
  for (const f of filtered.kept) {
    if (f && typeof f.id === 'string') byId.set(f.id, f)
  }

  const { funnel: _ignore, ...coalesceOpts } = opts && typeof opts === 'object' ? opts : {}
  const res = coalesce(filtered.kept, coalesceOpts)
  if (!res.ok) return res

  const annotate = (ev) => {
    let bestTier = 'noise'
    let bestRank = -1
    let hasEmptyPassThrough = false
    const tiers = []
    for (const fid of ev.frameIds) {
      const f = byId.get(fid)
      const t = (f && f._funnelTier) || 'ambient'
      tiers.push(t)
      const rank = TIER_PRIORITY[t] ?? 0
      if (rank > bestRank) {
        bestRank = rank
        bestTier = t
      }
      if (f && f._emptyPassThrough) hasEmptyPassThrough = true
    }
    return { ...ev, tier: bestTier, tiers, hasEmptyPokeOrMention: hasEmptyPassThrough }
  }

  const events = res.events.map(annotate)
  const open = res.open ? res.open.map(annotate) : null
  return {
    ok: true,
    events,
    open,
    droppedCount: filtered.dropped.length,
    dropped: filtered.dropped,
    droppedByReason: filtered.droppedByReason,
  }
}
