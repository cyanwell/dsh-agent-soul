import test from 'node:test'
import assert from 'node:assert/strict'
import fs from 'node:fs'
import os from 'node:os'
import path from 'node:path'

import { createBridgeSessionController } from '../src/aurabot/adapter/bridge-session-controller.mjs'
import { createAurabotCtx } from '../src/aurabot/adapter/ctx.mjs'
import { createNativeSessionController, createNativeWorkspaceRegistry } from '../src/aurabot/adapter/native-runtime.mjs'
import { stripThinking, parseReply } from '../src/aurabot/src/chat/reply.js'
import { pickForReply } from '../src/aurabot/src/features/stickers.js'
import { normalize as normalizeAurabotConfig } from '../src/aurabot/src/core/config.js'
import { createHub } from '../src/aurabot/src/chat/hub.js'
import { createReplyReaderViaBridge } from '../src/events/reply.mjs'
import { createEventsIngress } from '../src/events/index.mjs'
import { createEngage } from '../src/events/engage.mjs'
import { SessionStore } from '../src/session/store.mjs'
import { ToolRegistry } from '../src/tools/registry.mjs'
import { AgentLoop } from '../src/agent/loop.mjs'

function makeFakeControl (overrides = {}) {
  const execCalls = []
  const subs = new Map()
  return {
    execCalls,
    whoHas: () => [{ id: 'host-1', host: 'fake-host' }],
    exec: async (hostId, cap, action, args) => {
      execCalls.push({ hostId, cap, action, args })
      if (typeof overrides.exec === 'function') return overrides.exec(hostId, cap, action, args)
      if (cap === 'session' && action === 'attach') {
        return { handleId: 'h-' + args.sessionId, session: { id: args.sessionId } }
      }
      if (cap === 'session' && (action === 'followup' || action === 'steer')) {
        return { delivered: true, sessionId: args.sessionId }
      }
      if (cap === 'events' && action === 'subscribe') {
        return { subscriptionId: 'sub-1', seq: 0, backlog: [] }
      }
      return { ok: true }
    },
    subscribe (topic, fn) {
      if (!subs.has(topic)) subs.set(topic, new Set())
      subs.get(topic).add(fn)
      return () => subs.get(topic)?.delete(fn)
    },
    push (topic, frame) {
      for (const fn of subs.get(topic) || []) fn({ topic, ...frame })
    },
  }
}

test('Patch #1: bridge-session-controller agents.get enforces revalidateMs TTL', async () => {
  const control = makeFakeControl()
  const ctrl = createBridgeSessionController(control, { revalidateMs: 25 })
  await ctrl.attach('s1')
  assert.ok(ctrl.agents.get('s1'), 'fresh handle is returned within revalidateMs')
  assert.ok(ctrl.agents.get('session-s1'), 'session- prefix resolves within revalidateMs')

  await new Promise((r) => setTimeout(r, 40))
  assert.equal(ctrl.agents.get('s1'), undefined, 'expired handle must not be returned after revalidateMs')
  assert.equal(ctrl.agents.get('session-s1'), undefined)
})

test('Patch #2: retainOnly keeps live handles and clears all handles when liveSessionIds is empty []', async () => {
  const control = makeFakeControl()
  const ctrl = createBridgeSessionController(control, { revalidateMs: 60000 })
  await ctrl.attach('s1')
  await ctrl.attach('s2')
  await ctrl.attach('s3')
  assert.equal(ctrl.agents.roots().length, 3)

  const removedPartial = ctrl.retainOnly(['s2'])
  assert.equal(removedPartial, 2)
  assert.deepEqual(ctrl.agents.roots(), ['s2'])

  // 关键边界：合法空数组 []（宿主刚重启无活 agent）必须清空全部缓存，不能跳过！
  const removedAll = ctrl.retainOnly([])
  assert.equal(removedAll, 1)
  assert.deepEqual(ctrl.agents.roots(), [])
  assert.equal(ctrl.agents.get('s2'), undefined)
})

