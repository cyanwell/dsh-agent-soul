// v4.2.9-preview.1 Worker A2 验收单测：
//   1. 异步有界文件扫描（coder-tools grep_files/glob_files & builtin grep/glob）
//   2. 磁盘格式化守卫精确正则 + RUNTIME_INFO 静态导出
//   3. run_shell PowerShell UTF-8 EncodedCommand 通道 + 守卫不可绕过
//   4. ToolLog JS 侧三层防落空（durable 门闩 / providerCallId 透传 / ptr 不截断 / foldPolicy=never / frames 回退 / AMBIGUOUS 透传）
//   5. 运行态自知 + FocusState 幽灵文件清理 + context.mjs 原生 s_* 水位接入

import test from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

import { ToolRegistry } from '../src/tools/registry.mjs';
import { registerCoderTools, DEFAULT_SKIP_DIRS } from '../src/harness/coder-tools.mjs';
import { registerBuiltins } from '../src/tools/builtin.mjs';
import {
  formatTargetArgs,
  renderToolPointer,
  resolveKnownToolDigest,
  createInMemoryToolLogStub,
  createToolLogClient,
} from '../src/tools/digest-protocol.mjs';
import { registerToolLogReadTool, createToolLogReadDef } from '../src/tools/tool-log-read.mjs';
import { SessionStore } from '../src/session/store.mjs';
import { FRAME } from '../src/session/frame.mjs';
import { AgentLoop } from '../src/agent/loop.mjs';
import {
  createEmptyFocusState,
  pruneMissingActiveFiles,
  renderFocusState,
  saveFocusState,
  loadFocusState,
} from '../src/memory/huanqi/focus-state.mjs';
import {
  nativePressure,
  registerNativePressureReader,
  clearNativePressureReaders,
} from '../src/organs/context.mjs';

const REPO_ROOT = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..');
const SRC_DIR = path.join(REPO_ROOT, 'src');
const PKG_VERSION = JSON.parse(fs.readFileSync(path.join(REPO_ROOT, 'package.json'), 'utf8')).version;

function makeTmpDir(prefix = 'as-v429-a2-') {
  return fs.mkdtempSync(path.join(os.tmpdir(), prefix));
}

function rmDir(dir) {
  try { fs.rmSync(dir, { recursive: true, force: true }); } catch { /* ignore */ }
}

// ─── 1. 异步有界文件扫描：默认跳过重型目录、显式进入放行、超短 timeoutMs 优雅截断 ───

