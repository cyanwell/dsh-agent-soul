// AgentSoul v4 soul_waker HTTP surface: read views and write decisions against
// the same Core-owned Ledger instance. The absorbed lead-waker is one runtime owner.
// Legacy statusDir files remain available only to explicit offline readers/tests.
import { readWakerLedger } from '../organs/waker-read.mjs'

const WAKER_PATHS = new Set([
  '/api/waker',
  '/api/waker/decide',
  '/api/waker/decide/drill',
  '/api/waker/decide/ingest',
])

export function isWakerPath (req) {
  try {
    const p = new URL(req.url, 'http://x').pathname
    return WAKER_PATHS.has(p)
  } catch { return false }
}

function sendJson (res, code, obj) {
  if (res.writableEnded || res.headersSent) return
  let body
  try { body = JSON.stringify(obj) } catch { body = JSON.stringify({ ok: false, error: '结果不能序列化' }) }
  try {
    res.writeHead(code, {
      'Content-Type': 'application/json; charset=utf-8',
      'Content-Length': Buffer.byteLength(body),
      'Cache-Control': 'no-store',
    })
    res.end(body)
  } catch (e) {}
}

function readBody (req) {
  return new Promise((resolve) => {
    const chunks = []
    let size = 0
    req.on('data', (c) => {
      size += c.length
      if (size > 2 * 1024 * 1024) { try { req.destroy() } catch (e) {} resolve(null); return }
      chunks.push(c)
    })
    req.on('error', () => resolve(null))
    req.on('end', () => {
      const raw = Buffer.concat(chunks).toString('utf8')
      if (!raw) return resolve({})
      try { resolve(JSON.parse(raw)) } catch { resolve(null) }
    })
  })
}

function slimRecord (e) {
  return {
    key: e.key,
    t: e.t || null,
    title: String(e.title || '').slice(0, 200),
    from: e.from || null,
    tier: e.tier || null,
    stage: e.stage || null,
    wakeCount: Number.isFinite(e.wakeCount) ? e.wakeCount : 0,
    wokenAt: Number.isFinite(e.wokenAt) ? e.wokenAt : null,
    decidedAt: Number.isFinite(e.decidedAt) ? e.decidedAt : null,
    decision: e.decision || null,
    charter: e.charter || null,
    charterNote: String(e.charterNote || '').slice(0, 300),
    note: String(e.note || '').slice(0, 300),
  }
}

function createDrillRecord (ledger, body, log) {
  const nowIso = new Date().toISOString()
  const rand = Math.random().toString(36).slice(2, 8)
  const key = 'drill|' + nowIso + '|' + rand
  const rawTitle = String((body && body.title) || '').trim()
  const title = rawTitle
    ? (rawTitle.startsWith('[演练]') ? rawTitle : '[演练] ' + rawTitle)
    : '[演练] 台账全链路验证唤醒（安全无副作用）'
  const from = String((body && body.from) || 'waker-drill').trim().slice(0, 60) || 'waker-drill'
  const note = String((body && body.note) || '人工触发的安全演练唤醒，仅用于验证待拍板/已完成/审计/已拦截流转与持久化，不触发外部动作。').trim().slice(0, 300)
  const r = ledger.ingest({
    key,
    t: nowIso,
    title,
    from,
    tier: 'act',
    stage: 'woken',
    charter: 'unchecked',
    charterNote: '演练验证记录（等待人工拍板）',
    note,
  })
  if (!r || !r.ok) {
    const msg = (r && (r.error || r.err)) || '创建演练唤醒失败'
    return { code: 400, payload: { ok: false, error: msg, err: msg } }
  }
  const v = readWakerLedger({ ledger })
  log('[waker] 创建安全演练唤醒 ' + key)
  return {
    code: 200,
    payload: {
      ok: true,
      drill: true,
      key: r.record.key,
      event: slimRecord(r.record),
      counts: v.counts,
      badge: v.badge,
    },
  }
}

/**
 * @param {object} req @param {object} res
 * @param {{ledger: object, log?: Function}} o
 */
