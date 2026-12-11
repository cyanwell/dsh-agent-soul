// 首启向导后端（2026-12-02）
// ============================================================================
//   GET  /api/setup/status    （主 token）首启状态判定：模型/本地免 key、灵魂目录/数据目录、同步候选、五平台宿主状态
//   POST /api/setup/save      （主 token）保存向导配置：模型/本地免 key/authStyle/灵魂目录/同步来源/宿主偏好（原子写 config.json）
//   POST /api/setup/complete  （主 token）标记向导完成：<dataDir>/setup-state.json（支持附带配置一并保存）
//
// ★ 完整灵魂形态：不提供精简模式（mode: memory），不拆外挂包。
// ★ 首页跳转只针对真正的新安装：没完成过向导、且一个会话都没有。老用户永远不会被拦。
import crypto from 'node:crypto';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { DEV_PATHS, resolvePath, appRoot, describeApiKeyRef } from '../config.mjs';
import { effectiveSyncSourceRoot } from '../util/sync-root-policy.mjs';
import { isKeylessProfile } from '../llm/client.mjs';
import { SUPPORTED_HOSTS } from './capabilities.mjs';

const VALID_AUTH_STYLES = new Set(['auto', 'bearer', 'x-api-key', 'api-key', 'query', 'none']);
const VALID_PROTOCOLS = new Set(['openai', 'anthropic', 'gemini']);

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
  const tmp = f + '.' + process.pid + '.' + crypto.randomBytes(6).toString('hex') + '.tmp';
  try {
    fs.writeFileSync(tmp, JSON.stringify({ completedAt: now.toISOString() }, null, 2), 'utf8');
    fs.renameSync(tmp, f);
  } catch (err) {
    try { if (fs.existsSync(tmp)) fs.unlinkSync(tmp); } catch {}
    throw err;
  }
  return readSetupState(dataDir);
}

/** 安装根：发布版的程序根是 <安装根>/app/<版本>；开发时就是仓库根。 */
export function installRootOf(root) {
  const parent = path.dirname(root);
  return path.basename(parent).toLowerCase() === 'app' ? path.dirname(parent) : root;
}

/** 数会话（DSH 结构 sessions/<工作区>/<会话>/ 或平铺 sessions/<会话>/），只看 session.v4.jsonl.zstd 是否存在。 */
export function countSessionDirs(dir, limit = 20000) {
  let n = 0, looked = 0;
  const isSession = (d) => { try { return fs.existsSync(path.join(d, 'session.v4.jsonl.zstd')); } catch { return false; } };
  let top;
  try { top = fs.readdirSync(dir, { withFileTypes: true }).filter((d) => d.isDirectory()); } catch { return null; }
  for (const d1 of top) {
    const p1 = path.join(dir, d1.name);
    if (++looked > limit) break;
    if (isSession(p1)) { n++; continue; }
    let sub = [];
    try { sub = fs.readdirSync(p1, { withFileTypes: true }).filter((d) => d.isDirectory()); } catch { continue; }
    for (const d2 of sub) {
      if (++looked > limit) break;
      if (isSession(path.join(p1, d2.name))) n++;
    }
  }
  return n;
}

/** DSH 会话目录候选（只列出来让使用者挑，不自动读任何一个）。 */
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
  if (config && config.sync && typeof config.sync.sourceRoot === 'string' && config.sync.sourceRoot.trim()) {
    add(resolvePath(config.sync.sourceRoot.trim()), 'config');
  }
  add(DEV_PATHS.sessionRoot, 'dev-paths');
  if (env && env.DSH_HOME) add(path.join(env.DSH_HOME, 'sessions'), 'DSH_HOME');
  add(path.join(home, '.dsh', 'sessions'), 'DSH 默认位置');
  return out;
}

const _setupDoneCache = new Set();

function hasAnySessionFast(store) {
  if (!store) return false;
  if (Array.isArray(store.listCache) && store.listCache.length > 0) return true;
  if (typeof store.root === 'string' && store.root) {
    let dir = null;
    try {
      dir = fs.opendirSync(store.root);
      let ent;
      while ((ent = dir.readSync()) !== null) {
        if (ent.isDirectory()) return true;
      }
      return false;
    } catch {
      // fall through to store.list() for custom/mock stores
    } finally {
      try { if (dir) dir.closeSync(); } catch {}
    }
  }
  try { return store.list().length > 0; } catch { return false; }
}

