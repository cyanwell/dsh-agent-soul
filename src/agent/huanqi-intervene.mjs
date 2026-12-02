// ★★★ 换气 · 干预（S5 纯刹车边界 + StallGuard + 精准诊断恢复）
//
// ── S5 纯刹车边界（架构硬红线）──────────────────────────────────────────────
//   · 换气模块只负责「停滞 / 死循环刹车与安全恢复信号」以及经过独立来源验证的精准上下文诊断；
//   · 严格禁止静默改写长期记忆（ECHO / SELF.md / 人格层）；
//   · 严格禁止混入长会话压缩（长会话压缩归 src/organs/compaction.mjs 独立管线）。
//
// ── 原创轻量纯函数 StallGuard（零 I/O，MIT）──────────────────────────────────
//   1. tool_loop ：连续相同工具调用 + 相同关键参数 ≥ 3 次且无外部状态进展 → 触发刹车；
//   2. text_loop ：periodicTail 增量文本周期性重复检测 → 触发刹车；
//   3. 安全边界门控（isSafeBrakeBoundary）：关键写工具执行中途不硬断，延迟到工具结果返回
//      或回合边界再发出刹车信号。
//
// ── 纪律 ─────────────────────────────────────────────────────────────────
//   · 没有宿主就明说没有，绝不假装修好了。
//   · 未经独立来源校验（verifyProvenance）的帧到宿主 seq 映射，默认 fail-closed 不调用 purge；
//     当调用方提供独立 verifyProvenance 且校验通过时，恢复可达执行路径（不再写死硬短路）。
//   · StallGuard 刹车检查在取帧后即刻运行，不再被无 meta.seq 或无内嵌 LLM 早退短路。

import { analyzeContext, PURGEABLE_TYPES } from '../organs/huanqi-llm.mjs'
import {
  PURGEABLE_TYPE,
  buildSeqMap,
  expandRanges,
  summarizeResults,
  isPlaceholderFrame,
} from '../organs/huanqi-targets.mjs'

/** S5 纯刹车边界硬契约 */
export const HUANQI_S5_BOUNDARY = Object.freeze({
  stage: 'S5',
  role: 'pure-brake',
  allowedActions: Object.freeze(['brake', 'recover-signal', 'diagnose', 'verified-context-purge']),
  forbiddenTargets: Object.freeze(['echo-memory', 'SELF.md', 'persona', 'long-session-compaction']),
  compactionOwner: 'src/organs/compaction.mjs',
  mutatesMemory: false,
  mutatesPersona: false,
  runsCompaction: false,
})

const FORBIDDEN_ACTION_RE = /(?:write[_-]?memory|mutate[_-]?memory|echo[_-]?write|self\.md|rewrite[_-]?self|edit[_-]?persona|mutate[_-]?persona|persona[_-]?write|compact|compaction|summarize[_-]?session)/i

/**
 * 校验请求的换气动作是否越过 S5 纯刹车边界。
 * 任何试图写长期记忆 / 改 SELF.md / 改人格层 / 混入长会话压缩的请求均被硬拒。
 */
export function assertPureBrakeAction (action, target) {
  const act = String(action || '').trim()
  const tgt = String(target || '').trim()
  const combined = (act + ' ' + tgt).trim()
  if (combined && FORBIDDEN_ACTION_RE.test(combined)) {
    return {
      allowed: false,
      code: 'S5_BOUNDARY_VIOLATION',
      reason: '换气 S5 纯刹车边界禁止改写长期记忆（ECHO / SELF.md / 人格层）或执行长会话压缩（归 compaction.mjs 独立管线）：' + combined.slice(0, 120),
      boundary: HUANQI_S5_BOUNDARY,
    }
  }
  return {
    allowed: true,
    code: 'OK',
    reason: null,
    boundary: HUANQI_S5_BOUNDARY,
  }
}

export const DEFAULT_WRITE_TOOLS = Object.freeze([
  'write_file',
  'edit_file',
  'delete_file',
  'apply_patch',
  'run_shell',
  'exec',
  'bash',
  'powershell',
  'git_commit',
  'db_write',
  'outbox_send',
  'send_message',
  'file_write',
  'fs_write',
])