test('1. 异步 grep_files/glob_files 与 builtin grep/glob：默认跳过重型目录、显式路径放行、超时优雅截断', async (t) => {
  const ws = makeTmpDir('as-v429-scan-');
  t.after(() => rmDir(ws));

  // 验证 SKIP_DIRS 已扩容
  for (const d of ['data', 'models', 'wallpapers', 'assets', 'backups', 'runtime', '_verify']) {
    assert.equal(DEFAULT_SKIP_DIRS.has(d), true, `DEFAULT_SKIP_DIRS 必须包含 ${d}`);
  }

  fs.mkdirSync(path.join(ws, 'src'), { recursive: true });
  fs.mkdirSync(path.join(ws, 'data', 'sessions', 's1'), { recursive: true });
  fs.mkdirSync(path.join(ws, 'assets', 'docs'), { recursive: true });
  fs.mkdirSync(path.join(ws, 'models'), { recursive: true });
  fs.mkdirSync(path.join(ws, 'wallpapers'), { recursive: true });
  fs.mkdirSync(path.join(ws, 'backups'), { recursive: true });
  fs.mkdirSync(path.join(ws, 'runtime'), { recursive: true });
  fs.mkdirSync(path.join(ws, '_verify'), { recursive: true });

  fs.writeFileSync(path.join(ws, 'src', 'main.mjs'), 'export const MARKER = "SCAN_TOKEN_OK";\n', 'utf8');
  fs.writeFileSync(path.join(ws, 'data', 'sessions', 's1', 'log.txt'), 'SCAN_TOKEN_OK inside data/sessions\n', 'utf8');
  fs.writeFileSync(path.join(ws, 'assets', 'docs', 'note.txt'), 'SCAN_TOKEN_OK inside assets/docs\n', 'utf8');
  fs.writeFileSync(path.join(ws, 'models', 'm.txt'), 'SCAN_TOKEN_OK inside models\n', 'utf8');
  fs.writeFileSync(path.join(ws, 'wallpapers', 'w.txt'), 'SCAN_TOKEN_OK inside wallpapers\n', 'utf8');
  fs.writeFileSync(path.join(ws, 'backups', 'b.txt'), 'SCAN_TOKEN_OK inside backups\n', 'utf8');
  fs.writeFileSync(path.join(ws, 'runtime', 'r.txt'), 'SCAN_TOKEN_OK inside runtime\n', 'utf8');
  fs.writeFileSync(path.join(ws, '_verify', 'v.txt'), 'SCAN_TOKEN_OK inside _verify\n', 'utf8');

  const reg = new ToolRegistry();
  registerBuiltins(reg, { workspace: ws });
  registerCoderTools(reg, { workspace: ws });

  // 1a. coder-tools grep_files 默认扫 '.' 应只命中 src/main.mjs，跳过全部重型目录
  const cfRoot = await reg.execute('grep_files', { pattern: 'SCAN_TOKEN_OK', dir: '.' });
  assert.equal(cfRoot.ok, true);
  const cfRootData = JSON.parse(cfRoot.content);
  assert.deepEqual(cfRootData.matches.map((m) => m.file), ['src/main.mjs']);
  assert.equal(cfRootData.timedOut, false);

  // 1b. coder-tools grep_files 显式传入 dir: "data/sessions" 与 "assets/docs" 必须放行
  const cfData = await reg.execute('grep_files', { pattern: 'SCAN_TOKEN_OK', dir: 'data/sessions' });
  assert.equal(cfData.ok, true);
  assert.deepEqual(JSON.parse(cfData.content).matches.map((m) => m.file), ['data/sessions/s1/log.txt']);

  const cfAssets = await reg.execute('grep_files', { pattern: 'SCAN_TOKEN_OK', dir: 'assets/docs' });
  assert.equal(cfAssets.ok, true);
  assert.deepEqual(JSON.parse(cfAssets.content).matches.map((m) => m.file), ['assets/docs/note.txt']);

  // 1c. coder-tools glob_files 同样默认跳过 data/，显式 dir: "data" 放行
  const glRoot = JSON.parse((await reg.execute('glob_files', { pattern: '**/*', dir: '.' })).content);
  assert.deepEqual(glRoot.files, ['src/main.mjs']);
  const glData = JSON.parse((await reg.execute('glob_files', { pattern: '**/*.txt', dir: 'data' })).content);
  assert.deepEqual(glData.files, ['data/sessions/s1/log.txt']);

  // 1d. builtin grep/glob 默认跳过 data/，显式 path: "data/sessions" 放行
  const bGrepRoot = await reg.execute('grep', { pattern: 'SCAN_TOKEN_OK', path: '.' });
  assert.equal(bGrepRoot.ok, true);
  assert.ok(bGrepRoot.content.includes('src/main.mjs'));
  assert.equal(bGrepRoot.content.includes('data/sessions'), false);

  const bGrepData = await reg.execute('grep', { pattern: 'SCAN_TOKEN_OK', path: 'data/sessions' });
  assert.equal(bGrepData.ok, true);
  assert.ok(bGrepData.content.includes('data/sessions/s1/log.txt'));

  const bGlobData = await reg.execute('glob', { pattern: '**/*.txt', path: 'data/sessions' });
  assert.equal(bGlobData.ok, true);
  assert.ok(bGlobData.content.includes('data/sessions/s1/log.txt'));

  // 1e. 超短 timeoutMs 优雅截断 + 不阻塞事件循环
  const bulkDir = path.join(ws, 'bulk');
  fs.mkdirSync(bulkDir, { recursive: true });
  const bigLine = 'hello world padding '.repeat(400) + '\n';
  const bigBody = bigLine.repeat(20);
  for (let i = 0; i < 220; i++) {
    fs.writeFileSync(path.join(bulkDir, `f_${String(i).padStart(3, '0')}.txt`), bigBody, 'utf8');
  }

  let timerFired = false;
  const tickTimer = setTimeout(() => { timerFired = true; }, 1);
  const timedGrep = await reg.execute('grep_files', {
    pattern: 'NEVER_MATCH_ZZZ_999',
    dir: 'bulk',
    timeoutMs: 1,
  });
  await new Promise((r) => setTimeout(r, 10));
  clearTimeout(tickTimer);
  assert.equal(timerFired, true, '异步扫描不应阻塞事件循环定时器');
  assert.equal(timedGrep.ok, true);
  const timedData = JSON.parse(timedGrep.content);
  assert.equal(timedData.timedOut, true, '超短 timeoutMs 必须返回 timedOut: true');
  assert.equal(timedData.truncated, true, '超时必须同时返回 truncated: true');
  assert.equal(typeof timedData.scannedFiles, 'number');

  const timedBuiltinGrep = await reg.execute('grep', {
    pattern: 'NEVER_MATCH_ZZZ_999',
    path: 'bulk',
    timeoutMs: 1,
  });
  assert.equal(timedBuiltinGrep.ok, true);
  assert.ok(timedBuiltinGrep.content.includes('timedOut=true'), 'builtin grep 超时绝不冒充 0 命中: ' + timedBuiltinGrep.content);
});

