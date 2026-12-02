// 主动诊断：扫所有活跃会话，跑换气诊断（不等退化才起作用）
// ============================================================================
// ★ 为什么要有这个（开发者 2026-11-13 定）：
//   「除了被动，还应该做主动的诊断和清除，不是要等到思考退化了才起作用，
//     这样子我们也能更快验证。」
//
//   v4 原来只有 `/api/huanqi/analyze` —— **一次一个会话、要人点名**。
//   那是「被动」：得先怀疑某个会话脏了，才去问它。
//
//   这个 scan 不一样：**它主动把最近活跃的会话都过一遍**，
//   所以不用等「思考退化」这种事后信号，**随时能看见污染长什么样**。
//
// ★ 设计上的三条：
//   ① **只诊断，不清理。** 清理是不可逆的（走宿主 pruner），必须人来点。
//   ② **按 mtime 取最近 N 个** —— 活动中的才值得看，几周没动的会话诊断了也没人管。
//   ③ **并发跑但限流** —— 每个会话一次 LLM 调用，扫 10 个就是 10 次，串行太慢、无限并发会打爆。
// ============================================================================

import fs from 'node:fs'
import path from 'node:path'
import { analyzeContext, PURGEABLE_TYPES } from '../organs/huanqi-llm.mjs'
import { PURGEABLE_TYPE, hostSeqOf, isPlaceholderFrame } from '../organs/huanqi-targets.mjs'
import { HOST_MUTATION_POLICY, createHostPatchProposal, guardHostMutationAction } from '../organs/autonomy.mjs'

export { HOST_MUTATION_POLICY }

/**
 * 安全解析会话根目录。
 * ★ 修复未配置会话根时把 null 传给 fs.existsSync 导致弃用警告/抛错的 bug：
 *   只有在拿到非空字符串路径时才调用 fs.existsSync。
 */
export function resolveSessionsRoot (o = {}) {
  const opt = o && typeof o === 'object' ? o : {}
  const explicitRoot = typeof opt.sessionRoot === 'string' && opt.sessionRoot.trim()
    ? opt.sessionRoot.trim()
    : (typeof opt.root === 'string' && opt.root.trim() ? opt.root.trim() : null)
  const fromDataDir = !explicitRoot && typeof opt.dataDir === 'string' && opt.dataDir.trim()
    ? path.join(opt.dataDir.trim(), 'sessions')
    : null
  const fromEnv = !explicitRoot && !fromDataDir && opt.useEnv !== false
    && typeof process.env.AGENT_SOUL_SESSIONS_ROOT === 'string' && process.env.AGENT_SOUL_SESSIONS_ROOT.trim()
    ? process.env.AGENT_SOUL_SESSIONS_ROOT.trim()
    : null
  const root = explicitRoot || fromDataDir || fromEnv || null
  if (!root) {
    return { ok: false, exists: false, root: null, reason: '未配置会话根（sessionRoot / dataDir 为空）' }
  }
  if (!fs.existsSync(root)) {
    return { ok: false, exists: false, root, reason: '会话根目录不存在：' + root }
  }
  return { ok: true, exists: true, root, reason: null }
}

/**
 * 给一段 ranges 标注「这一段到底能不能清、编号属于哪个空间」。
 *
 * ★★★ 2026-11-17（task-9 缺陷②⑤）：这个接口是**面板**用的，人看见 ranges 之后
 *   很可能就照着 seq 去 POST /api/huanqi/context/purge —— 而那条路要的是**宿主 seq**，
 *   这里给的是 **v4 帧 seq**（实测两者从不是同一个数：帧 7 ↔ 宿主 26）。
 *   原来的输出没有任何一处说明这件事，于是「按面板给的号去清」必然清错或清不动。
 *   ★ 修法：**不改编号**（改了面板上的数字就和会话对不上了），而是把两件事写在同一行——
 *     seqSpace 说明这是帧编号；每条区间带上 purgeable / hostSeqs，让调用方知道能不能动。
 */
