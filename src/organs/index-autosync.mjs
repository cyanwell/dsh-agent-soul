// 自动建索引 / 增量同步 v4 会话索引（2026-12-02 审阅补）
// ============================================================================
// ★ 为什么要有：/api/search 依赖 <memory 库>/meta.sqlite，而那个库**只有 tools/db-sync.mjs 会建**。
//   README 的装配步骤里专门有一条「漏了这步，检索一定 503」—— 让每个新用户手动跑一条命令，
//   而程序自己完全知道库在不在。现在 core 启动后自己跑：
//     · 首轮：启动后 firstDelayMs（默认 15 秒，让服务先起来）跑一次 db-sync --incr
//       （库不存在时 --incr 等于全量：游标为空，自动建库 + migrate）；
//     · 之后每 intervalMin 分钟增量一次（默认 10）；
//     · 子进程里跑 —— 写库不占 core 的事件循环（与 echo-live 同一取舍）；
//     · 同一时刻只跑一个；关机时收掉子进程。
//   关掉：config.index.autoSync = false。手动：node tools/db-sync.mjs（仍然可用）。
import fs from 'node:fs';
import path from 'node:path';
import { spawn } from 'node:child_process';

export const INDEX_AUTOSYNC_DEFAULTS = Object.freeze({ autoSync: true, intervalMin: 10, firstDelayMs: 15000 });

export function indexAutoSyncSettings(config) {
  const c = (config && config.index) || {};
  const num = (v, d) => (Number.isFinite(Number(v)) && Number(v) > 0 ? Number(v) : d);
  return {
    autoSync: c.autoSync === undefined ? INDEX_AUTOSYNC_DEFAULTS.autoSync : c.autoSync !== false,
    intervalMin: num(c.intervalMin, INDEX_AUTOSYNC_DEFAULTS.intervalMin),
    firstDelayMs: c.firstDelayMs === 0 ? 0 : num(c.firstDelayMs, INDEX_AUTOSYNC_DEFAULTS.firstDelayMs),
  };
}

/**
 * @param {{ root: string, config: object, dbPath: string, log?: Function, spawnImpl?: Function, execPath?: string, env?: object }} o
 */
export function createIndexAutoSync({ root, config, dbPath, log = () => {}, spawnImpl = spawn, execPath = process.execPath, env = process.env }) {
  const S = indexAutoSyncSettings(config);
  const script = path.join(root, 'tools', 'db-sync.mjs');
  const st = {
    enabled: S.autoSync, intervalMin: S.intervalMin, script, dbPath,
    running: false, runs: 0, lastReason: null, lastStartedAt: null, lastFinishedAt: null,
    lastExitCode: null, lastDurationMs: null, lastSummary: null, lastError: null,
  };
  let child = null;
  let timer = null;
  let firstTimer = null;

  /** 立即跑一次（已在跑就返回 false，不叠加）。 */
  function runOnce(reason = 'manual') {
    if (st.running) return { started: false, reason: 'ALREADY_RUNNING' };
    if (!fs.existsSync(script)) {
      st.lastError = '找不到 ' + script + '（发布包应包含 tools/db-sync.mjs）';
      return { started: false, reason: 'SCRIPT_MISSING' };
    }
    st.running = true;
    st.runs += 1;
    st.lastReason = reason;
    st.lastStartedAt = new Date().toISOString();
    st.lastError = null;
    const t0 = Date.now();
    let out = '';
    try {
      child = spawnImpl(execPath, [script, '--incr'], { cwd: root, env, windowsHide: true, stdio: ['ignore', 'pipe', 'pipe'] });
    } catch (e) {
      st.running = false;
      st.lastError = String((e && e.message) || e);
      return { started: false, reason: 'SPAWN_FAILED', error: st.lastError };
    }
    const keep = (b) => { out = (out + String(b)).slice(-4000); };
    if (child.stdout) child.stdout.on('data', keep);
    if (child.stderr) child.stderr.on('data', keep);
    child.on('error', (e) => { st.lastError = String((e && e.message) || e); });
    child.on('close', (code) => {
      st.running = false;
      child = null;
      st.lastExitCode = code;
      st.lastFinishedAt = new Date().toISOString();
      st.lastDurationMs = Date.now() - t0;
      const lines = out.split(/\r?\n/).map((s) => s.trim()).filter(Boolean);
      st.lastSummary = lines.slice(-3).join(' | ').slice(0, 600) || null;
      if (code !== 0 && !st.lastError) st.lastError = 'db-sync 退出码 ' + code + (st.lastSummary ? '：' + st.lastSummary : '');
      log((code === 0 ? '索引同步完成' : '索引同步失败') + '（' + reason + '，' + st.lastDurationMs + 'ms）' + (st.lastSummary ? '：' + st.lastSummary : ''));
    });
    return { started: true };
  }

  function start() {
    if (!S.autoSync) { log('自动建索引已关（config.index.autoSync=false）'); return false; }
    const missing = !fs.existsSync(dbPath);
    if (missing) log('索引库还不存在 —— ' + Math.round(S.firstDelayMs / 1000) + ' 秒后自动建（' + dbPath + '）');
    firstTimer = setTimeout(() => runOnce(missing ? 'first-build' : 'startup'), S.firstDelayMs);
    if (firstTimer.unref) firstTimer.unref();
    timer = setInterval(() => runOnce('interval'), S.intervalMin * 60000);
    if (timer.unref) timer.unref();
    return true;
  }

  function stop() {
    if (firstTimer) clearTimeout(firstTimer);
    if (timer) clearInterval(timer);
    firstTimer = null;
    timer = null;
    if (child) { try { child.kill(); } catch {} }
  }

  function view() {
    return { ...st, dbExists: fs.existsSync(dbPath), dbBytes: fs.existsSync(dbPath) ? fs.statSync(dbPath).size : 0 };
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
  if (!autoSync) return send(503, { ok: false, error: 'INDEX_AUTOSYNC_UNAVAILABLE' });
  if (p === '/api/index/status') {
    if (req.method !== 'GET') return send(405, { ok: false, error: 'METHOD_NOT_ALLOWED' });
    return send(200, { ok: true, ...autoSync.view() });
  }
  if (req.method !== 'POST') return send(405, { ok: false, error: 'METHOD_NOT_ALLOWED' });
  const r = autoSync.runOnce('manual');
  return send(r.started ? 202 : 409, { ok: r.started, ...r });
}