// ─── 2. 磁盘格式化守卫精确正则 + core-entry RUNTIME_INFO 导出 ───────────────

test('2. 磁盘格式化守卫精确正则：放行 Format-List/Format-Table/--format，严拦 format C:/Format-Volume/Clear-Disk', () => {
  const coreSrc = fs.readFileSync(path.join(SRC_DIR, 'core-entry.mjs'), 'utf8');

  // 确认导出 RUNTIME_INFO
  assert.match(coreSrc, /export\s+const\s+RUNTIME_INFO\s*=/, 'core-entry.mjs 必须导出 RUNTIME_INFO');

  // 从 core-entry.mjs 提取真实 DANGEROUS_SHELL_RE 进行精准行为校验
  const m = /const\s+DANGEROUS_SHELL_RE\s*=\s*(\/[^\n]+\/[a-z]*);/.exec(coreSrc);
  assert.ok(m, 'core-entry.mjs 中应定义 DANGEROUS_SHELL_RE');
  const lastSlash = m[1].lastIndexOf('/');
  const re = new RegExp(m[1].slice(1, lastSlash), m[1].slice(lastSlash + 1));

  // 合法常用命令：全部放行
  const safeCommands = [
    'Get-Process | Format-List Name, Id',
    'Get-ChildItem | Format-Table -AutoSize',
    'git log -n 5 --format=%H',
    'npm run format',
    'node --format=json script.mjs',
  ];
  for (const cmd of safeCommands) {
    assert.equal(re.test(cmd), false, `不应误杀合法命令: ${cmd}`);
  }

  // 危险命令：全部严拦
  const dangerousCommands = [
    'format C:',
    'format D: /q /y',
    'format.com E: /fs:ntfs',
    'format C:/q',
    'Format-Volume -DriveLetter D -FileSystem NTFS',
    'Clear-Disk -Number 1 -RemoveData',
    'rd /s /q C:\\temp',
    'del /f /s /q D:\\data',
  ];
  for (const cmd of dangerousCommands) {
    assert.equal(re.test(cmd), true, `必须拦截危险命令: ${cmd}`);
  }
});

// ─── 3. run_shell PowerShell UTF-8 EncodedCommand 通道 + 守卫不可绕过 ───────

test('3. run_shell(shell="powershell") 正确运行嵌套引号与中文 UTF-8 命令，且守卫不可绕过', async (t) => {
  const ws = makeTmpDir('as-v429-ps-');
  t.after(() => rmDir(ws));

  const reg = new ToolRegistry();
  registerBuiltins(reg, { workspace: ws });

  // 挂载与 core-entry.mjs 同源的精确守卫
  const coreSrc = fs.readFileSync(path.join(SRC_DIR, 'core-entry.mjs'), 'utf8');
  const m = /const\s+DANGEROUS_SHELL_RE\s*=\s*(\/[^\n]+\/[a-z]*);/.exec(coreSrc);
  const lastSlash = m[1].lastIndexOf('/');
  const dangerRe = new RegExp(m[1].slice(1, lastSlash), m[1].slice(lastSlash + 1));
  reg.guard((exec) => {
    if (exec.name === 'run_shell' && dangerRe.test(String(exec.args?.command || ''))) {
      return '守卫拒绝：危险磁盘命令';
    }
    return undefined;
  });

  // schema 校验
  const shellSchema = reg.tools.get('run_shell')?.parameters?.properties?.shell;
  assert.deepEqual(shellSchema?.enum, ['cmd', 'powershell']);

  // PowerShell 含嵌套引号、管道 Format-List 与中文 UTF-8
  const psRes = await reg.execute('run_shell', {
    shell: 'powershell',
    command: '$msg = "中文测试：\'单引号\' 与 ""双引号"""; Write-Output $msg; [pscustomobject]@{Item="Agent";Ok=$true} | Format-List',
  });
  assert.equal(psRes.ok, true, 'PowerShell 执行应成功: ' + (psRes.error || psRes.content));
  assert.ok(psRes.content.includes('中文测试：\'单引号\' 与 "双引号"'), '中文与嵌套引号不得乱码或损坏: ' + psRes.content);
  assert.ok(psRes.content.includes('Agent'), 'Format-List 输出中文应清晰完整: ' + psRes.content);
  assert.ok(psRes.content.includes('[exit 0]'));

  // 守卫作用于原始 command，shell="powershell" 不可绕过
  const blocked = await reg.execute('run_shell', {
    shell: 'powershell',
    command: 'Format-Volume -DriveLetter Z -Confirm:$false',
  });
  assert.equal(blocked.ok, false);
  assert.equal(blocked.denied, true);

  // 非法 shell 参数拒绝
  const badShell = await reg.execute('run_shell', { shell: 'fish', command: 'echo hi' });
  assert.equal(badShell.ok, false);
});