function hasExistingUserData(dataDir) {
  if (!dataDir) return false;
  try {
    const abs = path.resolve(String(dataDir));
    const secretsDir = path.join(abs, 'secrets');
    if (fs.existsSync(secretsDir) && fs.readdirSync(secretsDir).some((f) => f.toLowerCase().endsWith('.dpapi'))) {
      return true;
    }
    const metaFile = path.join(abs, 'meta.sqlite');
    if (fs.existsSync(metaFile) && fs.statSync(metaFile).size > 0) {
      return true;
    }
  } catch { /* ignore */ }
  return false;
}

export function shouldRedirectToSetup({ dataDir, store }) {
  const key = dataDir ? path.resolve(String(dataDir)) : '';
  if (key && _setupDoneCache.has(key)) return false;
  if (readSetupState(dataDir).completed) {
    if (key) _setupDoneCache.add(key);
    return false;
  }
  const hasAny = hasAnySessionFast(store) || hasExistingUserData(dataDir);
  if (hasAny && key) _setupDoneCache.add(key);
  return !hasAny;
}

/**
 * 只读配置文件中向导关心的字段（config.json 之上叠 config.local.json，不触发 DPAPI / 环境变量覆盖）。
 */
export function readSavedSetupSettings(root = appRoot()) {
  const out = { llm: {}, sync: {}, soul: {}, self: {}, diary: {}, hosts: {}, chat: {}, aurabot: {} };
  for (const f of ['config.json', 'config.local.json']) {
    const p = path.join(root, f);
    if (!fs.existsSync(p)) continue;
    const j = JSON.parse(fs.readFileSync(p, 'utf8').replace(/^\ufeff/, ''));
    if (!j || typeof j !== 'object') continue;
    if (j.llm && typeof j.llm === 'object') out.llm = { ...out.llm, ...j.llm };
    if (j.sync && typeof j.sync === 'object') out.sync = { ...out.sync, ...j.sync };
    if (j.soul && typeof j.soul === 'object') out.soul = { ...out.soul, ...j.soul };
    if (j.self && typeof j.self === 'object') out.self = { ...out.self, ...j.self };
    if (j.diary && typeof j.diary === 'object') out.diary = { ...out.diary, ...j.diary };
    if (j.hosts && typeof j.hosts === 'object') out.hosts = { ...out.hosts, ...j.hosts };
    if (j.chat && typeof j.chat === 'object') out.chat = { ...out.chat, ...j.chat };
    if (j.aurabot && typeof j.aurabot === 'object') out.aurabot = { ...out.aurabot, ...j.aurabot };
  }
  return out;
}

function summarizeLlm(llmCfg) {
  const l = (llmCfg && typeof llmCfg === 'object') ? llmCfg : {};
  const profile = {
    id: l.provider || '',
    protocol: l.protocol || 'openai',
    baseUrl: l.baseUrl || '',
    apiKey: l.apiKey || '',
  };
  const keyless = Boolean(l.keyless === true || (!l.apiKey && isKeylessProfile(profile)));
  const hasKey = Boolean(l.apiKey || (l.apiKeyRef && describeApiKeyRef(l.apiKeyRef).valid));
  return {
    configured: Boolean(hasKey || keyless),
    keyless,
    hasKey,
    provider: l.provider || null,
    providerName: l.providerName || null,
    protocol: l.protocol || 'openai',
    baseUrl: l.baseUrl || '',
    model: l.model || null,
    authStyle: l.authStyle || 'auto',
    apiKeyRef: l.apiKeyRef ? describeApiKeyRef(l.apiKeyRef).display : null,
  };
}

export function setupSettingsView(running, { load = readSavedSetupSettings, resolve = resolvePath, env = process.env } = {}) {
  let saved = running || {};
  let savedError = null;
  try { saved = load(); } catch (e) { savedError = String((e && e.message) || e).slice(0, 200); }

  const syncOf = (cfg) => {
    const eff = effectiveSyncSourceRoot(cfg, { resolve });
    return {
      enabled: !(cfg && cfg.sync && cfg.sync.enabled === false),
      configured: (cfg && cfg.sync && cfg.sync.sourceRoot) || null,
      sourceRoot: eff.sourceRoot || null,
      via: eff.via,
    };
  };

  const savedSync = syncOf(saved);
  const runningSync = syncOf(running);
  const envSyncOff = ['off', '0', 'false', 'no'].includes(String((env && env.AGENT_SOUL_SYNC) || '').trim().toLowerCase());
  if (envSyncOff) Object.assign(runningSync, { enabled: false, via: 'env-off' });

  const savedLlm = summarizeLlm(saved.llm);
  const runningLlm = summarizeLlm(running && running.llm);
  const savedSoulRoot = (saved.soul && saved.soul.root) ? resolve(String(saved.soul.root)) : null;
  const runningSoulRoot = (running && running.soul && running.soul.root) ? resolve(String(running.soul.root)) : null;

  const llmChanged = (savedLlm.provider || '') !== (runningLlm.provider || '')
    || (savedLlm.baseUrl || '') !== (runningLlm.baseUrl || '')
    || (savedLlm.model || '') !== (runningLlm.model || '')
    || (savedLlm.authStyle || 'auto') !== (runningLlm.authStyle || 'auto')
    || savedLlm.keyless !== runningLlm.keyless;

  const restartRequired = savedSync.sourceRoot !== runningSync.sourceRoot
    || savedSoulRoot !== runningSoulRoot
    || llmChanged;

  return {
    llm: savedLlm,
    sync: savedSync,
    soul: {
      root: savedSoulRoot,
      selfFile: (saved.self && saved.self.file) ? resolve(String(saved.self.file)) : null,
      diaryDir: (saved.diary && saved.diary.dir) ? resolve(String(saved.diary.dir)) : null,
    },
    hosts: saved.hosts || {},
    running: {
      llm: runningLlm,
      sync: runningSync,
      soul: { root: runningSoulRoot },
    },
    restartRequired,
    ...(savedError ? { savedError } : {}),
  };
}