export async function handleWakerApi (req, res, o) {
  let p = ''
  try { p = new URL(req.url, 'http://x').pathname } catch { return false }
  if (!WAKER_PATHS.has(p)) return false

  const ledger = o && o.ledger
  const log = (o && o.log) || (() => {})
  if (!ledger || typeof ledger.views !== 'function') {
    sendJson(res, 503, { ok: false, error: '台账没接上（ledger 不可用）' })
    return true
  }

  // —— 读：五视图 + 徽章 + 脱敏审计轨迹（★ 从当前 Core 单写者 Ledger 读）
  if (p === '/api/waker' && req.method === 'GET') {
    try {
      // Read the same v4-owned Ledger instance that the POST decide path mutates.
      // The pre-integration statusDir file is not a second live source of truth.
      const v = readWakerLedger({ ledger })
      // ★ 只回面板要的字段，别把整条事件（可能含长 facts）全推过去
      const slim = (arr) => (arr || []).slice(0, 200).map(slimRecord)
      sendJson(res, 200, {
        ok: true,
        badge: v.badge,
        total: v.total || 0,
        file: v.file || null,
        updatedAt: v.updatedAt || null,
        why: v.why || null,
        counts: v.counts || { act: 0, done: 0, audit: 0, auto: 0, blocked: 0 },
        views: {
          act: slim(v.views && v.views.act), done: slim(v.views && v.views.done),
          audit: slim(v.views && v.views.audit), auto: slim(v.views && v.views.auto),
          blocked: slim(v.views && v.views.blocked),
        },
        auditLog: Array.isArray(v.auditLog) ? v.auditLog.slice(-100) : [],
      })
    } catch (e) {
      log('[waker] 读失败：' + String((e && e.message) || e))
      sendJson(res, 500, { ok: false, error: String((e && e.message) || e).slice(0, 300) })
    }
    return true
  }

  // —— 写：安全演练唤醒（受 /api/waker/decide 前缀鉴权保护）
  if (p === '/api/waker/decide/drill' && req.method === 'POST') {
    const body = await readBody(req)
    if (body === null || typeof body !== 'object') {
      sendJson(res, 400, { ok: false, error: '请求体不是 JSON 对象' })
      return true
    }
    try {
      const out = createDrillRecord(ledger, body, log)
      sendJson(res, out.code, out.payload)
    } catch (e) {
      const msg = String((e && e.message) || e).slice(0, 300)
      sendJson(res, 500, { ok: false, error: msg, err: msg })
    }
    return true
  }

  // —— 写：受控入账（受 /api/waker/decide 前缀鉴权保护，全部经 Ledger.ingest 白名单与脱敏）
  if (p === '/api/waker/decide/ingest' && req.method === 'POST') {
    const body = await readBody(req)
    if (!body || typeof body !== 'object') {
      sendJson(res, 400, { ok: false, error: '请求体不是 JSON 对象' })
      return true
    }
    try {
      const nowIso = new Date().toISOString()
      const key = String(body.key || ('waker|' + nowIso + '|' + Math.random().toString(36).slice(2, 8))).trim()
      const r = ledger.ingest({
        key,
        t: body.t || nowIso,
        title: String(body.title || '').slice(0, 200),
        from: String(body.from || 'api').slice(0, 80),
        tier: String(body.tier || 'act').slice(0, 32),
        stage: body.stage,
        decision: body.decision,
        charter: body.charter,
        charterNote: body.charterNote !== undefined ? body.charterNote : body.charter_note,
        note: body.note,
        fromSession: body.fromSession,
      })
      if (!r || !r.ok) {
        const msg = (r && (r.error || r.err)) || '入账失败'
        sendJson(res, 400, { ok: false, dup: Boolean(r && r.dup), error: msg, err: msg })
        return true
      }
      const v = readWakerLedger({ ledger })
      log('[waker] 入账 ' + r.record.key.slice(0, 48))
      sendJson(res, 200, {
        ok: true,
        key: r.record.key,
        event: slimRecord(r.record),
        counts: v.counts,
        badge: v.badge,
      })
    } catch (e) {
      const msg = String((e && e.message) || e).slice(0, 300)
      sendJson(res, 500, { ok: false, error: msg, err: msg })
    }
    return true
  }

  // —— 写：判定（同时支持 key === '__drill__' && decision === 'drill' 给桌面端原生按钮一键演练）
  if (p === '/api/waker/decide' && req.method === 'POST') {
    const body = await readBody(req)
    if (!body || typeof body !== 'object') {
      sendJson(res, 400, { ok: false, error: '请求体不是 JSON 对象' })
      return true
    }
    const key = String(body.key || '').trim()
    if (!key) { sendJson(res, 400, { ok: false, error: '缺 key', err: '缺 key' }); return true }

    if (key === '__drill__' && String(body.decision || '').trim().toLowerCase() === 'drill') {
      try {
        const out = createDrillRecord(ledger, body, log)
        sendJson(res, out.code, out.payload)
      } catch (e) {
        const msg = String((e && e.message) || e).slice(0, 300)
        sendJson(res, 500, { ok: false, error: msg, err: msg })
      }
      return true
    }

    // ★ 只接受白名单字段 —— 别让请求体里的任意键写进台账
    const patch = {}
    for (const f of ['decision', 'charter', 'charterNote', 'note']) {
      if (body[f] !== undefined && body[f] !== null) patch[f] = String(body[f])
    }
    if (patch.charterNote === undefined && body.charter_note !== undefined && body.charter_note !== null) {
      patch.charterNote = String(body.charter_note)
    }
    if (!Object.keys(patch).length) {
      const msg = '没有任何可写字段（decision/charter/charterNote/note）'
      sendJson(res, 400, { ok: false, error: msg, err: msg })
      return true
    }
    try {
      const r = ledger.decide(key, patch)
      log('[waker] 判定 ' + key.slice(0, 40) + ' → ' + JSON.stringify(patch).slice(0, 120))
      if (!r || !r.ok) {
        const msg = (r && (r.error || r.err)) || '判定失败'
        sendJson(res, 400, { ok: false, key, error: msg, err: msg })
        return true
      }
      const v = readWakerLedger({ ledger })
      sendJson(res, 200, {
        ok: true,
        key: r.event.key,
        event: slimRecord(r.event),
        auditEntry: r.auditEntry || null,
        counts: v.counts,
        badge: v.badge,
      })
    } catch (e) {
      const msg = String((e && e.message) || e).slice(0, 300)
      sendJson(res, 500, { ok: false, error: msg, err: msg })
    }
    return true
  }

  sendJson(res, 405, { ok: false, error: '方法不对：GET /api/waker，POST /api/waker/decide' })
  return true
}