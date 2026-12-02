// 自动建索引 / 增量同步 v4 会话索引（2026-12-02 审阅补）
// ============================================================================
// ★ 为什么要有：/api/search 依赖 <memory 库>/meta.sqlite，而那个库**只有 tools/db-sync.mjs 会建**。
//   README 的装配步骤里专门有一条「漏了这步，检索一定 503」—— 让每个新用户手动跑一条命令，
//   而程序自己完全知道库在不在。现在 core 启动后自己跑：
//     · 首轮：启动后 firstDelayMs（默认 15 秒，让服务先起来）跑一次 db-sync --incr
//       （库不存在时 db-sync 会作废旧游标、从头建库 + migrate）；
//     · 之后每 intervalMin 分钟增量一次（默认 10）；
//     · 子进程里跑 —— 写库不占 core 的事件循环（与 echo-live 同一取舍）；
//     · 同一时刻只跑一个；关机时收掉子进程。
//   关掉：config.index.autoSync = false。手动：node tools/db-sync.mjs（仍然可用）。
//
// ★ 2026-12-02 复核修：
//   · 子进程的库路径由 core 指定（AGENT_SOUL_META_DB / AGENT_SOUL_DATA）—— 两边绝不会算出两本库；
//   · 子进程不解 DPAPI 秘密（AGENT_SOUL_NO_SECRETS=1，也不继承 AGENT_SOUL_KEY）—— 建索引用不到 key；
//   · 子进程知道父进程是谁（AGENT_SOUL_PARENT）：core 崩了，它在下一个检查点自己停（不留锁库的孤儿）；
//     core 正常退出时也在 process 'exit' 上把它杀掉；
//   · 单次最多跑 timeoutMs（默认 30 分钟），超时杀掉并记成失败；
//   · AGENT_SOUL_SYNC=off（隔离测试用的「不许后台写」开关）同样关掉定时；手动「立即同步」不受影响；
//   · 状态口里的路径把用户目录换成 ~（这个口不要 token）。
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { spawn } from 'node:child_process';

export const INDEX_AUTOSYNC_DEFAULTS = Object.freeze({ autoSync: true, intervalMin: 10, firstDelayMs: 15000, timeoutMs: 30 * 60 * 1000 });

const OFF_WORDS = new Set(['false', '0', 'off', 'no']);
/** 与 write-manifest.mjs 的 syncDisabled() 同一组取值，只是读注入的 env（测试要能传）。 */
function syncOffIn(env) {
  const v = env && env.AGENT_SOUL_SYNC;
  return OFF_WORDS.has(String(v == null ? '' : v).trim().toLowerCase());
}
function boolOf(v, d) {
  if (v === undefined || v === null || v === '') return d;
  if (typeof v === 'string') return !OFF_WORDS.has(v.trim().toLowerCase());
  return v !== false && v !== 0;
}
function numIn(v, d, min, max) {
  if (v === undefined || v === null || typeof v === 'boolean') return d;
  if (typeof v === 'string' && v.trim() === '') return d;
  const n = Number(typeof v === 'string' ? v.trim() : v);
  if (!Number.isFinite(n)) return d;
  return Math.min(max, Math.max(min, n));
}

export function indexAutoSyncSettings(config) {
  const c = (config && config.index) || {};
  return {
    autoSync: boolOf(c.autoSync, INDEX_AUTOSYNC_DEFAULTS.autoSync),
    // 设置页的范围是 1–1440 分钟；手写 0 / 负数 / 字符串都收进范围（以前 0.0001 会变成每 6 毫秒一轮）
    intervalMin: numIn(c.intervalMin, INDEX_AUTOSYNC_DEFAULTS.intervalMin, 1, 1440),
    firstDelayMs: numIn(c.firstDelayMs, INDEX_AUTOSYNC_DEFAULTS.firstDelayMs, 0, 10 * 60 * 1000),
    timeoutMs: numIn(c.timeoutMs, INDEX_AUTOSYNC_DEFAULTS.timeoutMs, 60 * 1000, 6 * 60 * 60 * 1000),
  };
}