export const DEFAULT_STALL_GUARD_CONFIG = Object.freeze({
  toolLoopThreshold: 3,
  periodicMinSpan: 96,
  periodicMaxPeriod: 256,
  periodicMinRepeats: 3,
  maxTextBufferChars: 16384,
  writeTools: DEFAULT_WRITE_TOOLS,
})

const VOLATILE_ARG_KEYS = new Set(['requestId', 'request_id', 'callId', 'call_id', 'timestamp', 'ts', 'at', 'nonce', 'traceId', 'trace_id'])

function stableStringify (value, depth = 0) {
  if (depth > 6) return '"[depth]"'
  if (value === null || value === undefined) return 'null'
  if (typeof value === 'string') return JSON.stringify(value)
  if (typeof value === 'number' || typeof value === 'boolean') return String(value)
  if (Array.isArray(value)) return '[' + value.map((v) => stableStringify(v, depth + 1)).join(',') + ']'
  if (typeof value === 'object') {
    const keys = Object.keys(value).filter((k) => !VOLATILE_ARG_KEYS.has(k)).sort()
    return '{' + keys.map((k) => JSON.stringify(k) + ':' + stableStringify(value[k], depth + 1)).join(',') + '}'
  }
  return JSON.stringify(String(value))
}

/** 提取稳定的「工具名 + 关键参数」签名（纯函数，忽略易变噪声键）。 */
export function canonicalToolSignature (call) {
  const c = call && typeof call === 'object' ? call : {}
  const name = String(c.name || c.tool || '').trim()
  if (!name) return ''
  let args = c.args !== undefined ? c.args : c.arguments
  if (typeof args === 'string') {
    try { args = JSON.parse(args) } catch { /* 保留原始字符串 */ }
  }
  return name + '::' + stableStringify(args == null ? {} : args)
}

/**
 * 判据 1：连续相同工具调用 + 相同关键参数 ≥ 3 次且无外部状态进展 → 触发 tool_loop。
 * @param {Array<{name?:string, tool?:string, args?:any, progressHash?:string, externalProgress?:boolean}>} history
 * @param {{ toolLoopThreshold?: number }} [opts]
 */
export function detectToolLoop (history, opts = {}) {
  const threshold = Number(opts.toolLoopThreshold) > 0 ? Math.floor(Number(opts.toolLoopThreshold)) : DEFAULT_STALL_GUARD_CONFIG.toolLoopThreshold
  const list = Array.isArray(history) ? history : []
  if (list.length < threshold) {
    return { stalled: false, kind: null, count: 0, signature: null, toolName: null, reason: null }
  }
  const last = list[list.length - 1]
  const sig = canonicalToolSignature(last)
  if (!sig) {
    return { stalled: false, kind: null, count: 0, signature: null, toolName: null, reason: null }
  }
  if (last && last.externalProgress === true) {
    return { stalled: false, kind: null, count: 1, signature: sig, toolName: String(last.name || last.tool || ''), reason: null }
  }

  const lastProgress = last && last.progressHash != null ? String(last.progressHash) : null
  let streak = 1
  for (let i = list.length - 2; i >= 0; i--) {
    const cur = list[i]
    if (!cur) break
    if (canonicalToolSignature(cur) !== sig) break
    if (cur.externalProgress === true) break
    const curProgress = cur.progressHash != null ? String(cur.progressHash) : null
    if (lastProgress !== null && curProgress !== null && curProgress !== lastProgress) break
    streak += 1
  }

  const toolName = String((last && (last.name || last.tool)) || '')
  if (streak >= threshold) {
    return {
      stalled: true,
      kind: 'tool_loop',
      count: streak,
      signature: sig,
      toolName,
      reason: '连续 ' + streak + ' 次重复调用同一工具与相同关键参数（' + toolName + '）且无外部状态进展',
    }
  }
  return { stalled: false, kind: null, count: streak, signature: sig, toolName, reason: null }
}

/**
 * 判据 2：periodicTail 增量文本周期性重复检测 → 触发 text_loop。
 *
 * 保护正常文本不被误伤：
 *   · 精确逐字比对周期尾部；
 *   · 周期模板去掉空白后必须包含至少 2 个不同字符（排除 ------ / ====== / 缩进空格）；
 *   · 必须同时达到最小重复跨度 minSpan 与最小重复次数 minRepeats。
 */