/**
 * 原子保存向导配置到 <root>/config.json（保留其它已有配置项，绝不写 mode:'memory'，绝不回显明文 apiKey）。
 */
export function saveSetupConfig(payload, { root = appRoot() } = {}) {
  if (!payload || typeof payload !== 'object' || Array.isArray(payload)) {
    throw Object.assign(new Error('请求体必须是 JSON 对象'), { code: 'INVALID_BODY', status: 400 });
  }
  const cfgPath = path.join(root, 'config.json');
  let cur = {};
  if (fs.existsSync(cfgPath)) {
    try { cur = JSON.parse(fs.readFileSync(cfgPath, 'utf8').replace(/^\ufeff/, '')); }
    catch (e) { throw Object.assign(new Error('现有 config.json 解析失败：' + String((e && e.message) || e)), { code: 'CONFIG_CORRUPT', status: 500 }); }
  }
  if (!cur || typeof cur !== 'object' || Array.isArray(cur)) cur = {};
  const next = structuredClone(cur);
  // 严禁写入精简模式
  if ('mode' in next && String(next.mode || '').trim().toLowerCase() === 'memory') delete next.mode;

  const updated = [];

  if (payload.llm && typeof payload.llm === 'object') {
    const l = payload.llm;
    next.llm = { ...(next.llm || {}) };
    if (l.protocol !== undefined) {
      const proto = String(l.protocol || '').trim().toLowerCase();
      if (!VALID_PROTOCOLS.has(proto)) {
        throw Object.assign(new Error('不支持的协议：' + proto + '（仅支持 openai / anthropic / gemini）'), { code: 'INVALID_PROTOCOL', status: 400 });
      }
      next.llm.protocol = proto;
      updated.push('llm.protocol');
    }
    if (l.provider !== undefined) { next.llm.provider = String(l.provider || '').trim(); updated.push('llm.provider'); }
    if (l.providerName !== undefined) { next.llm.providerName = String(l.providerName || '').trim(); updated.push('llm.providerName'); }
    if (l.baseUrl !== undefined) { next.llm.baseUrl = String(l.baseUrl || '').trim(); updated.push('llm.baseUrl'); }
    if (l.model !== undefined) { next.llm.model = String(l.model || '').trim(); updated.push('llm.model'); }
    if (l.authStyle !== undefined) {
      const st = String(l.authStyle || 'auto').trim().toLowerCase();
      if (!VALID_AUTH_STYLES.has(st)) {
        throw Object.assign(new Error('不支持的 authStyle：' + st), { code: 'INVALID_AUTH_STYLE', status: 400 });
      }
      next.llm.authStyle = st;
      updated.push('llm.authStyle');
    }
    if (l.keyless === true) {
      // 本地免 key 模式（Ollama / LM Studio / 本地回环端点）
      next.llm.keyless = true;
      next.llm.apiKey = '';
      next.llm.apiKeyRef = '';
      if (!next.llm.baseUrl) {
        const pid = String(next.llm.provider || '').toLowerCase();
        next.llm.baseUrl = pid === 'lmstudio' ? 'http://127.0.0.1:1234/v1' : 'http://127.0.0.1:11434/v1';
      }
      if (!next.llm.protocol) next.llm.protocol = 'openai';
      updated.push('llm.keyless');
    } else if (l.keyless === false) {
      delete next.llm.keyless;
      updated.push('llm.keyless');
    }
    if (l.apiKeyRef !== undefined && l.keyless !== true) {
      const ref = String(l.apiKeyRef || '').trim();
      if (ref) {
        const desc = describeApiKeyRef(ref);
        if (!desc.valid) {
          throw Object.assign(new Error('apiKeyRef 格式不合法（仅接受 env:NAME 或 dpapi:<id>）'), { code: 'INVALID_API_KEY_REF', status: 400 });
        }
        next.llm.apiKeyRef = ref;
        next.llm.apiKey = '';
        updated.push('llm.apiKeyRef');
      } else if (l.clearApiKeyRef === true || !next.llm.apiKeyRef) {
        // 保护已有 DPAPI / env 密钥槽位：仅在显式 clearApiKeyRef:true 或原本为空时才置空
        next.llm.apiKeyRef = '';
        updated.push('llm.apiKeyRef');
      }
    }
    if (typeof l.apiKey === 'string' && l.apiKey.trim() && l.keyless !== true) {
      next.llm.apiKey = l.apiKey.trim();
      updated.push('llm.apiKey');
    }
  }

  if (payload.soul && typeof payload.soul === 'object') {
    next.soul = { ...(next.soul || {}) };
    if (payload.soul.root !== undefined) {
      const v = payload.soul.root === null ? null : String(payload.soul.root).trim() || null;
      next.soul.root = v;
      updated.push('soul.root');
    }
  }
  if (payload.self && typeof payload.self === 'object' && payload.self.file !== undefined) {
    next.self = { ...(next.self || {}) };
    next.self.file = payload.self.file === null ? null : String(payload.self.file).trim() || null;
    updated.push('self.file');
  }
  if (payload.diary && typeof payload.diary === 'object' && payload.diary.dir !== undefined) {
    next.diary = { ...(next.diary || {}) };
    next.diary.dir = payload.diary.dir === null ? null : String(payload.diary.dir).trim() || null;
    updated.push('diary.dir');
  }
  if (payload.sync && typeof payload.sync === 'object') {
    next.sync = { ...(next.sync || {}) };
    if (payload.sync.enabled !== undefined) { next.sync.enabled = Boolean(payload.sync.enabled); updated.push('sync.enabled'); }
    if (payload.sync.sourceRoot !== undefined) {
      next.sync.sourceRoot = payload.sync.sourceRoot === null ? null : String(payload.sync.sourceRoot).trim() || null;
      updated.push('sync.sourceRoot');
    }
  }
  if (payload.hosts && typeof payload.hosts === 'object') {
    next.hosts = { ...(next.hosts || {}) };
    if (Array.isArray(payload.hosts.selected)) {
      const validIds = new Set(SUPPORTED_HOSTS.map((h) => h.id));
      next.hosts.selected = [...new Set(payload.hosts.selected.map((x) => String(x).trim().toLowerCase()).filter((x) => validIds.has(x)))];
      updated.push('hosts.selected');
    }
  }
  if (payload.chat && typeof payload.chat === 'object' && payload.chat.enabled !== undefined) {
    next.chat = { ...(next.chat || {}), enabled: Boolean(payload.chat.enabled) };
    updated.push('chat.enabled');
  }
  if (payload.aurabot && typeof payload.aurabot === 'object' && payload.aurabot.enabled !== undefined) {
    next.aurabot = { ...(next.aurabot || {}), enabled: Boolean(payload.aurabot.enabled) };
    updated.push('aurabot.enabled');
  }

  fs.mkdirSync(path.dirname(cfgPath), { recursive: true });
  const tmp = cfgPath + '.' + process.pid + '.' + crypto.randomBytes(6).toString('hex') + '.tmp';
  const serialized = JSON.stringify(next, null, 2) + '\n';
  try {
    fs.writeFileSync(tmp, serialized, 'utf8');
    fs.renameSync(tmp, cfgPath);
  } catch (err) {
    try { if (fs.existsSync(tmp)) fs.unlinkSync(tmp); } catch {}
    throw err;
  }

  return {
    ok: true,
    updated,
    llm: summarizeLlm(next.llm),
    soul: next.soul || {},
    sync: next.sync || {},
    hosts: next.hosts || {},
  };
}

