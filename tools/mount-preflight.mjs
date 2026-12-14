// 挂载预演 —— 模拟 DSH 启动时对 MCP server 的完整调用序列，逐项计时
//
// ★ 2026-12-14（根治 Issue #60）：
//   1. 永远在 os.tmpdir() 下创建独占临时空库（mkdtempSync），绝不触碰或删除用户已有 data/sessions/preflight-1；
//   2. 子进程强制注入 SOUL_STDIO_MODE=standalone 与隔离 AGENT_SOUL_HOME / AGENT_SOUL_DATA；
//   3. 严格校验 JSON-RPC m.error、MCP m.result.isError 与写入样本的真实读回及落盘；
//   4. 修复 waitFor 超时 ReferenceError（method 未定义）与子进程提前退出僵等；
//   5. 等待子进程彻底退出后再清理临时目录，任何失败严格返回非零退出码（process.exitCode = 1）。

import { spawn } from 'node:child_process';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

const ROOT = path.resolve(fileURLToPath(new URL('..', import.meta.url)));
const SESSION = 'preflight-1';
const STEP_TIMEOUT_MS = (() => {
  const raw = Number(process.env.PREFLIGHT_STEP_TIMEOUT_MS);
  return Number.isFinite(raw) && raw > 0 ? Math.floor(raw) : 30000;
})();

function extractToolText(msg) {
  const content = msg && msg.result && Array.isArray(msg.result.content) ? msg.result.content : [];
  return content
    .map((c) => (c && typeof c.text === 'string' ? c.text : ''))
    .filter(Boolean)
    .join('\n');
}

function assertRpcOk(stepName, msg) {
  if (!msg || typeof msg !== 'object') {
    throw new Error(stepName + ' 返回了空响应');
  }
  if (msg.error) {
    const code = msg.error.code !== undefined ? msg.error.code : 'UNKNOWN';
    const message = msg.error.message || JSON.stringify(msg.error);
    throw new Error(stepName + ' JSON-RPC 错误 (' + code + '): ' + message);
  }
  if (!msg.result || typeof msg.result !== 'object') {
    throw new Error(stepName + ' 响应缺少 result 字段');
  }
  if (msg.result.isError === true) {
    const detail = extractToolText(msg).trim() || JSON.stringify(msg.result);
    throw new Error(stepName + ' MCP 返回 isError=true: ' + detail);
  }
  return msg.result;
}

async function waitChildExit(child, timeoutMs) {
  if (!child || child.exitCode !== null || child.signalCode !== null) return true;
  return new Promise((resolve) => {
    let settled = false;
    const done = (ok) => {
      if (settled) return;
      settled = true;
      clearTimeout(timer);
      child.off('close', onClose);
      child.off('exit', onExit);
      resolve(ok);
    };
    const onClose = () => done(true);
    const onExit = () => done(true);
    const timer = setTimeout(() => done(false), timeoutMs);
    if (typeof timer.unref === 'function') timer.unref();
    child.once('close', onClose);
    child.once('exit', onExit);
  });
}

async function stopChildCleanly(child) {
  if (!child) return;
  try {
    if (child.stdin && !child.stdin.destroyed) child.stdin.end();
  } catch {}
  const graceful = await waitChildExit(child, 3000);
  if (!graceful && child.exitCode === null && child.signalCode === null) {
    try { child.kill(); } catch {}
    await waitChildExit(child, 3000);
  }
}

async function removeDirWithRetry(dirPath, retries = 10) {
  if (!dirPath || !fs.existsSync(dirPath)) return;
  let lastErr = null;
  for (let i = 0; i < retries; i++) {
    try {
      fs.rmSync(dirPath, { recursive: true, force: true });
      if (!fs.existsSync(dirPath)) return;
    } catch (e) {
      lastErr = e;
    }
    await new Promise((r) => setTimeout(r, 80));
  }
  if (fs.existsSync(dirPath)) {
    throw new Error('清理临时目录失败: ' + dirPath + (lastErr ? ' (' + lastErr.message + ')' : ''));
  }
}

