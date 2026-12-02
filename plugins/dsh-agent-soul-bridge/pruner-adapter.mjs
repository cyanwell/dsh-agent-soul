/**
 * pruner-adapter.mjs —— 「定点清理」在桥这一侧的**薄适配**（2026-11-11）
 * ==================================================================
 *
 * 它只做四件事，**不写任何 surface 逻辑**：
 *   ① 解析请求（复用 index.js 的 describePrunerRequest —— 纯函数，已经测过）
 *   ② 找到目标会话的活 Agent（agents.get(sessionId)，显式 id，不兜底）
 *   ③ 找到**真正干活的 pruner 实例**（三条通道，见 resolvePruner）
 *   ④ 调它的 applyDrops(...)，把回执翻译成 v4 认得的那几个字段
 *
 * ★ 三条通道为什么都要试：
 *   a) module-registry —— 桥 import 'dsh-soul-pruner'，同一份模块实例里有个活实例表。
 *      这是**最硬**的一条：不依赖任何 realm 语义。但它只在「桥解析到的绝对路径 =
 *      宿主加载的那一份」时成立；解析到另一份副本时表是空的（那就如实失败，不造假）。
 *   b) ctx.get('toolResultPruner') —— 桥挂在 profile 根层，pruner 注册在 preset 的
 *      agent ctx 上。根层 ctx **拿不到子 ctx 的服务**（Cordis 的可见性是向父不向子）。
 *      留着它是因为「万一」—— 命令结果为空就继续往下试，不报错。
 *   c) agent.ctx / agent.session.ctx —— 这两个是**子 ctx**，按 Cordis 语义看得见父层服务。
 *      这是 EVALUATION.md §四 里那个「未验」的前提；本文件把它变成**运行时尝试**，
 *      而不是靠猜。
 *
 * ★ 拿不到实例 → 抛错（stage='no-pruner'），**绝不**自己拼 compaction/prune +
 *   surfaceOp.replace 顶上（那是把 pruner 的策略抄一份到桥里：门牌、影子定价、
 *   replay 语义全要跟着漂）。
 */

import { pathToFileURL } from 'node:url'

export const PRUNER_CAP = 'pruner'
export const PRUNER_ACTION = 'targeted-cleanup'

let _mod = null
let _modTried = false

/** 默认的模块加载器：失败就记 null（不抛到 exec 链路上，让它变成一条可读的 stage）。 */
async function defaultLoadModule () {
  if (_modTried) return _mod
  _modTried = true
  try {
    _mod = await import('dsh-soul-pruner')
  } catch (e) {
    _mod = null
    defaultLoadModule.lastError = String((e && e.message) || e)
  }
  return _mod
}

function getService (ctx, name) {
  try {
    if (!ctx || typeof ctx.get !== 'function') return undefined
    return ctx.get(name)
  } catch { return undefined }
}

/**
 * 找 pruner 实例。返回 { pruner, how, tried }；找不到时 pruner 为 null 且 tried 里写着每条为什么。
 */
export async function resolvePruner (ctx, sessionId, deps = {}) {
  const load = typeof deps.loadPrunerModule === 'function' ? deps.loadPrunerModule : defaultLoadModule
  const tried = []

  // a) 模块级活实例表
  let mod = null
  try { mod = await load() } catch (e) { mod = null; tried.push({ how: 'module-registry', got: false, why: 'load threw: ' + String((e && e.message) || e) }) }
  if (mod && typeof mod.getLivePruner === 'function') {
    let p = null
    try { p = mod.getLivePruner(sessionId) } catch { p = null }
    const ok = !!(p && typeof p.applyDrops === 'function')
    tried.push({ how: 'module-registry', got: ok, live: typeof mod.livePrunerCount === 'function' ? mod.livePrunerCount() : null })
    if (ok) return { pruner: p, how: 'module-registry', tried }
  } else {
    tried.push({ how: 'module-registry', got: false, why: 'import 不到 dsh-soul-pruner（或那份副本没有 getLivePruner）' })
  }

  // b) 根 ctx（大概率是 undefined —— 留着是为了「万一」）
  const direct = getService(ctx, 'toolResultPruner')
  const directOk = !!(direct && typeof direct.applyDrops === 'function')
  tried.push({ how: 'ctx.toolResultPruner', got: directOk, present: direct !== undefined })
  if (directOk) return { pruner: direct, how: 'ctx.toolResultPruner', tried }

  // c) 活 Agent 的子 ctx（Cordis 语义上看得见父层服务）
  const agents = getService(ctx, 'agents')
  let agent = null
  if (agents && typeof agents.get === 'function') {
    try { agent = agents.get(sessionId) || null } catch { agent = null }
  }
  const cands = [
    ['agent.ctx', agent && agent.ctx],
    ['agent.session.ctx', agent && agent.session && agent.session.ctx],
  ]
  for (const [how, c] of cands) {
    const svc = getService(c, 'toolResultPruner')
    const ok = !!(svc && typeof svc.applyDrops === 'function')
    tried.push({ how, got: ok, present: svc !== undefined })
    if (ok) return { pruner: svc, how, tried }
  }
  return { pruner: null, how: null, tried }
}

