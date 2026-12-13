#!/usr/bin/env node
// tools/harness-tail-prefix-bench.mjs —— 包尾改造量化对比：模拟一个多步多回合会话，
// 统计相邻两次上传报文的「公共前缀字节占比」（= 下一次请求里能命中前缀缓存的上限）。
//
// 用法：
//   node tools/harness-tail-prefix-bench.mjs                          # 用本仓库 src/
//   node tools/harness-tail-prefix-bench.mjs --src=<另一份 src 目录>   # 例如改造前的 src，做前后对比
//   node tools/harness-tail-prefix-bench.mjs --protocol=anthropic --json
//
// ★ 全程本地：真 AgentLoop + 真 LlmClient，LLM 是 127.0.0.1 上的 mock 服务（按剧本回工具调用 / 正文）。
// ★ 剧本覆盖常见的临时注入：时钟与水位（每回合变）、SELF 活体、HMM 主动联想与活跃链（跨回合变）、
//   问答状态（跨回合变）、步数近限提醒、死循环换策略提醒、执行中途插话纠偏。
// ★ 口径：报文按协议序列化（OpenAI：tools + messages；Anthropic：tools + system + messages，去掉 cache_control 标记），
//   公共前缀按 UTF-8 字节计。ratio = 公共前缀 / 当前请求字节。
// ★ 读数怎么理解：这是「能命中前缀缓存的上限」，不是服务端实测命中率 —— 真实缓存按 token 块（OpenAI 128、DeepSeek 64）
//   或断点（Anthropic，往回找 20 个块）对齐，实际只会更低；但新旧两版同一剧本、同一口径，前后对比是公平的。
//   代价也照实算：新方案每次请求的包尾都是新的（上一次的包尾永远复用不了），所以没有任何临时注入变化的回合内相邻步
//   会比旧方案略低（旧方案把整轮冻结的时空块并进锚点 user，这类步能 100% 复用）；换来的是提醒 / 纠偏 / 记忆召回
//   变化与跨回合时不再从 system 或锚点 user 起整段失效。

import fs from 'node:fs';
import http from 'node:http';
import os from 'node:os';
import path from 'node:path';
import { fileURLToPath, pathToFileURL } from 'node:url';

const HERE = path.dirname(fileURLToPath(import.meta.url));
const DEFAULT_SRC = path.resolve(HERE, '..', 'src');

const SCRIPT = [
  // 回合 1：4 次读工具 + 收尾（maxSteps=6 → 第 3 步有步数近限提醒）
  { turn: 1, tool: 'read_chunk', args: { i: 1 } },
  { turn: 1, tool: 'read_chunk', args: { i: 2 } },
  { turn: 1, tool: 'read_chunk', args: { i: 3 } },
  { turn: 1, tool: 'read_chunk', args: { i: 4 } },
  { turn: 1, text: '模块 A 分析完成：入口、配置、缓存三处都已核对。' },
  // 回合 2：同参轮询两次（触发换策略提醒）+ 中途插话纠偏 + 一次读 + 收尾
  { turn: 2, tool: 'poll_job', args: { job: 'b' } },
  { turn: 2, tool: 'poll_job', args: { job: 'b' } },
  { turn: 2, tool: 'read_chunk', args: { i: 5 } },
  { turn: 2, text: '模块 B 检查完成，已按你的纠偏只看接口层。' },
  // 回合 3：直接回答
  { turn: 3, text: '总结：A 与 B 均已核对，无阻塞问题。' },
];

const TURN_INPUTS = {
  1: '请逐个读取模块 A 的四段日志并分析问题。',
  2: '继续检查模块 B 的后台任务。',
  3: '总结一下今天的结论。',
};

function chunkText(i) {
  const lines = [];
  for (let k = 1; k <= 24; k++) lines.push(`[chunk ${i}] line ${k}: module=A cache=hit latency=${(i * 7 + k) % 97}ms status=ok`);
  return lines.join('\n');
}

