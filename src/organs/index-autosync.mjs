// 自动建索引 / 增量同步 v4 会话索引（移植自 PR #37 M6 + 单写者锁观测与首建回调加固）
// ============================================================================
// ★ 为什么要有：/api/search 依赖 <memory 库>/meta.sqlite，而那个库只有 tools/db-sync.mjs 会建。
//   core 启动后自己跑：
//     · 首轮：启动后 firstDelayMs（默认 15 秒，让服务先起来）跑一次 db-sync --incr；
//     · 之后每 intervalMin 分钟增量一次（默认 10）；
//     · 子进程里跑 —— 写库不占 core 的事件循环，且受 src/db/meta-lock.mjs 跨进程单写者锁保护；
//     · 首次建库完成（或每次成功同步）触发 onDbBuilt / onSynced 回调，通知 echo-live 重新评估就绪状态。
import fs from 'node:fs';
import path from 'node:path';
import { spawn } from 'node:child_process';
import { redactHome } from '../util/redact-home.mjs';
import { inspectMetaWriteLock } from '../db/meta-lock.mjs';

export const INDEX_AUTOSYNC_DEFAULTS = Object.freeze({ autoSync: true, intervalMin: 10, firstDelayMs: 15000, timeoutMs: 30 * 60 * 1000 });

const OFF_WORDS = new Set(['false', '0', 'off', 'no']);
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
    intervalMin: numIn(c.intervalMin, INDEX_AUTOSYNC_DEFAULTS.intervalMin, 1, 1440),
    firstDelayMs: numIn(c.firstDelayMs, INDEX_AUTOSYNC_DEFAULTS.firstDelayMs, 0, 10 * 60 * 1000),
    timeoutMs: numIn(c.timeoutMs, INDEX_AUTOSYNC_DEFAULTS.timeoutMs, 60 * 1000, 6 * 60 * 60 * 1000),
  };
}

export { redactHome };

function summarize(out, failed) {
  const lines = String(out || '')
    .split(/\r?\n/)
    .map((s) => s.trim())
    .filter((l) => l
      && !/^\(node:\d+\)\s*ExperimentalWarning:/i.test(l)
      && !/^\(Use `node --trace-warnings/i.test(l));
  if (!lines.length) return null;
  if (failed) {
    const errs = lines.filter((l) => /error|失败|错误|Error|ERR_|SQLITE_|STORE_BUSY|META_LOCK_BUSY/i.test(l));
    if (errs.length) return errs.slice(-3).join(' | ').slice(0, 600);
  }
  return lines.slice(-3).join(' | ').slice(0, 600);
}

/**
 * @param {{
 *   root: string,
 *   config: object,
 *   dbPath: string,
 *   log?: Function,
 *   onDbBuilt?: Function,
 *   onSynced?: Function,
 *   spawnImpl?: Function,
 *   execPath?: string,
 *   env?: object,
 *   processRef?: object,
 * }} o
 */
export function createIndexAutoSync({
  root,
  config,
  dbPath,
  log = () => {},
  onDbBuilt = null,
  onSynced = null,
  spawnImpl = spawn,
  execPath = process.execPath,
  env = process.env,
  processRef = process,
}) {
  const S = indexAutoSyncSettings(config);
  const script = path.join(root, 'tools', 'db-sync.mjs');
  const st = {
    enabled: S.autoSync, intervalMin: S.intervalMin, script, dbPath,
    running: false, runs: 0, lastReason: null, lastStartedAt: null, lastFinishedAt: null,
    lastExitCode: null, lastDurationMs: null, lastSummary: null, lastError: null, lastTimedOut: false,
    scheduled: false, scheduleOffReason: null, firstBuildNotified: false,
  };
  let child = null;
  let timer = null;
  let firstTimer = null;
  let killTimer = null;
  let stopped = false;
  const killChild = () => { if (child) { try { child.kill(); } catch {} } };

  function childEnv() {
    const e = { ...env };
    delete e.AGENT_SOUL_KEY;
    e.AGENT_SOUL_META_DB = dbPath;
    if (config && config.dataDir) e.AGENT_SOUL_DATA = config.dataDir;
    e.AGENT_SOUL_NO_SECRETS = '1';
    e.AGENT_SOUL_PARENT = String(processRef.pid);
    return e;
  }

  /** 立即跑一次（已在跑就返回 ALREADY_RUNNING，不叠加）。 */
  function runOnce(reason = 'manual') {
    if (stopped) return { started: false, reason: 'STOPPED' };
    if (st.running) return { started: false, reason: 'ALREADY_RUNNING' };
    if (!fs.existsSync(script)) {
      st.lastError = '找不到 tools/db-sync.mjs（发布包应包含它）';
      return { started: false, reason: 'SCRIPT_MISSING' };
    }
    const existedBefore = fs.existsSync(dbPath);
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
      if (!stopped) {
        log((failed ? '索引同步失败' : '索引同步完成') + '（' + reason + '，' + st.lastDurationMs + 'ms）' + (st.lastSummary ? '：' + st.lastSummary : ''));
        if (!failed) {
          const existsNow = fs.existsSync(dbPath);
          const isFirstBuild = (!existedBefore && existsNow) || (reason === 'first-build' && !st.firstBuildNotified);
          const info = { dbPath, reason, durationMs: st.lastDurationMs, firstBuild: isFirstBuild };
          if (isFirstBuild) {
            st.firstBuildNotified = true;
            if (typeof onDbBuilt === 'function') {
              try { onDbBuilt(info); } catch (e) { log('onDbBuilt 回调异常：' + String((e && e.message) || e).slice(0, 160)); }
            }
          }
          if (typeof onSynced === 'function') {
            try { onSynced(info); } catch (e) { log('onSynced 回调异常：' + String((e && e.message) || e).slice(0, 160)); }
          }
        }
      }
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

  try { processRef.once('exit', killChild); } catch {}

  function view() {
    let dbExists = false, dbBytes = 0;
    try { const s = fs.statSync(dbPath); dbExists = s.isFile(); dbBytes = s.size; } catch {}
    let writeLock = null;
    try {
      const l = inspectMetaWriteLock(dbPath);
      writeLock = { locked: l.locked, holder: l.holder ? { owner: l.holder.owner, pid: l.holder.pid } : null };
    } catch {}
    return {
      ...st,
      script: path.relative(root, script) || script,
      dbPath: redactHome(dbPath),
      lastSummary: st.lastSummary ? redactHome(st.lastSummary) : null,
      lastError: st.lastError ? redactHome(st.lastError) : null,
      dbExists, dbBytes,
      writeLock,
    };
  }

  return { start, stop, runOnce, view, settings: S };
}

/** GET /api/index/status（只读）与 POST /api/index/sync（立即同步，需主 token）。 */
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