function stageError (stage, msg) {
  const e = new Error(msg)
  e.stage = stage
  return e
}

/**
 * 执行一次定点清理。成功返回 v4 回执（data 段），失败抛带 stage 的 Error。
 *
 * @param {object} o
 * @param {object} o.ctx            桥的 ctx
 * @param {object} [o.agents]       agents 服务（不给就从 ctx 取）
 * @param {object} o.args           v4 的 exec.args
 * @param {Function} o.describe     index.js 的 describePrunerRequest（纯函数）
 * @param {object} [o.deps]         { loadPrunerModule } —— 只给测试注入用
 * @returns {Promise<object>}       { targetSession, opId, startSeq, endSeq, framesAffected, at, ... }
 */
export async function runTargetedCleanup (o = {}) {
  const describe = o.describe
  if (typeof describe !== 'function') throw stageError('bad-request', 'adapter 需要 describePrunerRequest')
  const d = describe(o.args)
  if (!d.ok) throw stageError('bad-request', '请求不合法：' + d.problems.join('；'))
  const sid = d.echo.sessionId
  const startSeq = d.echo.startSeq
  const endSeq = d.echo.endSeq
  const opId = d.echo.opId
  const reason = String((o.args && o.args.reason) || '').slice(0, 200)

  const A = o.agents || getService(o.ctx, 'agents')
  if (!A || typeof A.get !== 'function') throw stageError('no-agents', '拿不到 agents 服务（ctx.get(\'agents\') 是空的）')
  let agent = null
  try { agent = A.get(sid) || null } catch { agent = null }
  if (!agent) throw stageError('no-target', '目标会话 ' + sid + ' 不在活的 agent 里（本桥不替你换一个）')
  const session = agent.session
  if (!session || typeof session.eventAt !== 'function') throw stageError('no-session', '目标 agent 没有可用的 session')
  if (String(session.id || '') !== String(sid)) {
    throw stageError('target-mismatch', 'agents.get(' + sid + ') 给出的 session.id 是 ' + String(session.id) + ' —— 不认')
  }

  const { pruner, how, tried } = await resolvePruner(o.ctx, sid, o.deps || {})
  if (!pruner) {
    throw stageError('no-pruner', '够不到真正干活的 pruner：' + JSON.stringify(tried)
      + ' —— 本桥不自己拼 surface 改写（那把 pruner 的策略抄了一份到桥里）')
  }

  // ★★★ 2026-11-21：**dryRun 必须转发**。
  //   上一版这里只传了五个字段，dryRun 被吃掉 —— 调用方写 dryRun:true 以为「只解析」，
  //   实际是**真的动了刀**。pruner 侧（applyDrops:1067）明确有 dryRun 分支，
  //   是适配器把它拦在门外。这种「参数被静默吞掉」比报错坏得多：它看起来成功了。
  // ★★★ 2026-11-21：**先自己量一遍区间，再交给 pruner**。
  //   起因：线上连续三次 framesAffected=0 / noMatch=true，pruner 的 resolved 又说
  //   inRange>0 —— 于是「有节点在区间里，但一个都不合格」。而回执**不说每个 seq 为什么不合格**，
  //   我跑了三轮才看清。这一层用**同一份 contract**（pruner 的 context-contract.mjs）
  //   给每个 seq 标一个原因码，写进回执的 diagnosis —— 不替 pruner 决策，只把它看到的翻译出来。
  let diagnosis = null
  try {
    // ★ 2026-12-02 复核修：隐私清理把作者本机的 pruner 路径换成了字面量 'file:///<DshTools>/…'，导入永远失败、
    //   诊断恒为空。改为显式配置：环境变量 AGENT_SOUL_PRUNER_CONTRACT 指向 pruner 的 context-contract.mjs；
    //   没配就跳过诊断（与导入失败时的行为一样，只是不再假装去找一个不存在的路径）。
    const contractPath = String(process.env.AGENT_SOUL_PRUNER_CONTRACT || '').trim()
    if (!contractPath) throw new Error('AGENT_SOUL_PRUNER_CONTRACT 没配：跳过区间诊断')
    const contract = await import(pathToFileURL(contractPath).href)
    // ★★ 关键：pruner 是从 `session.surface.nodes` 判「在不在区间」，**不是**从 eventAt。
    //   而 eventAt(seq) 对**已被移出 surface** 的 seq 照样能返回事件（事件还在库里）。
    //   所以只看 eventAt 会把「这个 seq 早就不在 surface 上了」误报成「形状合格」——
    //   那正是我第一次诊断时被误导的地方。这里必须两边都查。
    let surfaceNodes = null
    try { surfaceNodes = new Set([...session.surface.nodes].map(Number)) } catch { surfaceNodes = null }
    const seen = []
    for (let s = startSeq; s <= endSeq; s += 1) {
      const onSurface = surfaceNodes ? surfaceNodes.has(s) : null
      let ev
      try { ev = session.eventAt(s) } catch { ev = undefined }
      if (ev === undefined || ev === null) { seen.push({ seq: s, onSurface, why: 'no-event' }); continue }
      if (onSurface === false) {
        // 有事件、但不在 surface 上 —— pruner 根本看不见它，不会剪
        seen.push({ seq: s, onSurface, type: typeof ev.type === 'string' ? ev.type : null, why: 'not-on-surface' })
        continue
      }
      const type = typeof ev.type === 'string' ? ev.type : null
      if (type !== 'tool/result') { seen.push({ seq: s, onSurface, type, why: 'not-tool-result' }); continue }
      let c = null
      try { c = contract.canonicalEventText(ev) } catch { c = null }
      seen.push({
        seq: s,
        onSurface,
        type,
        callId: (contract.callIdOf ? (contract.callIdOf(ev) || null) : null),
        // ★★ 2026-11-21（第七处同形）：**这里把 event 对象传给了只收字符串的函数。**
        //   `hasPruneMarker(text)` 的第一行是 `if (typeof text !== 'string') return false`
        //   → 传 event 进去**恒 false** → diagnosis 永远说「这条没剪过」，
        //   而 pruner 自己说 already-pruned —— **两个判据互相打架**。
        //   2026-11-21 实测：seq 84649 的 diagnosis.hasMarker=false，
        //   而同一次调用的 skipped 说 "already-pruned"。**这就是矛盾的现场。**
        //   ★ 判据：**同一个谓词在两个地方各写一遍，参数类型一定会有人传错。**
        hasMarker: contract.hasPruneMarker
          ? contract.hasPruneMarker(contract.canonicalEventText ? (contract.canonicalEventText(ev).text || '') : '') === true
          : null,
        supported: c ? c.supported === true : null,
        mixed: c ? c.mixed === true : null,
        chars: c && Number.isInteger(c.chars) ? c.chars : null,
        why: c ? (c.supported ? (c.mixed ? 'mixed-frame' : 'ok') : 'unsupported-shape') : 'canonical-threw',
      })
    }
    diagnosis = { range: [startSeq, endSeq], surfaceSize: surfaceNodes ? surfaceNodes.size : null, nodes: seen }
  } catch { diagnosis = null }

  const out = pruner.applyDrops({
    session, targetSession: sid, startSeq, endSeq, opId, reason,
    ...(o.args && o.args.dryRun === true ? { dryRun: true } : {}),
  })
  if (!out || out.ok !== true) {
    const code = out && out.code ? String(out.code) : 'apply-failed'
    const why = out && out.reason ? String(out.reason) : 'applyDrops 没有返回 ok:true'
    throw stageError(code, '宿主侧 applyDrops 失败（' + code + '）：' + why)
  }

  // ★ 只翻译 v4 认得的字段，并且**原样**：targetSession / opId / startSeq / endSeq 不重算
  const data = {
    targetSession: out.targetSession,
    opId: out.opId,
    startSeq: out.startSeq,
    endSeq: out.endSeq,
    framesAffected: out.framesAffected,
    at: out.at,
    pointer: out.pointer,
    coverage: out.coverage,
    charsRemoved: out.charsRemoved,
    noMatch: out.noMatch === true,
    replayed: out.replayed === true,
    how,
    ...(out.dryRun === true ? { dryRun: true, wouldAffect: out.wouldAffect } : {}),
  }
  // ★ 量不出就不给这个键 —— 不补 0（0 与「没量」在 v4 的界面上必须能分开）
  if (Number.isInteger(out.bytesAffected) && out.bytesAffected >= 0) data.bytesAffected = out.bytesAffected

  // ★★★ 2026-11-21：**把诊断字段也透出去**。
  //   上一版只翻白名单那 11 个字段，于是 pruner 明明在回执里给了
  //   resolved:{surfaceSize, inRange, candidates} / pairs / skipped / reason，
  //   全被丢在这里 —— 结果 framesAffected=0 时，调用方**分不出**这三种情况：
  //     ① 区间里真的没有 tool/result（noMatch，正常）
  //     ② 那些 seq 根本不在 surface 上（挑错了 seq）
  //     ③ surface 读不出来 / 配对被 strict 跳过
  //   ★ 这和 hub.snapshot 白名单漏字段是**同一个形状**：白名单本身没问题，
  //     问题在于「0 必须能自证原因」。所以诊断字段一律原样带上，不做裁剪。
  if (out.reason !== undefined) data.reason = out.reason
  if (out.resolved && typeof out.resolved === 'object') data.resolved = out.resolved
  if (Array.isArray(out.skipped)) data.skipped = out.skipped
  if (Array.isArray(out.pairs)) data.pairs = out.pairs
  if (Number.isInteger(out.splitPairs)) data.splitPairs = out.splitPairs
  if (Array.isArray(out.entries)) data.entries = out.entries
  if (diagnosis) data.diagnosis = diagnosis
  return data
}