export function periodicTail (text, opts = {}) {
  const s = String(text || '')
  const minSpan = Number(opts.periodicMinSpan) > 0 ? Math.floor(Number(opts.periodicMinSpan)) : DEFAULT_STALL_GUARD_CONFIG.periodicMinSpan
  const maxPeriod = Number(opts.periodicMaxPeriod) > 0 ? Math.floor(Number(opts.periodicMaxPeriod)) : DEFAULT_STALL_GUARD_CONFIG.periodicMaxPeriod
  const minRepeats = Number(opts.periodicMinRepeats) >= 2 ? Math.floor(Number(opts.periodicMinRepeats)) : DEFAULT_STALL_GUARD_CONFIG.periodicMinRepeats

  if (s.length < minSpan) {
    return { stalled: false, kind: null, period: 0, repeats: 0, span: 0, sample: '', reason: null }
  }

  const len = s.length
  const upper = Math.min(maxPeriod, Math.floor(len / minRepeats))
  for (let period = 1; period <= upper; period++) {
    const tpl = s.slice(len - period)
    const compact = tpl.replace(/\s+/g, '')
    if (compact.length < 2 || new Set(compact).size < 2) continue

    const limit = len - period
    let matched = 0
    while (matched < limit && s[len - period - 1 - matched] === s[len - 1 - matched]) {
      matched += 1
    }
    const span = matched + period
    const repeats = Math.floor(span / period)
    if (span >= minSpan && repeats >= minRepeats) {
      return {
        stalled: true,
        kind: 'text_loop',
        period,
        repeats,
        span,
        sample: tpl.slice(0, 60),
        reason: '尾部文本出现周期性重复（周期 ' + period + ' 字符 × ' + repeats + ' 次，跨度 ' + span + ' 字符）',
      }
    }
  }

  return { stalled: false, kind: null, period: 0, repeats: 0, span: 0, sample: '', reason: null }
}

/**
 * 判据 3：安全边界门控。
 * 正在执行关键写工具中途不硬断，延迟到工具结果返回（tool_result）或回合边界（turn_boundary）才发出刹车信号。
 */
export function isSafeBrakeBoundary (ctx, opts = {}) {
  const c = ctx && typeof ctx === 'object' ? ctx : {}
  const phase = String(c.phase || 'turn_boundary').trim().toLowerCase()
  const activeTool = String(c.activeTool || c.toolName || '').trim()
  const writeSet = new Set(Array.isArray(opts.writeTools) ? opts.writeTools.map(String) : DEFAULT_WRITE_TOOLS)

  const safePhases = new Set(['turn_boundary', 'tool_result', 'before_llm', 'after_llm', 'idle', 'completed'])
  if (safePhases.has(phase) && c.inFlightWrite !== true) {
    return { safe: true, phase, activeTool: activeTool || null, deferUntil: null, reason: '处于安全刹车边界（' + phase + '）' }
  }

  const isWriteTool = Boolean(
    c.inFlightWrite === true
    || c.mutating === true
    || String(c.toolKind || '').toLowerCase() === 'write'
    || (activeTool && writeSet.has(activeTool)),
  )

  if ((phase === 'tool_executing' || phase === 'in_tool' || c.inFlightWrite === true) && isWriteTool) {
    return {
      safe: false,
      phase,
      activeTool: activeTool || 'write-tool',
      deferUntil: 'tool_result',
      reason: '关键写工具执行中途禁止硬断（' + (activeTool || 'write-tool') + '），延迟至 tool_result 或 turn_boundary 发出刹车信号',
    }
  }

  return { safe: true, phase, activeTool: activeTool || null, deferUntil: null, reason: '非写工具阶段，可安全发出刹车信号' }
}

function buildBrakeSignal (verdict, boundary) {
  return {
    type: 'huanqi/brake',
    stage: HUANQI_S5_BOUNDARY.stage,
    role: HUANQI_S5_BOUNDARY.role,
    kind: verdict.kind,
    reason: verdict.reason,
    safeToRecover: true,
    boundaryPhase: boundary.phase,
    mutatesMemory: false,
    mutatesPersona: false,
    runsCompaction: false,
    compactionOwner: HUANQI_S5_BOUNDARY.compactionOwner,
  }
}

