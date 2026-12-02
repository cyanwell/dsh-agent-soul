import test from 'node:test'
import assert from 'node:assert/strict'
import { EventEmitter } from 'node:events'
import fs from 'node:fs'
import os from 'node:os'
import path from 'node:path'

import {
  HUANQI_S5_BOUNDARY,
  assertPureBrakeAction,
  canonicalToolSignature,
  detectToolLoop,
  periodicTail,
  isSafeBrakeBoundary,
  evaluateStallGuard,
  StallGuard,
  createStallGuard,
  intervene,
} from '../src/agent/huanqi-intervene.mjs'
import {
  DegradationDetector,
  ACTION,
  TIER,
  EVIDENCE,
  S5_BRAKE_BOUNDARY,
  describeBrakeBoundary,
} from '../src/organs/degradation.mjs'
import {
  Autonomy,
  DEFAULT_AUTONOMY,
  HOST_MUTATION_POLICY,
  createHostPatchProposal,
  guardHostMutationAction,
} from '../src/organs/autonomy.mjs'
import { createHostAutonomy } from '../src/organs/autonomy-host.mjs'
import { resolveSessionsRoot, handleHuanqiScan } from '../src/adapters/huanqi-scan.mjs'
import { handleHuanqiAnalyze, HUANQI_ANALYZE_PORT } from '../src/adapters/huanqi-http.mjs'

function makeMockRes () {
  return {
    statusCode: 0,
    headers: {},
    body: '',
    headersSent: false,
    writableEnded: false,
    writeHead (code, headers) {
      this.statusCode = code
      this.headers = headers || {}
      this.headersSent = true
    },
    end (chunk) {
      if (chunk) this.body += String(chunk)
      this.writableEnded = true
    },
    json () {
      return JSON.parse(this.body || '{}')
    },
  }
}

test('StallGuard detects tool_loop on >=3 consecutive identical tool+args without external progress', () => {
  const sigA = canonicalToolSignature({ name: 'read_file', args: { b: 2, a: 1, timestamp: 100 } })
  const sigB = canonicalToolSignature({ name: 'read_file', args: { a: 1, b: 2, timestamp: 999 } })
  assert.equal(sigA, sigB, 'key order and volatile timestamps do not break canonical signature')

  // 2 次不触发
  const two = detectToolLoop([
    { name: 'read_file', args: { path: 'a.txt' }, progressHash: 'same' },
    { name: 'read_file', args: { path: 'a.txt' }, progressHash: 'same' },
  ])
  assert.equal(two.stalled, false)

  // 连续 3 次无进展 -> 触发 tool_loop
  const three = detectToolLoop([
    { name: 'read_file', args: { path: 'a.txt' }, progressHash: 'same' },
    { name: 'read_file', args: { path: 'a.txt' }, progressHash: 'same' },
    { name: 'read_file', args: { path: 'a.txt' }, progressHash: 'same' },
  ])
  assert.equal(three.stalled, true)
  assert.equal(three.kind, 'tool_loop')
  assert.equal(three.count, 3)

  // 有外部状态进展 -> 不误触发
  const withProgress = detectToolLoop([
    { name: 'read_file', args: { path: 'a.txt' }, progressHash: 'h1' },
    { name: 'read_file', args: { path: 'a.txt' }, progressHash: 'h2' },
    { name: 'read_file', args: { path: 'a.txt' }, progressHash: 'h3' },
  ])
  assert.equal(withProgress.stalled, false)

  const withExternalFlag = detectToolLoop([
    { name: 'read_file', args: { path: 'a.txt' } },
    { name: 'read_file', args: { path: 'a.txt' }, externalProgress: true },
    { name: 'read_file', args: { path: 'a.txt' } },
  ])
  assert.equal(withExternalFlag.stalled, false)
})

test('StallGuard periodicTail detects incremental periodic text repetition without false positives', () => {
  // 合法分隔线（单字符周期）不误判
  assert.equal(periodicTail('结果如下：\n' + '-'.repeat(300)).stalled, false)
  assert.equal(periodicTail('标题\n' + '='.repeat(300)).stalled, false)
  // 正常文本不误判
  assert.equal(periodicTail('第一步读取配置，第二步检查依赖，第三步运行测试并输出报告。').stalled, false)

  // 增量周期重复 -> 触发 text_loop
  const guard = createStallGuard({ periodicMinSpan: 60, periodicMinRepeats: 3 })
  let hit = null
  for (let i = 0; i < 15; i++) {
    hit = guard.pushText('好。执行。')
  }
  assert.equal(hit.shouldBrake, true)
  assert.equal(hit.kind, 'text_loop')
  assert.equal(hit.signal.stage, 'S5')
  assert.equal(hit.signal.mutatesMemory, false)
  assert.equal(hit.signal.mutatesPersona, false)
  assert.equal(hit.signal.runsCompaction, false)
})

