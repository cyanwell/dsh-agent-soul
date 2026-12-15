// derive.mjs：被 @ 的 Envelope 推出的帧带 isMention，coalesce 的被 @ 上限要靠它。
import test from 'node:test'
import assert from 'node:assert/strict'
import { framesFromEnvelopes } from '../src/events/derive.mjs'
import { coalesce } from '../src/events/coalesce.mjs'

const env = (id, at, extra = {}) => ({ event_id: id, chatId: 'group:g1', created_at: new Date(at).toISOString(), ...extra })

test('被 @ 的帧带 isMention，其余帧形状不变', () => {
  const { frames } = framesFromEnvelopes([
    env('e1', 0),
    env('e2', 1000, { isMention: true }),
    env('e3', 2000, { payload: { mentioned: true } }),
    env('e4', 3000, { payload: { mentioned: false } }),
  ])
  assert.deepEqual(frames.map((f) => Object.keys(f).sort()), [
    ['at', 'chatId', 'id'],
    ['at', 'chatId', 'id', 'isMention'],
    ['at', 'chatId', 'id', 'isMention'],
    ['at', 'chatId', 'id'],
  ])
  assert.deepEqual(frames.map((f) => f.isMention === true), [false, true, true, false])
})

test('推导出的帧能触发 coalesce 的被 @ 上限', () => {
  const { frames } = framesFromEnvelopes([env('e1', 0), env('e2', 1000, { isMention: true }), env('e3', 2000)])
  const r = coalesce(frames, { now: 1e9 })
  assert.equal(r.ok, true)
  assert.equal(r.events.length, 1)
  assert.equal(r.events[0].closedAt, 3000) // 被 @ 的那帧 1000 + 被 @ 上限 2000
})