test('Patch #3 & #4: ctx.mjs wires onHostState from bridge-events into sessionController.retainOnly', async () => {
  const control = makeFakeControl()
  const ctrl = createBridgeSessionController(control, { revalidateMs: 60000 })
  await ctrl.attach('alive-1')
  await ctrl.attach('dead-2')

  const hostStates = []
  const ab = createAurabotCtx({
    onebotConnect: false,
    control,
    eventRetryMs: 0,
    log: () => {},
    eventLog: () => {},
    onRevoked: (info) => ctrl.revoke(info),
    onHostState: (data) => {
      hostStates.push(data)
      if (data && Array.isArray(data.agents)) {
        const live = data.agents.map((a) => String((a && a.sessionId) || '')).filter(Boolean)
        ctrl.retainOnly(live)
      }
    },
  })

  try {
    await ab.events.start()
    control.push('host/state', { sub: 'sub-1', seq: 1, data: { agents: [{ sessionId: 'alive-1' }] } })
    await ab.events.drain()
    assert.equal(hostStates.length, 1)
    assert.deepEqual(ctrl.agents.roots(), ['alive-1'])

    // 宿主刚重启推空列表 agents: [] -> 必须清空全部缓存
    control.push('host/state', { sub: 'sub-1', seq: 2, data: { agents: [] } })
    await ab.events.drain()
    assert.deepEqual(ctrl.agents.roots(), [])
  } finally {
    ab.ctx.dispose()
  }
})

test('Patch #5: hub sticker collection defaults to collectFrom="owner" and respects explicit override', async () => {
  const tmpDir = fs.mkdtempSync(path.join(os.tmpdir(), 'as-patch5-'))
  const prevDir = process.env.AURABOT_DATA_DIR
  process.env.AURABOT_DATA_DIR = tmpDir
  try {
    const defaults = normalizeAurabotConfig({})
    assert.equal(defaults.stickers.collectFrom, 'owner')
    assert.equal(defaults.stickers.randomFallback, false)

    const collected = []
    const quietLog = new Proxy({}, { get: () => () => {} })
    const makeCfg = (collectFrom) => ({
      enabled: false, // 不触发下游回复，仅测试入站采集门槛
      dryRun: true,
      ownerQQ: '10000001',
      botQQ: '10000002',
      ownerName: '主人',
      allow: { private: [], groups: ['90000001'] },
      workspaceDir: path.join(tmpDir, 'ws'),
      merge: { enabled: false, waitSec: 1, maxSec: 2, groupWaitSec: 1, groupMaxSec: 2 },
      voice: { enabled: false, asr: false, autoChance: 0, autoMaxChars: 60 },
      stickers: {
        enabled: true, faces: false, collect: true, fromGroups: true, fromPrivate: true,
        ...(collectFrom !== undefined ? { collectFrom } : {}),
      },
      titleFilter: { enabled: false, groups: [], title: '' },
      model: {},
      group: {},
      files: { enabled: false, dirs: [] },
    })

    let currentCfg = makeCfg(undefined) // 未显式配置时默认只收主人
    const hub = createHub({
      dsh: { agents: { get: () => null }, get: () => null },
      getConfig: () => currentCfg,
      log: quietLog,
      onebot: { call: async () => ({}) },
      stickers: {
        collect: async (seg, chatId) => { collected.push({ seg, chatId }); return { ok: true } },
        match: () => null,
        pickForReply: () => null,
        segmentFor: () => null,
      },
      tts: { speak: async () => { throw new Error('unused') } },
      buildTools: () => [],
    })

    const stickerSeg = { type: 'image', data: { file: 'x.gif', sub_type: 1, summary: '[动画表情]' } }
    // 群友发的表情：默认不收
    await hub.onMessage({
      post_type: 'message', message_type: 'group', group_id: 90000001,
      self_id: 10000002, user_id: 20000009, message_id: 1,
      sender: { nickname: '群友' },
      message: [stickerSeg],
    })
    assert.equal(collected.length, 0, 'group member sticker must not be collected under default collectFrom=owner')

    // 主人发的表情：正常收集
    await hub.onMessage({
      post_type: 'message', message_type: 'group', group_id: 90000001,
      self_id: 10000002, user_id: 10000001, message_id: 2,
      sender: { nickname: '主人' },
      message: [stickerSeg],
    })
    assert.equal(collected.length, 1, 'owner sticker should be collected')

    // 显式配置 collectFrom='all' 时允许白名单群友收集
    currentCfg = makeCfg('all')
    await hub.onMessage({
      post_type: 'message', message_type: 'group', group_id: 90000001,
      self_id: 10000002, user_id: 20000009, message_id: 3,
      sender: { nickname: '群友' },
      message: [stickerSeg],
    })
    assert.equal(collected.length, 2, 'explicit collectFrom=all allows whitelisted group stickers')
    hub.disposeRecentMedia()
  } finally {
    if (prevDir === undefined) delete process.env.AURABOT_DATA_DIR
    else process.env.AURABOT_DATA_DIR = prevDir
    fs.rmSync(tmpDir, { recursive: true, force: true })
  }
})