test('StallGuard safe boundary gate defers brake mid-write-tool and fires at tool_result or turn_boundary', () => {
  assert.equal(isSafeBrakeBoundary({ phase: 'tool_executing', activeTool: 'write_file' }).safe, false)
  assert.equal(isSafeBrakeBoundary({ phase: 'tool_executing', activeTool: 'run_shell' }).safe, false)
  assert.equal(isSafeBrakeBoundary({ phase: 'tool_result', activeTool: 'write_file' }).safe, true)
  assert.equal(isSafeBrakeBoundary({ phase: 'turn_boundary' }).safe, true)

  const g = new StallGuard()
  g.observeToolCall({ name: 'write_file', args: { path: 'out.txt', content: 'x' } })
  g.observeToolResult({ progressHash: 'unchanged' })
  g.observeToolCall({ name: 'write_file', args: { path: 'out.txt', content: 'x' } })
  g.observeToolResult({ progressHash: 'unchanged' })

  // 第 3 次关键写工具正在执行中途：绝不硬断，必须 defer！
  const midWrite = g.observeToolCall({ name: 'write_file', args: { path: 'out.txt', content: 'x' } })
  assert.equal(midWrite.stalled, true)
  assert.equal(midWrite.shouldBrake, false, 'must not hard-break while write tool is in flight')
  assert.equal(midWrite.deferred, true)
  assert.equal(midWrite.deferUntil, 'tool_result')

  // 工具结果返回（仍无进展）-> 在安全边界立即兑现刹车信号
  const afterResult = g.observeToolResult({ progressHash: 'unchanged' })
  assert.equal(afterResult.shouldBrake, true)
  assert.equal(afterResult.deferred, false)
  assert.equal(afterResult.kind, 'tool_loop')
  assert.equal(afterResult.signal.type, 'huanqi/brake')

  // 同步验证 DegradationDetector 在写工具中途也不越界给 BREAK
  const det = new DegradationDetector()
  const degDeferred = det.observe('h1', 'host', {
    contextTokens: 200000,
    contextWindow: 1000000,
    turnId: 't1',
    outputTokens: 100,
    stall: { stalled: true, kind: 'tool_loop', safeBoundary: false, reason: '写工具中途' },
  })
  assert.equal(degDeferred.brakeDeferred, true)
  assert.notEqual(degDeferred.action, ACTION.BREAK)
  assert.equal(degDeferred.reasons.some((r) => r.code === EVIDENCE.STALL_LOOP), true)
  assert.equal(degDeferred.reasons.reduce((s, r) => s + r.weight, 0), degDeferred.score)

  const degSafe = det.observe('h1', 'host', {
    contextTokens: 200000,
    contextWindow: 1000000,
    turnId: 't2',
    outputTokens: 100,
    stall: { stalled: true, kind: 'tool_loop', safeBoundary: true, reason: '安全边界' },
  })
  assert.equal(degSafe.tier, TIER.INTERVENE)
  assert.equal(degSafe.action, ACTION.BREAK)
  assert.deepEqual(describeBrakeBoundary(), S5_BRAKE_BOUNDARY)
})

test('S5 pure-brake boundary forbids writing ECHO/SELF.md/persona or running long-session compaction', async () => {
  assert.equal(HUANQI_S5_BOUNDARY.mutatesMemory, false)
  assert.equal(HUANQI_S5_BOUNDARY.mutatesPersona, false)
  assert.equal(HUANQI_S5_BOUNDARY.runsCompaction, false)
  assert.equal(HUANQI_S5_BOUNDARY.compactionOwner, 'src/organs/compaction.mjs')

  for (const forbidden of ['write_memory', 'echo_write', 'rewrite_self', 'SELF.md', 'edit_persona', 'compact', 'summarize_session']) {
    const gate = assertPureBrakeAction(forbidden)
    assert.equal(gate.allowed, false, forbidden + ' must be rejected by S5 pure-brake boundary')
    assert.equal(gate.code, 'S5_BOUNDARY_VIOLATION')
  }

  const fakeStore = { recent: () => [{ seq: 1, type: 'user', text: 'hi' }] }
  const rejected = await intervene({ sessionId: 's1', store: fakeStore, action: 'rewrite_self', target: 'SELF.md' })
  assert.equal(rejected.ok, false)
  assert.equal(rejected.stage, 's5-boundary-rejected')
  assert.equal(rejected.code, 'S5_BOUNDARY_VIOLATION')
})

