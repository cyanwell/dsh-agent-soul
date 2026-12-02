// 首启向导的后端（2026-12-02 审阅补）
// ============================================================================
// ★ 为什么要有：以前的「安装」是一份 900 行 README + 一段要复制给宿主会话的提示词：
//   手动建索引、去 git 仓库找插件、手填 targetSession、用一个读作者本机 QQ 配置的 start-soul.cmd 启动……
//   程序自己知道的事（库在不在、宿主连没连、插件在哪、有哪些 DSH 会话目录）不该让人去 README 里找。
//   /setup 页把这些放在一页里，每一步都给「现在的状态 + 一个按钮」。
//
//   GET  /api/setup/status    （主 token）向导需要的全部状态
//   POST /api/setup/complete  （主 token）标记完成：<dataDir>/setup-state.json
//   设置项的写入一律走既有的 POST /api/config（字段表与校验只有一份）。
//
// ★ 首页跳转只针对**真正的新安装**：没完成过向导、且一个会话都没有。老用户永远不会被拦。
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { DEV_PATHS, resolvePath, appRoot } from '../config.mjs';
import { effectiveSyncSourceRoot } from '../util/sync-root-policy.mjs';

export function setupStatePath(dataDir) { return path.join(dataDir || '.', 'setup-state.json'); }

export function readSetupState(dataDir) {
  try {
    const j = JSON.parse(fs.readFileSync(setupStatePath(dataDir), 'utf8'));
    return { completed: Boolean(j && j.completedAt), completedAt: (j && j.completedAt) || null };
  } catch { return { completed: false, completedAt: null }; }
}

export function markSetupComplete(dataDir, now = new Date()) {
  const f = setupStatePath(dataDir);
  fs.mkdirSync(path.dirname(f), { recursive: true });
  const tmp = f + '.tmp-' + process.pid;
  fs.writeFileSync(tmp, JSON.stringify({ completedAt: now.toISOString() }, null, 2), 'utf8');
  fs.renameSync(tmp, f);
  return readSetupState(dataDir);
}

/** 安装根：发布版的程序根是 <安装根>/app/<版本>；开发时就是仓库根。 */
export function installRootOf(root) {
  const parent = path.dirname(root);
  return path.basename(parent).toLowerCase() === 'app' ? path.dirname(parent) : root;
}

/**
 * 数会话（第二轮复核修：以前只数 sessions\ 下第一层子目录 —— DSH 的结构是 sessions\<工作区>\<会话>\，
 * 数出来的是工作区数）。只看目录与文件名（session.v4.jsonl.zstd 在不在），不读内容；最多看 2 万个目录。
 */
export function countSessionDirs(dir, limit = 20000) {
  let n = 0, looked = 0;
  const isSession = (d) => { try { return fs.existsSync(path.join(d, 'session.v4.jsonl.zstd')); } catch { return false; } };
  let top;
  try { top = fs.readdirSync(dir, { withFileTypes: true }).filter((d) => d.isDirectory()); } catch { return null; }
  for (const d1 of top) {
    const p1 = path.join(dir, d1.name);
    if (++looked > limit) break;
    if (isSession(p1)) { n++; continue; }   // 平铺的结构：sessions\<会话>\
    let sub = [];
    try { sub = fs.readdirSync(p1, { withFileTypes: true }).filter((d) => d.isDirectory()); } catch { continue; }
    for (const d2 of sub) {
      if (++looked > limit) break;
      if (isSession(path.join(p1, d2.name))) n++;
    }
  }
  return n;
}

/** DSH 会话目录的候选（只列出来让使用者挑 —— 不自动去读任何一个）。 */
export function dshSessionCandidates(config, env = process.env, home = os.homedir()) {
  const out = [];
  const seen = new Set();
  const add = (p, source) => {
    if (!p) return;
    const abs = path.resolve(String(p));
    const key = abs.toLowerCase();
    if (seen.has(key)) return;
    seen.add(key);
    const exists = fs.existsSync(abs) && fs.statSync(abs).isDirectory();
    out.push({ path: abs, source, exists, sessions: exists ? countSessionDirs(abs) : null });
  };
  // config 里的相对路径按安装根解析 —— 与 core-entry 用 resolvePath 的口径一致
  if (config && config.sync && typeof config.sync.sourceRoot === 'string' && config.sync.sourceRoot.trim()) {
    add(resolvePath(config.sync.sourceRoot.trim()), 'config');
  }
  add(DEV_PATHS.sessionRoot, 'dev-paths');
  if (env && env.DSH_HOME) add(path.join(env.DSH_HOME, 'sessions'), 'DSH_HOME');
  add(path.join(home, '.dsh', 'sessions'), 'DSH 默认位置');
  return out;
}

export function shouldRedirectToSetup({ dataDir, store }) {
  if (readSetupState(dataDir).completed) return false;
  try { return !(store && store.list().length > 0); } catch { return false; }
}

/**
 * 「已保存的」与「正在运行的」两份设置（2026-12-02 复核补）。
 * ★ 向导经 POST /api/config 写盘，但这些项都要重启才生效 —— 以前状态口回的是启动时的内存值，
 *   点完「不同步」刷新页面还显示旧选择，像是没保存上。现在两份都给，不一致就提示重启。
 */
