#!/usr/bin/env node
// run-selftests-gate.mjs —— AgentSoul 全量自测扫描与门禁脚本
//
// 用法：
//   node tools/run-selftests-gate.mjs                       # 跑全部 tools/*selftest*.mjs
//   node tools/run-selftests-gate.mjs --json                # 输出结构化 JSON（total/ok/suspicious/crashed/results）
//   node tools/run-selftests-gate.mjs --filter=echo         # 按文件名子串过滤
//   node tools/run-selftests-gate.mjs --timeout=30000       # 单条超时（默认 30000ms）
//   node tools/run-selftests-gate.mjs --concurrency=4       # 并发度（默认 4）
//   node tools/run-selftests-gate.mjs --max-crashed=0 --max-non-ok=5
import fs from 'node:fs';
import path from 'node:path';
import { spawn, spawnSync } from 'node:child_process';
import { fileURLToPath } from 'node:url';

const HERE = path.dirname(fileURLToPath(import.meta.url));
const REPO_ROOT = path.resolve(HERE, '..');

function parseArgs(argv) {
  const opts = {
    json: false,
    verbose: false,
    filter: '',
    only: [],
    timeoutMs: 30000,
    concurrency: 4,
    maxCrashed: null,
    maxNonOk: null,
    outFile: '',
  };
  for (const a of argv) {
    if (a === '--json') opts.json = true;
    else if (a === '--verbose' || a === '-v') opts.verbose = true;
    else if (a.startsWith('--filter=')) opts.filter = a.slice('--filter='.length).trim().toLowerCase();
    else if (a.startsWith('--only=')) opts.only = a.slice('--only='.length).split(',').map((s) => s.trim()).filter(Boolean);
    else if (a.startsWith('--timeout=')) opts.timeoutMs = Math.max(1000, Number(a.slice('--timeout='.length)) || 30000);
    else if (a.startsWith('--concurrency=')) opts.concurrency = Math.max(1, Math.min(16, Number(a.slice('--concurrency='.length)) || 4));
    else if (a.startsWith('--max-crashed=')) opts.maxCrashed = Number(a.slice('--max-crashed='.length));
    else if (a.startsWith('--max-non-ok=')) opts.maxNonOk = Number(a.slice('--max-non-ok='.length));
    else if (a.startsWith('--out=')) opts.outFile = a.slice('--out='.length).trim();
  }
  return opts;
}

function listSelftests(opts) {
  let files = fs.readdirSync(HERE)
    .filter((f) => /^(?:.*-)?selftest\.mjs$/i.test(f))
    .sort((a, b) => a.localeCompare(b));
  if (opts.only.length > 0) {
    const set = new Set(opts.only.map((x) => path.basename(x).toLowerCase()));
    files = files.filter((f) => set.has(f.toLowerCase()));
  }
  if (opts.filter) {
    files = files.filter((f) => f.toLowerCase().includes(opts.filter));
  }
  return files;
}

function tailText(text, maxLines = 12, maxChars = 1200) {
  const lines = String(text || '').replace(/\r\n/g, '\n').split('\n').filter((l) => l.trim().length > 0);
  const sliced = lines.slice(-maxLines).join('\n');
  return sliced.length > maxChars ? sliced.slice(-maxChars) : sliced;
}