// 静态前缀的体量尽量贴近线上：SELF 骨架约 6KB、十几个带说明的工具（线上 42+ 个 MCP 工具，只会更大）
const SELF_SKELETON = ['# SELF', '我是长期存在的助手，说话直接、做事先核对证据。']
  .concat(Array.from({ length: 60 }, (_, i) => `- 约定 ${i + 1}：遇到第 ${i + 1} 类情况先查门牌原文，再下结论；不确定就明说不确定，不编造。`))
  .join('\n');
const EXTRA_TOOL_NAMES = ['soul_echo_search', 'soul_echo_open', 'soul_ledger', 'soul_frame', 'soul_query', 'soul_grep',
  'soul_self', 'soul_context', 'list_dir', 'grep_files', 'workspace_status', 'run_shell'];
function extraToolSpec(name, idx) {
  return {
    name,
    description: `示例工具 ${name}：` + '按参数读取或检索会话、记忆、工作区里的内容，返回结构化 JSON，失败时给出可读原因。'.repeat(3),
    parameters: {
      type: 'object',
      properties: {
        query: { type: 'string', description: '检索词或门牌（log:<会话>#seq=<n>）' },
        limit: { type: 'integer', description: '最多返回条数，默认 ' + (10 + idx) },
        scope: { type: 'string', enum: ['session', 'echo', 'workspace'], description: '检索范围' },
      },
    },
    digest: { kind: 'json', targetArgs: ['query', 'scope'], foldPolicy: 'turn-end' },
    handler: () => '{"ok":true}',
  };
}

function sse(res, events) {
  res.writeHead(200, { 'Content-Type': 'text/event-stream; charset=utf-8' });
  for (const e of events) {
    if (e.event) res.write('event: ' + e.event + '\n');
    res.write('data: ' + (typeof e.data === 'string' ? e.data : JSON.stringify(e.data)) + '\n\n');
  }
  res.end();
}

function respondOpenAI(res, step, n) {
  const events = [];
  if (step && step.tool) {
    events.push({ data: { choices: [{ delta: { tool_calls: [{ index: 0, id: 'call_' + n, function: { name: step.tool, arguments: JSON.stringify(step.args || {}) } }] } }] } });
  } else {
    events.push({ data: { choices: [{ delta: { content: (step && step.text) || '好的。' } }] } });
  }
  events.push({ data: { choices: [], usage: { prompt_tokens: 100, completion_tokens: 10, total_tokens: 110 } } });
  events.push({ data: '[DONE]' });
  sse(res, events);
}

function respondAnthropic(res, step, n) {
  const events = [{ event: 'message_start', data: { type: 'message_start', message: { usage: { input_tokens: 100 } } } }];
  if (step && step.tool) {
    events.push({ event: 'content_block_start', data: { type: 'content_block_start', index: 0, content_block: { type: 'tool_use', id: 'toolu_' + n, name: step.tool, input: {} } } });
    events.push({ event: 'content_block_delta', data: { type: 'content_block_delta', index: 0, delta: { type: 'input_json_delta', partial_json: JSON.stringify(step.args || {}) } } });
  } else {
    events.push({ event: 'content_block_start', data: { type: 'content_block_start', index: 0, content_block: { type: 'text', text: '' } } });
    events.push({ event: 'content_block_delta', data: { type: 'content_block_delta', index: 0, delta: { type: 'text_delta', text: (step && step.text) || '好的。' } } });
  }
  events.push({ event: 'message_delta', data: { type: 'message_delta', usage: { output_tokens: 10 } } });
  events.push({ event: 'message_stop', data: { type: 'message_stop' } });
  sse(res, events);
}

function stripCacheControl(v) {
  if (Array.isArray(v)) return v.map(stripCacheControl);
  if (v && typeof v === 'object') {
    const out = {};
    for (const [k, x] of Object.entries(v)) {
      if (k === 'cache_control') continue;
      out[k] = stripCacheControl(x);
    }
    return out;
  }
  return v;
}