async function runPreflight() {
  const tmpHome = fs.mkdtempSync(path.join(os.tmpdir(), 'agent-soul-preflight-'));
  const dataDir = path.join(tmpHome, 'data');
  fs.mkdirSync(dataDir, { recursive: true });
  const dataArg = dataDir.replace(/\\/g, '/');
  const homeArg = tmpHome.replace(/\\/g, '/');
  const sessionDir = path.join(dataDir, 'sessions', SESSION);

  const sampleMarker = 'preflight-sample-' + process.pid + '-' + Date.now().toString(36);
  const sampleText = '挂载预演：宿主写进来的第一帧。' + sampleMarker;

  let child = null;
  let cleanupError = null;
  let mainError = null;

  try {
    child = spawn(process.execPath, ['src/adapters/mcp.mjs'], {
      cwd: ROOT,
      stdio: ['pipe', 'pipe', 'pipe'],
      env: {
        ...process.env,
        SOUL_STDIO_MODE: 'standalone',
        AGENT_SOUL_HOME: homeArg,
        AGENT_SOUL_DATA: dataArg,
      },
    });

    const pending = new Map();
    const earlyMessages = new Map();
    let stdoutBuf = '';
    let childClosed = false;
    let childCloseReason = '';

    const rejectAllPending = (err) => {
      for (const [, waiter] of pending) {
        clearTimeout(waiter.timer);
        waiter.reject(err);
      }
      pending.clear();
    };

    child.stdout.setEncoding('utf8');
    child.stdout.on('data', (chunk) => {
      stdoutBuf += chunk;
      let nl;
      while ((nl = stdoutBuf.indexOf('\n')) >= 0) {
        const line = stdoutBuf.slice(0, nl).trim();
        stdoutBuf = stdoutBuf.slice(nl + 1);
        if (!line) continue;
        let msg;
        try { msg = JSON.parse(line); } catch { continue; }
        if (msg && msg.id !== undefined && msg.id !== null) {
          const waiter = pending.get(msg.id);
          if (waiter) {
            pending.delete(msg.id);
            clearTimeout(waiter.timer);
            waiter.resolve(msg);
          } else {
            earlyMessages.set(msg.id, msg);
          }
        }
      }
    });

    child.stderr.on('data', (d) => {
      process.stderr.write('[srv] ' + d.toString());
    });

    child.on('error', (err) => {
      childClosed = true;
      childCloseReason = '子进程启动错误: ' + String((err && err.message) || err);
      rejectAllPending(new Error(childCloseReason));
    });

    child.on('close', (code, signal) => {
      childClosed = true;
      childCloseReason = 'MCP 子进程意外退出 (code=' + String(code) + ', signal=' + String(signal) + ')';
      rejectAllPending(new Error(childCloseReason));
    });

    let seq = 0;
    function rpc(method, params) {
      const id = ++seq;
      const startedAt = Date.now();
      child.stdin.write(JSON.stringify({ jsonrpc: '2.0', id, method, params }) + '\n');
      return { id, startedAt };
    }

    function waitFor(id, label, ms = STEP_TIMEOUT_MS) {
      if (earlyMessages.has(id)) {
        const hit = earlyMessages.get(id);
        earlyMessages.delete(id);
        return Promise.resolve(hit);
      }
      if (childClosed) {
        return Promise.reject(new Error(childCloseReason || ('MCP 子进程已退出，无法等待 ' + label)));
      }
      return new Promise((resolve, reject) => {
        const timer = setTimeout(() => {
          pending.delete(id);
          reject(new Error('超时 (' + ms + 'ms): ' + label + ' (id=' + id + ')'));
        }, ms);
        if (typeof timer.unref === 'function') timer.unref();
        pending.set(id, { resolve, reject, timer });
      });
    }

    const rows = [];
    async function step(name, method, params) {
      const { id, startedAt } = rpc(method, params);
      const msg = await waitFor(id, method + ' [' + name + ']');
      assertRpcOk(name, msg);
      rows.push([name, Date.now() - startedAt]);
      return msg;
    }

    // DSH 启动时会走的序列
    await step('① initialize（握手）', 'initialize', {
      protocolVersion: '2024-11-05',
      capabilities: {},
      clientInfo: { name: 'dsh-preflight', version: '1' },
    });
    await step('② tools/list（拿工具清单）', 'tools/list', {});

    // 宿主第一次真正用工具
    await step('③ soul_persona（取人格）', 'tools/call', { name: 'soul_persona', arguments: {} });
    await step('④ soul_index（写一帧）', 'tools/call', {
      name: 'soul_index',
      arguments: { session: SESSION, type: 'user', text: sampleText },
    });

    const recallFirstMsg = await step('⑤ soul_recall（第一次检索，建索引并验读回）', 'tools/call', {
      name: 'soul_recall',
      arguments: { query: sampleMarker },
    });
    const recallFirstText = extractToolText(recallFirstMsg);
    if (!recallFirstText.includes(sampleMarker)) {
      throw new Error('首次 soul_recall 未读回本次写入的真实样本标记: ' + sampleMarker);
    }

    const recallSecondMsg = await step('⑥ soul_recall（第二次，索引已建好）', 'tools/call', {
      name: 'soul_recall',
      arguments: { query: '挂载预演' },
    });
    const recallSecondText = extractToolText(recallSecondMsg);
    if (!recallSecondText.includes(sampleMarker)) {
      throw new Error('第二次 soul_recall 未读回本次写入的真实样本正文: ' + sampleMarker);
    }

    const sessionsMsg = await step('⑦ soul_sessions（列会话）', 'tools/call', {
      name: 'soul_sessions',
      arguments: { limit: 10 },
    });
    const sessionsText = extractToolText(sessionsMsg);
    if (!sessionsText.includes(SESSION)) {
      throw new Error('soul_sessions 未返回隔离预演会话: ' + SESSION);
    }

    await step('⑧ soul_health（健康）', 'tools/call', { name: 'soul_health', arguments: {} });

    const total = rows.reduce((s, r) => s + r[1], 0);
    console.log('');
    console.log('=== 挂载预演（模拟 DSH 启动序列）===');
    console.log('');
    console.log('  隔离目录 ' + tmpHome);
    console.log('  数据目录 ' + dataDir + '（独占临时空库，SOUL_STDIO_MODE=standalone）');
    console.log('');
    for (const [name, ms] of rows) {
      const bar = '█'.repeat(Math.min(40, Math.max(1, Math.round(ms / 60))));
      console.log('  ' + name.padEnd(36) + String(ms).padStart(6) + 'ms  ' + bar);
    }
    console.log('');
    console.log('  合计 ' + total + 'ms');
    console.log('');

    // 判定输出
    const initMs = rows[0][1];
    const firstRecallMs = rows[4][1];
    const secondRecallMs = rows[5][1];
    console.log('  判据:');
    console.log('    握手 < 1000ms      ' + (initMs < 1000 ? '✓ ' + initMs + 'ms' : '✗ ' + initMs + 'ms'));
    console.log('    第二次检索 < 500ms  ' + (secondRecallMs < 500 ? '✓ ' + secondRecallMs + 'ms' : '✗ ' + secondRecallMs + 'ms'));
    console.log('    首次检索 ≤ 5000ms   ' + (firstRecallMs <= 5000 ? '✓ ' + firstRecallMs + 'ms（建索引）' : '✗ ' + firstRecallMs + 'ms'));
    console.log('');

    // 检查写入的帧真落盘了，且包含本次写入的真实样本
    const framesFile = path.join(sessionDir, 'frames.jsonl');
    if (!fs.existsSync(framesFile)) {
      throw new Error('落盘校验失败：找不到 ' + framesFile);
    }
    const rawFrames = fs.readFileSync(framesFile, 'utf8');
    const frameCount = rawFrames.split('\n').filter(Boolean).length;
    if (frameCount < 2 || !rawFrames.includes(sampleText)) {
      throw new Error('落盘校验失败：帧数=' + frameCount + '，未包含预期样本正文');
    }
    console.log('  落盘校验: ' + SESSION + ' 有 ' + frameCount + ' 帧且样本已读回 ✓');
  } catch (err) {
    mainError = err;
  } finally {
    await stopChildCleanly(child);
    try {
      await removeDirWithRetry(tmpHome);
    } catch (e) {
      cleanupError = e;
    }
  }

  if (mainError) {
    console.error('[mount-preflight] 失败: ' + String((mainError && mainError.message) || mainError));
    process.exitCode = 1;
  }
  if (cleanupError) {
    console.error('[mount-preflight] 清理异常: ' + String((cleanupError && cleanupError.message) || cleanupError));
    process.exitCode = 1;
  }
}

await runPreflight();
