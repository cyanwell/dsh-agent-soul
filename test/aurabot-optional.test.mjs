import test from 'node:test'
import assert from 'node:assert/strict'
import fs from 'node:fs'
import os from 'node:os'
import path from 'node:path'
import { fileURLToPath } from 'node:url'

import {
  createRustAurabotCoordinator,
  mountAurabot,
  disposeHalfMounted,
  formatAurabotStatus,
  AURABOT_STATUS_MESSAGES,
  AURABOT_API_PREFIX,
} from '../src/aurabot/adapter/mount.mjs'
import { createWakeDeliverer } from '../src/events/deliver.mjs'
import { createEventsIngress } from '../src/events/index.mjs'

const ROOT = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..')
const mountSrc = () => fs.readFileSync(path.join(ROOT, 'src/aurabot/adapter/mount.mjs'), 'utf8')

test('mount.mjs is a pure-Rust coordinator with zero legacy JS host.js imports', () => {
  const src = mountSrc()
  assert.equal(typeof createRustAurabotCoordinator, 'function')
  assert.equal(typeof mountAurabot, 'function')
  assert.equal(typeof disposeHalfMounted, 'function')
  assert.equal(AURABOT_API_PREFIX, '/api/aurabot/rust/api')
  assert.doesNotMatch(src, /import\s*\(\s*['"]\.\.\/src\/host\.js['"]\s*\)/)
  assert.doesNotMatch(src, /from\s+['"]\.\/(ctx|http|static|bridge-)/)

  for (const state of ['mounted', 'loading', 'disabled', 'managed', 'readonly', 'unavailable', 'failed']) {
    const info = formatAurabotStatus({ state, mode: 'rust', error: state === 'failed' ? 'boom' : '' })
    assert.equal(info.builtin, true)
    assert.equal(info.state, state)
    assert.equal(info.mode, 'rust')
    assert.equal(info.ready, state === 'mounted')
    assert.equal(info.reason, AURABOT_STATUS_MESSAGES[state])
  }
  const failed = formatAurabotStatus({ state: 'failed', error: 'init crashed' })
  assert.equal(failed.error, 'init crashed')
})

test('createRustAurabotCoordinator reflects kernel readiness and routes send via Rust Kernel or controlled outbox', async () => {
  let kernelReady = true
  const kernelCalls = []
  const mockKernel = {
    isReady: () => kernelReady,
    aurabotApiWithStatus: async (method, subPath, body) => {
      kernelCalls.push({ method, subPath, body })
      return { ok: true, statusCode: 200, body: { ok: true, sent: true } }
    },
  }
  const obSent = []
  let egressMode = 'off'
  const fakeOutbox = {
    send: async (target, text) => {
      obSent.push({ target, text })
      return { ok: true, messageId: 'm-1' }
    },
  }

  const coord = createRustAurabotCoordinator({
    config: { aurabot: { enabled: true } },
    kernel: mockKernel,
    getOutbox: () => fakeOutbox,
    getEgressMode: () => egressMode,
    readonly: false,
  })

  assert.deepEqual(coord.getStatus().mode, 'rust')
  assert.equal(coord.getStatus().state, 'mounted')
  assert.equal(coord.getStatus().ready, true)
  assert.equal(coord.getOutbox(), null, 'egressMode=off 时绝不交出裸 outbox')

  const svc = coord.getService()
  assert.ok(svc)
  const r1 = await svc.send({ target: 'group:10001', text: 'hello rust' })
  assert.equal(r1.ok, true)
  assert.equal(r1.via, 'rust-kernel')
  assert.equal(kernelCalls.length, 1)
  assert.equal(kernelCalls[0].subPath, 'test-send')

  // Kernel 离线时按 egressMode 走受控 outbox；off 时拒绝
  kernelReady = false
  assert.equal(coord.getStatus().state, 'unavailable')
  assert.equal(coord.getStatus().ready, false)
  assert.equal(coord.getService(), null)

  egressMode = 'onebot-http'
  assert.equal(coord.getOutbox(), fakeOutbox)
  const r2 = await coord.getService().send({ target: 'private:20002', text: 'fallback outbox' })
  assert.equal(r2.ok, true)
  assert.equal(r2.via, 'core-outbox')
  assert.equal(obSent.length, 1)

  // mountAurabot 兼容包装也返回纯 Rust 状态
  kernelReady = true
  const mounted = await mountAurabot({ config: { aurabot: { enabled: true } }, kernel: mockKernel, readonly: false })
  assert.equal(mounted.status.mode, 'rust')
  assert.equal(mounted.status.state, 'mounted')
  assert.equal(mounted.status.ready, true)
})

test('events/deliver.mjs and events/index.mjs evaluate wakeDeliveryBlockedReason dynamically', async () => {
  let state = 'mounted'
  const reasonFn = () => (state === 'mounted' ? 'QQ社交回复由 Pure-Rust AuraBot 处理；leadRelay的跨会话宪章链独立运行' : '')

  const d = createWakeDeliverer({
    enabled: () => !reasonFn(),
    disabledReason: reasonFn,
    dispatch: {
      resolve: async () => ({ ok: true, sessionId: 'sess-dyn-1' }),
      followup: async ({ sessionId }) => ({ ok: true, sessionId }),
    },
  })
  assert.equal(d.view().enabled, false)
  assert.equal(d.view().disabledReason, 'QQ社交回复由 Pure-Rust AuraBot 处理；leadRelay的跨会话宪章链独立运行')

  state = 'unavailable'
  assert.equal(d.view().enabled, true)
  assert.equal(d.view().disabledReason, '')
  const res = await d.deliver([{ chatId: 'group:90000001', text: 'fallback delivery', eventId: 'ev_dyn_1' }])
  assert.equal(res.ok, true)
  assert.equal(res.delivered, 1)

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