export function annotateRanges (ranges, frames) {
  const byV4 = new Map()
  for (const f of frames) {
    const n = Number(f && f.seq)
    if (Number.isInteger(n)) byV4.set(n, f)
  }
  return (Array.isArray(ranges) ? ranges : []).map((r) => {
    const a = Number(r && r.start)
    const b = Number(r && (r.end != null ? r.end : r.start))
    let mappedCandidates = 0
    let noHostSeq = 0
    let placeholders = 0
    for (let v4 = a; Number.isInteger(a) && v4 <= b; v4++) {
      const f = byV4.get(v4)
      if (!f) continue
      if (String(f.type) !== PURGEABLE_TYPE) continue
      if (isPlaceholderFrame(f)) { placeholders += 1; continue }
      const h = hostSeqOf(f)
      if (!Number.isInteger(h)) { noHostSeq += 1; continue }
      mappedCandidates += 1
    }
    return {
      start: Number.isInteger(a) ? a : null,
      end: Number.isInteger(b) ? b : null,
      kinds: Array.isArray(r && r.kinds) ? r.kinds.map(String) : [],
      reasons: Array.isArray(r && r.reasons) ? r.reasons.map((x) => String(x).slice(0, 200)) : [],
      // Mapped integers are diagnostic only until provenance is independently verified.
      taggedFrames: Number.isInteger(a) ? Math.max(0, b - a + 1) : 0,
      mappedCandidates,
      unverifiedProvenance: mappedCandidates,
      executionAvailable: false,
      provenance: 'unverified',
      notPurgeable: Number.isInteger(a) ? Math.max(0, (b - a + 1) - mappedCandidates - placeholders - noHostSeq) : 0,
      noHostSeq,
      placeholders,
    }
  })
}