/**
 * 纯函数一次判定：结合 toolHistory + text + boundaryContext 产出统一刹车结论。
 */
export function evaluateStallGuard (state = {}, opts = {}) {
  const toolVerdict = detectToolLoop(state.toolHistory || [], opts)
  const textVerdict = periodicTail(state.text || '', opts)
  const hit = toolVerdict.stalled ? toolVerdict : (textVerdict.stalled ? textVerdict : null)
  const boundary = isSafeBrakeBoundary(state.boundary || state, opts)

  if (!hit) {
    return {
      stalled: false,
      shouldBrake: false,
      deferred: false,
      kind: null,
      reason: null,
      boundary,
      s5Boundary: HUANQI_S5_BOUNDARY,
      toolLoop: toolVerdict,
      textLoop: textVerdict,
      signal: null,
    }
  }

  if (!boundary.safe) {
    return {
      stalled: true,
      shouldBrake: false,
      deferred: true,
      pendingBrake: true,
      kind: hit.kind,
      reason: hit.reason,
      deferUntil: boundary.deferUntil,
      boundary,
      s5Boundary: HUANQI_S5_BOUNDARY,
      toolLoop: toolVerdict,
      textLoop: textVerdict,
      signal: null,
    }
  }

  return {
    stalled: true,
    shouldBrake: true,
    deferred: false,
    pendingBrake: false,
    kind: hit.kind,
    reason: hit.reason,
    deferUntil: null,
    boundary,
    s5Boundary: HUANQI_S5_BOUNDARY,
    toolLoop: toolVerdict,
    textLoop: textVerdict,
    signal: buildBrakeSignal(hit, boundary),
  }
}

/**
 * 有状态轻量 StallGuard：用于增量接收工具调用、工具结果与流式文本，严格遵守安全边界门控。
 */
export class StallGuard {
  constructor (opts = {}) {
    this.opts = { ...DEFAULT_STALL_GUARD_CONFIG, ...(opts || {}) }
    this.toolHistory = []
    this.textBuffer = ''
    this.phase = 'idle'
    this.activeTool = null
    this.inFlightWrite = false
    this.pendingVerdict = null
  }

  observeToolCall (call = {}) {
    const entry = {
      name: String(call.name || call.tool || '').trim(),
      args: call.args !== undefined ? call.args : call.arguments,
      progressHash: call.progressHash !== undefined ? call.progressHash : null,
      externalProgress: call.externalProgress === true,
      mutating: call.mutating === true,
      toolKind: call.toolKind || null,
    }
    this.toolHistory.push(entry)
    if (this.toolHistory.length > 64) this.toolHistory.shift()

    const writeSet = new Set(Array.isArray(this.opts.writeTools) ? this.opts.writeTools.map(String) : DEFAULT_WRITE_TOOLS)
    this.phase = 'tool_executing'
    this.activeTool = entry.name || null
    this.inFlightWrite = Boolean(
      entry.mutating
      || String(entry.toolKind || '').toLowerCase() === 'write'
      || (entry.name && writeSet.has(entry.name)),
    )

    const verdict = this.evaluate()
    if (verdict.deferred) this.pendingVerdict = verdict
    return verdict
  }

  observeToolResult (result = {}) {
    const last = this.toolHistory.length ? this.toolHistory[this.toolHistory.length - 1] : null
    if (last) {
      if (result.externalProgress === true) last.externalProgress = true
      if (result.progressHash !== undefined) last.progressHash = result.progressHash
    }
    this.phase = 'tool_result'
    this.inFlightWrite = false

    const verdict = this.evaluate()
    if (verdict.shouldBrake) {
      this.pendingVerdict = null
      return verdict
    }
    // 工具结果证明已有外部状态进展 → 撤销之前挂起的工具死循环刹车
    if (this.pendingVerdict && this.pendingVerdict.kind === 'tool_loop' && !verdict.stalled) {
      this.pendingVerdict = null
    }
    if (this.pendingVerdict) {
      const pending = this.pendingVerdict
      this.pendingVerdict = null
      const boundary = isSafeBrakeBoundary({ phase: this.phase, activeTool: this.activeTool, inFlightWrite: false }, this.opts)
      return {
        ...pending,
        shouldBrake: true,
        deferred: false,
        pendingBrake: false,
        boundary,
        signal: buildBrakeSignal(pending, boundary),
      }
    }
    return verdict
  }