function readJsonBody(req, maxBytes = 65536) {
  return new Promise((resolve) => {
    let size = 0;
    let settled = false;
    const chunks = [];
    const done = (v) => { if (!settled) { settled = true; resolve(v); } };
    req.on('data', (c) => {
      if (settled) return;
      size += c.length;
      if (size > maxBytes) { done({ error: 'BODY_TOO_LARGE' }); try { req.pause(); } catch {} return; }
      chunks.push(c);
    });
    req.on('end', () => {
      if (settled) return;
      const raw = Buffer.concat(chunks).toString('utf8').trim();
      if (!raw) return done({ value: {} });
      try { done({ value: JSON.parse(raw) }); } catch (e) { done({ error: 'BAD_JSON', message: String((e && e.message) || e) }); }
    });
    req.on('error', () => done({ error: 'READ_ERROR' }));
  });
}

const SETUP_PATHS = new Set(['/api/setup/status', '/api/setup/save', '/api/setup/complete']);
export function isSetupApiPath(p) { return SETUP_PATHS.has(String(p || '')); }

/**
 * 处理首启向导全部后端路由（GET /api/setup/status、POST /api/setup/save、POST /api/setup/complete）。
 * 注意：POST 路径涉及异步读 body，本函数对命中路由返回 true（同步）或 Promise<true>，未命中返回 false。
 */