export function isHuanqiScanPath (req) {
  try { return new URL(req.url, 'http://x').pathname === '/api/huanqi/scan' } catch { return false }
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

/** 读一个会话的尾部帧（sessionsRoot 为 sessions 目录本身或含 sessions 子目录的 dataDir） */
function readTailFrames (sessionsRoot, sessionId, maxFrames) {
  if (!sessionsRoot || typeof sessionsRoot !== 'string' || !sessionId || typeof sessionId !== 'string') return null
  const f = path.join(sessionsRoot, sessionId, 'frames.jsonl')
  if (!fs.existsSync(f)) return null
  let st
  try { st = fs.statSync(f) } catch { return null }
  // 只读尾部 1MB —— 10MB 的会话全读太慢，而污染总在最近
  const tailBytes = 1024 * 1024
  const start = Math.max(0, st.size - tailBytes)
  let raw = ''
  try {
    const fd = fs.openSync(f, 'r')
    const buf = Buffer.alloc(st.size - start)
    fs.readSync(fd, buf, 0, buf.length, start)
    fs.closeSync(fd)
    raw = buf.toString('utf8')
  } catch { return null }
  const lines = raw.split('\n').filter((l) => l.trim())
  const frames = []
  for (const l of lines.slice(-maxFrames)) {
    try { frames.push(JSON.parse(l)) } catch { /* 半行丢掉 */ }
  }
  return { frames, bytes: st.size, mtimeMs: st.mtimeMs }
}

/**
 * @param {object} req @param {object} res
 * @param {{dataDir?:string|null, sessionRoot?:string|null, llm:object, log?:Function, limit?:number, framesPerSession?:number}} o
 */
export async function handleHuanqiScan (req, res, o) {
  let p = ''
  try { p = new URL(req.url, 'http://x').pathname } catch { return false }
  if (p !== '/api/huanqi/scan') return false

  const opt = o && typeof o === 'object' ? o : {}
  // 跨宿主安全红线：扫描接口永远只读，不允许附带任何写宿主/重启宿主意图
  if (opt.mutateHost === true || opt.restartHost === true || opt.autoApply === true) {
    const blocked = guardHostMutationAction({
      action: opt.restartHost ? 'restart-host' : 'modify-host-source',
      autonomous: true,
      restartsHost: Boolean(opt.restartHost),
      mutatesHostSource: Boolean(opt.mutateHost || opt.autoApply),
      reason: 'huanqi-scan 仅允许只读诊断，禁止无人值守修改或重启外部宿主',
    })
    sendJson(res, 403, { ok: false, blocked: true, code: blocked.code, policy: blocked.policy, error: blocked.reason, requiresHumanApproval: true, patchProposal: blocked.patchProposal })
    return true
  }

  const resolvedRoot = resolveSessionsRoot({ sessionRoot: opt.sessionRoot, root: opt.root, dataDir: opt.dataDir, useEnv: opt.useEnv })
  const llm = opt.llm || null
  const log = opt.log || (() => {})
  const limit = Number(opt.limit || 5)
  const framesPer = Number(opt.framesPerSession || 40)

  if (!resolvedRoot.root) {
    sendJson(res, 503, { ok: false, policy: HOST_MUTATION_POLICY, readOnly: true, error: resolvedRoot.reason })
    return true
  }
  if (!llm) {
    sendJson(res, 503, { ok: false, policy: HOST_MUTATION_POLICY, readOnly: true, error: '没有 llm（诊断要它判断语义）' })
    return true
  }
  if (!resolvedRoot.exists) {
    sendJson(res, 200, { ok: true, policy: HOST_MUTATION_POLICY, readOnly: true, scanned: 0, polluted: 0, results: [], patchProposals: [], reason: resolvedRoot.reason })
    return true
  }

  const sessionsRoot = resolvedRoot.root
  const t0 = Date.now()
  // ① 按 mtime 取最近活跃的 N 个会话
  let dirs = []
  try {
    dirs = fs.readdirSync(sessionsRoot, { withFileTypes: true })
      .filter((d) => d.isDirectory())
      .map((d) => {
        const f = path.join(sessionsRoot, d.name, 'frames.jsonl')
        try { const st = fs.statSync(f); return { id: d.name, mtime: st.mtimeMs, bytes: st.size } } catch { return null }
      })
      .filter(Boolean)
      .sort((a, b) => b.mtime - a.mtime)
      .slice(0, limit)
  } catch (e) {
    sendJson(res, 500, { ok: false, policy: HOST_MUTATION_POLICY, readOnly: true, error: '读 sessions 目录失败：' + String((e && e.message) || e) })
    return true
  }

  if (!dirs.length) {
    sendJson(res, 200, { ok: true, policy: HOST_MUTATION_POLICY, readOnly: true, scanned: 0, polluted: 0, results: [], patchProposals: [], ms: Date.now() - t0 })
    return true
  }

  // ② 逐个诊断（串行 —— 限流，避免同时打多个 LLM 请求）
  const results = []
  const patchProposals = []
  for (const d of dirs) {
    const got = readTailFrames(sessionsRoot, d.id, framesPer)
    if (!got || !got.frames.length) {
      results.push({ sessionId: d.id, ok: false, why: '读不到帧', bytes: d.bytes })
      continue
    }
    const t1 = Date.now()
    const live = got.frames.filter((f) => !isPlaceholderFrame(f))
    try {
      const r = await analyzeContext({ llm, frames: live, onlyTypes: PURGEABLE_TYPES, log: () => {} })
      const ranges = annotateRanges((r && r.ranges) || [], got.frames)
      const isPolluted = Boolean(r && r.polluted)
      if (isPolluted) {
        patchProposals.push(createHostPatchProposal({
          host: 'session:' + d.id,
          anomaly: 'context-pollution-detected',
          reason: String((r && r.summary) || '扫描发现会话上下文疑似污染，仅输出只读诊断提案'),
          suggestedChanges: ranges.map((rg) => ({
            summary: '核查 v4 帧区间 [' + rg.start + '..' + rg.end + ']（' + (rg.reasons[0] || rg.kinds[0] || '污染候选') + '）',
          })),
          riskLevel: 'medium',
          diagnostics: { sessionId: d.id, rangesCount: ranges.length },
        }))
      }
      results.push({
        sessionId: d.id,
        ok: true,
        bytes: got.bytes,
        frames: got.frames.length,
        analyzedFrames: r && r.analyzed,
        filteredOut: r && r.filteredOut,
        alreadyCleared: got.frames.length - live.length,
        seqSpace: 'v4-frame',
        polluted: isPolluted,
        ranges,
        summary: String((r && r.summary) || '').slice(0, 300),
        ms: Date.now() - t1,
      })
    } catch (e) {
      results.push({ sessionId: d.id, ok: false, why: String((e && e.message) || e).slice(0, 200), ms: Date.now() - t1 })
    }
  }

  const polluted = results.filter((r) => r.polluted).length
  log('[huanqi/scan] 扫了 ' + results.length + ' 个会话，' + polluted + ' 个有污染（' + (Date.now() - t0) + 'ms）')
  sendJson(res, 200, {
    ok: true,
    policy: HOST_MUTATION_POLICY,
    readOnly: true,
    scanned: results.length,
    polluted,
    ms: Date.now() - t0,
    results,
    patchProposals,
  })
  return true
}