test('Patch #6: pickForReply returns null on miss by default and supports randomFallback=true', () => {
  const items = [{ file: 'cat.gif', name: '小猫', tags: ['猫'] }]
  assert.equal(pickForReply(items, '今天天气不错，什么都没提'), null, 'no random sticker when randomFallback is false/default')
  assert.equal(pickForReply(items, '这只猫真可爱')?.file, 'cat.gif', 'keyword match still works')
  assert.equal(
    pickForReply(items, '今天天气不错', { randomFallback: true, rand: () => 0 })?.file,
    'cat.gif',
    'explicit randomFallback=true restores random fallback',
  )
})

test('Patch #7: stripThinking strips all 5 tag types (paired/open/close), filters machine summaries, and protects code blocks & Chinese text', () => {
  // 5 类标签成对
  assert.equal(stripThinking('<thinking>内部推理</thinking>正文'), '正文')
  assert.equal(stripThinking('<思考>先想想</思考>答复'), '答复')
  assert.equal(stripThinking('<reasoning>step1\nstep2</reasoning>完成'), '完成')
  assert.equal(stripThinking('<analysis>分析</analysis><summary>摘要</summary>面团喂了一轮'), '面团喂了一轮')

  // 只有闭合标签（开标签被截断）
  assert.equal(stripThinking('推理推理 </thinking> 正文'), '正文')
  assert.equal(stripThinking('压缩分析内容</analysis>真实回复'), '真实回复')

  // 只有开标签（没写完）
  assert.equal(stripThinking('<thinking>没写完 正文'), '')
  assert.equal(stripThinking('前面正常<reasoning>后面写一半'), '前面正常')

  // 正常中文正文不误伤
  assert.equal(stripThinking('我在思考你说的话'), '我在思考你说的话')
  assert.equal(stripThinking('我分析了一下，这事不急'), '我分析了一下，这事不急')
  assert.equal(stripThinking('我刚在游戏里到了 checkpoint'), '我刚在游戏里到了 checkpoint')

  // 保护 Markdown 代码块内原样内容
  const withCode = '给你示例：\n```xml\n<thinking>保留示例</thinking>\n```\n看懂了吗'
  assert.equal(stripThinking(withCode), withCode)
  const parsedCode = parseReply(withCode)
  assert.equal(parsedCode.silent, false)
  assert.ok(parsedCode.items.some((it) => it.value.includes('<thinking>保留示例</thinking>')))

  // 纯推理静默；||| 分条路径也过 pushText 的 stripThinking
  assert.equal(parseReply('<thinking>只有推理</thinking>').silent, true)
  const split = parseReply('第一句|||<thinking>偷塞的思考</thinking>第二句')
  assert.equal(split.silent, false)
  assert.deepEqual(split.items.map((x) => x.value), ['第一句', '第二句'])

  // 过滤 compacted-summary / checkpoint 机器摘要
  assert.equal(stripThinking('<compacted-summary>历史对话压缩...</compacted-summary>'), '')
  assert.equal(parseReply('<compacted-summary>内部摘要</compacted-summary>').silent, true)
  assert.equal(
    parseReply('This session is being continued from a previous conversation that ran out of context.\nSummary: ...').silent,
    true,
  )
  assert.equal(parseReply('[checkpoint]\nPrevious state: done').silent, true)
})

