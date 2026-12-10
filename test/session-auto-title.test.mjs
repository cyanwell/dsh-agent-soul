import test from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { SessionStore, deriveAutoTitle } from '../src/session/store.mjs';
import { FRAME } from '../src/session/frame.mjs';

test('deriveAutoTitle 清洗前缀与 Markdown 并截断超长标题', () => {
  assert.equal(deriveAutoTitle('你好，帮我看看为什么昨天报错了'), '为什么昨天报错了');
  assert.equal(deriveAutoTitle('请问 `store.mjs` 里的缓存怎么清理？'), 'store.mjs 里的缓存怎么清理？');
  const long = deriveAutoTitle('这是一段非常非常非常非常非常非常非常长的一句话用来测试自动截断功能');
  assert.equal([...long].length, 23); // 22 chars + '…'
  assert.ok(long.endsWith('…'));
});

test('SessionStore 首条用户消息自动命名且不覆盖已有标题', () => {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'as-autotitle-'));
  try {
    const store = new SessionStore(dir);
    const created = store.create({ cwd: dir });
    assert.ok(created && created.id);

    // 发第一句话：自动取名
    store.append(created.id, FRAME.USER, { text: '帮我看看 Rust 编译为什么报错' });
    const loaded1 = store.load(created.id);
    assert.equal(loaded1.header.title, 'Rust 编译为什么报错');

    // 发第二句话：不覆盖已有标题
    store.append(created.id, FRAME.USER, { text: '另外再帮我写个单元测试' });
    const loaded2 = store.load(created.id);
    assert.equal(loaded2.header.title, 'Rust 编译为什么报错');
  } finally {
    fs.rmSync(dir, { recursive: true, force: true });
  }
});