/**
 * 只读配置文件里向导关心的两个键（mode、sync），config.json 之上叠 config.local.json（与 loadConfig 同一顺序）。
 * ★ 第二轮复核修：以前「已保存的」用的是 loadConfig() —— 它会套用环境变量（AGENT_SOUL_MODE 的值被当成已保存的模式，
 *   选「全部能力」保存后仍显示 memory 且不提示重启），而且每次都解一次 DPAPI 秘密（随包配置写着 dpapi: 引用，
 *   每刷新一次向导就同步跑一次 SecretStore.exe）。这里只做两次 JSON.parse。
 */
export function readSavedSetupSettings(root = appRoot()) {
  const out = { mode: undefined, sync: {} };
  for (const f of ['config.json', 'config.local.json']) {
    const p = path.join(root, f);
    if (!fs.existsSync(p)) continue;
    const j = JSON.parse(fs.readFileSync(p, 'utf8').replace(/^\ufeff/, ''));   // 解析失败由调用方报出来
    if (j && Object.prototype.hasOwnProperty.call(j, 'mode')) out.mode = j.mode;
    if (j && j.sync && typeof j.sync === 'object') out.sync = { ...out.sync, ...j.sync };
  }
  return out;
}

export function setupSettingsView(running, { load = readSavedSetupSettings, resolve = resolvePath, env = process.env } = {}) {
  let saved = running;
  let savedError = null;
  try { saved = load(); } catch (e) { savedError = String((e && e.message) || e).slice(0, 200); }
  const syncOf = (cfg) => {
    const eff = effectiveSyncSourceRoot(cfg, { resolve });
    return { enabled: !(cfg.sync && cfg.sync.enabled === false), configured: (cfg.sync && cfg.sync.sourceRoot) || null, sourceRoot: eff.sourceRoot || null, via: eff.via };
  };
  const savedSync = syncOf(saved);
  const runningSync = syncOf(running);
  // 运行中的同步还要看 AGENT_SOUL_SYNC=off（core 据此不起同步定时器）
  const envSyncOff = ['off', '0', 'false', 'no'].includes(String((env && env.AGENT_SOUL_SYNC) || '').trim().toLowerCase());
  if (envSyncOff) Object.assign(runningSync, { enabled: false, via: 'env-off' });
  const modeOf = (m) => (String(m || '').trim().toLowerCase() === 'memory' ? 'memory' : 'full');
  const savedMode = modeOf(saved.mode);
  const runningMode = modeOf(running.mode);
  const envMode = String((env && env.AGENT_SOUL_MODE) || '').trim();
  return {
    mode: savedMode,
    sync: savedSync,
    running: { mode: runningMode, sync: runningSync },
    // 环境变量盖过配置时，「已保存的」改了也不会生效 —— 说出来，不提示「重启后生效」
    ...(envMode ? { envOverride: { mode: modeOf(envMode), variable: 'AGENT_SOUL_MODE' } } : {}),
    restartRequired: (!envMode && savedMode !== runningMode) || savedSync.sourceRoot !== runningSync.sourceRoot,
    ...(savedError ? { savedError } : {}),
  };
}

export function handleSetupApi(req, res, p, { config, control, store, root }) {
  if (p !== '/api/setup/status' && p !== '/api/setup/complete') return false;
  const send = (code, obj) => {
    const body = JSON.stringify(obj);
    res.writeHead(code, { 'Content-Type': 'application/json; charset=utf-8', 'Cache-Control': 'no-store', 'Content-Length': Buffer.byteLength(body) });
    res.end(body);
    return true;
  };
  if (p === '/api/setup/complete') {
    if (req.method !== 'POST') return send(405, { ok: false, error: 'METHOD_NOT_ALLOWED' });
    return send(200, { ok: true, ...markSetupComplete(config.dataDir) });
  }
  if (req.method !== 'GET') return send(405, { ok: false, error: 'METHOD_NOT_ALLOWED' });
  let hosts = [];
  try { hosts = control && typeof control.snapshot === 'function' ? control.snapshot() : []; } catch { hosts = []; }
  let v4Sessions = 0;
  try { v4Sessions = store ? store.list().length : 0; } catch { v4Sessions = 0; }
  const installRoot = installRootOf(root);
  const pluginsDir = path.join(installRoot, 'plugins');
  const st = setupSettingsView(config);
  return send(200, {
    ok: true,
    ...readSetupState(config.dataDir),
    mode: st.mode,                       // 已保存的（重启后生效的）模式
    running: st.running,                 // 这次启动实际在用的
    restartRequired: st.restartRequired,
    ...(st.envOverride ? { envOverride: st.envOverride } : {}),
    ...(st.savedError ? { savedError: st.savedError } : {}),
    v4Sessions,
    host: { connected: hosts.length > 0, hosts: hosts.map((h) => ({ host: h.host, caps: h.caps })) },
    plugins: { dir: fs.existsSync(pluginsDir) ? pluginsDir : null, readme: fs.existsSync(path.join(pluginsDir, 'README.md')) ? path.join(pluginsDir, 'README.md') : null },
    // 候选里的「config」一项按已保存的值列（刚在向导里选的那一项要显示成已选）
    dsh: { ...st.sync, candidates: dshSessionCandidates({ sync: { sourceRoot: st.sync.configured } }) },
  });
}