export function handleSetupApi(req, res, p, { config, control, store, root, configRoot = null } = {}) {
  if (!SETUP_PATHS.has(p)) return false;
  const send = (code, obj) => {
    const body = JSON.stringify(obj);
    res.writeHead(code, { 'Content-Type': 'application/json; charset=utf-8', 'Cache-Control': 'no-store', 'Content-Length': Buffer.byteLength(body) });
    res.end(body);
    return true;
  };
  const cfgRoot = configRoot || appRoot();

  if (p === '/api/setup/save') {
    if (req.method !== 'POST') return send(405, { ok: false, error: 'METHOD_NOT_ALLOWED' });
    return readJsonBody(req).then((body) => {
      if (body.error) return send(body.error === 'BODY_TOO_LARGE' ? 413 : 400, { ok: false, error: body.error, detail: body.message });
      try {
        const saved = saveSetupConfig(body.value, { root: cfgRoot });
        const view = setupSettingsView(config, { load: () => readSavedSetupSettings(cfgRoot) });
        return send(200, { ...saved, restartRequired: view.restartRequired });
      } catch (e) {
        return send((e && e.status) || 500, { ok: false, error: (e && e.code) || 'SAVE_FAILED', hint: String((e && e.message) || e) });
      }
    });
  }

  if (p === '/api/setup/complete') {
    if (req.method !== 'POST') return send(405, { ok: false, error: 'METHOD_NOT_ALLOWED' });
    // 兼容无 body 的旧调用，以及携带向导配置一步完成的新调用
    if (typeof req.on !== 'function') {
      return send(200, { ok: true, ...markSetupComplete(config.dataDir) });
    }
    return readJsonBody(req).then((body) => {
      if (body.error) return send(400, { ok: false, error: body.error, detail: body.message });
      let savedInfo = null;
      if (body.value && Object.keys(body.value).length > 0) {
        try { savedInfo = saveSetupConfig(body.value, { root: cfgRoot }); }
        catch (e) { return send((e && e.status) || 500, { ok: false, error: (e && e.code) || 'SAVE_FAILED', hint: String((e && e.message) || e) }); }
      }
      const state = markSetupComplete(config.dataDir);
      return send(200, { ok: true, ...state, ...(savedInfo ? { saved: savedInfo.updated } : {}) });
    });
  }

  if (req.method !== 'GET') return send(405, { ok: false, error: 'METHOD_NOT_ALLOWED' });
  let hosts = [];
  try { hosts = control && typeof control.snapshot === 'function' ? control.snapshot() : []; } catch { hosts = []; }
  let v4Sessions = 0;
  try { v4Sessions = store ? store.list().length : 0; } catch { v4Sessions = 0; }
  const installRoot = installRootOf(root || process.cwd());
  const pluginsDir = path.join(installRoot, 'plugins');
  const st = setupSettingsView(config, { load: () => readSavedSetupSettings(cfgRoot) });

  return send(200, {
    ok: true,
    ...readSetupState(config.dataDir),
    llm: st.llm,
    soul: st.soul,
    hostsConfig: st.hosts,
    running: st.running,
    restartRequired: st.restartRequired,
    ...(st.savedError ? { savedError: st.savedError } : {}),
    v4Sessions,
    host: {
      connected: hosts.length > 0,
      hosts: hosts.map((h) => ({ host: h.host, caps: h.caps || [] })),
      supported: SUPPORTED_HOSTS,
    },
    plugins: {
      dir: fs.existsSync(pluginsDir) ? pluginsDir : null,
      readme: fs.existsSync(path.join(pluginsDir, 'README.md')) ? path.join(pluginsDir, 'README.md') : null,
    },
    dsh: { ...st.sync, candidates: dshSessionCandidates({ sync: { sourceRoot: st.sync.configured } }) },
  });
}
