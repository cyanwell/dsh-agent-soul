import test from 'node:test'
import assert from 'node:assert/strict'
import fs from 'node:fs'
import os from 'node:os'
import path from 'node:path'
import { fileURLToPath } from 'node:url'

import {
  mountAurabot,
  disposeHalfMounted,
  formatAurabotStatus,
  AURABOT_STATUS_MESSAGES,
  handleAurabotApi,
  handleAurabotStatic,
  AURABOT_API_PREFIX,
} from '../src/aurabot/adapter/mount.mjs'
import { createAurabotCtx } from '../src/aurabot/adapter/ctx.mjs'
import { createWakeDeliverer } from '../src/events/deliver.mjs'
import { createEventsIngress } from '../src/events/index.mjs'

const ROOT = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..')
const mountSrc = () => fs.readFileSync(path.join(ROOT, 'src/aurabot/adapter/mount.mjs'), 'utf8')

test('mount.mjs keeps Aurabot as a full built-in capability without addon split or memory-mode hints', () => {
  const src = mountSrc()
  assert.equal(typeof mountAurabot, 'function')
  assert.equal(typeof disposeHalfMounted, 'function')
  assert.equal(typeof handleAurabotApi, 'function')
  assert.equal(typeof handleAurabotStatic, 'function')
  assert.equal(typeof AURABOT_API_PREFIX, 'string')
  assert.doesNotMatch(src, /扩展包|not-installed|memory-mode|mode\s*===\s*'memory'|\baddon\b/i)

  for (const state of ['mounted', 'loading', 'disabled', 'managed', 'failed']) {
    const info = formatAurabotStatus({ state, error: state === 'failed' ? 'boom' : '' })
    assert.equal(info.builtin, true)
    assert.equal(info.state, state)
    assert.equal(info.ready, state === 'mounted')
    assert.equal(info.reason, AURABOT_STATUS_MESSAGES[state])
    assert.doesNotMatch(info.reason, /扩展包|精简模式|memory/)
  }
  const failed = formatAurabotStatus({ state: 'failed', error: 'host apply crashed' })
  assert.equal(failed.error, 'host apply crashed')
})

test('mount.mjs passes outbox only through selectAurabotOutbox (never raw outbox)', () => {
  const m = mountSrc()
  assert.match(m, /const resolveOutbox = \(\) => selectAurabotOutbox\(resolveEgressMode\(\), typeof getOutbox === 'function' \? getOutbox\(\) : outbox\);/)
  const getters = m.match(/get outbox\(\) \{ return resolveOutbox\(\); \}/g) || []
  assert.equal(getters.length, 2, 'bridge 与 native 两种 runtime 均必须经 resolveOutbox 动态获取受控出站口')
  assert.doesNotMatch(m, /^\s*outbox,\s*$/m, 'mount.mjs services 不允许直接暴露裸 outbox')
})

test('disposeHalfMounted really disposes timers, effects, events and sessionController on failure', async () => {
  const ab = createAurabotCtx({ onebotConnect: false, log: () => {}, logLevel: 'error', services: {} })
  let ticks = 0
  let cleaned = 0
  ab.ctx.interval(() => { ticks++ }, 5)
  ab.ctx.effect(() => () => { cleaned++ }, 'test-effect')
  assert.equal(ab.view().intervals, 1)

  let controllerDisposed = 0
  disposeHalfMounted({ ab, sessionController: { dispose () { controllerDisposed++ } } })
  assert.equal(ab.view().intervals, 0)
  assert.equal(cleaned, 1)
  assert.equal(controllerDisposed, 1)

  const before = ticks
  await new Promise((r) => setTimeout(r, 30))
  assert.equal(ticks, before, 'timer must stop firing after disposeHalfMounted')
})

test('mountAurabot cleans up half-mounted resources when host.apply throws', async () => {
  const tmpDir = fs.mkdtempSync(path.join(os.tmpdir(), 'as-ab-half-mount-'))
  let ticks = 0
  let effectCleaned = 0
  try {
    await assert.rejects(
      () => mountAurabot({
        config: { quiet: true, dataDir: tmpDir, aurabot: { runtime: 'native' } },
        control: null,
        llm: { provider: 'mock', model: 'mock', ready: () => false },
        outbox: null,
        egressMode: 'off',
        store: { load: () => null, create: () => {}, append: () => {} },
        loop: { turn: async () => ({ text: '' }) },
        tools: { tools: new Map(), guards: [] },
        importHost: async () => ({
          apply: async (ctx) => {
            ctx.interval(() => { ticks++ }, 5)
            ctx.effect(() => () => { effectCleaned++ }, 'partial-init')
            throw new Error('simulated half-mount crash')
          },
        }),
      }),
      /simulated half-mount crash/,
    )
    assert.equal(effectCleaned, 1, 'half-mounted effect disposer must execute')
    const afterFail = ticks
    await new Promise((r) => setTimeout(r, 30))
    assert.equal(ticks, afterFail, 'half-mounted interval must not leak after mount failure')
  } finally {
    fs.rmSync(tmpDir, { recursive: true, force: true })
  }
})

test('events/deliver.mjs and events/index.mjs evaluate wakeDeliveryBlockedReason dynamically', async () => {
  let state = 'mounted'
  const reasonFn = () => (state === 'mounted' ? 'QQ社交回复由Aurabot处理；leadRelay的跨会话宪章链独立运行' : '')

  const d = createWakeDeliverer({
    enabled: () => !reasonFn(),
    disabledReason: reasonFn,
    dispatch: {
      resolve: async () => ({ ok: true, sessionId: 'sess-dyn-1' }),
      followup: async ({ sessionId }) => ({ ok: true, sessionId }),
    },
  })
  assert.equal(d.view().enabled, false)
  assert.equal(d.view().disabledReason, 'QQ社交回复由Aurabot处理；leadRelay的跨会话宪章链独立运行')

  // Simulate Aurabot mount failure / disabled -> unblock dynamically
  state = 'failed'
  assert.equal(d.view().enabled, true)
  assert.equal(d.view().disabledReason, '')
  const res = await d.deliver([{ chatId: 'group:90000001', text: 'fallback delivery', eventId: 'ev_dyn_1' }])
  assert.equal(res.ok, true)
  assert.equal(res.delivered, 1)

  // Verify createEventsIngress also accepts dynamic wakeDeliveryBlockedReason function
  const tmpDir = fs.mkdtempSync(path.join(os.tmpdir(), 'as-ev-dyn-'))
  try {
    let blocked = true
    const ing = createEventsIngress({
      config: {
        quiet: true,
        dataDir: tmpDir,
        events: {
          ingress: { mode: 'bridge-events', bridge: { eventsPath: path.join(tmpDir, 'bridge.jsonl') } },
          wake: { deliver: true },
        },
      },
      wakeDeliveryBlockedReason: () => (blocked ? 'blocked while aurabot active' : ''),
    })
    const started = ing.start()
    assert.equal(started.started, true)
    assert.equal(ing.status().deliver.enabled, false)
    assert.equal(ing.status().deliver.disabledReason, 'blocked while aurabot active')

    blocked = false
    assert.equal(ing.status().deliver.enabled, true)
    assert.equal(ing.status().deliver.disabledReason, '')
    ing.stop('test')
  } finally {
    fs.rmSync(tmpDir, { recursive: true, force: true })
  }
})