// ─── 4. ToolLog JS 侧三层防落空 ─────────────────────────────────────────────

test('4a. 持久性门闩：durable:false 绝不折叠为 [TOOL_REF]；durable:true 正常折叠并透传 providerCallId', async (t) => {
  const dir = makeTmpDir('as-v429-durable-');
  t.after(() => rmDir(dir));

  const bigOutput = Array.from({ length: 120 }, (_, i) => `export const row_${i} = "payload_${i}";`).join('\n');
  const bigWriteArg = Array.from({ length: 100 }, (_, i) => `const line_${i} = ${i};`).join('\n');

  const runWithClient = async (sid, client) => {
    const store = new SessionStore(dir);
    store.create(dir, null, { id: sid });
    const tools = new ToolRegistry();
    tools.register({
      name: 'read_big',
      effect: 'read',
      digest: { kind: 'file-read', targetArgs: ['path'], foldPolicy: 'turn-end' },
      handler: () => bigOutput,
    });
    tools.register({
      name: 'write_big',
      effect: 'write',
      digest: { kind: 'file-edit', targetArgs: ['path'], foldPolicy: 'turn-end' },
      handler: () => 'ok',
    });

    let step = 0;
    const mockLlm = {
      protocol: 'openai',
      async chatRetry() {
        step += 1;
        if (step === 1) {
          return {
            text: '',
            reasoning: '',
            toolCalls: [
              { id: 'call_orig_read', name: 'read_big', args: { path: 'src/big.mjs' } },
              { id: 'call_orig_write', name: 'write_big', args: { path: 'src/out.mjs', content: bigWriteArg } },
            ],
          };
        }
        return { text: 'done', reasoning: '', toolCalls: [] };
      },
    };
    const loop = new AgentLoop({
      store,
      llm: mockLlm,
      tools,
      config: { huanqi: { processGuard: false }, persona: { files: [] } },
    });
    loop.__toolLogClient = client;
    store.append(sid, FRAME.USER, { text: '测试折叠门闩' });
    await loop.turn(sid, () => {}, { autoCompact: false });
    return store.load(sid).frames;
  };

  // Case 1: durable: false 内存桩 -> 绝不折叠成 [TOOL_REF] / [FOLDED_ARG]，保留内联并标非持久
  const memClient = createToolLogClient({ getKernel: () => null, fallbackStub: createInMemoryToolLogStub() });
  const framesNonDurable = await runWithClient('s_nondurable', memClient);
  const ndReadRes = framesNonDurable.find((f) => f.type === FRAME.TOOL_RESULT && f.callId === 'call_orig_read');
  const ndWriteCall = framesNonDurable.find((f) => f.type === FRAME.TOOL_CALL && f.callId === 'call_orig_write');
  assert.ok(ndReadRes);
  assert.equal(ndReadRes.folded, false, 'durable:false 严禁折叠');
  assert.equal(ndReadRes.toolLogDurable, false, '应标注 toolLogDurable:false');
  assert.equal(ndReadRes.content.startsWith('[TOOL_REF '), false, '绝不生成重启即失效的死指针');
  assert.ok(ndReadRes.content.includes('row_119'), '应保留内联内容');
  assert.equal(ndWriteCall.argsFolded, undefined, 'durable:false 入参也不得折叠');
  assert.equal(ndWriteCall.args.content, bigWriteArg);

  // Case 2: durable: true 模拟 Rust 内核 -> 正常折叠，且透传原始 providerCallId
  const putPayloads = [];
  const mockKernel = {
    isReady: () => true,
    async toolLogsPut(rec) {
      putPayloads.push(rec);
      return {
        ok: true,
        durable: true,
        ptr: `tool:202612p1:${rec.sessionId}#call=${rec.callId}`,
        shardId: '202612p1',
        storageCallId: rec.callId,
      };
    },
  };
  const durableClient = createToolLogClient({ getKernel: () => mockKernel });
  const framesDurable = await runWithClient('s_durable', durableClient);
  const dReadRes = framesDurable.find((f) => f.type === FRAME.TOOL_RESULT && f.callId === 'call_orig_read');
  assert.ok(dReadRes);
  assert.equal(dReadRes.folded, true, 'durable:true 应正常折叠');
  assert.ok(dReadRes.content.startsWith('[TOOL_REF tool:202612p1:s_durable#call=call_orig_read'));
  const readPut = putPayloads.find((p) => p.toolName === 'read_big');
  assert.ok(readPut);
  assert.equal(readPut.providerCallId, 'call_orig_read', '必须透传原始未加 ~hash 后缀的 providerCallId');
  assert.ok(readPut.callId.startsWith('call_orig_read~'), 'storage callId 仍带 ~hash 防覆写');
});