test('huanqi-intervene fixes hard short-circuit: StallGuard fires without meta.seq/llm and verified provenance unblocks purge', async () => {
  // 1) 无 meta.seq 且无 LLM 时，不再被早退短路，StallGuard 照常发出刹车信号
  const loopFrames = [
    { seq: 1, type: 'tool_call', name: 'search_files', args: { q: 'foo' } },
    { seq: 2, type: 'tool_result', content: '0 hits' },
    { seq: 3, type: 'tool_call', name: 'search_files', args: { q: 'foo' } },
    { seq: 4, type: 'tool_result', content: '0 hits' },
    { seq: 5, type: 'tool_call', name: 'search_files', args: { q: 'foo' } },
    { seq: 6, type: 'tool_result', content: '0 hits' },
  ]
  const brakeRes = await intervene({
    sessionId: 'native-no-meta',
    store: { recent: () => loopFrames },
    llm: null,
  })
  assert.equal(brakeRes.ok, true)
  assert.equal(brakeRes.stage, 'brake-signaled')
  assert.equal(brakeRes.brake.shouldBrake, true)
  assert.equal(brakeRes.brake.kind, 'tool_loop')

  // 2) 当调用方提供独立 verifyProvenance 且校验通过时，解除硬短路进入真实 purge 路径
  const hostFrames = [
    { seq: 1, type: 'user', text: 'do', meta: { seq: 10 } },
    { seq: 2, type: 'tool_result', text: 'dup output', meta: { seq: 20 } },
    { seq: 3, type: 'tool_result', text: 'dup output', meta: { seq: 30 } },
  ]
  const purged = []
  const verifiedRes = await intervene({
    sessionId: 'sess-verified',
    store: { recent: () => hostFrames },
    llm: {
      ready: () => true,
      chat: async () => JSON.stringify({ polluted: true, ranges: [{ start: 2, end: 3, kind: 'loop', reason: 'dup' }] }),
    },
    verifyProvenance: async ({ targets }) => ({ verified: true, verifiedTargets: targets }),
    purge: async ({ startSeq, endSeq }) => {
      purged.push([startSeq, endSeq])
      return { ok: true, purgedCount: 1 }
    },
  })
  assert.equal(verifiedRes.ok, true)
  assert.equal(verifiedRes.stage, 'cleaned')
  assert.equal(verifiedRes.provenance.status, 'verified')
  assert.deepEqual(purged, [[20, 20], [30, 30]])
})

test('Cross-host safety redline: HOST_MUTATION_POLICY="read-only-proposal" forbids unattended code edits and host restarts', async () => {
  assert.equal(HOST_MUTATION_POLICY, 'read-only-proposal')
  assert.equal(DEFAULT_AUTONOMY.hostMutationPolicy, 'read-only-proposal')
  assert.equal(DEFAULT_AUTONOMY.allowAutonomousHostCodeEdit, false)
  assert.equal(DEFAULT_AUTONOMY.allowAutonomousHostRestart, false)

  // 直接守卫测试：修改外部宿主源码/插件被硬拒
  const editBlocked = guardHostMutationAction({
    action: 'modify-host-plugin',
    host: 'external-dsh',
    targetFiles: ['plugins/bridge/index.js'],
    reason: '尝试自动打补丁',
  })
  assert.equal(editBlocked.allowed, false)
  assert.equal(editBlocked.code, 'HOST_MUTATION_FORBIDDEN')
  assert.equal(editBlocked.requiresHumanApproval, true)
  assert.equal(editBlocked.patchProposal.policy, 'read-only-proposal')
  assert.equal(editBlocked.patchProposal.requiresHumanApproval, true)
  assert.equal(editBlocked.patchProposal.autoApplied, false)
  assert.equal(editBlocked.patchProposal.autoRestarted, false)

  // 无人值守自动重启外部宿主进程被硬拒
  const restartBlocked = guardHostMutationAction({
    action: 'restart-host',
    host: 'external-dsh',
    restartsHost: true,
  })
  assert.equal(restartBlocked.allowed, false)
  assert.equal(restartBlocked.code, 'HOST_MUTATION_FORBIDDEN')
  assert.equal(restartBlocked.patchProposal.requiresHumanApproval, true)
  assert.equal(restartBlocked.patchProposal.autoRestarted, false)

  // Autonomy 实例不允许通过配置打开无人值守宿主代码编辑/重启
  const tmpDir = fs.mkdtempSync(path.join(os.tmpdir(), 'as-autonomy-redline-'))
  try {
    const aut = new Autonomy(null, {
      enabled: true,
      targetSession: 'sess-lead',
      allowAutonomousHostCodeEdit: true,
      allowAutonomousHostRestart: true,
    }, path.join(tmpDir, 'autonomy.json'))
    assert.equal(aut.config.hostMutationPolicy, 'read-only-proposal')
    assert.equal(aut.config.allowAutonomousHostCodeEdit, false)
    assert.equal(aut.config.allowAutonomousHostRestart, false)

    const hostAut = createHostAutonomy({
      autonomy: aut,
      control: {
        canDo: () => [],
        exec: async () => { throw new Error('must never call exec for host mutation') },
      },
    })
    assert.equal(hostAut.hostMutationPolicy, 'read-only-proposal')

    const mutRes = hostAut.requestHostMutation({ action: 'modify-host-source', host: 'dsh', targetFiles: ['index.js'] })
    assert.equal(mutRes.ok, false)
    assert.equal(mutRes.blocked, true)
    assert.equal(mutRes.code, 'HOST_MUTATION_FORBIDDEN')
    assert.equal(mutRes.requiresHumanApproval, true)
    assert.equal(mutRes.patchProposal.requiresHumanApproval, true)

    const proposal = hostAut.proposeHostRepair({ host: 'dsh', anomaly: 'bridge-disconnect', reason: '宿主桥断开' })
    assert.equal(proposal.mode, 'read-only')
    assert.equal(proposal.requiresHumanApproval, true)
    assert.equal(proposal.autoApplied, false)
    assert.equal(proposal.autoRestarted, false)
  } finally {
    fs.rmSync(tmpDir, { recursive: true, force: true })
  }

  // 直接构造提案也强制锁定只读不变量
  const p = createHostPatchProposal({ reason: '异常诊断', riskLevel: 'critical', requiresHumanApproval: false })
  assert.equal(p.requiresHumanApproval, true)
  assert.equal(p.autoApplied, false)
  assert.equal(p.autoRestarted, false)
})