  pushText (delta, boundaryOverride) {
    if (typeof delta === 'string' && delta) {
      this.textBuffer += delta
      const maxBuf = this.opts.maxTextBufferChars || DEFAULT_STALL_GUARD_CONFIG.maxTextBufferChars
      if (this.textBuffer.length > maxBuf) {
        this.textBuffer = this.textBuffer.slice(-maxBuf)
      }
    }
    const verdict = this.evaluate(boundaryOverride)
    if (verdict.deferred) this.pendingVerdict = verdict
    return verdict
  }

  onTurnBoundary () {
    this.phase = 'turn_boundary'
    this.activeTool = null
    this.inFlightWrite = false
    const verdict = this.evaluate()
    if (verdict.shouldBrake) {
      this.pendingVerdict = null
      return verdict
    }
    if (this.pendingVerdict) {
      const pending = this.pendingVerdict
      this.pendingVerdict = null
      const boundary = isSafeBrakeBoundary({ phase: 'turn_boundary', inFlightWrite: false }, this.opts)
      return {
        ...pending,
        shouldBrake: true,
        deferred: false,
        pendingBrake: false,
        boundary,
        signal: buildBrakeSignal(pending, boundary),
      }
    }
    return verdict
  }

  evaluate (boundaryOverride) {
    const boundary = boundaryOverride || {
      phase: this.phase,
      activeTool: this.activeTool,
      inFlightWrite: this.inFlightWrite,
    }
    return evaluateStallGuard({
      toolHistory: this.toolHistory,
      text: this.textBuffer,
      boundary,
    }, this.opts)
  }

  reset () {
    this.toolHistory = []
    this.textBuffer = ''
    this.phase = 'idle'
    this.activeTool = null
    this.inFlightWrite = false
    this.pendingVerdict = null
  }

  snapshot () {
    return {
      phase: this.phase,
      activeTool: this.activeTool,
      inFlightWrite: this.inFlightWrite,
      toolCallsTracked: this.toolHistory.length,
      textBufferChars: this.textBuffer.length,
      hasPendingBrake: Boolean(this.pendingVerdict),
      s5Boundary: HUANQI_S5_BOUNDARY,
    }
  }
}

export function createStallGuard (opts = {}) {
  return new StallGuard(opts)
}

/** 从会话帧提取工具调用与最近文本，执行零 I/O 的 StallGuard 刹车检查。 */
export function evaluateFramesForBrake (frames, opts = {}, boundaryContext) {
  const list = Array.isArray(frames) ? frames : []
  const toolHistory = []
  const textParts = []
  for (const f of list) {
    if (!f || typeof f !== 'object') continue
    const t = String(f.type || '')
    if (t === 'tool_call' || t === 'tool/call') {
      toolHistory.push({
        name: f.name || (f.data && f.data.name) || '',
        args: f.args !== undefined ? f.args : (f.data && f.data.args),
        progressHash: f.progressHash !== undefined ? f.progressHash : (f.meta && f.meta.progressHash),
        externalProgress: f.externalProgress === true || Boolean(f.meta && f.meta.externalProgress),
      })
    } else if (t === 'tool_result' || t === 'tool/result') {
      const last = toolHistory.length ? toolHistory[toolHistory.length - 1] : null
      if (last) {
        if (f.externalProgress === true || Boolean(f.meta && f.meta.externalProgress)) last.externalProgress = true
        if (last.progressHash == null) {
          const body = typeof f.content === 'string' ? f.content : (typeof f.text === 'string' ? f.text : '')
          if (body) last.progressHash = body.slice(0, 200)
        }
      }
    } else if (t === 'assistant' || t === 'assistant/message') {
      const piece = String(f.reasoning || f.text || '')
      if (piece) textParts.push(piece)
    }
  }
  const tailText = textParts.slice(-4).join('\n')
  return evaluateStallGuard({
    toolHistory,
    text: tailText,
    boundary: boundaryContext || { phase: 'turn_boundary', inFlightWrite: false },
  }, opts)
}