export function classifyResult({ exitCode, signal, timedOut, stdout, stderr }) {
  if (timedOut) return { status: 'crashed', reason: 'timeout' };
  if (signal) return { status: 'crashed', reason: 'signal:' + signal };
  if (exitCode !== 0) return { status: 'crashed', reason: 'exit:' + exitCode };

  const out = String(stdout || '');
  const err = String(stderr || '');
  const combined = (out + '\n' + err).trim();

  if (!combined) return { status: 'suspicious', reason: 'empty-output' };

  // 检查 stderr 是否有未预期的 Node/断言异常堆栈
  if (/(?:AssertionError|UnhandledPromiseRejection|TypeError:|ReferenceError:|SyntaxError:|RangeError:)/m.test(err)) {
    return { status: 'suspicious', reason: 'stderr-exception' };
  }

  // 检查 stdout/stderr 中是否存在明确的失败统计（例如 "1 failed" / "failed: 2" / "FAIL:" / "✗ "）
  const outLines = out.replace(/\r\n/g, '\n').split('\n');
  for (const rawLine of outLines) {
    const line = rawLine.trim();
    if (!line) continue;
    // 以通过勾号或 PASS 开头的单用例描述行（如 "✓ stats.failed +1 failed=1" / "✔ 连接失败：ECONNREFUSED"）不是失败行
    const isPassPrefixed = /^(?:PASS\b|\[PASS\]|✓|✔|√|✅|ok\b)/i.test(line);
    if (isPassPrefixed) continue;

    // 汇总或独立行中的非零失败数
    const failCountMatch = line.match(/\b(\d+)\s+failed\b/i)
      || line.match(/\bfailed\s*[:=]\s*(\d+)\b/i)
      || line.match(/失败\s*(\d+)\s*项?/);
    if (failCountMatch && Number(failCountMatch[1]) > 0) {
      return { status: 'suspicious', reason: 'nonzero-failed-count:' + line.slice(0, 120) };
    }
    if (/^(?:\[?FAIL\]?|✗|✘|❌|not ok\b)/i.test(line) || /\bFAILED\b/.test(line)) {
      if (!/PASS\b/.test(line)) {
        return { status: 'suspicious', reason: 'failure-marker:' + line.slice(0, 120) };
      }
    }
    if (/\b(?:HTTP\s+401|status\s*[:=]\s*401|Unauthorized|ECONNREFUSED|EADDRINUSE)\b/i.test(line)) {
      if (!/expected/i.test(line) && !/PASS\b/.test(line)) {
        return { status: 'suspicious', reason: 'runtime-error-marker:' + line.slice(0, 120) };
      }
    }
  }

  // 检查是否整个测试被跳过（有 SKIP 标记但没有任何 PASS）
  const hasPassSignal = /(?:\bPASS(?:ED)?\b|\bOK\b|✓|✅|通过|passed|all checks|verified|succeeded|"ok"\s*:\s*true)/i.test(out);
  const hasSkipLine = /(?:^|\n)\s*(?:\[?SKIP(?:PED)?\]?|SKIP\s*:)/im.test(combined);
  if (hasSkipLine && !hasPassSignal) {
    return { status: 'suspicious', reason: 'skipped-without-pass' };
  }
  if (!hasPassSignal) {
    return { status: 'suspicious', reason: 'no-pass-signal' };
  }

  // 检查 stderr 是否有明显错误输出（非 ExperimentalWarning / DeprecationWarning）
  const errMeaningful = err
    .replace(/\r\n/g, '\n')
    .split('\n')
    .map((l) => l.trim())
    .filter((l) => l && !/ExperimentalWarning|DeprecationWarning|SQLite is an experimental feature|^\(Use `node --trace-warnings/i.test(l));
  if (errMeaningful.length > 0 && /(?:error|fail|denied|unauthorized|enoent|eaddrinuse|econnrefused|401)/i.test(errMeaningful.join('\n'))) {
    // 有些测试故意检验 stderr 行为或记录非致命 info，只在看起来像真实失败时标 suspicious
    const joinedErr = errMeaningful.join(' | ');
    if (!/\bPASS\b/i.test(joinedErr)) {
      return { status: 'suspicious', reason: 'stderr-error:' + joinedErr.slice(0, 140) };
    }
  }

  return { status: 'ok', reason: '' };
}

function runOne(file, timeoutMs) {
  return new Promise((resolve) => {
    const abs = path.join(HERE, file);
    const t0 = Date.now();
    const child = spawn(process.execPath, [abs], {
      cwd: REPO_ROOT,
      env: { ...process.env },
      stdio: ['ignore', 'pipe', 'pipe'],
      windowsHide: true,
    });

    let stdout = '';
    let stderr = '';
    let timedOut = false;
    let settled = false;

    const MAX_CAPTURE = 512 * 1024;
    child.stdout.on('data', (d) => {
      if (stdout.length < MAX_CAPTURE) stdout += d.toString('utf8');
    });
    child.stderr.on('data', (d) => {
      if (stderr.length < MAX_CAPTURE) stderr += d.toString('utf8');
    });

    const killTree = () => {
      if (process.platform === 'win32' && child.pid) {
        try { spawnSync('taskkill', ['/PID', String(child.pid), '/T', '/F'], { stdio: 'ignore', windowsHide: true, timeout: 5000 }); } catch {}
      }
      try { child.kill('SIGKILL'); } catch {}
      try { child.stdout && child.stdout.destroy(); } catch {}
      try { child.stderr && child.stderr.destroy(); } catch {}
    };

    const timer = setTimeout(() => {
      timedOut = true;
      killTree();
      setTimeout(() => finish(-1, 'SIGKILL'), 500);
    }, timeoutMs);

    const finish = (exitCode, signal) => {
      if (settled) return;
      settled = true;
      clearTimeout(timer);
      const durationMs = Date.now() - t0;
      const verdict = classifyResult({ exitCode, signal, timedOut, stdout, stderr });
      resolve({
        file,
        status: verdict.status,
        reason: verdict.reason,
        exitCode,
        signal: signal || null,
        timedOut,
        durationMs,
        stdoutTail: tailText(stdout),
        stderrTail: tailText(stderr),
      });
    };

    child.on('error', (err) => {
      stderr += '\n' + String(err.stack || err.message || err);
      finish(-1, null);
    });
    child.on('close', (code, signal) => finish(code, signal));
  });
}

async function runPool(items, concurrency, worker) {
  const results = new Array(items.length);
  let cursor = 0;
  async function next() {
    while (true) {
      const idx = cursor++;
      if (idx >= items.length) return;
      results[idx] = await worker(items[idx], idx);
    }
  }
  const workers = Array.from({ length: Math.min(concurrency, items.length) }, () => next());
  await Promise.all(workers);
  return results;
}

async function main() {
  const opts = parseArgs(process.argv.slice(2));
  const files = listSelftests(opts);
  const t0 = Date.now();
  const results = await runPool(files, opts.concurrency, (f) => runOne(f, opts.timeoutMs));
  const durationMs = Date.now() - t0;

  const ok = results.filter((r) => r.status === 'ok').length;
  const suspicious = results.filter((r) => r.status === 'suspicious').length;
  const crashed = results.filter((r) => r.status === 'crashed').length;
  const nonOk = suspicious + crashed;

  const summary = {
    total: results.length,
    ok,
    suspicious,
    crashed,
    nonOk,
    durationMs,
    timeoutMs: opts.timeoutMs,
    concurrency: opts.concurrency,
    results,
  };

  if (opts.outFile) {
    fs.mkdirSync(path.dirname(path.resolve(opts.outFile)), { recursive: true });
    fs.writeFileSync(opts.outFile, JSON.stringify(summary, null, 2) + '\n', 'utf8');
  }

  if (opts.json) {
    console.log(JSON.stringify(summary, null, 2));
  } else {
    console.log(
      `selftests gate: total=${summary.total} ok=${ok} suspicious=${suspicious} crashed=${crashed} (${(durationMs / 1000).toFixed(1)}s)`
    );
    const crashedList = results.filter((r) => r.status === 'crashed');
    if (crashedList.length) {
      console.log('\n── CRASHED (' + crashedList.length + ') ──');
      for (const r of crashedList) {
        console.log(`  [CRASH] ${r.file} (${r.reason}, ${r.durationMs}ms)`);
        const detail = (r.stderrTail || r.stdoutTail || '').split('\n').slice(-3).join(' | ');
        if (detail) console.log('          ' + detail.slice(0, 260));
      }
    }
    const suspList = results.filter((r) => r.status === 'suspicious');
    if (suspList.length) {
      console.log('\n── SUSPICIOUS (' + suspList.length + ') ──');
      for (const r of suspList) {
        console.log(`  [SUSP ] ${r.file} (${r.reason}, ${r.durationMs}ms)`);
        const detail = (r.stderrTail || r.stdoutTail || '').split('\n').slice(-2).join(' | ');
        if (detail) console.log('          ' + detail.slice(0, 260));
      }
    }
    if (opts.verbose) {
      console.log('\n── OK (' + ok + ') ──');
      for (const r of results.filter((x) => x.status === 'ok')) {
        console.log(`  [OK   ] ${r.file} (${r.durationMs}ms)`);
      }
    }
  }

  let failGate = false;
  if (opts.maxCrashed !== null && crashed > opts.maxCrashed) failGate = true;
  if (opts.maxNonOk !== null && nonOk > opts.maxNonOk) failGate = true;
  if (opts.maxCrashed === null && opts.maxNonOk === null && crashed > 0) failGate = true;
  process.exit(failGate ? 1 : 0);
}

if (process.argv[1] && path.resolve(process.argv[1]) === fileURLToPath(import.meta.url)) {
  await main();
}