test('Patch #8: promptContexts are scoped by sessionId across ctx, bridge controller, and native controller', async () => {
  // 1) ctx.mjs + bridge-session-controller.mjs
  const control = makeFakeControl()
  let abApi = null
  const bsc = createBridgeSessionController(control, {
    registerPromptContext: (spec) => abApi.registerPromptContext(spec),
    renderContext: (sessionId) => abApi.renderPromptContexts(sessionId),
  })
  const ab = createAurabotCtx({ onebotConnect: false, log: () => {} })
  abApi = ab

  ab.registerPromptContext({ name: 'global-note', order: 100, text: () => '【全局规则】所有人可见' })
  const gAttach = await bsc.attach('group-sess')
  const pAttach = await bsc.attach('private-sess')
  gAttach.agent.ctx.systemPrompt.context({ name: 'aurabot-context', order: 905, sessionId: 'group-sess', text: () => '【群规】你在这个群只是普通成员' })
  pAttach.agent.ctx.systemPrompt.context({ name: 'aurabot-context', order: 905, sessionId: 'private-sess', text: () => '【私聊】这是主人私聊' })

  assert.match(ab.renderPromptContexts('group-sess'), /全局规则/)
  assert.match(ab.renderPromptContexts('group-sess'), /群规/)
  assert.doesNotMatch(ab.renderPromptContexts('group-sess'), /主人私聊/)

  assert.match(ab.renderPromptContexts('private-sess'), /全局规则/)
  assert.match(ab.renderPromptContexts('private-sess'), /主人私聊/)
  assert.doesNotMatch(ab.renderPromptContexts('private-sess'), /群规/)

  await pAttach.agent.followup({ content: [{ type: 'text', text: '嗨' }] })
  const followupCall = control.execCalls.find((c) => c.action === 'followup')
  assert.ok(followupCall)
  const prefixText = followupCall.args.content[0].text
  assert.match(prefixText, /全局规则/)
  assert.match(prefixText, /主人私聊/)
  assert.doesNotMatch(prefixText, /群规/, 'group rules must never leak into private chat')
  ab.ctx.dispose()

  // 2) native-runtime.mjs 同样隔离
  const tmpDir = fs.mkdtempSync(path.join(os.tmpdir(), 'as-patch8-native-'))
  try {
    const store = new SessionStore(tmpDir)
    const tools = new ToolRegistry()
    const seenSystems = []
    const seenTails = []
    const fakeLlm = {
      ready: () => true,
      chatRetry: async (messages, _specs, _onDelta, _tries, callOpts) => {
        seenSystems.push(messages[0].content)
        seenTails.push(String((callOpts && callOpts.runtimeTail && callOpts.runtimeTail.text) || ''))
        return { text: '好的', reasoning: '', toolCalls: [] }
      },
    }
    const loop = new AgentLoop({
      store,
      llm: fakeLlm,
      tools,
      config: { context: { maxFrames: 20, maxTokens: 32000, keepTailFrames: 4, windowTokens: 64000 }, huanqi: { processGuard: false }, persona: { files: [] } },
    })
    const wsReg = createNativeWorkspaceRegistry({ dataDir: tmpDir })
    const ws = await wsReg.create(path.join(tmpDir, 'qq'), 'QQ')
    const nativeAb = createAurabotCtx({ onebotConnect: false, log: () => {} })
    nativeAb.registerPromptContext({ name: 'global-native', order: 100, text: () => '【原生全局】' })
    nativeAb.registerPromptContext({ name: 'only-s1', order: 200, sessionId: 'other-session', text: () => '【仅限其他会话】' })

    const nCtrl = createNativeSessionController({
      store,
      loop,
      baseTools: tools,
      workspaceRegistry: wsReg,
      renderContext: (sid) => nativeAb.renderPromptContexts(sid),
    })
    const sA = await nCtrl.create({ workspaceId: ws.id })
    const sB = await nCtrl.create({ workspaceId: ws.id })
    const { agent: agentA } = await nCtrl.resolveAgent(sA.sessionId)
    const { agent: agentB } = await nCtrl.resolveAgent(sB.sessionId)
    agentA.ctx.systemPrompt.context({ name: 'aurabot-context', order: 905, sessionId: sA.sessionId, text: () => '【A群规则】' })
    agentB.ctx.systemPrompt.context({ name: 'aurabot-context', order: 905, sessionId: sB.sessionId, text: () => '【B私聊上下文】' })

    await agentB.followup({ content: [{ type: 'text', text: '你好' }] })
    // Harness 包尾：这些上下文每轮现算（text 是函数），进 B 这次请求的包尾而不是 system；
    // 断言意图不变 —— 隔离照旧：B 只看到全局 + 自己的，看不到 A 的和别的会话的（包尾、system 两处都不能有）。
    assert.match(seenTails[0], /原生全局/)
    assert.match(seenTails[0], /B私聊上下文/)
    for (const seen of [seenTails[0], seenSystems[0]]) {
      assert.doesNotMatch(seen, /A群规则/)
      assert.doesNotMatch(seen, /仅限其他会话/)
    }
    assert.doesNotMatch(seenSystems[0], /原生全局|B私聊上下文/, '每轮现算的上下文不进 system（会打穿前缀缓存）')
    nativeAb.ctx.dispose()
  } finally {
    fs.rmSync(tmpDir, { recursive: true, force: true })
  }
})

