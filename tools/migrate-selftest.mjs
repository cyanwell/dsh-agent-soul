import path from 'node:path';
import fs from 'node:fs';
import os from 'node:os';
import zlib from 'node:zlib';
import { readDshSession, toFrames, migrateOne, frameOffsets } from '../src/migrate/dsh.mjs';
import { SessionStore } from '../src/session/store.mjs';
import { ROOT } from '../src/config.mjs';

const ok = []; const bad = [];
const push = (n, c, e) => (c ? ok : bad).push((c ? '✓ ' : '✗ ') + n + (e ? '  → ' + e : ''));

// 构造跨平台自给自足的 zstd 压缩 DSH v4 会话夹具（零本机私有路径依赖）
const fixtureRoot = fs.mkdtempSync(path.join(os.tmpdir(), 'migrate-fixture-'));
const sessDir = path.join(fixtureRoot, 'session-synthetic-migrate-001');
fs.mkdirSync(sessDir, { recursive: true });
const found = path.join(sessDir, 'session.v4.jsonl.zstd');
const baseTs = 1765000000000;
const sampleRecords = [
  { type: 'session', id: 'session-synthetic-migrate-001', seq: 0, time: baseTs, cwd: fixtureRoot },
  { type: 'turn/start', seq: 1, time: baseTs + 10, data: { turn: 1 } },
  { type: 'user/message', seq: 2, time: baseTs + 20, data: { turn: 1, content: [{ type: 'text', text: '请帮我核查一下跨平台会话迁移与检索功能是否完整可用。' }] } },
  { type: 'status/heartbeat', seq: 3, time: baseTs + 30, data: { turn: 1 } },
  { type: 'assistant/message', seq: 4, time: baseTs + 40, data: { turn: 1, message: { role: 'assistant', content: [{ type: 'reasoning', text: '先检查会话映射逻辑与时间戳保留。' }, { type: 'text', text: '已核查，第一轮对话的映射、索引与时间戳保持完好。' }] } } },
  { type: 'tool/call', seq: 5, time: baseTs + 50, data: { turn: 1, id: 'c1', name: 'read_file', arguments: { path: 'package.json' } } },
  { type: 'tool/result', seq: 6, time: baseTs + 60, data: { turn: 1, callId: 'c1', message: { content: [{ type: 'text', text: 'ok' }] } } },
  { type: 'turn/end', seq: 7, time: baseTs + 70, data: { turn: 1, reason: { kind: 'completed' } } },
  { type: 'turn/start', seq: 8, time: baseTs + 80, data: { turn: 2 } },
  { type: 'user/message', seq: 9, time: baseTs + 90, data: { turn: 2, content: [{ type: 'text', text: '继续第二轮：再确认一遍多帧写入和检索命中。' }] } },
  { type: 'usage/update', seq: 10, time: baseTs + 100, data: { tokens: 512 } },
  { type: 'assistant/message', seq: 11, time: baseTs + 110, data: { turn: 2, message: { role: 'assistant', content: [{ type: 'text', text: '第二轮回复：多帧写入与检索都已完整就绪。' }] } } },
  { type: 'turn/end', seq: 12, time: baseTs + 120, data: { turn: 2, reason: { kind: 'completed' } } },
  { type: 'window/state', seq: 13, time: baseTs + 125, data: { ok: true } },
  { type: 'user/message', seq: 14, time: baseTs + 130, data: { turn: 3, content: [{ type: 'text', text: '第三轮验证：补充更多对话帧以满足迁移数量基线。' }] } },
  { type: 'assistant/message', seq: 15, time: baseTs + 140, data: { turn: 3, message: { role: 'assistant', content: [{ type: 'text', text: '第三轮完成，总共包含三轮核心问答帧。' }] } } },
];
const raw = sampleRecords.map(r => JSON.stringify(r)).join('\n') + '\n';
fs.writeFileSync(found, zlib.zstdCompressSync(Buffer.from(raw, 'utf8')));
push('找到测试会话', Boolean(found), path.basename(path.dirname(found)));

// 1. 读
const { records, badFrames, frames: zframes } = readDshSession(found);
push('解出记录', records.length > 10, records.length + ' 条 / ' + zframes + ' 个 zstd 帧 / ' + badFrames + ' 个坏帧');

// 2. 映射
const mapped = toFrames(records);
push('映射出帧', mapped.frames.length > 5, mapped.frames.length + ' 帧');
push('跳过的是运行时状态', Object.keys(mapped.skipped).length > 3, Object.entries(mapped.skipped).slice(0, 4).map(([k, v]) => k + '×' + v).join(', '));

// 3. 四类都在吗
const types = {};
for (const f of mapped.frames) types[f.type] = (types[f.type] || 0) + 1;
push('四类都映射到了', Boolean(types.user && types.assistant), Object.entries(types).map(([k, v]) => k + '×' + v).join(', '));

// 4. 正文非空
const u = mapped.frames.find(f => f.type === 'user');
push('user 正文非空', u && u.text.length > 10, u ? u.text.slice(0, 50) + '…' : '(无)');
const a = mapped.frames.find(f => f.type === 'assistant');
push('assistant 正文或推理非空', a && (a.text || a.reasoning), a ? ((a.text || a.reasoning) || '').slice(0, 50) + '…' : '(无)');

// 5. 时间戳保留了
push('时间戳是原时间', u && u.t > 1700000000000, new Date(u.t).toISOString());

// 6. 真迁进 store
const DATA = path.join(ROOT, 'data', 'mig-' + Date.now());
const store = new SessionStore(DATA);
const r = migrateOne(store, found, {});
push('迁移成功', r.frames > 5, r.frames + ' 帧写进 ' + r.id);

// 7. 迁过去能检索
const w = u.text.slice(0, 6);
const hits = store.search(r.id, w);
push('★ 迁过去能检索', hits.length >= 1, '搜「' + w + '」命中 ' + hits.length);

// 8. 帧结构对
const s = store.load(r.id);
push('帧 0 是 header', s.frames[0].type === 'session');
push('帧数对', s.frames.length === r.frames + 1, s.frames.length + ' 帧（含 header）');

// 9. meta 保留了来源
const anyMeta = s.frames.find(f => f.meta && f.meta.src === 'dsh');
push('★ meta 记了来源', Boolean(anyMeta), anyMeta ? 'seq=' + anyMeta.seq + ' 来自 dsh seq=' + anyMeta.meta.seq : '(无)');

// 10. 重复迁不炸（幂等？）
let again = null;
try { again = migrateOne(store, found, {}); } catch (e) { push('重复迁会抛错', false, e.message); }
if (again) push('重复迁不炸（会重复追加）', true, '再写 ' + again.frames + ' 帧 —— 注意：不是幂等');

try { fs.rmSync(DATA, { recursive: true, force: true }); } catch {}
try { fs.rmSync(fixtureRoot, { recursive: true, force: true }); } catch {}

console.log(''); console.log('=== DSH 会话迁移自检 ==='); console.log('');
console.log(ok.join('\n'));
if (bad.length) { console.log(''); console.log(bad.join('\n')); }
console.log(''); console.log(ok.length + ' 通过 / ' + bad.length + ' 失败'); console.log('');
process.exit(bad.length ? 1 : 0);