/** 按协议把一次上传报文序列化成「模型看到的前缀顺序」。 */
export function serializeForPrefix(body, protocol) {
  if (protocol === 'anthropic') {
    const b = stripCacheControl(body);
    return JSON.stringify(b.tools || []) + JSON.stringify(b.system || '') + JSON.stringify(b.messages || []);
  }
  return JSON.stringify(body.tools || []) + JSON.stringify(body.messages || []);
}

/** 公共前缀（UTF-8 字节）。 */
export function commonPrefixBytes(a, b) {
  const n = Math.min(a.length, b.length);
  let i = 0;
  while (i < n && a.charCodeAt(i) === b.charCodeAt(i)) i++;
  return Buffer.byteLength(a.slice(0, i), 'utf8');
}

/**
 * 跑一次模拟会话并统计。
 * @param {{ srcDir?: string, protocol?: 'openai'|'anthropic' }} opts
 */
export async function runPrefixBench({ srcDir = DEFAULT_SRC, protocol = 'openai' } = {}) {
  const imp = (rel) => import(pathToFileURL(path.join(srcDir, rel)).href);
  const [{ SessionStore }, { FRAME }, { ToolRegistry }, { AgentLoop }, { LlmClient }] = await Promise.all([
    imp('session/store.mjs'),
    imp('session/frame.mjs'),
    imp('tools/registry.mjs'),
    imp('agent/loop.mjs'),
    imp('llm/client.mjs'),
  ]);

  const captured = [];
  let served = 0;
  const server = http.createServer(async (req, res) => {
    let raw = '';
    for await (const c of req) raw += c;
    let body = {};
    try { body = JSON.parse(raw || '{}'); } catch { body = {}; }
    const n = served++;
    captured.push(body);
    const step = SCRIPT[n] || { text: '（剧本外的多余请求）' };
    if (protocol === 'anthropic') respondAnthropic(res, step, n);
    else respondOpenAI(res, step, n);
  });
  await new Promise((r) => server.listen(0, '127.0.0.1', r));
  const baseUrl = 'http://127.0.0.1:' + server.address().port;

  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'as-tail-bench-'));
  const prevQuestionStore = globalThis.__questionStore;
  try {
    const store = new SessionStore(dir);
    const sid = store.create(dir, null, { id: 's_tail_bench' }).id;

    let currentTurn = 1;
    const steerQueue = [];
    let steerSent = false;
    const tools = new ToolRegistry();
    tools.register({
      name: 'read_chunk',
      effect: 'read',
      description: '读一段模块日志',
      parameters: { type: 'object', properties: { i: { type: 'integer' } } },
      digest: { kind: 'text', targetArgs: ['i'], foldPolicy: 'turn-end' },
      handler: ({ i }) => chunkText(i),
    });
    tools.register({
      name: 'poll_job',
      effect: 'read',
      description: '查看后台任务进度',
      parameters: { type: 'object', properties: { job: { type: 'string' } } },
      digest: { kind: 'text', targetArgs: ['job'], foldPolicy: 'turn-end' },
      handler: () => {
        if (!steerSent) { steerSent = true; steerQueue.push('改为只看接口层，别再读实现细节。'); }
        return 'job b: running（进度不变）';
      },
    });
    EXTRA_TOOL_NAMES.forEach((name, idx) => tools.register(extraToolSpec(name, idx)));

    const llm = protocol === 'anthropic'
      ? new LlmClient({ provider: 'anthropic', protocol: 'anthropic', baseUrl, apiKey: 'bench-key', model: 'claude-sonnet-4-5', stream: true })
      : new LlmClient({ provider: 'deepseek-official', protocol: 'openai', baseUrl, apiKey: 'bench-key', model: 'deepseek-chat', stream: true });

    const config = {
      huanqi: { processGuard: false },
      persona: { files: [] },
      context: { maxTokens: 120000, compactWatermarkRatio: 0.95, windowTokens: 128000, prefixCacheMode: 'sticky-epoch' },
    };
    const loop = new AgentLoop({ store, llm, tools, config });

    // —— 会每回合变化的器官（与 core-entry.mjs 的接线同形）——
    let clock = Date.UTC(2026, 11, 3, 1, 0, 0);
    const fmt = (ms) => new Date(ms).toISOString().slice(0, 16).replace('T', ' ');
    loop.__selfLayer = {
      skeletonText: () => SELF_SKELETON,
      liveText: () => { clock += 60000; return '【此刻】' + fmt(clock) + '\n【本容器】' + sid; },
    };
    loop.__ctxMod = {
      renderContext: () => { clock += 60000; return '现在：' + fmt(clock) + '\n上次有人说话：' + (currentTurn * 3) + ' 分钟前\n【水位】还剩 ' + (900 - currentTurn * 40) + 'K'; },
      usedTokens: () => 1000 * currentTurn,
    };
    const chainBlock = (v) => `===== ECHO 动态推理链（chain-bench · 阶段 v${v}） =====\n主证据门牌：log:${sid}#seq=${v * 3}（装载权重 0.9${v}）\n可追溯推理链：\n  1. [轮#${v}] w:${v} log:${sid}#seq=${v * 3}`;
    loop.__hmmDispatcher = {
      getLoadedChainBlock: () => (currentTurn === 1 ? '' : chainBlock(currentTurn - 1)),
    };
    loop.__hmmObserver = async () => ({
      pushed: {
        ptr: `log:${sid}#seq=${currentTurn}`,
        nodeId: 'w:' + currentTurn,
        ephemeralWeight: 0.5 + currentTurn / 10,
        turnsAccumulated: currentTurn,
        snippet: '第 ' + currentTurn + ' 回合联想到的历史结论片段',
        reasoningTrace: [{ turn: currentTurn, nodeId: 'w:' + currentTurn, ptr: `log:${sid}#seq=${currentTurn}` }],
      },
      topicShifted: false,
    });
    globalThis.__questionStore = {
      digest: () => {
        if (currentTurn === 1) return { open: [], answered: [] };
        if (currentTurn === 2) return { open: [{ question: '要不要连带检查模块 C？' }], answered: [] };
        return { open: [], answered: [{ question: '要不要连带检查模块 C？', answer: '先不用' }] };
      },
    };

    const stepMeta = [];
    for (const turn of [1, 2, 3]) {
      currentTurn = turn;
      store.append(sid, FRAME.USER, { text: TURN_INPUTS[turn] });
      const res = await loop.turn(sid, (ev) => {
        if (ev && ev.kind === 'step') stepMeta.push({ turn, step: ev.step });
      }, {
        maxSteps: 6,
        loopRepeatLimit: 2,
        consumeSteers: () => steerQueue.splice(0),
      });
      if (res && res.error) throw new Error('回合 ' + turn + ' 出错：' + res.error);
    }

    const serialized = captured.map((b) => serializeForPrefix(b, protocol));
    const rows = [];
    for (let i = 1; i < serialized.length; i++) {
      const prev = serialized[i - 1];
      const curr = serialized[i];
      const bytes = Buffer.byteLength(curr, 'utf8');
      const prevBytes = Buffer.byteLength(prev, 'utf8');
      const common = commonPrefixBytes(prev, curr);
      const meta = stepMeta[i] || {};
      const prevMeta = stepMeta[i - 1] || {};
      rows.push({
        pair: (i) + '→' + (i + 1),
        turn: meta.turn,
        step: meta.step,
        crossTurn: meta.turn !== prevMeta.turn,
        bytes,
        prevBytes,
        common,
        // ratio：本次请求里与上一次请求逐字节相同的前缀占比（= 这次能命中前缀缓存的上限）
        ratio: bytes ? common / bytes : 0,
        // reuse：上一次请求有多少被这次原样复用（新方案里丢的只有上一次的包尾）
        reuse: prevBytes ? common / prevBytes : 0,
      });
    }
    const sum = (arr, k) => arr.reduce((acc, r) => acc + r[k], 0);
    const summarize = (arr) => ({
      pairs: arr.length,
      meanRatio: arr.length ? arr.reduce((a, r) => a + r.ratio, 0) / arr.length : 0,
      minRatio: arr.length ? Math.min(...arr.map((r) => r.ratio)) : 0,
      weightedRatio: sum(arr, 'bytes') ? sum(arr, 'common') / sum(arr, 'bytes') : 0,
      meanReuse: arr.length ? arr.reduce((a, r) => a + r.reuse, 0) / arr.length : 0,
      minReuse: arr.length ? Math.min(...arr.map((r) => r.reuse)) : 0,
      commonBytes: sum(arr, 'common'),
      totalBytes: sum(arr, 'bytes'),
    });
    return {
      srcDir,
      protocol,
      requests: captured.length,
      expectedRequests: SCRIPT.length,
      rows,
      all: summarize(rows),
      withinTurn: summarize(rows.filter((r) => !r.crossTurn)),
      crossTurn: summarize(rows.filter((r) => r.crossTurn)),
      captured,
      frames: store.load(sid).frames,
    };
  } finally {
    if (prevQuestionStore === undefined) delete globalThis.__questionStore;
    else globalThis.__questionStore = prevQuestionStore;
    server.closeAllConnections?.();
    await new Promise((r) => server.close(() => r()));
    try { fs.rmSync(dir, { recursive: true, force: true }); } catch { /* 临时目录清不掉不影响结果 */ }
  }
}