/** 把用户目录换成 ~（Windows 上大小写与斜杠方向都不敏感）。 */
export function redactHome(s, home = os.homedir()) {
  const text = String(s == null ? '' : s);
  if (!home) return text;
  const esc = (x) => x.replace(/[.*+?^${}()|[\]\\]/g, '\\$&');
  const variants = new Set([home, home.replace(/\\/g, '/'), home.replace(/\//g, '\\')]);
  let out = text;
  for (const v of variants) out = out.replace(new RegExp(esc(v), process.platform === 'win32' ? 'gi' : 'g'), '~');
  return out;
}

/** 子进程输出里挑最能说明问题的几行：失败时优先带「错误」字样的行。 */
function summarize(out, failed) {
  const lines = String(out || '').split(/\r?\n/).map((s) => s.trim()).filter(Boolean);
  if (!lines.length) return null;
  if (failed) {
    const errs = lines.filter((l) => /error|失败|错误|Error|ERR_|SQLITE_|STORE_BUSY/i.test(l));
    if (errs.length) return errs.slice(-3).join(' | ').slice(0, 600);
  }
  return lines.slice(-3).join(' | ').slice(0, 600);
}

/**
 * @param {{ root: string, config: object, dbPath: string, log?: Function, spawnImpl?: Function, execPath?: string, env?: object, processRef?: object }} o
 */
export function createIndexAutoSync({ root, config, dbPath, log = () => {}, spawnImpl = spawn, execPath = process.execPath, env = process.env, processRef = process }) {
  const S = indexAutoSyncSettings(config);
  const script = path.join(root, 'tools', 'db-sync.mjs');
  const st = {
    enabled: S.autoSync, intervalMin: S.intervalMin, script, dbPath,
    running: false, runs: 0, lastReason: null, lastStartedAt: null, lastFinishedAt: null,
    lastExitCode: null, lastDurationMs: null, lastSummary: null, lastError: null, lastTimedOut: false,
    scheduled: false, scheduleOffReason: null,
  };
  let child = null;
  let timer = null;
  let firstTimer = null;
  let killTimer = null;
  let stopped = false;
  const killChild = () => { if (child) { try { child.kill(); } catch {} } };

  function childEnv() {
    const e = { ...env };
    delete e.AGENT_SOUL_KEY;                    // 建索引用不到 key，不让它进子进程
    e.AGENT_SOUL_META_DB = dbPath;              // 两边同一本库：不让子进程自己再算一遍
    if (config && config.dataDir) e.AGENT_SOUL_DATA = config.dataDir;
    e.AGENT_SOUL_NO_SECRETS = '1';
    e.AGENT_SOUL_PARENT = String(processRef.pid);
    return e;
  }

  /** 立即跑一次（已在跑就返回 false，不叠加）。 */
  function runOnce(reason = 'manual') {
    if (stopped) return { started: false, reason: 'STOPPED' };
    if (st.running) return { started: false, reason: 'ALREADY_RUNNING' };
    if (!fs.existsSync(script)) {
      st.lastError = '找不到 tools/db-sync.mjs（发布包应包含它）';
      return { started: false, reason: 'SCRIPT_MISSING' };
    }
    st.running = true;
    st.runs += 1;
    st.lastReason = reason;
    st.lastStartedAt = new Date().toISOString();
    st.lastError = null;
    st.lastTimedOut = false;
    const t0 = Date.now();
    let out = '';
    try {
      child = spawnImpl(execPath, [script, '--incr'], { cwd: root, env: childEnv(), windowsHide: true, stdio: ['ignore', 'pipe', 'pipe'] });
    } catch (e) {
      st.running = false;
      child = null;
      st.lastError = String((e && e.message) || e);
      return { started: false, reason: 'SPAWN_FAILED', error: st.lastError };
    }
    const keep = (b) => { out = (out + String(b)).slice(-8000); };
    if (child.stdout) child.stdout.on('data', keep);
    if (child.stderr) child.stderr.on('data', keep);
    child.on('error', (e) => { st.lastError = String((e && e.message) || e); });
    killTimer = setTimeout(() => {
      st.lastTimedOut = true;
      log('索引同步超过 ' + Math.round(S.timeoutMs / 60000) + ' 分钟，强制结束（下一轮从游标继续）');
      killChild();
    }, S.timeoutMs);
    if (killTimer.unref) killTimer.unref();
    child.on('close', (code) => {
      if (killTimer) { clearTimeout(killTimer); killTimer = null; }
      st.running = false;
      child = null;
      st.lastExitCode = code;
      st.lastFinishedAt = new Date().toISOString();
      st.lastDurationMs = Date.now() - t0;
      const failed = code !== 0;
      st.lastSummary = summarize(out, failed);
      if (st.lastTimedOut) st.lastError = 'TIMEOUT：超过 ' + Math.round(S.timeoutMs / 60000) + ' 分钟被结束';
      else if (failed && !st.lastError) st.lastError = 'db-sync 退出码 ' + code + (st.lastSummary ? '：' + st.lastSummary : '');
      if (!stopped) log((failed ? '索引同步失败' : '索引同步完成') + '（' + reason + '，' + st.lastDurationMs + 'ms）' + (st.lastSummary ? '：' + st.lastSummary : ''));
    });
    return { started: true };
  }

  function start() {
    if (!S.autoSync) { st.scheduleOffReason = 'config.index.autoSync=false'; log('自动建索引已关（config.index.autoSync=false）'); return false; }
    if (syncOffIn(env)) { st.scheduleOffReason = 'AGENT_SOUL_SYNC=off'; log('自动建索引的定时已关（AGENT_SOUL_SYNC=off）；「立即同步」仍可手动触发'); return false; }
    const missing = !fs.existsSync(dbPath);
    if (missing) log('索引库还不存在 —— ' + Math.round(S.firstDelayMs / 1000) + ' 秒后自动建（' + redactHome(dbPath) + '）');
    firstTimer = setTimeout(() => runOnce(missing ? 'first-build' : 'startup'), S.firstDelayMs);
    if (firstTimer.unref) firstTimer.unref();
    timer = setInterval(() => runOnce('interval'), S.intervalMin * 60000);
    if (timer.unref) timer.unref();
    st.scheduled = true;
    return true;
  }

  function stop() {
    stopped = true;
    st.scheduled = false;
    if (firstTimer) clearTimeout(firstTimer);
    if (timer) clearInterval(timer);
    if (killTimer) clearTimeout(killTimer);
    firstTimer = null;
    timer = null;
    killTimer = null;
    killChild();
    try { processRef.removeListener('exit', killChild); } catch {}
  }

  // core 不论怎么退出（正常 / 未捕获异常 / process.exit），都不留下还在写库的子进程
  try { processRef.once('exit', killChild); } catch {}

  function view() {
    let dbExists = false, dbBytes = 0;
    try { const s = fs.statSync(dbPath); dbExists = s.isFile(); dbBytes = s.size; } catch {}
    return {
      ...st,
      script: path.relative(root, script) || script,
      dbPath: redactHome(dbPath),
      lastSummary: st.lastSummary ? redactHome(st.lastSummary) : null,
      lastError: st.lastError ? redactHome(st.lastError) : null,
      dbExists, dbBytes,
    };
  }

  return { start, stop, runOnce, view, settings: S };
}

/** GET /api/index/status（只读）与 POST /api/index/sync（立即同步，需主 token —— 见 auth.mjs）。 */
export function handleIndexApi(req, res, p, autoSync) {
  if (p !== '/api/index/status' && p !== '/api/index/sync') return false;
  const send = (code, obj) => {
    const body = JSON.stringify(obj);
    res.writeHead(code, { 'Content-Type': 'application/json; charset=utf-8', 'Cache-Control': 'no-store', 'Content-Length': Buffer.byteLength(body) });
    res.end(body);
    return true;
  };
  if (!autoSync) return send(503, { ok: false, error: 'INDEX_AUTOSYNC_UNAVAILABLE', hint: '托管预检或只读模式下不自动建索引' });
  if (p === '/api/index/status') {
    if (req.method !== 'GET') return send(405, { ok: false, error: 'METHOD_NOT_ALLOWED' });
    try { return send(200, { ok: true, ...autoSync.view() }); }
    catch (e) { return send(500, { ok: false, error: 'INDEX_STATUS_FAILED', detail: redactHome(String((e && e.message) || e)).slice(0, 200) }); }
  }
  if (req.method !== 'POST') return send(405, { ok: false, error: 'METHOD_NOT_ALLOWED' });
  let r;
  try { r = autoSync.runOnce('manual'); }
  catch (e) { return send(500, { ok: false, error: 'INDEX_SYNC_FAILED', detail: redactHome(String((e && e.message) || e)).slice(0, 200) }); }
  if (r.started) return send(202, { ok: true, ...r });
  const code = r.reason === 'ALREADY_RUNNING' ? 409 : (r.reason === 'STOPPED' ? 503 : 500);
  return send(code, { ok: false, ...r, ...(r.error ? { error: r.reason, detail: redactHome(r.error) } : {}) });
}
