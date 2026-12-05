// 唤醒投递：把「投递请求」真的送进会话 —— 链路最末那一步
// ============================================================================
// 上游 wake.compose() 产出 { chatId, text, eventId }，但**不投**（它能单测，正是因为它不投）。
// 本文负责投：resolve(chatId) → followup(sessionId, text) → 判回执。
//
// ── 为什么 resolve 和 followup 必须成对出现在这里 ──────────────
//   resolve 只证明「这个 chatId 有对应会话」，不证明「这句话送到了」；
//   followup 的回执才证明投递。把两步写在一起，是为了让「投了没有」只有一个答案 ——
//   分开写就会出现「resolve 成功了，然后没人调 followup」这种看起来一切正常的空转。
//
// ── 四条纪律 ────────────────────────────────────────────────
//   ① **默认不投**。enabled 由调用方给（函数或布尔），每次投递前读一次 —— 热开关，
//      改配置不用重启。关着的时候返回 { disabled:true }，不是静默成功。
//   ② **按会话串行**。同一个 chatId 的两条投递不能并发：会话侧是「一轮」模型，
//      并发投进去就是两条消息抢同一个回合。
//   ③ **同一条事件只投一次**。seen 记 eventId；进程重启就清空（事件账本身是幂等的，
//      这里防的是同一进程内 derive 被多路径触发）。
//   ④ **正文不外泄**。日志只写「投了几个、跳过几个、什么码」，不写 text。
// ============================================================================

const SEEN_MAX = 5000

export const DELIVER_STATES = Object.freeze({
  PENDING: 'pending',
  DELIVERED: 'delivered',
  FAILED: 'failed',
  UNCONFIRMED: 'unconfirmed',
})

const DEFINITE_NON_DELIVERY_CODES = new Set([
  'NO_DISPATCH',
  'NO_HOST',
  'NO_CONTROL',
  'NOT_FOUND',
  'NOT_RUNNING',
  'NO_TARGET',
  'UNSUPPORTED',
  'BAD_REQUEST',
  'NOT_DELIVERED',
  'RESOLVE_FAILED',
  'RESOLVE_NO_SESSION',
  'RESPOND_BASELINE_UNAVAILABLE',
  'ECONNREFUSED',
  'ENOTFOUND',
  'EAI_AGAIN',
])

const AMBIGUOUS_DELIVER_CODES = new Set([
  'UNCONFIRMED',
  'TIMEOUT',
  'ETIMEDOUT',
  'ECONNRESET',
  'EPIPE',
  'BAD_RECEIPT',
  'TRANSPORT_DROP',
  'SESSION_MISMATCH',
  'ABORT_ERR',
])

/**
 * 判定 followup 投递后的异常/回执是否属于「已发出但结果未确认（unconfirmed）」终态。
 */
export function isAmbiguousFollowupFailure (receipt, err) {
  if (receipt && typeof receipt === 'object') {
    if (receipt.state === DELIVER_STATES.UNCONFIRMED || receipt.deliveryState === DELIVER_STATES.UNCONFIRMED || receipt.unconfirmed === true) {
      return true
    }
    const rCode = String(receipt.code || '').trim().toUpperCase()
    if (rCode && DEFINITE_NON_DELIVERY_CODES.has(rCode)) return false
    if (rCode && AMBIGUOUS_DELIVER_CODES.has(rCode)) return true
  }
  if (err) {
    const eCode = String(err.code || (err.cause && err.cause.code) || err.stage || '').trim().toUpperCase()
    if (eCode && DEFINITE_NON_DELIVERY_CODES.has(eCode)) return false
    if (eCode && AMBIGUOUS_DELIVER_CODES.has(eCode)) return true
    if (err.name === 'AbortError' || err.name === 'TimeoutError') return true
    const msg = String(err.message || err || '')
    if (/timeout|timed\s*out|超时|aborted|socket\s*hang\s*up|econnreset|epipe|closed|dropped|reset/i.test(msg)) {
      return true
    }
  }
  return false
}