test('4b. formatTargetArgs 永不截断 80+ 字符 ptr；tool_log_read foldPolicy=never、frames.jsonl 回退与 AMBIGUOUS 透传', async (t) => {
  const dir = makeTmpDir('as-v429-tlr-');
  t.after(() => rmDir(dir));

  // 1) formatTargetArgs 保留完整 80+ 字符 ptr（显式 targetArgs 与 auto 模式）
  const longToolPtr = 'tool:202612p1:s_very_long_session_identifier_20261216#call=call_abc123456789~deadbeef1234:args.content';
  const longV4Ptr = 'v4log:s_very_long_session_identifier_20261216_extra_segment#seq=123456:args.payload_body';
  const longIdxPtr = 'idx:echo_source_long_identifier_20261216:summary_segment_alpha_beta_gamma_delta_999999';
  assert.ok(longToolPtr.length > 85);
  assert.ok(longV4Ptr.length > 80);

  const t1 = formatTargetArgs({ ptr: longToolPtr, mode: 'slice' }, ['ptr', 'mode'], 'text');
  assert.ok(t1.includes(longToolPtr), 'targetArgs 中 ptr 绝不能被截断: ' + t1);
  assert.equal(t1.includes('...'), false);

  const t2 = formatTargetArgs({ ref: longV4Ptr }, ['ref'], 'text');
  assert.ok(t2.includes(longV4Ptr), 'v4log: 前缀值绝不能被截断: ' + t2);

  const t3 = formatTargetArgs({ target: longIdxPtr }, [], 'auto');
  assert.ok(t3.includes(longIdxPtr), 'auto 模式中 idx: 指针绝不能被丢弃或截断: ' + t3);

  const compactPtr = renderToolPointer({
    ptr: 'tool:202612p1:s1#call=c1',
    toolName: 'tool_log_read',
    ok: true,
    origBytes: 1024,
    origLines: 20,
    targetLine: t1,
    summary: 'ok',
    compact: true,
  });
  assert.ok(compactPtr.includes(longToolPtr), 'compact 指针渲染也不得截断 targetLine 中的完整 ptr');

  // 2) tool_log_read 禁止二次套娃：foldPolicy === 'never'
  const def = createToolLogReadDef();
  assert.equal(def.digest.foldPolicy, 'never', 'tool_log_read 必须声明 foldPolicy="never"');
  assert.equal(resolveKnownToolDigest('tool_log_read').foldPolicy, 'never', 'resolveKnownToolDigest 也必须对齐 foldPolicy="never"');

  // 3) tool: 主查询未命中时，安全回退到同一会话 frames.jsonl 中 toolPtr === ptr 且含原始结果的帧
  const store = new SessionStore(dir);
  const sid = 's_fb_01';
  store.create(dir, null, { id: sid });
  const ptrWithInline = `tool:202612p1:${sid}#call=c_inline~aabbccddeeff`;
  const ptrDeadOnly = `tool:202612p1:${sid}#call=c_dead~112233445566`;

  store.append(sid, FRAME.TOOL_CALL, { callId: 'c_inline', name: 'read_file', toolPtr: ptrWithInline, args: { path: 'a.mjs', content: 'RAW_ARG_SECRET_LINE' } });
  store.append(sid, FRAME.TOOL_RESULT, {
    callId: 'c_inline',
    name: 'read_file',
    toolPtr: ptrWithInline,
    ok: true,
    folded: false,
    content: 'line1_alpha\nline2_FRAMES_FALLBACK_HIT\nline3_omega',
    inlineContent: 'line1_alpha\nline2_FRAMES_FALLBACK_HIT\nline3_omega',
  });
  store.append(sid, FRAME.TOOL_RESULT, {
    callId: 'c_dead',
    name: 'read_file',
    toolPtr: ptrDeadOnly,
    ok: true,
    folded: true,
    content: `[TOOL_REF ${ptrDeadOnly} | read_file | ok | 2KB/50L]`,
  });

  // 客户端主查询一律 NOT_FOUND（模拟重启后内存桩丢失）
  const emptyClient = createToolLogClient({ getKernel: () => null, fallbackStub: createInMemoryToolLogStub() });
  const reg = new ToolRegistry();
  registerToolLogReadTool(reg, { getClient: () => emptyClient, store });

  const fbSlice = await reg.execute('tool_log_read', { ptr: ptrWithInline, mode: 'slice', startLine: 2, limit: 1 });
  assert.equal(fbSlice.ok, true);
  assert.equal(fbSlice.rawResult.ok, true);
  assert.equal(fbSlice.rawResult.source, 'frames-fallback');
  assert.ok(fbSlice.rawResult.text.includes('line2_FRAMES_FALLBACK_HIT'));

  const fbGrep = await reg.execute('tool_log_read', { ptr: ptrWithInline, mode: 'grep', pattern: 'FRAMES_FALLBACK_HIT' });
  assert.equal(fbGrep.rawResult.ok, true);
  assert.equal(fbGrep.rawResult.source, 'frames-fallback');
  assert.equal(fbGrep.rawResult.totalHits, 1);

  const fbArgs = await reg.execute('tool_log_read', { ptr: `${ptrWithInline}:args.content`, mode: 'args' });
  assert.equal(fbArgs.rawResult.ok, true);
  assert.equal(fbArgs.rawResult.source, 'frames-fallback');
  assert.ok(fbArgs.rawResult.text.includes('RAW_ARG_SECRET_LINE'));

  // 帧里只有 [TOOL_REF] 占位符（无真实原文）→ 绝不把占位符当原文，返回明确 TOOL_LOG_UNAVAILABLE
  const deadRes = await reg.execute('tool_log_read', { ptr: ptrDeadOnly, mode: 'slice' });
  assert.equal(deadRes.rawResult.ok, false);
  assert.equal(deadRes.rawResult.code, 'TOOL_LOG_UNAVAILABLE');

  // 4) AMBIGUOUS 透传（不吞掉歧义候选）
  const ambigClient = {
    async slice() {
      return {
        ok: false,
        code: 'AMBIGUOUS',
        error: 'multiple matching records for callId',
        candidates: [
          `tool:202612p1:${sid}#call=c_1~111111111111`,
          `tool:202612p1:${sid}#call=c_1~222222222222`,
        ],
      };
    },
  };
  const regAmbig = new ToolRegistry();
  registerToolLogReadTool(regAmbig, { getClient: () => ambigClient, store });
  const ambigRes = await regAmbig.execute('tool_log_read', { ptr: `tool:202612p1:${sid}#call=c_1`, mode: 'slice' });
  assert.equal(ambigRes.rawResult.ok, false);
  assert.equal(ambigRes.rawResult.code, 'AMBIGUOUS');
  assert.equal(ambigRes.rawResult.ambiguous, true);
  assert.equal(ambigRes.rawResult.candidates.length, 2);

  // 4b) Rust 409 AMBIGUOUS_CALL_ID 回执完整透传，不被吞掉或改写为 TOOL_LOG_UNAVAILABLE
  const ambigCallIdClient = {
    async slice() {
      return {
        ok: false,
        code: 'AMBIGUOUS_CALL_ID',
        error: 'multiple records share bare call_id; provide disambiguated ptr',
        candidates: [
          `tool:202612p1:${sid}#call=c_dup~aaaa1111bbbb`,
          `tool:202612p1:${sid}#call=c_dup~cccc2222dddd`,
        ],
      };
    },
  };
  const regAmbigCallId = new ToolRegistry();
  registerToolLogReadTool(regAmbigCallId, { getClient: () => ambigCallIdClient, store });
  const ambigCallIdRes = await regAmbigCallId.execute('tool_log_read', { ptr: `tool:202612p1:${sid}#call=c_dup`, mode: 'slice' });
  assert.equal(ambigCallIdRes.rawResult.ok, false);
  assert.equal(ambigCallIdRes.rawResult.code, 'AMBIGUOUS_CALL_ID');
  assert.equal(ambigCallIdRes.rawResult.ambiguous, true);
  assert.deepEqual(ambigCallIdRes.rawResult.candidates, [
    `tool:202612p1:${sid}#call=c_dup~aaaa1111bbbb`,
    `tool:202612p1:${sid}#call=c_dup~cccc2222dddd`,
  ]);
});