export const INTERVENE_DEFAULTS = {
  // 送去分析的帧数（太多会拖慢，而且污染总在最近）
  framesToAnalyze: 40,
  // 一次最多认几段污染区间（防手抖裁太多）
  maxRangesPerCall: 3,
  // 一次最多真的清几帧
  maxTargetsPerCall: 40,
}

/**
 * 换气干预（S5 纯刹车边界 + 可选经独立来源校验的精准诊断清理）。
 *
 * @param {object} o
 * @param {string} o.sessionId
 * @param {object} o.store              SessionStore（需 recent()）
 * @param {object} [o.llm]              内嵌 LLM（语义定位污染区间用；缺失时不阻塞 StallGuard 刹车检查）
 * @param {Function} [o.purge]          宿主精准替换通道
 * @param {Function} [o.verifyProvenance] 独立来源校验函数 ({ sessionId, targets, frames }) => { verified, verifiedTargets?, reason? }
 * @param {object} [o.boundaryContext]  当前执行阶段（用于写工具安全边界门控）
 * @param {boolean} [o.brakeOnly]       仅跑纯刹车 StallGuard 检查，不调 LLM 与 purge
 * @param {string} [o.action]           可选显式动作声明（越过 S5 边界直接拒绝）
 * @param {Function} [o.log]
 * @returns {Promise<object>}
 */