function pct(x) { return (x * 100).toFixed(1) + '%'; }

async function main() {
  const args = process.argv.slice(2);
  const get = (k, d) => {
    const hit = args.find((a) => a.startsWith('--' + k + '='));
    return hit ? hit.slice(k.length + 3) : d;
  };
  const srcDir = path.resolve(get('src', DEFAULT_SRC));
  const protocols = get('protocol', 'openai,anthropic').split(',').map((s) => s.trim()).filter(Boolean);
  const out = [];
  for (const protocol of protocols) {
    const r = await runPrefixBench({ srcDir, protocol });
    out.push({
      protocol,
      requests: r.requests,
      all: r.all,
      withinTurn: r.withinTurn,
      crossTurn: r.crossTurn,
      rows: r.rows.map(({ pair, turn, step, crossTurn, bytes, prevBytes, common, ratio, reuse }) => ({
        pair, turn, step, crossTurn, bytes, prevBytes, common, ratio: Number(ratio.toFixed(4)), reuse: Number(reuse.toFixed(4)),
      })),
    });
  }
  if (args.includes('--json')) {
    process.stdout.write(JSON.stringify({ srcDir, results: out }, null, 2) + '\n');
    return;
  }
  console.log('src: ' + srcDir);
  for (const r of out) {
    console.log('\n[' + r.protocol + '] 请求 ' + r.requests + ' 次（ratio = 公共前缀 / 本次请求；reuse = 公共前缀 / 上一次请求）');
    for (const row of r.rows) {
      console.log(`  ${row.pair.padEnd(6)} 回合${row.turn} 第${row.step}步${row.crossTurn ? '（跨回合）' : '        '}  ${String(row.common).padStart(6)} / ${String(row.bytes).padStart(6)} B  ratio ${pct(row.ratio).padStart(6)}  reuse ${pct(row.reuse).padStart(6)}`);
    }
    for (const [label, s] of [['全部  ', r.all], ['回合内', r.withinTurn], ['跨回合', r.crossTurn]]) {
      console.log(`  ${label}  ratio 平均 ${pct(s.meanRatio)} / 加权 ${pct(s.weightedRatio)} / 最低 ${pct(s.minRatio)}；reuse 平均 ${pct(s.meanReuse)} / 最低 ${pct(s.minReuse)}`);
    }
  }
}

if (process.argv[1] && path.resolve(process.argv[1]) === fileURLToPath(import.meta.url)) {
  main().catch((e) => {
    console.error(String((e && e.stack) || e));
    process.exit(1);
  });
}