// ─── 5. 运行态自知 + FocusState 幽灵清理 + context.mjs 原生 s_* 水位接入 ─────

test('5. 运行态静态自知、FocusState 幽灵文件清理与 context.mjs 原生 s_* 水位接入', async (t) => {
  const dir = makeTmpDir('as-v429-runtime-');
  const ws = makeTmpDir('as-v429-focus-ws-');
  t.after(() => {
    clearNativePressureReaders();
    rmDir(dir);
    rmDir(ws);
  });

  // 5a. FocusState 幽灵清理单元测试
  fs.mkdirSync(path.join(ws, 'src'), { recursive: true });
  fs.writeFileSync(path.join(ws, 'src', 'alive.mjs'), 'export const a = 1;\n', 'utf8');

  const st = createEmptyFocusState('s_ghost_1');
  st.activeFiles = [
    { id: 'file:src/alive.mjs', path: 'src/alive.mjs', op: 'write', touchedAt: 100, pinned: false },
    { id: 'file:src/deleted-unpinned.mjs', path: 'src/deleted-unpinned.mjs', op: 'write', touchedAt: 200, pinned: false },
    { id: 'file:src/deleted-pinned.mjs', path: 'src/deleted-pinned.mjs', op: 'read', touchedAt: 300, pinned: true },
  ];

  const pruned = await pruneMissingActiveFiles(st, ws, 8);
  assert.deepEqual(
    pruned.activeFiles.map((f) => ({ path: f.path, pinned: f.pinned, missing: Boolean(f.missing) })),
    [
      { path: 'src/alive.mjs', pinned: false, missing: false },
      { path: 'src/deleted-pinned.mjs', pinned: true, missing: true },
    ],
    '已删除的非 pinned 文件必须被自动剔除；pinned 且已删除的文件必须保留并标 missing:true'
  );
  const rendered = renderFocusState(pruned);
  assert.equal(rendered.text.includes('deleted-unpinned.mjs'), false);
  assert.ok(rendered.text.includes('deleted-pinned.mjs') && rendered.text.includes('missing'));

  // 5b. AgentLoop 静态运行态自知 + 回合渲染 FocusState 前自动清理幽灵 + 原生 s_* 水位接入
  clearNativePressureReaders();
  const store = new SessionStore(dir);
  const sid = 's_native_vitals_01';
  store.create(dir, null, { id: sid });
  saveFocusState(store, sid, st);

  let capturedTail = '';
  const mockLlm = {
    protocol: 'openai',
    async chatRetry(_msgs, _specs, _onDelta, _tries, callOpts) {
      capturedTail = callOpts?.runtimeTail?.text || '';
      return {
        text: 'ok',
        reasoning: '',
        toolCalls: [],
        usage: {
          protocol: 'openai',
          inputTokens: 24680,
          outputTokens: 120,
          cacheReadTokens: 12000,
          cacheHitRatio: 0.486,
        },
      };
    },
  };
  const tools = new ToolRegistry();
  const loop = new AgentLoop({
    store,
    llm: mockLlm,
    tools,
    config: { workspace: ws, huanqi: { processGuard: false }, persona: { files: [] } },
  });

  // 静态系统提示含运行态版本与源码目录，且多次调用稳定不变
  const sys1 = loop.systemPrompt(sid);
  const sys2 = loop.systemPrompt(sid);
  assert.equal(sys1, sys2, '静态系统提示跨次调用必须逐字节稳定');
  const expectedRuntimeLine = `AgentSoul runtime v${PKG_VERSION} · source=${SRC_DIR}`;
  assert.ok(sys1.includes(expectedRuntimeLine), `静态系统提示必须包含 "${expectedRuntimeLine}"`);

  // 仅写入本地预算时 -> source: 'local_budget_estimate'
  loop.recordSessionBudget(sid, {
    kept: 2,
    keptTokens: 500,
    totalTokens: 1500,
    calibratedTotalTokens: 1850,
    budgetTokens: 96000,
    contextWindow: 128000,
    watermarkRatio: 0.02,
  });
  const pBudget = nativePressure(sid);
  assert.equal(pBudget.ok, true);
  assert.equal(pBudget.source, 'local_budget_estimate');
  assert.equal(pBudget.tokens, 1850);
  assert.equal(pBudget.window, 128000);

  // 跑完一轮拿到真实 provider usage 后 -> 优先返回 source: 'provider_usage'，且 FocusState 幽灵已清理
  store.append(sid, FRAME.USER, { text: '核查幽灵文件与真实引擎水位' });
  await loop.turn(sid, () => {}, { autoCompact: false });

  assert.equal(capturedTail.includes('deleted-unpinned.mjs'), false, '渲染 FocusState 前必须已剔除非 pinned 幽灵文件');
  assert.ok(capturedTail.includes('deleted-pinned.mjs'), 'pinned 且已删除文件应保留在渲染结果中');
  const reloadedFocus = loadFocusState(store, sid);
  assert.equal(reloadedFocus.activeFiles.some((f) => f.path === 'src/deleted-unpinned.mjs'), false);

  const pUsage = nativePressure(sid);
  assert.equal(pUsage.ok, true);
  assert.equal(pUsage.source, 'provider_usage');
  assert.equal(pUsage.tokens, 24680);
  assert.equal(pUsage.cacheReadTokens, 12000);

  // 注销读取器后再查应明确返回 ok:false
  const customDispose = registerNativePressureReader((id) => (id === 's_custom' ? { budget: { calibratedTotalTokens: 42, contextWindow: 8192 } } : null));
  assert.equal(nativePressure('s_custom').tokens, 42);
  customDispose();
  assert.equal(nativePressure('s_custom').ok, false);

  // P1-2 回归：主循环 pinNativePressure:true 在 20 个短命 AgentLoop 冲击后绝不被驱逐，dispose() 后正确注销
  clearNativePressureReaders();
  const pinnedLoop = new AgentLoop({
    store,
    llm: mockLlm,
    tools,
    config: { workspace: ws, huanqi: { processGuard: false }, persona: { files: [] } },
    pinNativePressure: true,
  });
  const pinnedSid = 's_pinned_main_loop';
  pinnedLoop.recordSessionBudget(pinnedSid, {
    kept: 4,
    keptTokens: 1200,
    totalTokens: 7777,
    calibratedTotalTokens: 7777,
    budgetTokens: 96000,
    contextWindow: 128000,
    watermarkRatio: 0.08,
  });

  for (let i = 0; i < 20; i += 1) {
    const shortLoop = new AgentLoop({
      store,
      llm: mockLlm,
      tools,
      config: { workspace: ws, huanqi: { processGuard: false }, persona: { files: [] } },
    });
    shortLoop.recordSessionBudget(`s_ephemeral_${i}`, {
      calibratedTotalTokens: 100 + i,
      contextWindow: 32000,
    });
  }

  const afterChurn = nativePressure(pinnedSid);
  assert.equal(afterChurn.ok, true, '20 个短命 loop 后 pinned 主 loop 水位读取器必须仍存活');
  assert.equal(afterChurn.tokens, 7777);
  assert.equal(nativePressure('s_ephemeral_19').ok, true, '最新的短命 loop 应仍可读');
  assert.equal(nativePressure('s_ephemeral_0').ok, false, '最早的非 pinned 短命 loop 应被淘汰');

  pinnedLoop.dispose();
  pinnedLoop.dispose(); // 幂等
  assert.equal(nativePressure(pinnedSid).ok, false, '主 loop dispose() 后应正确注销 pinned 水位读取器');
});