/**
 * @param {object} opts
 *   dispatch —— session-dispatch 实例（resolve / followup / view）
 *   enabled  —— boolean 或 () => boolean；默认 false
 *   now      —— 可注入时间
 *   log      —— 一行一次，**不含正文**
 */
export function createWakeDeliverer (opts = {}) {
  const dispatch = opts.dispatch || null
  // ★★ 2026-11-12：投递成功后，把「等这一轮回复并发回 QQ」交给它。
  //   没有它 = 只投不回（旧行为，aurabot 负责回）；有它 = v4 自己闭环。
  //   **不要在这里判空就当成功** —— 没配 responder 就是「只投不回」，
  //   那是明确的能力缺口，view() 里要能看出来。
  const responder = opts.responder || null
  // ★★ 2026-11-12：投递成功 = 她在这个群里说了一次话。
  //   要记进 engage（noteReply + joinTopic），否则：
  //     · botReplyTimes 永远是空的 → 「刚说太多就歇会儿」的刹车永远不触发
  //     · engagedUntil 永远是 0 → 插话判定永远不走「接着聊」那条分支
  //   状态建起来但没人写，等于没建 —— 上一轮就是停在这里。
  const engage = opts.engage || null
  const enabledOf = typeof opts.enabled === 'function' ? opts.enabled : () => Boolean(opts.enabled)
  // 支持静态字符串或动态函数（实时按当前挂载状态评估拦截原因）
  const disabledReasonOf = typeof opts.disabledReason === 'function'
    ? () => { try { return String(opts.disabledReason() || '') } catch { return '' } }
    : (() => { const s = String(opts.disabledReason || ''); return () => s })()
  const log = typeof opts.log === 'function' ? opts.log : () => {}
  const now = typeof opts.now === 'function' ? opts.now : () => Date.now()

  const seen = new Set()
  /** 终态 unconfirmed 台账（绝不存消息正文）：id → record；eventId → id */
  const unconfirmed = new Map()
  const unconfirmedByEventId = new Map()
  let unconfirmedSeq = 0
  /** 每个 chatId 的串行闸：前一条没回来，后一条排队。 */
  const chains = new Map()

  const stats = {
    rounds: 0,
    asks: 0,
    delivered: 0,
    unconfirmed: 0,
    unconfirmedBlocked: 0,
    requested: 0,      // resolve 成功的次数
    skipped: {},       // code → 次数
    // ★ 按判定的 mode 分账（must / interject / engaged）。asks 上带着 mode ——
    //   「被 @ 叫出来的」和「自己插一句的」在事后核对时是两件事，混成一个数就查不出异常。
    byMode: {},
    lastMode: null,
    lastAt: null,
    lastCode: null,
    lastEventId: null,
    lastError: null,
  }

  function recordUnconfirmed ({ eventId, chatId, sessionId, code }) {
    unconfirmedSeq += 1
    const uncId = 'dunc_' + now().toString(36) + '_' + unconfirmedSeq
    const rec = {
      id: uncId,
      eventId: eventId || null,
      chatId: String(chatId || ''),
      sessionId: sessionId ? String(sessionId) : null,
      state: DELIVER_STATES.UNCONFIRMED,
      terminal: true,
      retryable: false,
      reconciliationRequired: true,
      code: String(code || 'UNCONFIRMED'),
      at: new Date(now()).toISOString(),
      reconciled: false,
      reconciliation: null,
    }
    unconfirmed.set(uncId, rec)
    if (rec.eventId) unconfirmedByEventId.set(rec.eventId, uncId)
    if (unconfirmed.size > SEEN_MAX) {
      const oldest = unconfirmed.keys().next().value
      if (oldest !== undefined) {
        const old = unconfirmed.get(oldest)
        unconfirmed.delete(oldest)
        if (old && old.eventId && unconfirmedByEventId.get(old.eventId) === oldest) {
          unconfirmedByEventId.delete(old.eventId)
        }
      }
    }
    return rec
  }

  function bump (code) {
    stats.skipped[code] = (stats.skipped[code] || 0) + 1
    stats.lastCode = code
  }

  function remember (id) {
    seen.add(id)
    if (seen.size > SEEN_MAX) {
      // ★ 简单粗暴地丢掉最老的一批：这个集合只防「同一进程内重复投」，
      //   丢早了最坏是多投一次（会被 seen 之外的幂等层拦，或用户收到两遍）。
      //   丢晚了是内存泄漏。两害相权取前者，而且只在这个量级才会发生。
      const drop = [...seen].slice(0, SEEN_MAX - Math.floor(SEEN_MAX * 0.9))
      for (const d of drop) seen.delete(d)
    }
  }

  /** 一条投递请求：resolve → followup。返回 { ok, state, retryable, terminal, unconfirmed?, code?, sessionId? } */
  async function deliverOne (ask) {
    if (!dispatch) return { ok: false, state: DELIVER_STATES.FAILED, retryable: true, terminal: false, code: 'NO_DISPATCH' }

    const r = await dispatch.resolve({ chatId: ask.chatId })
    if (!r || r.ok !== true) return { ok: false, state: DELIVER_STATES.FAILED, retryable: true, terminal: false, code: (r && r.code) || 'RESOLVE_FAILED' }
    const sessionId = String(r.sessionId || '')
    if (!sessionId) return { ok: false, state: DELIVER_STATES.FAILED, retryable: true, terminal: false, code: 'RESOLVE_NO_SESSION' }
    stats.requested++

    // Capture before followup: a fast DSH turn may finish before the delivery receipt returns.
    let turnBefore = null
    if (responder && typeof responder.captureBaseline === 'function') {
      const baseline = await responder.captureBaseline(sessionId)
      if (!baseline || baseline.ok !== true) {
        return { ok: false, state: DELIVER_STATES.FAILED, retryable: true, terminal: false, code: (baseline && baseline.code) || 'RESPOND_BASELINE_UNAVAILABLE' }
      }
      turnBefore = baseline.turn
    }

    let d
    try {
      d = await dispatch.followup({ sessionId, text: ask.text })
    } catch (e) {
      const code = String((e && (e.code || (e.cause && e.cause.code))) || 'FOLLOWUP_THREW').toUpperCase()
      if (isAmbiguousFollowupFailure(null, e)) {
        return {
          ok: false,
          state: DELIVER_STATES.UNCONFIRMED,
          deliveryState: DELIVER_STATES.UNCONFIRMED,
          terminal: true,
          retryable: false,
          unconfirmed: true,
          code: code === 'FOLLOWUP_THREW' ? 'UNCONFIRMED' : code,
          sessionId,
        }
      }
      return { ok: false, state: DELIVER_STATES.FAILED, deliveryState: DELIVER_STATES.FAILED, terminal: false, retryable: true, unconfirmed: false, code, sessionId }
    }

    if (!d || d.ok !== true) {
      const code = (d && d.code) || 'FOLLOWUP_FAILED'
      if (isAmbiguousFollowupFailure(d, null)) {
        return {
          ok: false,
          state: DELIVER_STATES.UNCONFIRMED,
          deliveryState: DELIVER_STATES.UNCONFIRMED,
          terminal: true,
          retryable: false,
          unconfirmed: true,
          code,
          sessionId,
        }
      }
      return { ok: false, state: DELIVER_STATES.FAILED, deliveryState: DELIVER_STATES.FAILED, terminal: false, retryable: true, unconfirmed: false, code, sessionId }
    }

    // ★ 回执里的 sessionId 必须与 resolve 给的那个逐字相同。
    //   session-dispatch 内部已判过「与请求一致」，这里是第二道 —— 因为请求是我拼的，
    //   如果哪天我拼错了（传了别的 id），只有这一道能看出来。
    //   注意：followup 已经发出，若回执 sessionId 失配，结果属不确定终态，禁止盲目重发。
    const back = String(d.sessionId || '')
    if (back && back !== sessionId) {
      return {
        ok: false,
        state: DELIVER_STATES.UNCONFIRMED,
        deliveryState: DELIVER_STATES.UNCONFIRMED,
        terminal: true,
        retryable: false,
        unconfirmed: true,
        code: 'SESSION_MISMATCH',
        sessionId,
      }
    }

    return { ok: true, state: DELIVER_STATES.DELIVERED, deliveryState: DELIVER_STATES.DELIVERED, terminal: true, retryable: false, sessionId, turnBefore }
  }

  /**
   * 投一批。**逐条串行**，同一 chatId 内部再串行。
   * @returns {Promise<{ ok:true, disabled?:true, delivered:number, unconfirmed?:number, skipped:Object, outcomes?:Array }>}
   */
  async function deliver (asks) {
    const list = Array.isArray(asks) ? asks : (asks ? [asks] : [])
    if (!enabledOf()) return { ok: true, disabled: true, delivered: 0, skipped: {} }
    if (!list.length) return { ok: true, delivered: 0, skipped: {} }

    stats.rounds++
    stats.asks += list.length
    const skipped = {}
    const outcomes = []
    let roundUnconfirmed = 0

    for (const ask of list) {
      const id = String((ask && ask.eventId) || '')
      if (id && seen.has(id)) {
        bump('ALREADY_DONE')
        skipped.ALREADY_DONE = (skipped.ALREADY_DONE || 0) + 1
        outcomes.push({ eventId: id, state: DELIVER_STATES.DELIVERED, terminal: true, retryable: false, code: 'ALREADY_DONE' })
        continue
      }
      if (id && unconfirmedByEventId.has(id)) {
        const uncRec = unconfirmed.get(unconfirmedByEventId.get(id))
        if (uncRec && !uncRec.reconciled) {
          stats.unconfirmedBlocked++
          bump('UNCONFIRMED_NO_RETRY')
          skipped.UNCONFIRMED_NO_RETRY = (skipped.UNCONFIRMED_NO_RETRY || 0) + 1
          outcomes.push({
            eventId: id,
            state: DELIVER_STATES.UNCONFIRMED,
            deliveryState: DELIVER_STATES.UNCONFIRMED,
            terminal: true,
            retryable: false,
            unconfirmed: true,
            unconfirmedId: uncRec.id,
            reconciliationRequired: true,
            code: 'UNCONFIRMED_NO_RETRY',
          })
          continue
        }
        if (uncRec && uncRec.reconciled && uncRec.reconciliation && uncRec.reconciliation.resolution === 'discarded') {
          stats.unconfirmedBlocked++
          bump('UNCONFIRMED_DISCARDED')
          skipped.UNCONFIRMED_DISCARDED = (skipped.UNCONFIRMED_DISCARDED || 0) + 1
          outcomes.push({
            eventId: id,
            state: DELIVER_STATES.UNCONFIRMED,
            deliveryState: DELIVER_STATES.UNCONFIRMED,
            terminal: true,
            retryable: false,
            unconfirmed: true,
            discarded: true,
            unconfirmedId: uncRec.id,
            reconciliationRequired: false,
            code: 'UNCONFIRMED_DISCARDED',
          })
          continue
        }
        unconfirmedByEventId.delete(id)
      }

      // 同一 chatId 串行：拿它的链尾，接上，再把新的链尾放回去。
      const key = String((ask && ask.chatId) || '')
      const prev = chains.get(key) || Promise.resolve()
      const run = prev.then(() => deliverOne(ask)).catch(() => ({ ok: false, state: DELIVER_STATES.FAILED, retryable: true, terminal: false, code: 'THREW' }))
      chains.set(key, run.then(() => {}).catch(() => {}))
      const res = await run
      const outcome = res || { ok: false, state: DELIVER_STATES.FAILED, retryable: true, terminal: false, code: 'NO_RESULT' }
      if (outcome.ok) {
        stats.delivered++
        const md = String((ask && ask.mode) || 'unknown')
        stats.byMode[md] = (stats.byMode[md] || 0) + 1
        stats.lastMode = md
        if (id) { remember(id); stats.lastEventId = id }
        outcomes.push({
          eventId: id || null,
          state: DELIVER_STATES.DELIVERED,
          deliveryState: DELIVER_STATES.DELIVERED,
          terminal: true,
          retryable: false,
          sessionId: outcome.sessionId,
        })
        // ★★ 投出去了 = 她真的开口了 → 记一次「说话」+ 加入这个话题。
        //   注意记的是「投递成功」，不是「回复发出去成功」——
        //   因为判定的那一刻她就已经决定说了，后面是发送环节。
        //   （发送失败会由 respond 记 failed，那是另一件事。）
        const gid = String(key || '').startsWith('group:') ? String(key).slice(6) : ''
        if (engage && gid) {
          try {
            // ★ mode='interject' 的那次已经在 decide 阶段记过 noteInterject 了
            //   （noteInterject 内部会同时记 botReplyTimes）。这里再记一遍会让
            //   「刚说太多」的刹车把一次插话数成两次 —— 刹车会提前 40% 触发。
            if (String((ask && ask.mode) || '') !== 'interject') engage.noteReply(gid)
            engage.joinTopic(gid)
          } catch (e) {
            log('[deliver] 记 engage 失败：' + String((e && e.message) || e))
          }
        }
        // ★★ 投出去了 → 开始等这一轮的回复。
        //   用 outcome.sessionId（回执里那个，已与 resolve 逐字比对过），不是重新 resolve ——
        //   重解析可能拿到另一个会话，那样就会去读别人的回复。
        if (responder) {
          try {
            // ★ 2026-11-13：watch 现在是 async（bridge 版 reader 是异步的）。
            const w = await responder.watch(outcome.sessionId, key, Number.isFinite(outcome.turnBefore) ? { turnBefore: outcome.turnBefore } : {})
            if (!w || w.ok !== true) {
              stats.watchFailed = (stats.watchFailed || 0) + 1
              stats.lastWatchCode = (w && w.code) || 'WATCH_FAILED'
            }
          } catch (e) {
            stats.watchFailed = (stats.watchFailed || 0) + 1
            stats.lastWatchCode = 'WATCH_THREW'
            stats.lastWatchError = String((e && e.message) || e).slice(0, 200)
            log('[deliver] 登记等回复失败：' + stats.lastWatchError)
          }
        }
      } else if (outcome.unconfirmed === true || outcome.state === DELIVER_STATES.UNCONFIRMED) {
        const uncRec = recordUnconfirmed({
          eventId: id || null,
          chatId: key,
          sessionId: outcome.sessionId || null,
          code: outcome.code,
        })
        stats.unconfirmed++
        roundUnconfirmed++
        bump(outcome.code)
        skipped[outcome.code] = (skipped[outcome.code] || 0) + 1
        outcomes.push({
          eventId: id || null,
          state: DELIVER_STATES.UNCONFIRMED,
          deliveryState: DELIVER_STATES.UNCONFIRMED,
          terminal: true,
          retryable: false,
          unconfirmed: true,
          unconfirmedId: uncRec.id,
          reconciliationRequired: true,
          sessionId: outcome.sessionId || null,
          code: outcome.code,
        })
      } else {
        bump(outcome.code)
        skipped[outcome.code] = (skipped[outcome.code] || 0) + 1
        outcomes.push({
          eventId: id || null,
          state: DELIVER_STATES.FAILED,
          deliveryState: DELIVER_STATES.FAILED,
          terminal: false,
          retryable: true,
          unconfirmed: false,
          code: outcome.code,
        })
      }
    }

    // ★★ 一轮投完就清空。
    chains.clear()

    stats.lastAt = new Date(now()).toISOString()
    log('[deliver] 投 ' + stats.delivered + ' 条'
      + (roundUnconfirmed ? '，unconfirmed ' + roundUnconfirmed + ' 条' : '')
      + (Object.keys(skipped).length ? '，跳过 ' + JSON.stringify(skipped) : ''))
    return { ok: true, delivered: stats.delivered, unconfirmed: roundUnconfirmed, skipped, outcomes }
  }

  function listUnconfirmed ({ includeReconciled = false } = {}) {
    const out = []
    for (const rec of unconfirmed.values()) {
      if (!includeReconciled && rec.reconciled) continue
      out.push({ ...rec, reconciliation: rec.reconciliation ? { ...rec.reconciliation } : null })
    }
    return out.reverse()
  }

  function reconcileUnconfirmed (idOrEventId, resolutionOrOpts = {}) {
    const opts = typeof resolutionOrOpts === 'string' ? { resolution: resolutionOrOpts } : (resolutionOrOpts || {})
    const { resolution, note = '', by = 'manual' } = opts
    const res = String(resolution == null ? '' : resolution).trim().toLowerCase()
    if (res !== 'confirmed' && res !== 'discarded' && res !== 'allow-retry') {
      return { ok: false, code: 'INVALID_RESOLUTION', error: 'resolution 仅支持 confirmed | allow-retry | discarded' }
    }
    const keyStr = String(idOrEventId || '')
    const targetId = unconfirmed.has(keyStr) ? keyStr : (unconfirmedByEventId.get(keyStr) || null)
    const rec = targetId ? unconfirmed.get(targetId) : null
    if (!rec) {
      return { ok: false, code: 'UNCONFIRMED_NOT_FOUND', error: '未找到指定 unconfirmed 投递记录' }
    }
    rec.reconciled = true
    rec.reconciliationRequired = false
    rec.discarded = res === 'discarded'
    rec.reconciliation = {
      resolution: res,
      note: String(note == null ? '' : note).slice(0, 160),
      by: String(by == null ? 'manual' : by).slice(0, 60),
      at: new Date(now()).toISOString(),
    }
    // 只有 allow-retry（显式允许重投）或 confirmed（写入 seen 幂等表）才移出 unconfirmedByEventId；
    // discarded 保留终态墓碑，严禁同一 eventId 再次投递！
    if (res === 'allow-retry' || res === 'confirmed') {
      if (rec.eventId && unconfirmedByEventId.get(rec.eventId) === rec.id) {
        unconfirmedByEventId.delete(rec.eventId)
      }
    }
    if (res === 'confirmed' && rec.eventId) {
      remember(rec.eventId)
    }
    return { ok: true, record: { ...rec, reconciliation: { ...rec.reconciliation } } }
  }

  function view () {
    const isEnabled = (() => { try { return Boolean(enabledOf()) } catch { return false } })()
    const activeUnconfirmed = listUnconfirmed({ includeReconciled: false })
    return {
      enabled: isEnabled,
      disabledReason: !isEnabled ? disabledReasonOf() : '',
      hasDispatch: Boolean(dispatch),
      // ★ 有没有「投完等回复」这一环。false = 只投不回（能力缺口，不是正常状态）。
      hasResponder: Boolean(responder),
      hasEngage: Boolean(engage),
      seen: seen.size,
      unconfirmedActive: activeUnconfirmed.length,
      unconfirmedItems: activeUnconfirmed.slice(0, 20),
      // ★ 挂着的链数。正常情况下永远是 0（一轮结束就清空）——
      //   不是 0 就说明有东西没跑完，或者清理逻辑又坏了。
      pendingChains: chains.size,
      ...stats,
    }
  }

  return { deliver, view, listUnconfirmed, reconcileUnconfirmed }
}

export default { createWakeDeliverer, SEEN_MAX, DELIVER_STATES, isAmbiguousFollowupFailure }