test('huanqi-scan and huanqi-http safely handle null/unconfigured session root and enforce read-only-proposal policy', async () => {
  // 未配置会话根时绝不把 null 传给 fs.existsSync 导致抛错
  const rNull = resolveSessionsRoot({ sessionRoot: null, root: null, dataDir: null, useEnv: false })
  assert.equal(rNull.ok, false)
  assert.equal(rNull.exists, false)
  assert.equal(rNull.root, null)

  const scanRes = makeMockRes()
  const handled = await handleHuanqiScan({ url: '/api/huanqi/scan' }, scanRes, { dataDir: null, sessionRoot: null, useEnv: false, llm: { ready: () => true } })
  assert.equal(handled, true)
  assert.equal(scanRes.statusCode, 503)
  assert.equal(scanRes.json().policy, 'read-only-proposal')
  assert.equal(scanRes.json().readOnly, true)

  // huanqi-scan 拒绝任何宿主变更/重启请求
  const scanMutRes = makeMockRes()
  await handleHuanqiScan({ url: '/api/huanqi/scan' }, scanMutRes, { mutateHost: true, dataDir: null })
  assert.equal(scanMutRes.statusCode, 403)
  assert.equal(scanMutRes.json().code, 'HOST_MUTATION_FORBIDDEN')
  assert.equal(scanMutRes.json().requiresHumanApproval, true)

  // huanqi-http：未配置 dataDir 时不抛 TypeError，且拒绝 restartHost / autoApply
  assert.equal(HUANQI_ANALYZE_PORT.policy, 'read-only-proposal')
  const sendAnalyze = (bodyObj, opts) => new Promise((resolve) => {
    const req = new EventEmitter()
    req.url = '/api/huanqi/analyze'
    req.method = 'POST'
    const res = makeMockRes()
    const origEnd = res.end.bind(res)
    res.end = (chunk) => { origEnd(chunk); resolve(res) }
    handleHuanqiAnalyze(req, res, opts)
    req.emit('data', Buffer.from(JSON.stringify(bodyObj)))
    req.emit('end')
  })

  const nullDirRes = await sendAnalyze({ sessionId: 'sess-1' }, { dataDir: null, llm: { ready: () => true } })
  assert.equal(nullDirRes.statusCode, 404)
  assert.match(nullDirRes.json().error, /未配置 dataDir/)

  const forbiddenHttpRes = await sendAnalyze({ sessionId: 'sess-1', restartHost: true }, { dataDir: null, llm: { ready: () => true } })
  assert.equal(forbiddenHttpRes.statusCode, 403)
  assert.equal(forbiddenHttpRes.json().code, 'HOST_MUTATION_FORBIDDEN')
  assert.equal(forbiddenHttpRes.json().requiresHumanApproval, true)
  assert.equal(forbiddenHttpRes.json().patchProposal.autoRestarted, false)
})