export async function intervene (o) {
  const cfg = { ...INTERVENE_DEFAULTS, ...((o && o.options) || {}) }
  const log = (o && o.log) || (() => {})
  const sessionId = o && o.sessionId
  const store = o && o.store
  const llm = o && o.llm

  const out = {
    ok: false,
    stage: 'start',
    sessionId,
    boundary: HUANQI_S5_BOUNDARY,
    brake: null,
    ranges: [],
    targets: [],
    rejected: [],
    skipped: [],
    cleaned: null,
    reason: null,
    seqMap: { mapped: 0, noHostSeq: 0, duplicates: 0 },
  }

  // ── ⓪ S5 纯刹车边界硬校验：严禁越界写长期记忆 / SELF.md / 人格层 / 混入长会话压缩
  const gate = assertPureBrakeAction(o && o.action, o && o.target)
  if (!gate.allowed) {
    out.ok = false
    out.stage = 's5-boundary-rejected'
    out.code = gate.code
    out.reason = gate.reason
    return out
  }

  // ── ① 取上下文
  if (!store || typeof store.recent !== 'function') {
    out.reason = '没有 store，取不到会话上下文'
    return out
  }
  let frames = []
  try { frames = store.recent(sessionId, cfg.framesToAnalyze) || [] } catch (e) {
    out.reason = '取帧失败：' + String((e && e.message) || e)
    return out
  }
  if (!frames.length) { out.reason = '这个会话没有帧'; return out }

  // ── ①.2 优先运行零 I/O StallGuard 刹车检查（不被无 meta.seq / 无 LLM 短路）
  const brake = evaluateFramesForBrake(frames, (o && o.stallGuard) || cfg.stallGuard, o && o.boundaryContext)
  out.brake = brake
  if (o && o.brakeOnly === true) {
    out.ok = true
    out.stage = brake.shouldBrake ? 'brake-signaled' : (brake.deferred ? 'brake-deferred' : 'clean')
    out.reason = brake.shouldBrake
      ? brake.reason
      : (brake.deferred ? brake.boundary.reason : 'StallGuard 未检测到停滞或死循环')
    return out
  }

  // ── ①.5 编号表（用全部帧建表，缺 meta.seq 时对 purge 通道 fail-closed；
  //    但若 StallGuard 已检测到真实停滞/死循环，仍允许发出纯刹车恢复信号而不被早退吞掉）
  const seqMap = buildSeqMap(frames)
  out.seqMap = {
    mapped: seqMap.byV4.size,
    noHostSeq: seqMap.noHostSeq.length,
    dupV4: seqMap.dupV4.length,
    why: seqMap.why,
  }
  if (!seqMap.ok) {
    if (brake.shouldBrake || brake.deferred) {
      out.ok = true
      out.stage = brake.shouldBrake ? 'brake-signaled' : 'brake-deferred'
      out.reason = brake.shouldBrake ? brake.reason : brake.boundary.reason
      return out
    }
    out.stage = 'no-seq-map'
    out.reason = '编号映射不可用：' + String(seqMap.why || '未知') + ' —— 不拿帧序号当宿主 seq 去清'
    return out
  }

  // ── ①.6 占位帧不参与分析（避免反复清理已清占位造成循环）
  const live = frames.filter((f) => !isPlaceholderFrame(f))
  const placeholders = frames.length - live.length
  out.alreadyCleared = placeholders

  // ── ② 找污染点（若没有 LLM 但 StallGuard 已触发刹车，优先返回纯刹车信号）
  if (!llm) {
    if (brake.shouldBrake || brake.deferred) {
      out.ok = true
      out.stage = brake.shouldBrake ? 'brake-signaled' : 'brake-deferred'
      out.reason = brake.shouldBrake ? brake.reason : brake.boundary.reason
      return out
    }
    out.stage = 'analyze'
    out.reason = '没有内嵌 LLM，只能报多样性、不能定位污染点'
    return out
  }
  let verdict
  try {
    verdict = await analyzeContext({ llm, frames: live, onlyTypes: PURGEABLE_TYPES, log })
  } catch (e) {
    out.stage = 'analyze'
    out.reason = 'LLM 分析失败：' + String((e && e.message) || e)
    return out
  }
  if (!verdict || verdict.ok === false) {
    out.stage = 'analyze'
    out.reason = 'LLM 分析不可用：' + String((verdict && verdict.error) || '未知')
    return out
  }

  out.stage = 'analyzed'
  out.ranges = Array.isArray(verdict.ranges) ? verdict.ranges.slice(0, cfg.maxRangesPerCall) : []
  out.polluted = Boolean(verdict.polluted)
  out.summary = String(verdict.summary || '').slice(0, 500)
  out.analyzed = verdict.analyzed
  out.dropped = verdict.dropped
  out.filteredOut = verdict.filteredOut

  if (!out.polluted || !out.ranges.length) {
    if (brake.shouldBrake || brake.deferred) {
      out.ok = true
      out.stage = brake.shouldBrake ? 'brake-signaled' : 'brake-deferred'
      out.reason = brake.shouldBrake ? brake.reason : brake.boundary.reason
      return out
    }
    out.ok = true
    out.stage = 'clean'
    out.reason = 'LLM 判断这段上下文没找到明确污染点'
    return out
  }

  // ── ②.5 区间 → 逐条宿主 seq
  const expanded = expandRanges(out.ranges, seqMap, { maxTargets: cfg.maxTargetsPerCall })
  const mappedTargets = expanded.targets
  out.skipped = expanded.skipped
  out.truncated = expanded.truncated

  // 独立来源验证门控：
  //   · 默认（未注入 verifyProvenance 或校验未通过）：fail-closed，不暴露 hostSeq，不调 purge；
  //   · 注入了合法独立 verifyProvenance 且校验通过：解除硬短路，放行至后续安全执行链路。
  let verifiedTargets = null
  let provenanceReason = 'provenance-unverified: no verified v4-frame to DSH-event binding'
  if (mappedTargets.length && typeof (o && o.verifyProvenance) === 'function') {
    try {
      const pv = await o.verifyProvenance({ sessionId, targets: mappedTargets.map((t) => ({ ...t })), frames })
      if (pv && pv.verified === true) {
        const chosen = Array.isArray(pv.verifiedTargets) ? pv.verifiedTargets : mappedTargets
        verifiedTargets = chosen.filter((t) => t && Number.isInteger(t.hostSeq))
      } else if (pv && pv.reason) {
        provenanceReason = 'provenance-unverified: ' + String(pv.reason).slice(0, 160)
      }
    } catch (e) {
      provenanceReason = 'provenance-unverified: verifier error: ' + String((e && e.message) || e).slice(0, 160)
    }
  }

  if (mappedTargets.length && (!verifiedTargets || !verifiedTargets.length)) {
    out.targets = mappedTargets.map(({ hostSeq, ...target }) => target)
    out.provenance = { status: 'unverified', mappedTargets: mappedTargets.length, rejectedTargets: mappedTargets.length }
    out.rejected = expanded.rejected.concat(mappedTargets.map((target) => ({
      v4Seq: target.v4Seq,
      why: provenanceReason,
    })))
    out.ok = false
    out.stage = 'provenance-unverified'
    out.reason = provenanceReason + '; purge not invoked'
    out.executionAvailable = false
    log('[huanqi/intervene] provenance-unverified · ' + mappedTargets.length + ' mapped diagnostic targets; purge not invoked')
    return out
  }

  out.targets = verifiedTargets || []
  out.rejected = expanded.rejected
  out.provenance = { status: 'verified', mappedTargets: mappedTargets.length, verifiedTargets: out.targets.length }
  out.executionAvailable = out.targets.length > 0

  const purgeFn = (o && o.purge) || null
  if (typeof purgeFn !== 'function') {
    out.ok = true
    out.stage = 'diagnosed-only'
    out.reason = '**找到污染点，但没有宿主清理通道** —— 不假装修好了。ranges / 目标 seq 已给出，可人工处理'
    log('[huanqi/intervene] 诊断到 ' + out.ranges.length + ' 段污染（' + out.targets.length + ' 条可清），但无宿主，不清理')
    return out
  }
  if (!out.targets.length) {
    out.ok = false
    out.stage = 'clean-failed'
    out.reason = 'LLM 给了 ' + out.ranges.length + ' 段，但展开后一条可清的（' + PURGEABLE_TYPE + '）都没有'
      + (out.rejected.length ? '：' + out.rejected.map((x) => x.why).join('；').slice(0, 300) : '')
    return out
  }

  // 安全边界门控：若当前正处于写工具执行中途，延迟不硬断
  const boundaryCheck = isSafeBrakeBoundary(o && o.boundaryContext, (o && o.stallGuard) || cfg.stallGuard)
  if (!boundaryCheck.safe) {
    out.ok = true
    out.stage = 'brake-deferred'
    out.reason = boundaryCheck.reason
    out.executionAvailable = false
    return out
  }

  // ── ③ 精准修复：逐条（仅在来源已独立校验 + 安全边界通过时可达）
  const results = []
  for (const t of out.targets) {
    try {
      const res = await purgeFn({
        sessionId,
        startSeq: t.hostSeq,
        endSeq: t.hostSeq,
        reason: '换气干预：' + String(t.reason || '多样性收敛').slice(0, 80),
      })
      results.push({
        ok: Boolean(res && res.ok),
        dryRun: Boolean(res && res.dryRun),
        v4Seq: t.v4Seq,
        hostSeq: t.hostSeq,
        receipt: res,
        why: (res && (res.error || res.detail || res.code)) || null,
      })
    } catch (e) {
      results.push({
        ok: false, dryRun: false, v4Seq: t.v4Seq, hostSeq: t.hostSeq,
        why: String((e && e.message) || e).slice(0, 200),
      })
    }
  }

  out.cleaned = results
  const sum = summarizeResults(results)
  out.summaryOfClean = sum

  if (sum.stage === 'diagnosed-only') {
    out.ok = true
    out.stage = 'diagnosed-only'
    out.reason = '这次是 dryRun（' + sum.dryRunCount + ' 条目标只诊断、没有真的清）'
  } else if (sum.stage === 'cleaned') {
    out.ok = true
    out.stage = 'cleaned'
    if (out.truncated > 0) {
      out.reason = '已清 ' + sum.okCount + ' 条，还有 ' + out.truncated + ' 条超出单次上限（maxTargetsPerCall）没动 —— 下一轮再来'
    }
  } else if (sum.stage === 'partial') {
    out.ok = false
    out.stage = 'partial'
    out.reason = '部分成功：' + sum.okCount + '/' + sum.total + ' 条清成，' + sum.failCount + ' 条失败'
      + (sum.failures.length ? '（首条：' + sum.failures[0].why + '）' : '')
  } else {
    out.ok = false
    out.stage = 'clean-failed'
    out.reason = '**清理全部失败** —— 按 cleanup.mjs 的判据，没有宿主回执就不算成功'
      + (sum.failures.length ? '（首条：' + sum.failures[0].why + '）' : '')
  }

  log('[huanqi/intervene] ' + out.stage + ' · ' + sum.okCount + '/' + sum.total + ' 条成功'
    + (out.rejected.length ? ' · ' + out.rejected.length + ' 段区间不可清' : '')
    + (placeholders ? ' · ' + placeholders + ' 帧是已清占位' : ''))
  return out
}
