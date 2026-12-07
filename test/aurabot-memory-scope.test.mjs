// Aurabot 记忆召回按会话隔离：在 A 群提炼的记忆，不应在 B 群里被想起（数据全部虚构）。
import test from 'node:test'
import assert from 'node:assert/strict'
import fs from 'node:fs'
import os from 'node:os'
import path from 'node:path'
import { buildIndex, search, isRecallableIn, createMemoryStore } from '../src/aurabot/src/features/memory.js'

const now = Date.now()
const items = [
  { id: 'a1', text: '测试用户甲下周三要去医院复查', about: 'TEST-UID-1', aboutName: '测试用户甲', tags: [], importance: 0.8, chatId: 'group:TEST-A', at: now - 86400e3, hits: 0 },
  { id: 'b1', text: '这个群下周三要组织线下聚会', about: '', aboutName: '', tags: [], importance: 0.5, chatId: 'group:TEST-B', at: now - 7200e3, hits: 0 },
  { id: 'p1', text: '测试用户乙私下说下周三要去医院', about: 'TEST-UID-2', aboutName: '测试用户乙', tags: [], importance: 0.7, chatId: 'private:TEST-UID-2', at: now - 3600e3, hits: 0 },
  { id: 'q1', text: '空间动态：下周三去看海', about: '', aboutName: '', tags: [], importance: 0.5, chatId: 'qzone', at: now - 3600e3, hits: 0 },
  { id: 'old', text: '下周三是主人的生日', about: '', aboutName: '', tags: [], importance: 0.9, chatId: '', at: now - 9e6, hits: 0 },
]
const q = '下周三你去医院吗'
const ids = (hits) => hits.map((h) => h.it.id).sort()

test('给了 chatId：别的群、别人的私聊不召回；空间、旧条目照旧', () => {
  const hits = search(buildIndex(items), q, { now, limit: 10, minScore: 0, chatId: 'group:TEST-B' })
  assert.deepEqual(ids(hits), ['b1', 'old', 'q1'])
})

test('原会话里仍能想起自己的记忆', () => {
  assert.ok(ids(search(buildIndex(items), q, { now, limit: 10, minScore: 0, chatId: 'group:TEST-A' })).includes('a1'))
  assert.ok(ids(search(buildIndex(items), q, { now, limit: 10, minScore: 0, chatId: 'private:TEST-UID-2' })).includes('p1'))
})

test('不传 chatId 时行为不变（全部可召回）', () => {
  assert.deepEqual(ids(search(buildIndex(items), q, { now, limit: 10, minScore: 0 })), ['a1', 'b1', 'old', 'p1', 'q1'])
})

test('isRecallableIn：只有 group: / private: 来源受会话限制', () => {
  assert.equal(isRecallableIn({ chatId: 'group:X' }, 'group:Y'), false)
  assert.equal(isRecallableIn({ chatId: 'group:X' }, 'group:X'), true)
  assert.equal(isRecallableIn({ chatId: 'qzone' }, 'group:Y'), true)
  assert.equal(isRecallableIn({ chatId: '' }, 'group:Y'), true)
  assert.equal(isRecallableIn({}, 'group:Y'), true)
})

test('recall 用 chatId 隔离，不受 where 说明文字影响', () => {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'aurabot-mem-scope-'))
  const prev = process.env.AURABOT_DATA_DIR
  process.env.AURABOT_DATA_DIR = dir
  try {
    fs.writeFileSync(path.join(dir, 'memories.json'), JSON.stringify({ items }), 'utf8')
    const store = createMemoryStore({ dsh: null, getConfig: () => ({ memory: { recallCount: 10 } }), hub: null, log: { info () {}, warn () {}, error () {} } })
    // 不隔离时（旧行为），B 群的这句话会把 A 群和别人私聊里的就医记录都翻出来
    const leak = ids(store.recall(q, { limit: 10 }))
    assert.ok(leak.includes('a1') && leak.includes('p1'), '对照：' + leak)
    // 「翻记忆」工具的 where 带着后缀，chatId 单独传
    const inB = ids(store.recall(q, { where: 'group:TEST-B（翻记忆）', chatId: 'group:TEST-B', limit: 10 }))
    assert.ok(!inB.includes('a1') && !inB.includes('p1'), 'B 群不应召回：' + inB)
    assert.ok(ids(store.recall(q, { chatId: 'group:TEST-A', limit: 10 })).includes('a1'))
  } finally {
    if (prev === undefined) delete process.env.AURABOT_DATA_DIR
    else process.env.AURABOT_DATA_DIR = prev
    fs.rmSync(dir, { recursive: true, force: true })
  }
})