test('Patch #9: events/index.mjs passes tailFrames (default 1000, configurable & legacy compatible) to createReplyReaderViaBridge', async () => {
  // Standalone createReplyReaderViaBridge preserves 8000 default and supports tailFrames & legacy maxFrames
  const control = makeFakeControl()
  assert.equal(createReplyReaderViaBridge({ control }).view().tailFrames, 8000)
  assert.equal(createReplyReaderViaBridge({ control, tailFrames: 600 }).view().tailFrames, 600)
  assert.equal(createReplyReaderViaBridge({ control, maxFrames: 750 }).view().tailFrames, 750)

  // events/index.mjs passes tailFrames default 1000 and honors config.events.reply.tailFrames
  const tmpDir1 = fs.mkdtempSync(path.join(os.tmpdir(), 'as-patch9-def-'))
  const tmpDir2 = fs.mkdtempSync(path.join(os.tmpdir(), 'as-patch9-cfg-'))
  try {
    const fakeOutbox = { send: async () => ({ ok: true }) }
    const ingDefault = createEventsIngress({
      config: {
        quiet: true,
        dataDir: tmpDir1,
        integrations: { useBridgeSessions: true },
        events: {
          ingress: { mode: 'bridge-events', bridge: { eventsPath: path.join(tmpDir1, 'b.jsonl') } },
          reply: {},
        },
      },
      control,
      outbox: fakeOutbox,
    })
    ingDefault.start()
    assert.equal(ingDefault.status().reply.reader.tailFrames, 1000, 'default tailFrames in events/index.mjs should be 1000')
    ingDefault.stop('test')

    const ingConfigured = createEventsIngress({
      config: {
        quiet: true,
        dataDir: tmpDir2,
        integrations: { useBridgeSessions: true },
        events: {
          ingress: { mode: 'bridge-events', bridge: { eventsPath: path.join(tmpDir2, 'b.jsonl') } },
          reply: { tailFrames: 800 },
        },
      },
      control,
      outbox: fakeOutbox,
    })
    ingConfigured.start()
    assert.equal(ingConfigured.status().reply.reader.tailFrames, 800, 'explicit config.events.reply.tailFrames must propagate')
    ingConfigured.stop('test')
  } finally {
    fs.rmSync(tmpDir1, { recursive: true, force: true })
    fs.rmSync(tmpDir2, { recursive: true, force: true })
  }
})

test('Engage fix: clear() purges all timestamp tracking Maps (interjects, replies, engagedUntil, pokers, speakers)', () => {
  let t = 10_000
  const eng = createEngage({ now: () => t })
  eng.noteReply('90000001')
  t += 1000
  eng.noteInterject('90000001')
  eng.noteReply('90000002')
  eng.joinTopic('90000001')
  eng.notePoker('90000001', '123456')
  eng.noteSpeaker('90000002', '654321')

  assert.equal(eng.stateOf('90000001').botReplyTimes.length, 2)
  assert.equal(eng.stateOf('90000001').interjectTimes.length, 1)
  assert.ok(eng.stateOf('90000001').engagedUntil > 0)
  assert.equal(eng.pokeTarget('90000001'), '123456')
  assert.equal(eng.pokeTarget('90000002'), '654321')

  eng.clear()

  assert.deepEqual(eng.stateOf('90000001').botReplyTimes, [])
  assert.deepEqual(eng.stateOf('90000001').interjectTimes, [])
  assert.equal(eng.stateOf('90000001').engagedUntil, 0)
  assert.deepEqual(eng.stateOf('90000002').botReplyTimes, [])
  assert.equal(eng.pokeTarget('90000001'), '')
  assert.equal(eng.pokeTarget('90000002'), '')
  assert.equal(eng.view().engagedGroups, 0)
  assert.equal(eng.view().pokers, 0)
  assert.equal(eng.view().speakers, 0)
})
