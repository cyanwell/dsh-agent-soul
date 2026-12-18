// src/aurabot/qq-connect.mjs —— Aurabot QQ / OneBot 一键探诊与通道打通引擎
//
// ★ 安全与隐私底线：
//   1. 零硬编码：绝不硬编码任何本机用户名、盘符路径、QQ 号或 token；
//   2. 零密钥泄露：token 仅驻留进程内存或环境变量，绝不写明文进 config.json，绝不在任何 API 响应或日志中回显明文；
//   3. 严格只读守卫：AGENT_SOUL_READONLY=1 时 connectQqOneClick 直接 403 SOUL_READONLY 拒绝写盘；
//   4. 精准四态归类：ready | auth_failed | not_logged_in | gateway_offline，避免用户面对 ECONNREFUSED 刷屏无从下手。

import fs from 'node:fs';
import net from 'node:net';
import path from 'node:path';
import { readonlyEnabled, rejection } from '../security/write-manifest.mjs';
import { createQqRuntime, setQqRuntime } from '../adapters/qq/tools.mjs';

export const DEFAULT_HTTP_CANDIDATES = Object.freeze([
  'http://127.0.0.1:3002',
  'http://127.0.0.1:3000',
  'http://127.0.0.1:5700',
]);

export const DEFAULT_WS_CANDIDATES = Object.freeze([
  'ws://127.0.0.1:3003/',
  'ws://127.0.0.1:3001/',
  'ws://127.0.0.1:6700/',
]);

export const DEFAULT_ONEBOT_TOKEN_ENV = 'AGENT_SOUL_ONEBOT_TOKEN';
export const DEFAULT_ONEBOT_HTTP_TOKEN_ENV = 'SOUL_ONEBOT_HTTP_TOKEN';
export const DEFAULT_ONEBOT_WS_TOKEN_ENV = 'SOUL_ONEBOT_WS_TOKEN';
export const DEFAULT_SNOWLUMA_WEBUI_URL = 'http://127.0.0.1:5099';

const ONEBOT_CONFIG_PROBE_FIELDS = Object.freeze([
  'networks.httpServers[0].{host,port,path,url,accessToken,token}',
  'networks.wsServers[0].{host,port,path,url,accessToken,token}',
  'networks.websocketServers[0].{host,port,path,url,accessToken}',
  'httpUrl',
  'wsUrl',
]);

function isValidEnvName(name) {
  return /^[A-Za-z_][A-Za-z0-9_]*$/.test(String(name || '').trim());
}

const STANDARD_ONEBOT_PORTS = new Set([3000, 3001, 3002, 3003, 5700, 6700]);
const SNOWLUMA_HOOK_TIMEOUT_RE = /(?:hook[^.\r\n]{0,60}(?:timeout|timed?\s*out|pending|hang|failed|retry)|ntqq[^.\r\n]{0,60}(?:hook|inject)[^.\r\n]{0,40}(?:timeout|fail|wait)|onebot[^.\r\n]{0,40}not\s+ready|wait(?:ing)?\s+for\s+qq\s+hook)/i;

const DEFAULT_PROBE_TIMEOUT_MS = 2000;
const MAX_BODY_BYTES = 256 * 1024;
const MAX_LOG_TAIL_BYTES = 32 * 1024;

function normalizeHttpUrl(raw) {
  const s = String(raw == null ? '' : raw).trim();
  if (!s) return '';
  try {
    const u = new URL(s);
    if (u.protocol !== 'http:' && u.protocol !== 'https:') return '';
    return (u.origin + u.pathname).replace(/\/+$/, '');
  } catch {
    return '';
  }
}

function normalizeWsUrl(raw) {
  const s = String(raw == null ? '' : raw).trim();
  if (!s) return '';
  try {
    const u = new URL(s);
    if (u.protocol !== 'ws:' && u.protocol !== 'wss:') return '';
    return u.origin + (u.pathname || '/');
  } catch {
    return '';
  }
}

function normalizeHostForLocal(host) {
  const h = String(host || '').trim();
  if (!h || h === '0.0.0.0' || h === '::' || h === '[::]') return '127.0.0.1';
  return h;
}

function redactSecret(text, secrets = []) {
  let s = String(text == null ? '' : text);
  for (const sec of secrets) {
    if (sec && String(sec).length >= 4 && s.includes(String(sec))) {
      s = s.split(String(sec)).join('***');
    }
  }
  s = s.replace(/(Bearer\s+)[A-Za-z0-9._~+/=-]{4,}/gi, '$1***');
  s = s.replace(/(access_token=)[^&\s"']+/gi, '$1***');
  return s;
}

function uniqueStrings(items) {
  const seen = new Set();
  const out = [];
  for (const x of items) {
    const v = String(x || '').trim();
    if (!v || seen.has(v)) continue;
    seen.add(v);
    out.push(v);
  }
  return out;
}

/**
 * 内部读取 OneBot / SnowLuma JSON 配置文件（仅读取显式传入路径、config.events.*.onebot.configPath、SNOW_CFG
 * 或显式配置的 snowluma.dir / SNOWLUMA_DIR 下的 config/onebot_*.json，绝不猜测未配置的个人目录）。
 * 返回 `{ parsed, diagnostics }`：
 * - `parsed._httpToken` / `parsed._wsToken` 仅供本模块内存使用，两者不同时绝不互相覆盖，对外 API 绝不透出；
 * - `diagnostics` 完整列出尝试过的候选目录、文件名模式与字段名（P6 透明排障）。
 */
function parseOneBotConfigWithDiagnostics(filePath, env = process.env, config = null, aurabotCfg = null) {
  const cfgIngPath = String(
    (config && config.events && config.events.ingress && config.events.ingress.onebot && config.events.ingress.onebot.configPath) || ''
  ).trim();
  const cfgEgPath = String(
    (config && config.events && config.events.egress && config.events.egress.onebot && config.events.egress.onebot.configPath) || ''
  ).trim();
  const envSnowCfg = String((env && env.SNOW_CFG) || '').trim();
  const abSl = (aurabotCfg && aurabotCfg.snowluma && typeof aurabotCfg.snowluma === 'object') ? aurabotCfg.snowluma : {};
  const abBotQq = String((aurabotCfg && (aurabotCfg.botQq || aurabotCfg.botQQ)) || '').replace(/\D+/g, '');

  const triedDirs = [];
  const triedPatterns = [];
  if (abBotQq) triedPatterns.push(`onebot_${abBotQq}.json`);
  triedPatterns.push('onebot_*.json', 'onebot.json', 'onebot11.json');

  const pushTriedDir = (dir) => {
    const s = String(dir || '').trim();
    if (!s) return;
    const norm = redactLogSnippet(s);
    if (norm && !triedDirs.includes(norm)) triedDirs.push(norm);
  };

  const candidates = [];
  const pushCandidate = (target, source) => {
    const t = String(target || '').trim();
    if (!t) return;
    pushTriedDir(path.dirname(t));
    if (!candidates.some((c) => c.target === t)) {
      candidates.push({ target: t, source });
    }
  };

  if (String(filePath || '').trim()) pushCandidate(filePath, 'param');
  if (cfgIngPath) pushCandidate(cfgIngPath, 'config:onebotConfigPath');
  if (cfgEgPath) pushCandidate(cfgEgPath, 'config:onebotConfigPath');
  if (envSnowCfg) pushCandidate(envSnowCfg, 'env:SNOW_CFG');

  // 若显式配置了 snowluma.dir 或 SNOWLUMA_DIR，则按 onebot_<uin>.json / onebot_*.json / onebot.json 顺序探测
  const slDirs = uniqueStrings([
    String(abSl.dir || '').trim(),
    String((env && env.SNOWLUMA_DIR) || '').trim(),
  ]);
  for (const baseDir of slDirs) {
    for (const sub of [path.join(baseDir, 'config'), baseDir]) {
      pushTriedDir(sub);
      try {
        if (!fs.existsSync(sub) || !fs.statSync(sub).isDirectory()) continue;
        if (abBotQq) {
          pushCandidate(path.join(sub, `onebot_${abBotQq}.json`), 'snowluma:config');
        }
        const entries = fs.readdirSync(sub)
          .filter((n) => /^onebot_.*\.json$/i.test(n))
          .sort();
        for (const name of entries) {
          pushCandidate(path.join(sub, name), 'snowluma:config');
        }
        pushCandidate(path.join(sub, 'onebot.json'), 'snowluma:config');
        pushCandidate(path.join(sub, 'onebot11.json'), 'snowluma:config');
      } catch { /* ignore */ }
    }
  }

  for (const cand of candidates) {
    const target = cand.target;
    try {
      if (!fs.existsSync(target) || !fs.statSync(target).isFile()) continue;
      const raw = JSON.parse(fs.readFileSync(target, 'utf8').replace(/^\uFEFF/, ''));
      if (!raw || typeof raw !== 'object') continue;

      const nets = raw.networks || raw.network || {};
      const httpList = Array.isArray(nets.httpServers) ? nets.httpServers : [];
      const wsList = Array.isArray(nets.wsServers)
        ? nets.wsServers
        : (Array.isArray(nets.websocketServers) ? nets.websocketServers : []);

      const h = httpList.find((x) => x && x.enable !== false) || httpList[0] || null;
      const w = wsList.find((x) => x && x.enable !== false) || wsList[0] || null;

      const hPath = h && h.path && h.path !== '/' ? String(h.path) : '';
      const wPath = w && w.path ? String(w.path) : '/';
      const httpUrl = h && h.port
        ? normalizeHttpUrl(`http://${normalizeHostForLocal(h.host)}:${h.port}${hPath}`)
        : normalizeHttpUrl((h && h.url) || raw.httpUrl || raw.http_url);
      const wsUrl = w && w.port
        ? normalizeWsUrl(`ws://${normalizeHostForLocal(w.host)}:${w.port}${wPath.startsWith('/') ? wPath : '/' + wPath}`)
        : normalizeWsUrl((w && w.url) || raw.wsUrl || raw.ws_url);

      // P1 核心：严格独立提取 HTTP 与 WS 两把 accessToken，两者不同时绝不互相覆盖！
      const rawHttpToken = String((h && (h.accessToken ?? h.token ?? h.access_token)) || '').trim();
      const rawWsToken = String((w && (w.accessToken ?? w.token ?? w.access_token)) || '').trim();
      const topToken = String(raw.accessToken || raw.token || '').trim();

      const httpToken = rawHttpToken || topToken;
      const wsToken = rawWsToken || topToken;
      const anyToken = httpToken || wsToken;
      const tokensDiffer = Boolean(httpToken && wsToken && httpToken !== wsToken);

      if (!httpUrl && !wsUrl && !anyToken) continue;

      return {
        parsed: {
          source: cand.source,
          configPath: target,
          httpUrl,
          wsUrl,
          hasToken: Boolean(anyToken),
          hasHttpToken: Boolean(httpToken),
          hasWsToken: Boolean(wsToken),
          tokensDiffer,
          _httpToken: httpToken,
          _wsToken: wsToken,
        },
        diagnostics: {
          found: true,
          source: cand.source,
          triedDirs,
          triedPatterns,
          triedFields: [...ONEBOT_CONFIG_PROBE_FIELDS],
          triedFilesCount: candidates.length,
          reason: `已从 ${cand.source} 加载 OneBot 配置`,
        },
      };
    } catch {
      continue;
    }
  }

  return {
    parsed: null,
    diagnostics: {
      found: false,
      source: 'none',
      triedDirs,
      triedPatterns,
      triedFields: [...ONEBOT_CONFIG_PROBE_FIELDS],
      triedFilesCount: candidates.length,
      reason: triedDirs.length
        ? `未在候选目录 [${triedDirs.join(', ')}]（文件名模式：[${triedPatterns.join(', ')}]，字段：[${ONEBOT_CONFIG_PROBE_FIELDS.join(', ')}]）中读到有效 OneBot 配置`
        : `未配置 onebotConfigPath / SNOW_CFG / snowluma.dir，跳过配置文件自动读取（支持文件名模式：[${triedPatterns.join(', ')}]，字段：[${ONEBOT_CONFIG_PROBE_FIELDS.join(', ')}]）`,
    },
  };
}

function parseOneBotConfigInternal(filePath, env = process.env, config = null, aurabotCfg = null) {
  return parseOneBotConfigWithDiagnostics(filePath, env, config, aurabotCfg).parsed;
}

/**
 * 启动期只读辅助：若 config.events.*.onebot 配置了 tokenEnv + configPath（或 SNOW_CFG），
 * 且进程环境变量尚未设置对应 tokenEnv，则将 HTTP 与 WS 的 accessToken 分别只读加载进各自内存环境变量，
 * 两者不同时绝不互相覆盖。绝不回显明文、绝不写盘。
 */
export function hydrateOneBotTokenFromConfig(config = {}, env = process.env) {
  if (!config || typeof config !== 'object' || !env || typeof env !== 'object') {
    return { hydrated: false, tokenEnv: '', httpTokenEnv: '', wsTokenEnv: '', source: '' };
  }
  const ingOb = (config.events && config.events.ingress && config.events.ingress.onebot) || {};
  const egOb = (config.events && config.events.egress && config.events.egress.onebot) || {};
  const rawHttpEnv = String(egOb.tokenEnv || '').trim();
  const rawWsEnv = String(ingOb.tokenEnv || '').trim();
  const httpTokenEnv = isValidEnvName(rawHttpEnv) ? rawHttpEnv : (isValidEnvName(rawWsEnv) ? rawWsEnv : '');
  const wsTokenEnv = isValidEnvName(rawWsEnv) ? rawWsEnv : (isValidEnvName(rawHttpEnv) ? rawHttpEnv : '');

  if (!httpTokenEnv && !wsTokenEnv) {
    return { hydrated: false, tokenEnv: '', httpTokenEnv: '', wsTokenEnv: '', source: '' };
  }

  const needHttp = Boolean(httpTokenEnv && !String(env[httpTokenEnv] || '').trim());
  const needWs = Boolean(wsTokenEnv && !String(env[wsTokenEnv] || '').trim());
  if (!needHttp && !needWs) {
    return {
      hydrated: false,
      tokenEnv: wsTokenEnv || httpTokenEnv,
      httpTokenEnv,
      wsTokenEnv,
      source: 'env-present',
    };
  }

  const parsed = parseOneBotConfigInternal('', env, config);
  if (!parsed) {
    return { hydrated: false, tokenEnv: wsTokenEnv || httpTokenEnv, httpTokenEnv, wsTokenEnv, source: '' };
  }

  let hydratedAny = false;
  if (needHttp && parsed._httpToken) {
    env[httpTokenEnv] = parsed._httpToken;
    hydratedAny = true;
  }
  if (needWs && parsed._wsToken) {
    // 只有当两环境变量不同，或 http 未写入过时才写 wsToken，避免同 env 名下覆盖掉刚写入的 httpToken
    if (wsTokenEnv !== httpTokenEnv || !env[wsTokenEnv]) {
      env[wsTokenEnv] = parsed._wsToken;
      hydratedAny = true;
    }
  }

  return {
    hydrated: hydratedAny,
    tokenEnv: wsTokenEnv || httpTokenEnv,
    httpTokenEnv,
    wsTokenEnv,
    source: hydratedAny ? parsed.source : '',
  };
}

let _qqRuntimeSyncedFromEgress = false;

/**
 * 将 config.events.egress.onebot 与进程内 qqRuntime（/api/qq 与 8 个 qq_* 只读工具）自动同步。
 *   · mode === 'onebot-http' 且 httpUrl 有效 → 创建并注入带动态 tokenProvider（兼容 env 与 configPath/SNOW_CFG）的 qqRuntime；
 *   · mode 切回 'off' 或缺少有效 httpUrl → 同步复位 qqRuntime（绝不残留旧连接状态）。
 * 绝不打印、回显或落盘任何明文 token。
 */
export function syncQqRuntimeFromConfig(config = {}, env = process.env) {
  const safeEnv = (env && typeof env === 'object') ? env : process.env;
  const eg = (config && config.events && config.events.egress && typeof config.events.egress === 'object')
    ? config.events.egress
    : {};
  const egOb = (eg.onebot && typeof eg.onebot === 'object') ? eg.onebot : {};
  const ingOb = (config && config.events && config.events.ingress && config.events.ingress.onebot && typeof config.events.ingress.onebot === 'object')
    ? config.events.ingress.onebot
    : {};
  const mode = String(eg.mode || 'off').trim();
  const httpUrl = normalizeHttpUrl(egOb.httpUrl);

  if (mode === 'onebot-http' && httpUrl) {
    try { hydrateOneBotTokenFromConfig(config, safeEnv); } catch { /* ignore */ }
    const tokenEnv = String(egOb.tokenEnv || ingOb.tokenEnv || '').trim();
    const tokenProvider = () => {
      if (tokenEnv && safeEnv && String(safeEnv[tokenEnv] || '').trim()) {
        return String(safeEnv[tokenEnv]).trim();
      }
      const parsed = parseOneBotConfigInternal('', safeEnv, config);
      return parsed ? (parsed._httpToken || parsed._wsToken || '') : '';
    };
    setQqRuntime(createQqRuntime({
      env: safeEnv,
      onebot: {
        httpUrl,
        tokenEnv,
        timeoutMs: egOb.timeoutMs,
        tokenProvider,
      },
    }));
    _qqRuntimeSyncedFromEgress = true;
    return { synced: true, mode: 'on', httpUrl };
  }

  // egress 切回 off 或无有效 httpUrl：同步复位 qqRuntime，绝不残留旧运行时。
  if (_qqRuntimeSyncedFromEgress || String(egOb.httpUrl || '').trim()) {
    setQqRuntime(createQqRuntime({
      env: safeEnv,
      onebot: { httpUrl: '', tokenEnv: '' },
    }));
    _qqRuntimeSyncedFromEgress = false;
  } else {
    setQqRuntime(null);
  }
  return { synced: true, mode: 'off', httpUrl: '' };
}

/** 对外脱敏版 OneBot 配置读取（绝不暴露明文 token）。 */
export function readOneBotConfigFile(filePath, env = process.env) {
  const parsed = parseOneBotConfigInternal(filePath, env);
  if (!parsed) return null;
  return {
    source: parsed.source,
    httpUrl: parsed.httpUrl,
    wsUrl: parsed.wsUrl,
    hasToken: parsed.hasToken,
    hasHttpToken: parsed.hasHttpToken,
    hasWsToken: parsed.hasWsToken,
    tokensDiffer: parsed.tokensDiffer,
  };
}

/** TCP 探测 WS 端口是否有人监听（零字节写入，纯连通性检查）。 */
export function tcpProbeUrl(rawUrl, { timeoutMs = DEFAULT_PROBE_TIMEOUT_MS } = {}) {
  let u;
  try {
    u = new URL(String(rawUrl || ''));
  } catch {
    return Promise.resolve({ reachable: false, latencyMs: 0, error: 'INVALID_URL' });
  }
  const host = u.hostname;
  const port = Number(u.port || (u.protocol === 'wss:' || u.protocol === 'https:' ? 443 : 80));
  if (!host || !Number.isFinite(port) || port <= 0 || port > 65535) {
    return Promise.resolve({ reachable: false, latencyMs: 0, error: 'INVALID_PORT' });
  }

  const t0 = Date.now();
  return new Promise((resolve) => {
    let done = false;
    const finish = (reachable, error = null) => {
      if (done) return;
      done = true;
      try { sock.destroy(); } catch {}
      resolve({ reachable, latencyMs: Date.now() - t0, error });
    };
    const sock = net.createConnection({ host, port });
    sock.setTimeout(Math.max(200, Number(timeoutMs) || DEFAULT_PROBE_TIMEOUT_MS), () => finish(false, 'TIMEOUT'));
    sock.once('connect', () => finish(true, null));
    sock.once('error', (err) => finish(false, String((err && err.code) || (err && err.message) || 'CONNECT_ERROR')));
  });
}

async function probeSingleHttpGateway(httpUrl, { token = '', timeoutMs = DEFAULT_PROBE_TIMEOUT_MS, fetchImpl = globalThis.fetch } = {}) {
  const t0 = Date.now();
  const base = normalizeHttpUrl(httpUrl);
  if (!base) {
    return {
      url: String(httpUrl || ''),
      reachable: false,
      statusCode: 0,
      latencyMs: 0,
      authFailed: false,
      loggedIn: false,
      userId: '',
      nickname: '',
      error: 'INVALID_URL',
    };
  }

  const doFetch = async (method) => {
    const ctrl = new AbortController();
    const timer = setTimeout(() => { try { ctrl.abort(); } catch {} }, Math.max(300, Number(timeoutMs) || DEFAULT_PROBE_TIMEOUT_MS));
    try {
      const headers = { accept: 'application/json' };
      if (token) headers.authorization = 'Bearer ' + token;
      const init = { method, headers, signal: ctrl.signal };
      if (method === 'POST') {
        headers['content-type'] = 'application/json';
        init.body = '{}';
      }
      return await fetchImpl(base + '/get_login_info', init);
    } finally {
      clearTimeout(timer);
    }
  };

  let res;
  try {
    res = await doFetch('GET');
    // 部分 OneBot 实现仅允许 POST /get_login_info
    if (res && res.status === 405) {
      res = await doFetch('POST');
    }
  } catch (err) {
    const isAbort = Boolean(err && err.name === 'AbortError');
    const code = isAbort
      ? 'TIMEOUT'
      : String((err && err.cause && err.cause.code) || (err && err.code) || (err && err.message) || 'FETCH_FAILED');
    return {
      url: base,
      reachable: false,
      statusCode: 0,
      latencyMs: Date.now() - t0,
      authFailed: false,
      loggedIn: false,
      userId: '',
      nickname: '',
      error: redactSecret(code, [token]),
    };
  }

  const latencyMs = Date.now() - t0;
  const statusCode = Number(res && res.status) || 0;

  let rawText = '';
  try { rawText = await res.text(); } catch { rawText = ''; }
  let body = null;
  try { body = rawText ? JSON.parse(rawText) : null; } catch { body = null; }

  const retcode = body && body.retcode != null && Number.isFinite(Number(body.retcode)) ? Number(body.retcode) : null;
  const statusStr = body && typeof body.status === 'string' ? body.status.trim().toLowerCase() : '';
  const wording = body && (body.wording || body.msg || body.message) ? String(body.wording || body.msg || body.message) : '';

  const authFailed = statusCode === 401
    || statusCode === 403
    || retcode === 1403
    || (statusCode >= 400 && /(?:unauthori[sz]ed|forbidden|invalid.*token|access.?token)/i.test(wording));

  if (authFailed) {
    return {
      url: base,
      reachable: true,
      statusCode,
      latencyMs,
      authFailed: true,
      loggedIn: false,
      userId: '',
      nickname: '',
      error: redactSecret(wording || `HTTP ${statusCode}`, [token]),
    };
  }

  const okPayload = res.ok && body && typeof body === 'object' && (statusStr === 'ok' || retcode === 0);
  const data = okPayload && body.data && typeof body.data === 'object' ? body.data : null;
  const rawUid = data && data.user_id != null ? String(data.user_id).trim() : '';
  const validUid = Boolean(rawUid && rawUid !== '0' && rawUid !== 'null' && rawUid !== 'undefined');
  const nickname = data && data.nickname != null ? String(data.nickname).trim() : '';

  return {
    url: base,
    reachable: true,
    statusCode,
    latencyMs,
    authFailed: false,
    loggedIn: validUid,
    userId: validUid ? rawUid : '',
    nickname: validUid ? nickname : '',
    error: validUid
      ? null
      : redactSecret(wording || (res.ok ? 'NOT_LOGGED_IN' : `HTTP ${statusCode}`), [token]),
  };
}

function redactLogSnippet(line, secrets = []) {
  let s = redactSecret(String(line || '').trim(), secrets);
  s = s.replace(/[A-Za-z]:\\(?:Users|Documents and Settings)\\[^\\/\s"',;)]+/gi, '<USER_HOME>');
  s = s.replace(/\/(?:Users|home)\/[^/\s"',;)]+/gi, '<USER_HOME>');
  // 抹除日志中可能出现的高位数字账号（6-12 位数字），绝不透出真实 QQ 号
  s = s.replace(/\b(?:qq|uin|user_id|self_id|group_id)[\s:=]+(\d{6,12})\b/gi, '$1=<ID>');
  s = s.replace(/\b\d{7,12}\b/g, '<NUM>');
  return s.slice(0, 140);
}

function readTailTextSafe(filePath, maxBytes = MAX_LOG_TAIL_BYTES) {
  let fd = null;
  try {
    const st = fs.statSync(filePath);
    if (!st.isFile() || st.size <= 0) return '';
    const len = Math.min(st.size, maxBytes);
    const start = Math.max(0, st.size - len);
    const buf = Buffer.allocUnsafe(len);
    fd = fs.openSync(filePath, 'r');
    const read = fs.readSync(fd, buf, 0, len, start);
    return buf.subarray(0, read).toString('utf8');
  } catch {
    return '';
  } finally {
    if (fd !== null) {
      try { fs.closeSync(fd); } catch {}
    }
  }
}

function deriveSnowLumaLogDirs({ snowlumaLogDir = '', onebotConfigPath = '', env = process.env } = {}) {
  const dirs = [];
  const pushDir = (d) => {
    const s = String(d || '').trim();
    if (!s) return;
    try {
      const abs = path.resolve(s);
      if (fs.existsSync(abs) && fs.statSync(abs).isDirectory() && !dirs.includes(abs)) {
        dirs.push(abs);
      }
    } catch { /* ignore */ }
  };
  if (snowlumaLogDir) pushDir(snowlumaLogDir);
  if (env && env.SNOWLUMA_LOG_DIR) pushDir(env.SNOWLUMA_LOG_DIR);
  if (env && env.SNOWLUMA_HOME) pushDir(path.join(String(env.SNOWLUMA_HOME), 'logs'));
  const cfgPath = String(onebotConfigPath || (env && env.SNOW_CFG) || '').trim();
  if (cfgPath) {
    try {
      const absCfg = path.resolve(cfgPath);
      const base = path.dirname(absCfg);
      pushDir(path.join(base, 'logs'));
      pushDir(path.join(path.dirname(base), 'logs'));
    } catch { /* ignore */ }
  }
  return dirs;
}

function scanSnowLumaHookLogs(dirs, secrets = []) {
  if (!Array.isArray(dirs) || dirs.length === 0) {
    return { checked: false, recentHookTimeout: false, hookTimeoutCount: 0, lastMatch: null };
  }
  const files = [];
  for (const dir of dirs) {
    try {
      for (const name of fs.readdirSync(dir)) {
        if (!/\.(?:log|txt)$/i.test(name)) continue;
        const abs = path.join(dir, name);
        try {
          const st = fs.statSync(abs);
          if (st.isFile()) files.push({ abs, mtimeMs: st.mtimeMs });
        } catch {}
      }
    } catch {}
  }
  files.sort((a, b) => b.mtimeMs - a.mtimeMs);
  let count = 0;
  let lastMatch = null;
  for (const f of files.slice(0, 3)) {
    const tail = readTailTextSafe(f.abs, MAX_LOG_TAIL_BYTES);
    if (!tail) continue;
    for (const line of tail.split(/\r?\n/)) {
      if (SNOWLUMA_HOOK_TIMEOUT_RE.test(line)) {
        count += 1;
        lastMatch = redactLogSnippet(line, secrets);
      }
    }
  }
  return {
    checked: true,
    recentHookTimeout: count > 0,
    hookTimeoutCount: count,
    lastMatch,
  };
}

/**
 * 本地 SnowLuma WebUI（默认 127.0.0.1:5099）与近期 Hook 超时日志只读辅助探诊。
 * 严禁硬编码私人用户名或 QQ 号，绝不发送或回显任何 token。
 */
export async function probeSnowLumaAux({
  snowlumaWebUiUrl = '',
  snowlumaLogDir = '',
  onebotConfigPath = '',
  env = process.env,
  timeoutMs = DEFAULT_PROBE_TIMEOUT_MS,
  fetchImpl = globalThis.fetch,
  tcpProbeImpl = tcpProbeUrl,
  secrets = [],
} = {}) {
  const webUiUrl = normalizeHttpUrl(
    snowlumaWebUiUrl || (env && env.SNOWLUMA_WEBUI_URL) || DEFAULT_SNOWLUMA_WEBUI_URL
  ) || DEFAULT_SNOWLUMA_WEBUI_URL;

  const t0 = Date.now();
  let reachable = false;
  let statusCode = 0;
  let error = null;

  const probeTimeout = Math.max(250, Math.min(Number(timeoutMs) || DEFAULT_PROBE_TIMEOUT_MS, 1200));
  if (typeof fetchImpl === 'function') {
    const ctrl = new AbortController();
    const timer = setTimeout(() => { try { ctrl.abort(); } catch {} }, probeTimeout);
    try {
      const res = await fetchImpl(webUiUrl + '/', {
        method: 'GET',
        headers: { accept: 'text/html,application/json,*/*' },
        signal: ctrl.signal,
      });
      reachable = true;
      statusCode = Number(res && res.status) || 200;
      try { await res.body?.cancel?.(); } catch {}
    } catch (err) {
      const isAbort = Boolean(err && err.name === 'AbortError');
      error = isAbort
        ? 'TIMEOUT'
        : redactSecret(String((err && err.cause && err.cause.code) || (err && err.code) || (err && err.message) || 'CONNECT_ERROR'), secrets);
      // 若 fetch 异常非拒绝，可做一次纯 TCP 兜底确认
      if (!isAbort && typeof tcpProbeImpl === 'function') {
        const tcp = await tcpProbeImpl(webUiUrl, { timeoutMs: probeTimeout }).catch(() => null);
        if (tcp && tcp.reachable) {
          reachable = true;
          error = null;
        }
      }
    } finally {
      clearTimeout(timer);
    }
  } else if (typeof tcpProbeImpl === 'function') {
    const tcp = await tcpProbeImpl(webUiUrl, { timeoutMs: probeTimeout }).catch(() => null);
    reachable = Boolean(tcp && tcp.reachable);
    error = reachable ? null : ((tcp && tcp.error) || 'CONNECT_ERROR');
  }

  const logDirs = deriveSnowLumaLogDirs({ snowlumaLogDir, onebotConfigPath, env });
  const hookLog = scanSnowLumaHookLogs(logDirs, secrets);

  return {
    webUi: {
      url: webUiUrl,
      reachable,
      statusCode,
      latencyMs: Date.now() - t0,
      error,
    },
    hookLog,
  };
}

function urlUsesStandardOneBotPort(rawUrl) {
  try {
    const u = new URL(String(rawUrl || ''));
    const port = Number(u.port || 0);
    return STANDARD_ONEBOT_PORTS.has(port);
  } catch {
    return false;
  }
}

function readAurabotConfigSafe({ aurabot = null, aurabotConfig = null, aurabotDataDir = '', env = process.env } = {}) {
  if (aurabotConfig && typeof aurabotConfig === 'object') return aurabotConfig;
  if (aurabot && typeof aurabot.getConfig === 'function') {
    try {
      const c = aurabot.getConfig();
      if (c && typeof c === 'object') return c;
    } catch { /* ignore */ }
  }
  const dir = String(aurabotDataDir || (env && env.AURABOT_DATA_DIR) || '').trim();
  if (!dir) return null;
  try {
    const file = path.join(dir, 'config.json');
    if (fs.existsSync(file) && fs.statSync(file).isFile()) {
      const parsed = JSON.parse(fs.readFileSync(file, 'utf8').replace(/^\uFEFF/, ''));
      if (parsed && typeof parsed === 'object') return parsed;
    }
  } catch { /* ignore */ }
  return null;
}

function detectSnowlumaInstallSafe({ aurabotCfg = null } = {}) {
  const sl = (aurabotCfg && aurabotCfg.snowluma && typeof aurabotCfg.snowluma === 'object') ? aurabotCfg.snowluma : null;
  const dir = sl ? String(sl.dir || '').trim() : '';
  if (!dir) return { installed: false, hasDir: false, version: null, reason: '未配置 SnowLuma 目录' };
  if (/[^\x00-\x7f]/.test(dir)) {
    return { installed: false, hasDir: true, version: null, reason: 'SnowLuma 目录包含非 ASCII 字符，请改用纯英文路径' };
  }
  try {
    const entry = path.join(dir, 'index.mjs');
    if (fs.existsSync(entry) && fs.statSync(entry).isFile()) {
      return { installed: true, hasDir: true, version: null, reason: '' };
    }
  } catch { /* ignore */ }
  return { installed: false, hasDir: true, version: null, reason: '配置目录中未找到 SnowLuma 入口文件 (index.mjs)' };
}

async function queryKernelSnowlumaStatus(kernel) {
  if (!kernel || typeof kernel.isReady !== 'function' || !kernel.isReady()) return null;
  if (typeof kernel.aurabotApi !== 'function') return null;
  try {
    const res = await kernel.aurabotApi('GET', 'snowluma/status', null, 1500);
    if (!res || typeof res !== 'object' || res.ok === false) return null;
    const sl = (res.snowluma && typeof res.snowluma === 'object') ? res.snowluma : res;
    return {
      installed: Boolean(sl.installed),
      running: Boolean(sl.running),
      attached: Boolean(sl.attached),
      hasDir: Boolean(sl.dir || sl.hasDir),
      version: sl.version || null,
      reason: sl.installed ? '' : redactLogSnippet(sl.reason || sl.error || ''),
    };
  } catch {
    return null;
  }
}

async function resolveSnowlumaStatus({ kernel = null, aurabotCfg = null, snowlumaAux = null, status = 'gateway_offline' } = {}) {
  const kernelSl = await queryKernelSnowlumaStatus(kernel);
  const localInst = detectSnowlumaInstallSafe({ aurabotCfg });
  const installed = kernelSl ? (kernelSl.installed || localInst.installed) : localInst.installed;
  const hasDir = kernelSl ? (kernelSl.hasDir || localInst.hasDir) : localInst.hasDir;
  const version = (kernelSl && kernelSl.version) || localInst.version;
  const reason = installed ? '' : ((kernelSl && kernelSl.reason) || localInst.reason);
  const running = Boolean(
    (snowlumaAux && snowlumaAux.webUi && snowlumaAux.webUi.reachable)
    || (kernelSl && kernelSl.running)
  );
  let snowlumaStatus = 'not_installed';
  if (status === 'ready') {
    snowlumaStatus = 'ready';
  } else if (running) {
    snowlumaStatus = 'running_waiting_qq_login';
  } else if (installed) {
    snowlumaStatus = 'installed_not_running';
  } else {
    snowlumaStatus = 'not_installed';
  }
  return {
    snowlumaStatus,
    installed,
    running,
    hasDir,
    version,
    reason,
  };
}

async function probeQqGatewayInternal({
  config = {},
  kernel = null,
  aurabot = null,
  aurabotConfig = null,
  aurabotDataDir = '',
  onebotConfigPath = '',
  httpUrl = '',
  wsUrl = '',
  token = '',
  httpToken = '',
  wsToken = '',
  tokenEnv = '',
  httpTokenEnv = '',
  wsTokenEnv = '',
  snowlumaWebUiUrl = '',
  snowlumaLogDir = '',
  probeSnowLuma = undefined,
  env = process.env,
  timeoutMs = DEFAULT_PROBE_TIMEOUT_MS,
  fetchImpl = globalThis.fetch,
  tcpProbeImpl = tcpProbeUrl,
  discoverFallback = false,
} = {}) {
  const cfgIngOb = (config && config.events && config.events.ingress && config.events.ingress.onebot) || {};
  const cfgEgOb = (config && config.events && config.events.egress && config.events.egress.onebot) || {};
  const aurabotCfg = readAurabotConfigSafe({ aurabot, aurabotConfig, aurabotDataDir, env });
  const abSl = (aurabotCfg && aurabotCfg.snowluma && typeof aurabotCfg.snowluma === 'object') ? aurabotCfg.snowluma : {};
  const abOb = (aurabotCfg && aurabotCfg.onebot && typeof aurabotCfg.onebot === 'object') ? aurabotCfg.onebot : {};
  const slWebUiFallback = (!snowlumaWebUiUrl && Number(abSl.webuiPort) > 0)
    ? `http://127.0.0.1:${Number(abSl.webuiPort)}`
    : snowlumaWebUiUrl;

  const { parsed: parsedObCfg, diagnostics: configProbeDiagnostics } = parseOneBotConfigWithDiagnostics(
    onebotConfigPath,
    env,
    config,
    aurabotCfg,
  );

  const explicitHttp = normalizeHttpUrl(httpUrl);
  const explicitWs = normalizeWsUrl(wsUrl);
  const configHttp = normalizeHttpUrl(cfgEgOb.httpUrl) || normalizeHttpUrl(abOb.httpUrl) || normalizeHttpUrl(abSl.httpUrl);
  const configWs = normalizeWsUrl(cfgIngOb.wsUrl) || normalizeWsUrl(abOb.wsUrl) || normalizeWsUrl(abSl.wsUrl);
  const obCfgHttp = parsedObCfg ? parsedObCfg.httpUrl : '';
  const obCfgWs = parsedObCfg ? parsedObCfg.wsUrl : '';

  const httpCandidates = explicitHttp && !discoverFallback
    ? [explicitHttp]
    : uniqueStrings([explicitHttp, configHttp, obCfgHttp, ...DEFAULT_HTTP_CANDIDATES]);

  const wsCandidates = explicitWs && !discoverFallback
    ? [explicitWs]
    : uniqueStrings([explicitWs, configWs, obCfgWs, ...DEFAULT_WS_CANDIDATES]);

  // P1 双 Token 独立解析：HTTP 出站与 WS 入站各自独立提取，两者不同时绝不互相覆盖！
  const resolvedHttpTokenEnv = String(
    httpTokenEnv || tokenEnv || cfgEgOb.tokenEnv || ''
  ).trim();
  const resolvedWsTokenEnv = String(
    wsTokenEnv || tokenEnv || cfgIngOb.tokenEnv || ''
  ).trim();
  const envHttpToken = env
    ? String(
      (isValidEnvName(resolvedHttpTokenEnv) ? env[resolvedHttpTokenEnv] : '')
      || env[DEFAULT_ONEBOT_HTTP_TOKEN_ENV]
      || ''
    ).trim()
    : '';
  const envWsToken = env
    ? String(
      (isValidEnvName(resolvedWsTokenEnv) ? env[resolvedWsTokenEnv] : '')
      || env[DEFAULT_ONEBOT_WS_TOKEN_ENV]
      || ''
    ).trim()
    : '';
  const defaultEnvToken = env ? String(env[DEFAULT_ONEBOT_TOKEN_ENV] || env.ONEBOT_TOKEN || '').trim() : '';

  let secretHttpToken = '';
  let secretWsToken = '';
  let tokenSource = 'none';

  const paramHttpTok = String(httpToken || token || '').trim();
  const paramWsTok = String(wsToken || token || '').trim();
  if (paramHttpTok || paramWsTok) {
    secretHttpToken = paramHttpTok;
    secretWsToken = paramWsTok;
    tokenSource = 'param';
  } else if (parsedObCfg && (parsedObCfg._httpToken || parsedObCfg._wsToken)) {
    secretHttpToken = parsedObCfg._httpToken || '';
    secretWsToken = parsedObCfg._wsToken || '';
    tokenSource = 'onebot-config';
  } else if (envHttpToken || envWsToken) {
    secretHttpToken = envHttpToken || '';
    secretWsToken = envWsToken || '';
    tokenSource = 'config-env';
  } else if (defaultEnvToken) {
    secretHttpToken = defaultEnvToken;
    secretWsToken = defaultEnvToken;
    tokenSource = 'env';
  }

  const secretToken = secretHttpToken || secretWsToken;
  const allSecrets = uniqueStrings([secretHttpToken, secretWsToken]);

  let selectedHttp = null;
  const triedHttp = [];
  for (const cand of httpCandidates) {
    const r = await probeSingleHttpGateway(cand, { token: secretHttpToken, timeoutMs, fetchImpl });
    triedHttp.push({ url: r.url, reachable: r.reachable, statusCode: r.statusCode, error: r.error });
    if (r.reachable) {
      selectedHttp = r;
      break;
    }
    if (!selectedHttp) selectedHttp = r;
  }

  let selectedWs = null;
  const triedWs = [];
  for (const cand of wsCandidates) {
    const r = await tcpProbeImpl(cand, { timeoutMs });
    const entry = { url: cand, reachable: Boolean(r && r.reachable), latencyMs: Number(r && r.latencyMs) || 0, error: (r && r.error) || null };
    triedWs.push(entry);
    if (entry.reachable) {
      selectedWs = entry;
      break;
    }
    if (!selectedWs) selectedWs = entry;
  }

  // 精准四态归类：ready | auth_failed | not_logged_in | gateway_offline
  let status = 'gateway_offline';
  let substatus = null;
  let reason = null;
  let hint = '';
  let nextAction = 'start_gateway';

  if (!selectedHttp || !selectedHttp.reachable) {
    status = 'gateway_offline';
    substatus = selectedHttp && selectedHttp.error === 'TIMEOUT' ? 'timeout' : 'http_offline';
    hint = '未检测到运行中的 OneBot / SnowLuma HTTP 网关（ECONNREFUSED / 超时）。请先启动 OneBot / SnowLuma / NapCat 网关并开启 HTTP 与正向 WS 服务。';
    nextAction = 'start_gateway';
  } else if (selectedHttp.authFailed) {
    status = 'auth_failed';
    substatus = selectedHttp.statusCode ? `http_${selectedHttp.statusCode}` : 'auth_error';
    hint = '网关端口已连通，但 Token 鉴权失败（HTTP 401/403）。请核对 OneBot / SnowLuma 配置中的 accessToken，或填入正确 Token 后重试。';
    nextAction = 'check_token';
  } else if (!selectedHttp.loggedIn) {
    status = 'not_logged_in';
    substatus = 'qq_not_logged_in';
    hint = 'OneBot / SnowLuma 网关已启动，但 QQ 尚未登录（get_login_info 未返回有效 user_id）。请在网关界面扫码登录 QQ 后再点击重试。';
    nextAction = 'scan_qq_login';
  } else if (!selectedWs || !selectedWs.reachable) {
    status = 'gateway_offline';
    substatus = 'ws_offline';
    hint = 'HTTP 网关已登录 QQ，但正向 WebSocket 端口未连通。请在 OneBot / SnowLuma 网关中启用正向 WS 服务（默认 3003 / 3001 / 6700）后重试。';
    nextAction = 'enable_ws';
  } else {
    status = 'ready';
    substatus = null;
    hint = `QQ 网关已完全就绪（账号 ${selectedHttp.nickname || selectedHttp.userId}，HTTP 与正向 WS 双通）。`;
    nextAction = 'ready';
  }

  // ★ Stage 3 SnowLuma 增强辅助探诊：
  //   当 3002/3003 等标准 OneBot 端口不通（或显式指定了 SnowLuma WebUI/日志目录）时，
  //   只读探测本地 SnowLuma WebUI (默认 127.0.0.1:5099) 与近期 Hook 超时日志。
  const onebotPortsOffline = (!selectedHttp || !selectedHttp.reachable) || (!selectedWs || !selectedWs.reachable);
  const targetsStandardOneBot = !explicitHttp && !explicitWs
    || httpCandidates.some(urlUsesStandardOneBotPort)
    || wsCandidates.some(urlUsesStandardOneBotPort);
  const explicitSnowLumaRequested = Boolean(
    probeSnowLuma === true
    || snowlumaWebUiUrl
    || snowlumaLogDir
    || (env && (env.SNOWLUMA_WEBUI_URL || env.SNOWLUMA_LOG_DIR))
  );
  const shouldRunSnowLumaAux = probeSnowLuma !== false
    && onebotPortsOffline
    && (explicitSnowLumaRequested || targetsStandardOneBot);

  let snowluma = null;
  if (shouldRunSnowLumaAux) {
    snowluma = await probeSnowLumaAux({
      snowlumaWebUiUrl: slWebUiFallback,
      snowlumaLogDir,
      onebotConfigPath,
      env,
      timeoutMs,
      fetchImpl,
      tcpProbeImpl,
      secrets: allSecrets,
    });
    if (snowluma && snowluma.webUi && snowluma.webUi.reachable) {
      status = 'gateway_offline';
      substatus = 'snowluma_hook_pending';
      reason = 'snowluma_hook_pending';
      nextAction = 'check_snowluma_hook';
      const logExtra = snowluma.hookLog && snowluma.hookLog.recentHookTimeout
        ? `（近期日志检出 ${snowluma.hookLog.hookTimeoutCount} 次 Hook 超时）`
        : '';
      hint = `检测到 SnowLuma WebUI (${snowluma.webUi.url}) 在线，但 OneBot HTTP/WS 端口尚未就绪（snowluma_hook_pending）${logExtra}。通常是 QQ 客户端 Hook 注入挂起或未登录，请检查 QQ 客户端并重新启动注入后再试。`;
    }
  }

  const slRuntime = await resolveSnowlumaStatus({ kernel, aurabotCfg, snowlumaAux: snowluma, status });
  if (status === 'gateway_offline' && slRuntime.snowlumaStatus === 'installed_not_running' && substatus !== 'snowluma_hook_pending') {
    nextAction = 'start_snowluma';
    hint = '检测到本机已安装 SnowLuma 网关但尚未运行（installed_not_running）。请启动 SnowLuma 或点击「一键连接」自动拉起网关。';
  }

  const configSource = explicitHttp || explicitWs
    ? 'explicit'
    : (parsedObCfg && (selectedHttp?.url === obCfgHttp || selectedWs?.url === obCfgWs))
      ? 'onebot-config'
      : (configHttp && selectedHttp?.url === configHttp)
        ? 'config.json'
        : (selectedHttp && selectedHttp.reachable)
          ? 'discovered'
          : 'default';

  const publicProbe = {
    ok: status === 'ready',
    status,
    substatus,
    ...(reason ? { reason } : {}),
    http: {
      url: selectedHttp ? selectedHttp.url : (httpCandidates[0] || ''),
      reachable: Boolean(selectedHttp && selectedHttp.reachable),
      statusCode: selectedHttp ? selectedHttp.statusCode : 0,
      latencyMs: selectedHttp ? selectedHttp.latencyMs : 0,
      error: selectedHttp ? selectedHttp.error : 'NO_CANDIDATE',
    },
    ws: {
      url: selectedWs ? selectedWs.url : (wsCandidates[0] || ''),
      reachable: Boolean(selectedWs && selectedWs.reachable),
      latencyMs: selectedWs ? selectedWs.latencyMs : 0,
      error: selectedWs ? selectedWs.error : 'NO_CANDIDATE',
    },
    login: {
      loggedIn: Boolean(selectedHttp && selectedHttp.loggedIn),
      userId: selectedHttp ? selectedHttp.userId : '',
      nickname: selectedHttp ? selectedHttp.nickname : '',
    },
    ...(snowluma ? { snowluma } : {}),
    snowlumaStatus: slRuntime.snowlumaStatus,
    snowlumaInstall: {
      installed: slRuntime.installed,
      running: slRuntime.running,
      hasDir: slRuntime.hasDir,
      version: slRuntime.version,
      reason: slRuntime.reason,
    },
    hasToken: Boolean(secretToken),
    hasHttpToken: Boolean(secretHttpToken),
    hasWsToken: Boolean(secretWsToken),
    tokensDiffer: Boolean(secretHttpToken && secretWsToken && secretHttpToken !== secretWsToken),
    tokenEnv: resolvedHttpTokenEnv || resolvedWsTokenEnv || (secretToken ? DEFAULT_ONEBOT_HTTP_TOKEN_ENV : ''),
    httpTokenEnv: resolvedHttpTokenEnv || (secretHttpToken ? DEFAULT_ONEBOT_HTTP_TOKEN_ENV : ''),
    wsTokenEnv: resolvedWsTokenEnv || (secretWsToken ? DEFAULT_ONEBOT_WS_TOKEN_ENV : ''),
    tokenSource,
    configSource,
    onebotConfigLoaded: Boolean(parsedObCfg),
    configProbeDiagnostics,
    candidatesTried: {
      http: triedHttp,
      ws: triedWs,
    },
    hint,
    nextAction,
    probedAt: new Date().toISOString(),
  };

  return {
    probe: publicProbe,
    secretToken,
    httpToken: secretHttpToken,
    wsToken: secretWsToken,
    resolvedOnebotConfigPath: parsedObCfg ? parsedObCfg.configPath : '',
    configProbeDiagnostics,
  };
}

/**
 * 探诊 QQ / OneBot 网关（纯只读，0 写盘，绝不回显明文 token）。
 */
export async function probeQqGateway(opts = {}) {
  const { probe } = await probeQqGatewayInternal(opts);
  return probe;
}

function writeJsonAtomic(filePath, data) {
  const abs = path.resolve(String(filePath));
  fs.mkdirSync(path.dirname(abs), { recursive: true });
  const tmp = `${abs}.tmp-${process.pid}-${Date.now()}`;
  fs.writeFileSync(tmp, JSON.stringify(data, null, 2) + '\n', 'utf8');
  fs.renameSync(tmp, abs);
}

/**
 * 一键打通 Aurabot QQ / OneBot 连接：
 *   1. 只读模式下直接 403 SOUL_READONLY 拒绝；
 *   2. 自动探测 OneBot HTTP/WS 与登录状态；
 *   3. 内存注入 token 环境变量（绝不写明文进 config.json）；
 *   4. 原子更新 config.json（.tmp → rename）；
 *   5. 热刷新 outbox 并重置 eventsIngress giveup 退避立刻拉起 WS 重连。
 */
export async function connectQqOneClick({
  config = {},
  configPath = '',
  kernel = null,
  eventsIngress = null,
  outbox = null,
  aurabot = null,
  aurabotConfig = null,
  aurabotDataDir = '',
  options = {},
  env = process.env,
  onReloadIngress = null,
  onReloadOutbox = null,
  onSyncAurabotConfig = null,
  onStartSnowluma = null,
  fetchImpl = globalThis.fetch,
  tcpProbeImpl = tcpProbeUrl,
} = {}) {
  if (readonlyEnabled()) {
    return {
      ...rejection('http', {
        key: 'POST /api/aurabot/qq-connect',
        why: 'AGENT_SOUL_READONLY=1：只读模式下禁止写 config.json 或重连 QQ 通道',
      }, { method: 'POST', path: '/api/aurabot/qq-connect' }),
      httpStatus: 403,
      connected: false,
      steps: [],
    };
  }

  const opts = options && typeof options === 'object' ? options : {};
  const steps = [];

  const runProbeOnce = () => probeQqGatewayInternal({
    config,
    kernel,
    aurabot,
    aurabotConfig,
    aurabotDataDir,
    onebotConfigPath: opts.onebotConfigPath || '',
    httpUrl: opts.httpUrl || '',
    wsUrl: opts.wsUrl || '',
    token: opts.token || '',
    httpToken: opts.httpToken || '',
    wsToken: opts.wsToken || '',
    tokenEnv: opts.tokenEnv || '',
    httpTokenEnv: opts.httpTokenEnv || '',
    wsTokenEnv: opts.wsTokenEnv || '',
    env,
    timeoutMs: opts.timeoutMs || DEFAULT_PROBE_TIMEOUT_MS,
    fetchImpl,
    tcpProbeImpl,
    discoverFallback: Boolean(opts.discoverFallback),
  });

  // Step 1: 探诊网关
  let { probe, secretToken, httpToken, wsToken, resolvedOnebotConfigPath } = await runProbeOnce();
  const getSecrets = () => uniqueStrings([httpToken, wsToken, secretToken]);

  steps.push({
    id: 'probe_gateway',
    ok: probe.status === 'ready',
    status: probe.status,
    snowlumaStatus: probe.snowlumaStatus,
    detail: probe.hint,
  });

  // Step 1b: 若端口离线且本机已安装 SnowLuma，支持 autoStartSnowluma 经 Rust Kernel 自动拉起 SnowLuma 并等待网关就绪
  const wantAutoStartSnowluma = Boolean(opts.autoStartSnowluma);
  const startSnowlumaFn = typeof onStartSnowluma === 'function'
    ? onStartSnowluma
    : (kernel && typeof kernel.isReady === 'function' && kernel.isReady() && typeof kernel.aurabotApi === 'function'
        ? () => kernel.aurabotApi('POST', 'snowluma/start', {}, 15000)
        : null);

  if (
    wantAutoStartSnowluma
    && probe.status === 'gateway_offline'
    && probe.snowlumaStatus === 'installed_not_running'
    && startSnowlumaFn
  ) {
    let startRes = null;
    try {
      startRes = await Promise.resolve(startSnowlumaFn());
    } catch (err) {
      startRes = { ok: false, message: redactSecret(String((err && err.message) || err), getSecrets()) };
    }
    const startOk = startRes == null ? true : startRes.ok !== false;
    steps.push({
      id: 'start_snowluma',
      ok: startOk,
      detail: startOk
        ? (String((startRes && startRes.message) || '已启动 SnowLuma 网关，正在等待 OneBot 端口就绪…'))
        : ('启动 SnowLuma 失败：' + String((startRes && startRes.message) || '未知错误')),
    });
    if (startOk) {
      const waitMs = Math.max(200, Math.min(30000, Number(opts.snowlumaWaitMs) || 8000));
      const pollMs = Math.max(50, Math.min(2000, Number(opts.snowlumaPollMs) || 500));
      const deadline = Date.now() + waitMs;
      while (Date.now() < deadline) {
        await new Promise((r) => setTimeout(r, pollMs));
        const nextProbeRes = await runProbeOnce();
        probe = nextProbeRes.probe;
        if (nextProbeRes.secretToken) secretToken = nextProbeRes.secretToken;
        if (nextProbeRes.httpToken) httpToken = nextProbeRes.httpToken;
        if (nextProbeRes.wsToken) wsToken = nextProbeRes.wsToken;
        if (nextProbeRes.resolvedOnebotConfigPath) resolvedOnebotConfigPath = nextProbeRes.resolvedOnebotConfigPath;
        if (probe.status === 'ready' || probe.status === 'not_logged_in' || probe.status === 'auth_failed') {
          break;
        }
      }
      steps.push({
        id: 'probe_gateway_after_start',
        ok: probe.status === 'ready',
        status: probe.status,
        snowlumaStatus: probe.snowlumaStatus,
        detail: probe.hint,
      });
    }
  }

  const forceWrite = Boolean(opts.forceWrite);
  if (probe.status !== 'ready' && !forceWrite) {
    return {
      ok: false,
      httpStatus: 200,
      connected: false,
      status: probe.status,
      substatus: probe.substatus,
      snowlumaStatus: probe.snowlumaStatus,
      steps,
      probe,
      nextAction: probe.nextAction,
      hint: probe.hint,
    };
  }

  const finalHttpUrl = normalizeHttpUrl(opts.httpUrl) || probe.http.url;
  const finalWsUrl = normalizeWsUrl(opts.wsUrl) || probe.ws.url;
  if (!finalHttpUrl || !finalWsUrl) {
    steps.push({ id: 'validate_endpoints', ok: false, detail: '缺少有效的 HTTP 或 WS 地址' });
    return {
      ok: false,
      httpStatus: 400,
      connected: false,
      status: probe.status,
      steps,
      probe,
      nextAction: 'start_gateway',
      hint: '请提供有效的 OneBot HTTP 与正向 WS 地址。',
    };
  }

  // Step 2: 内存环境变量双通道分离注入 Token（P1：HTTP 与 WS 独立环境变量，config.json 仅保存 tokenEnv 名称，绝不落明文！）
  const cfgEvents = (config.events && typeof config.events === 'object') ? config.events : {};
  const cfgIng = (cfgEvents.ingress && typeof cfgEvents.ingress === 'object') ? cfgEvents.ingress : {};
  const cfgIngOb = (cfgIng.onebot && typeof cfgIng.onebot === 'object') ? cfgIng.onebot : {};
  const cfgEg = (cfgEvents.egress && typeof cfgEvents.egress === 'object') ? cfgEvents.egress : {};
  const cfgEgOb = (cfgEg.onebot && typeof cfgEg.onebot === 'object') ? cfgEg.onebot : {};
  const cfgAb = (config.aurabot && typeof config.aurabot === 'object') ? config.aurabot : {};

  const validOptHttpEnv = isValidEnvName(opts.httpTokenEnv) ? String(opts.httpTokenEnv).trim() : '';
  const validOptWsEnv = isValidEnvName(opts.wsTokenEnv) ? String(opts.wsTokenEnv).trim() : '';
  const validOptSingleEnv = isValidEnvName(opts.tokenEnv) ? String(opts.tokenEnv).trim() : '';
  const validCfgEgEnv = isValidEnvName(cfgEgOb.tokenEnv) ? String(cfgEgOb.tokenEnv).trim() : '';
  const validCfgIngEnv = isValidEnvName(cfgIngOb.tokenEnv) ? String(cfgIngOb.tokenEnv).trim() : '';

  const tokensDiffer = Boolean(httpToken && wsToken && httpToken !== wsToken);
  let effectiveHttpTokenEnv = '';
  let effectiveWsTokenEnv = '';

  if (tokensDiffer) {
    // 两把 token 不同时强制分离两个独立环境变量，绝不互相覆盖
    effectiveHttpTokenEnv = validOptHttpEnv
      || (validCfgEgEnv && validCfgEgEnv !== validCfgIngEnv ? validCfgEgEnv : DEFAULT_ONEBOT_HTTP_TOKEN_ENV);
    effectiveWsTokenEnv = validOptWsEnv
      || (validCfgIngEnv && validCfgIngEnv !== effectiveHttpTokenEnv ? validCfgIngEnv : DEFAULT_ONEBOT_WS_TOKEN_ENV);
    if (effectiveHttpTokenEnv === effectiveWsTokenEnv) {
      effectiveHttpTokenEnv = DEFAULT_ONEBOT_HTTP_TOKEN_ENV;
      effectiveWsTokenEnv = DEFAULT_ONEBOT_WS_TOKEN_ENV;
    }
  } else if (validOptHttpEnv || validOptWsEnv) {
    effectiveHttpTokenEnv = validOptHttpEnv || validOptSingleEnv || (httpToken ? DEFAULT_ONEBOT_HTTP_TOKEN_ENV : '');
    effectiveWsTokenEnv = validOptWsEnv || validOptSingleEnv || (wsToken ? DEFAULT_ONEBOT_WS_TOKEN_ENV : '');
  } else if (validOptSingleEnv) {
    effectiveHttpTokenEnv = validOptSingleEnv;
    effectiveWsTokenEnv = validOptSingleEnv;
  } else {
    effectiveHttpTokenEnv = validCfgEgEnv || (httpToken ? DEFAULT_ONEBOT_HTTP_TOKEN_ENV : '');
    effectiveWsTokenEnv = validCfgIngEnv || (wsToken ? DEFAULT_ONEBOT_WS_TOKEN_ENV : '');
  }

  const injectedEnvNames = [];
  if (httpToken && effectiveHttpTokenEnv && env) {
    env[effectiveHttpTokenEnv] = httpToken;
    injectedEnvNames.push(`HTTP→${effectiveHttpTokenEnv}`);
  }
  if (wsToken && effectiveWsTokenEnv && env) {
    if (effectiveWsTokenEnv !== effectiveHttpTokenEnv || !httpToken || wsToken === httpToken) {
      env[effectiveWsTokenEnv] = wsToken;
      injectedEnvNames.push(`WS→${effectiveWsTokenEnv}`);
    }
  }
  if (injectedEnvNames.length) {
    steps.push({
      id: 'inject_token_env',
      ok: true,
      detail: `已将鉴权凭据分别注入进程内存环境变量 ${injectedEnvNames.join(' / ')}（不写明文入根磁盘配置）`,
    });
  } else {
    const reused = uniqueStrings([effectiveHttpTokenEnv, effectiveWsTokenEnv]);
    steps.push({
      id: 'inject_token_env',
      ok: true,
      detail: reused.length ? `沿用环境变量引用 ${reused.join(' / ')}` : '网关无须 Token（未设置 tokenEnv）',
    });
  }

  // Step 3: 原子更新 config.json（.tmp → rename）并同步刷新内存 config
  const persistedObCfgPath = String(
    opts.onebotConfigPath
    || resolvedOnebotConfigPath
    || cfgIngOb.configPath
    || cfgEgOb.configPath
    || ''
  ).trim();

  const nextIngressOnebot = {
    ...cfgIngOb,
    wsUrl: finalWsUrl,
    tokenEnv: effectiveWsTokenEnv,
    ...(persistedObCfgPath ? { configPath: persistedObCfgPath } : {}),
    ...(probe.login.userId ? { selfId: String(probe.login.userId) } : {}),
  };
  const nextEgressOnebot = {
    ...cfgEgOb,
    httpUrl: finalHttpUrl,
    tokenEnv: effectiveHttpTokenEnv,
    ...(persistedObCfgPath ? { configPath: persistedObCfgPath } : {}),
  };

  // 更新内存中的 config 对象
  config.events = {
    ...cfgEvents,
    ingress: {
      ...cfgIng,
      mode: 'direct-ws',
      onebot: nextIngressOnebot,
    },
    egress: {
      ...cfgEg,
      mode: 'onebot-http',
      onebot: nextEgressOnebot,
    },
  };
  config.aurabot = {
    ...cfgAb,
    enabled: true,
    engine: 'rust',
    runtime: 'rust',
  };

  if (configPath) {
    let diskCfg = {};
    try {
      if (fs.existsSync(configPath)) {
        diskCfg = JSON.parse(fs.readFileSync(configPath, 'utf8').replace(/^\uFEFF/, '')) || {};
      }
    } catch {
      diskCfg = {};
    }
    const diskEvents = (diskCfg.events && typeof diskCfg.events === 'object') ? diskCfg.events : {};
    const diskIng = (diskEvents.ingress && typeof diskEvents.ingress === 'object') ? diskEvents.ingress : {};
    const diskIngOb = (diskIng.onebot && typeof diskIng.onebot === 'object') ? diskIng.onebot : {};
    const diskEg = (diskEvents.egress && typeof diskEvents.egress === 'object') ? diskEvents.egress : {};
    const diskEgOb = (diskEg.onebot && typeof diskEg.onebot === 'object') ? diskEg.onebot : {};
    const diskAb = (diskCfg.aurabot && typeof diskCfg.aurabot === 'object') ? diskCfg.aurabot : {};

    const nextDiskCfg = {
      ...diskCfg,
      events: {
        ...diskEvents,
        ingress: {
          ...diskIng,
          mode: 'direct-ws',
          onebot: {
            ...diskIngOb,
            wsUrl: finalWsUrl,
            tokenEnv: effectiveWsTokenEnv,
            ...(persistedObCfgPath ? { configPath: persistedObCfgPath } : {}),
            ...(probe.login.userId ? { selfId: String(probe.login.userId) } : {}),
          },
        },
        egress: {
          ...diskEg,
          mode: 'onebot-http',
          onebot: {
            ...diskEgOb,
            httpUrl: finalHttpUrl,
            tokenEnv: effectiveHttpTokenEnv,
            ...(persistedObCfgPath ? { configPath: persistedObCfgPath } : {}),
          },
        },
      },
      aurabot: {
        ...diskAb,
        enabled: true,
        engine: 'rust',
        runtime: 'rust',
      },
    };

    try {
      writeJsonAtomic(configPath, nextDiskCfg);
      steps.push({
        id: 'write_config',
        ok: true,
        detail: '已原子更新 config.json（events.ingress=direct-ws、events.egress=onebot-http、aurabot.engine=rust）',
      });
    } catch (err) {
      const msg = redactSecret(String((err && err.message) || err), getSecrets());
      steps.push({ id: 'write_config', ok: false, detail: '原子写 config.json 失败：' + msg });
      return {
        ok: false,
        httpStatus: 500,
        connected: false,
        status: probe.status,
        steps,
        probe,
        nextAction: 'check_permissions',
        hint: '写入 config.json 失败：' + msg,
      };
    }
  } else {
    steps.push({ id: 'write_config', ok: true, detail: '未提供 configPath，已仅更新内存运行配置' });
  }

  // Step 4: 热刷新出站口 Outbox（使用独立 HTTP tokenEnv）
  let outboxRefreshed = false;
  try {
    if (typeof onReloadOutbox === 'function') {
      await Promise.resolve(onReloadOutbox({
        mode: 'onebot-http',
        httpUrl: finalHttpUrl,
        tokenEnv: effectiveHttpTokenEnv,
        config,
      }));
      outboxRefreshed = true;
    } else if (outbox && typeof outbox.reconfigure === 'function') {
      await Promise.resolve(outbox.reconfigure({ mode: 'onebot-http', baseUrl: finalHttpUrl, tokenEnv: effectiveHttpTokenEnv }));
      outboxRefreshed = true;
    } else if (outbox && typeof outbox.reload === 'function') {
      await Promise.resolve(outbox.reload({ mode: 'onebot-http', baseUrl: finalHttpUrl, tokenEnv: effectiveHttpTokenEnv }));
      outboxRefreshed = true;
    }
    // 同步刷新 /api/qq 与 8 个 qq_* 工具的运行期接线（绝不回显或写盘明文 token）
    try { syncQqRuntimeFromConfig(config, env); } catch { /* ignore */ }
    steps.push({
      id: 'refresh_outbox',
      ok: true,
      refreshed: outboxRefreshed,
      detail: outboxRefreshed
        ? `已热刷新出站通道 Outbox → ${finalHttpUrl}`
        : '配置已写入，出站口将在重启或下次刷新时生效',
    });
  } catch (err) {
    steps.push({
      id: 'refresh_outbox',
      ok: false,
      detail: '出站通道热刷新失败：' + redactSecret(String((err && err.message) || err), getSecrets()),
    });
  }

  // Step 5: 热重连入站 WS（使用独立 WS tokenEnv，重置 giveup 退避并拉起连接）
  let ingressReconnected = false;
  try {
    if (typeof onReloadIngress === 'function') {
      await Promise.resolve(onReloadIngress({
        mode: 'direct-ws',
        wsUrl: finalWsUrl,
        tokenEnv: effectiveWsTokenEnv,
        selfId: probe.login.userId || '',
        config,
      }));
      ingressReconnected = true;
    } else if (eventsIngress && typeof eventsIngress.reconnect === 'function') {
      await Promise.resolve(eventsIngress.reconnect({ wsUrl: finalWsUrl, tokenEnv: effectiveWsTokenEnv }));
      ingressReconnected = true;
    } else if (eventsIngress && typeof eventsIngress.restart === 'function') {
      await Promise.resolve(eventsIngress.restart({ wsUrl: finalWsUrl, tokenEnv: effectiveWsTokenEnv }));
      ingressReconnected = true;
    } else if (eventsIngress && typeof eventsIngress.stop === 'function' && typeof eventsIngress.start === 'function') {
      eventsIngress.stop('qq-connect-reconnect', { finalSnapshot: false });
      await Promise.resolve(eventsIngress.start());
      ingressReconnected = true;
    }
    steps.push({
      id: 'reconnect_ingress',
      ok: true,
      reconnected: ingressReconnected,
      detail: ingressReconnected
        ? `已重置入站退避并拉起正向 WS 连接 → ${finalWsUrl}`
        : '入站配置已写入，重启 Core 后立即生效',
    });
  } catch (err) {
    steps.push({
      id: 'reconnect_ingress',
      ok: false,
      detail: '入站 WS 热重连失败：' + redactSecret(String((err && err.message) || err), getSecrets()),
    });
  }

  // Step 6: 同步端点、规范键名 botQq（清理旧大小写键 botQQ/ownerQQ）与 Rust AuraBot snowluma.httpToken/wsToken
  const cleanLoginBotQq = String(probe.login.userId || '').replace(/\D+/g, '');
  if (typeof onSyncAurabotConfig === 'function') {
    try {
      const syncRes = await Promise.resolve(onSyncAurabotConfig({
        httpUrl: finalHttpUrl,
        wsUrl: finalWsUrl,
        botQq: cleanLoginBotQq,
        ...(httpToken ? { httpToken } : {}),
        ...(wsToken ? { wsToken } : {}),
        config,
      }));
      const syncedOk = syncRes == null ? true : syncRes.ok !== false;
      steps.push({
        id: 'sync_aurabot_config',
        ok: syncedOk,
        detail: syncedOk
          ? `已同步 OneBot 端点到 aurabot/config.json（http=${finalHttpUrl}, ws=${finalWsUrl}）`
          : ('同步 aurabot/config.json 失败：' + redactSecret(String((syncRes && syncRes.error) || '未知错误'), getSecrets())),
      });
    } catch (err) {
      steps.push({
        id: 'sync_aurabot_config',
        ok: false,
        detail: '同步 aurabot/config.json 异常：' + redactSecret(String((err && err.message) || err), getSecrets()),
      });
    }
  }

  // 将分离后的 snowluma.httpToken / snowluma.wsToken 与规范键名 botQq 写入 Rust AuraBot（两者不同绝不互覆盖，相同各自填入）
  const rustPatch = {
    onebot: { httpUrl: finalHttpUrl, wsUrl: finalWsUrl },
    snowluma: {
      httpUrl: finalHttpUrl,
      wsUrl: finalWsUrl,
      ...(httpToken ? { httpToken } : {}),
      ...(wsToken ? { wsToken } : {}),
    },
    ...(cleanLoginBotQq ? { botQq: cleanLoginBotQq } : {}),
  };
  let rustTokenSynced = false;
  if (kernel && typeof kernel.isReady === 'function' && kernel.isReady() && typeof kernel.aurabotApi === 'function') {
    try {
      const kRes = await kernel.aurabotApi('POST', 'config', rustPatch, 4000);
      if (kRes && kRes.ok !== false) {
        rustTokenSynced = true;
      }
    } catch { /* ignore */ }
  }
  const abDir = String(aurabotDataDir || (env && env.AURABOT_DATA_DIR) || '').trim();
  if (abDir && (!rustTokenSynced || httpToken || wsToken || cleanLoginBotQq)) {
    try {
      const abFile = path.join(abDir, 'config.json');
      let diskAbCfg = {};
      if (fs.existsSync(abFile) && fs.statSync(abFile).isFile()) {
        diskAbCfg = JSON.parse(fs.readFileSync(abFile, 'utf8').replace(/^\uFEFF/, '')) || {};
      }
      const nextAb = { ...diskAbCfg };
      // P2：规范化为 botQq / ownerQq 并清理旧大小写键，彻底避免重复键报错
      const mergedBot = String(nextAb.botQq || nextAb.botQQ || cleanLoginBotQq || '').replace(/\D+/g, '');
      const mergedOwner = String(nextAb.ownerQq || nextAb.ownerQQ || '').replace(/\D+/g, '');
      delete nextAb.botQQ;
      delete nextAb.ownerQQ;
      if (mergedBot) nextAb.botQq = mergedBot;
      if (mergedOwner) nextAb.ownerQq = mergedOwner;

      const nextSl = (nextAb.snowluma && typeof nextAb.snowluma === 'object') ? { ...nextAb.snowluma } : {};
      nextSl.httpUrl = finalHttpUrl;
      nextSl.wsUrl = finalWsUrl;
      if (httpToken) nextSl.httpToken = httpToken;
      if (wsToken) nextSl.wsToken = wsToken;
      nextAb.snowluma = nextSl;

      const nextOb = (nextAb.onebot && typeof nextAb.onebot === 'object') ? { ...nextAb.onebot } : {};
      nextOb.httpUrl = finalHttpUrl;
      nextOb.wsUrl = finalWsUrl;
      nextAb.onebot = nextOb;

      writeJsonAtomic(abFile, nextAb);
      rustTokenSynced = true;
    } catch { /* ignore */ }
  }
  if (rustTokenSynced && (httpToken || wsToken)) {
    steps.push({
      id: 'sync_aurabot_dual_tokens',
      ok: true,
      detail: `已向 AuraBot 同步独立双 Token（httpTokenSet=${Boolean(httpToken)}, wsTokenSet=${Boolean(wsToken)}）`,
    });
  }

  // Step 7: 可选通知 Aurabot 运行时刷新（不阻断主回执）
  if (aurabot && typeof aurabot.refreshGateway === 'function') {
    try {
      await Promise.resolve(aurabot.refreshGateway({ httpUrl: finalHttpUrl, wsUrl: finalWsUrl }));
      steps.push({ id: 'notify_aurabot', ok: true, detail: '已通知内置 Aurabot 同步最新网关端点' });
    } catch { /* ignore */ }
  }

  const connected = probe.status === 'ready';
  return {
    ok: true,
    httpStatus: 200,
    connected,
    status: probe.status,
    substatus: probe.substatus,
    snowlumaStatus: probe.snowlumaStatus,
    steps,
    config: {
      ingressMode: 'direct-ws',
      wsUrl: finalWsUrl,
      egressMode: 'onebot-http',
      httpUrl: finalHttpUrl,
      tokenEnv: effectiveHttpTokenEnv || effectiveWsTokenEnv,
      httpTokenEnv: effectiveHttpTokenEnv,
      wsTokenEnv: effectiveWsTokenEnv,
      hasToken: Boolean(httpToken || wsToken),
      hasHttpToken: Boolean(httpToken),
      hasWsToken: Boolean(wsToken),
      tokensDiffer,
      selfId: probe.login.userId || '',
      aurabotEnabled: true,
      aurabotRuntime: 'rust',
    },
    probe,
    nextAction: connected ? 'connected' : probe.nextAction,
    hint: connected
      ? `QQ / OneBot 通道已一键打通（${probe.login.nickname || probe.login.userId}），入站 WS 与出站 HTTP 均已就绪！`
      : `配置已保存，但通道尚未完全就绪：${probe.hint}`,
  };
}

/**
 * 将 AuraBot 磁盘/Rust 权威配置热同步到 Core 侧传输层（eventsIngress / outbox / qqRuntime）。
 *   · 用户通过 POST /api/aurabot/rust/api/config 或 /aurabot/api/config 切换 enabled / gateway / onebot / snowluma 后，
 *     立刻生效，无需重启 Core；
 *   · P1 双 Token 分离：分别提取 HTTP 与 WS token，各自注入独立内存环境变量（SOUL_ONEBOT_HTTP_TOKEN / SOUL_ONEBOT_WS_TOKEN）；
 *   · 严守零明文写盘铁律：若配置中含 token，仅注入进程内存 env[tokenEnv]，绝不写入 Core config.json 或回显日志。
 */
export function syncCoreTransportFromAurabotConfig({
  aurabotConfig = null,
  aurabot = null,
  aurabotDataDir = '',
  config = {},
  env = process.env,
  onReloadOutbox = null,
  onReloadIngress = null,
} = {}) {
  const abCfg = readAurabotConfigSafe({ aurabot, aurabotConfig, aurabotDataDir, env });
  if (!abCfg || typeof abCfg !== 'object' || !config || typeof config !== 'object') {
    return { synced: false, reason: 'no-aurabot-config' };
  }

  const enabled = abCfg.enabled === true;
  const gw = String(abCfg.gateway || 'snowluma').trim().toLowerCase();
  const abOb = (abCfg.onebot && typeof abCfg.onebot === 'object') ? abCfg.onebot : {};
  const abSl = (abCfg.snowluma && typeof abCfg.snowluma === 'object') ? abCfg.snowluma : {};

  const httpUrl = gw === 'onebot'
    ? (normalizeHttpUrl(abOb.httpUrl) || normalizeHttpUrl(abSl.httpUrl))
    : (normalizeHttpUrl(abSl.httpUrl) || normalizeHttpUrl(abOb.httpUrl));
  const wsUrl = gw === 'onebot'
    ? (normalizeWsUrl(abOb.wsUrl) || normalizeWsUrl(abSl.wsUrl))
    : (normalizeWsUrl(abSl.wsUrl) || normalizeWsUrl(abOb.wsUrl));

  // P1：HTTP 优先 snowluma.httpToken 再回落 onebot.accessToken；WS 优先 snowluma.wsToken 再回落 onebot.accessToken
  const httpMemToken = String(abSl.httpToken || abOb.httpToken || abOb.accessToken || abOb.token || '').trim();
  const wsMemToken = String(abSl.wsToken || abOb.wsToken || abOb.accessToken || abOb.token || '').trim();
  const botQq = String(abCfg.botQq || abCfg.botQQ || '').replace(/\D+/g, '');

  const cfgEvents = (config.events && typeof config.events === 'object') ? config.events : {};
  const cfgIng = (cfgEvents.ingress && typeof cfgEvents.ingress === 'object') ? cfgEvents.ingress : {};
  const cfgIngOb = (cfgIng.onebot && typeof cfgIng.onebot === 'object') ? cfgIng.onebot : {};
  const cfgEg = (cfgEvents.egress && typeof cfgEvents.egress === 'object') ? cfgEvents.egress : {};
  const cfgEgOb = (cfgEg.onebot && typeof cfgEg.onebot === 'object') ? cfgEg.onebot : {};

  const tokensDiffer = Boolean(httpMemToken && wsMemToken && httpMemToken !== wsMemToken);
  let httpTokenEnv = isValidEnvName(cfgEgOb.tokenEnv) ? String(cfgEgOb.tokenEnv).trim() : '';
  let wsTokenEnv = isValidEnvName(cfgIngOb.tokenEnv) ? String(cfgIngOb.tokenEnv).trim() : '';

  if (tokensDiffer) {
    if (!httpTokenEnv || httpTokenEnv === wsTokenEnv) httpTokenEnv = DEFAULT_ONEBOT_HTTP_TOKEN_ENV;
    if (!wsTokenEnv || wsTokenEnv === httpTokenEnv) wsTokenEnv = DEFAULT_ONEBOT_WS_TOKEN_ENV;
  } else {
    if (httpMemToken && !httpTokenEnv) httpTokenEnv = DEFAULT_ONEBOT_HTTP_TOKEN_ENV;
    if (wsMemToken && !wsTokenEnv) wsTokenEnv = DEFAULT_ONEBOT_WS_TOKEN_ENV;
  }

  if (env) {
    if (httpMemToken && httpTokenEnv) env[httpTokenEnv] = httpMemToken;
    if (wsMemToken && wsTokenEnv) env[wsTokenEnv] = wsMemToken;
  }

  const prevIngMode = String(cfgIng.mode || 'off');
  const prevIngWs = normalizeWsUrl(cfgIngOb.wsUrl);
  const prevEgMode = String(cfgEg.mode || 'off');
  const prevEgHttp = normalizeHttpUrl(cfgEgOb.httpUrl);

  let changedIngress = false;
  let changedOutbox = false;

  if (!enabled) {
    if (prevIngMode !== 'off') {
      config.events = {
        ...cfgEvents,
        ingress: { ...cfgIng, mode: 'off' },
        egress: prevEgMode !== 'off' ? { ...cfgEg, mode: 'off' } : cfgEg,
      };
      changedIngress = true;
      changedOutbox = prevEgMode !== 'off';
    } else if (prevEgMode !== 'off') {
      config.events = {
        ...cfgEvents,
        egress: { ...cfgEg, mode: 'off' },
      };
      changedOutbox = true;
    }
  } else {
    const nextIng = { ...cfgIng };
    const nextEg = { ...cfgEg };
    if (wsUrl) {
      const nextIngOb = {
        ...cfgIngOb,
        wsUrl,
        ...(wsTokenEnv ? { tokenEnv: wsTokenEnv } : {}),
        ...(botQq ? { selfId: botQq } : {}),
      };
      if (prevIngMode !== 'direct-ws' || prevIngWs !== wsUrl || cfgIngOb.selfId !== nextIngOb.selfId || cfgIngOb.tokenEnv !== nextIngOb.tokenEnv) {
        nextIng.mode = 'direct-ws';
        nextIng.onebot = nextIngOb;
        changedIngress = true;
      }
    }
    if (httpUrl) {
      const nextEgOb = {
        ...cfgEgOb,
        httpUrl,
        ...(httpTokenEnv ? { tokenEnv: httpTokenEnv } : {}),
      };
      if (prevEgMode !== 'onebot-http' || prevEgHttp !== httpUrl || cfgEgOb.tokenEnv !== nextEgOb.tokenEnv) {
        nextEg.mode = 'onebot-http';
        nextEg.onebot = nextEgOb;
        changedOutbox = true;
      }
    }
    if (changedIngress || changedOutbox) {
      config.events = { ...cfgEvents, ingress: nextIng, egress: nextEg };
    }
  }

  if (changedOutbox) {
    if (typeof onReloadOutbox === 'function') {
      try { onReloadOutbox(); } catch { /* ignore */ }
    } else {
      try { syncQqRuntimeFromConfig(config, env); } catch { /* ignore */ }
    }
  }
  if (changedIngress && typeof onReloadIngress === 'function') {
    try { onReloadIngress(); } catch { /* ignore */ }
  }

  return {
    synced: true,
    enabled,
    gateway: gw,
    httpUrl,
    wsUrl,
    httpTokenEnv,
    wsTokenEnv,
    changedOutbox,
    changedIngress,
  };
}

function sendJson(res, code, obj, headOnly = false) {
  if (!res || res.writableEnded || res.headersSent) return;
  const body = JSON.stringify(obj);
  res.writeHead(code, {
    'Content-Type': 'application/json; charset=utf-8',
    'Content-Length': Buffer.byteLength(body),
    'Cache-Control': 'no-store',
  });
  res.end(headOnly ? undefined : body);
}

function readJsonBody(req) {
  return new Promise((resolve, reject) => {
    const chunks = [];
    let total = 0;
    req.on('data', (c) => {
      const buf = Buffer.isBuffer(c) ? c : Buffer.from(String(c));
      total += buf.length;
      if (total > MAX_BODY_BYTES) {
        try { req.destroy(); } catch {}
        reject(new Error('请求体超过上限'));
        return;
      }
      chunks.push(buf);
    });
    req.on('end', () => {
      if (!total) return resolve({});
      try {
        const parsed = JSON.parse(Buffer.concat(chunks).toString('utf8'));
        if (parsed && typeof parsed === 'object' && !Array.isArray(parsed)) return resolve(parsed);
        reject(new Error('请求体必须是 JSON 对象'));
      } catch {
        reject(new Error('JSON 解析失败'));
      }
    });
    req.on('error', reject);
  });
}

export function isAurabotQqConnectPath(pathname) {
  const p = String(pathname || '');
  return p === '/api/aurabot/qq-probe' || p === '/api/aurabot/qq-connect';
}

/**
 * HTTP 路由处理器：
 *   - GET  /api/aurabot/qq-probe   （只读探诊，0 写盘，绝不回显 token）
 *   - POST /api/aurabot/qq-connect （一键打通，拒只读）
 */
export async function handleAurabotQqConnectApi(req, res, pathname, deps = {}) {
  const p = String(pathname || '');
  if (!isAurabotQqConnectPath(p)) return false;

  const method = String((req && req.method) || 'GET').toUpperCase();

  if (p === '/api/aurabot/qq-probe') {
    if (method !== 'GET' && method !== 'HEAD') {
      sendJson(res, 405, { ok: false, error: '只支持 GET /api/aurabot/qq-probe' });
      return true;
    }
    let u = null;
    try { u = new URL(req.url, 'http://localhost'); } catch { u = null; }
    const sp = u ? u.searchParams : new URLSearchParams();
    try {
      const probe = await probeQqGateway({
        config: deps.config || {},
        kernel: deps.kernel || null,
        aurabot: typeof deps.getAurabot === 'function' ? deps.getAurabot() : (deps.aurabot || null),
        aurabotDataDir: deps.aurabotDataDir || '',
        onebotConfigPath: sp.get('onebotConfigPath') || '',
        httpUrl: sp.get('httpUrl') || '',
        wsUrl: sp.get('wsUrl') || '',
        tokenEnv: sp.get('tokenEnv') || '',
        snowlumaWebUiUrl: sp.get('snowlumaWebUiUrl') || '',
        snowlumaLogDir: sp.get('snowlumaLogDir') || '',
        env: deps.env || process.env,
        timeoutMs: Number(sp.get('timeoutMs')) || DEFAULT_PROBE_TIMEOUT_MS,
        fetchImpl: deps.fetchImpl || globalThis.fetch,
        tcpProbeImpl: deps.tcpProbeImpl || tcpProbeUrl,
      });
      sendJson(res, 200, probe, method === 'HEAD');
    } catch (err) {
      sendJson(res, 500, { ok: false, status: 'gateway_offline', error: String((err && err.message) || err).slice(0, 200) }, method === 'HEAD');
    }
    return true;
  }

  // POST /api/aurabot/qq-connect
  if (method !== 'POST') {
    sendJson(res, 405, { ok: false, error: '只支持 POST /api/aurabot/qq-connect' });
    return true;
  }
  if (readonlyEnabled()) {
    sendJson(
      res,
      403,
      rejection('http', {
        key: 'POST /api/aurabot/qq-connect',
        why: 'AGENT_SOUL_READONLY=1：只读模式下禁止写 config.json 或重连 QQ 通道',
      }, { method: 'POST', path: '/api/aurabot/qq-connect' })
    );
    return true;
  }

  let body;
  try {
    body = req.body && typeof req.body === 'object' ? req.body : await readJsonBody(req);
  } catch (err) {
    sendJson(res, 400, { ok: false, error: String((err && err.message) || err) });
    return true;
  }

  try {
    const result = await connectQqOneClick({
      config: deps.config || {},
      configPath: deps.configPath || '',
      kernel: deps.kernel || null,
      eventsIngress: typeof deps.getEventsIngress === 'function' ? deps.getEventsIngress() : (deps.eventsIngress || null),
      outbox: typeof deps.getOutbox === 'function' ? deps.getOutbox() : (deps.outbox || null),
      aurabot: typeof deps.getAurabot === 'function' ? deps.getAurabot() : (deps.aurabot || null),
      aurabotDataDir: deps.aurabotDataDir || '',
      options: body,
      env: deps.env || process.env,
      onReloadIngress: deps.onReloadIngress || null,
      onReloadOutbox: deps.onReloadOutbox || null,
      onSyncAurabotConfig: deps.onSyncAurabotConfig || null,
      onStartSnowluma: deps.onStartSnowluma || null,
      fetchImpl: deps.fetchImpl || globalThis.fetch,
      tcpProbeImpl: deps.tcpProbeImpl || tcpProbeUrl,
    });
    const code = result.httpStatus || (result.ok ? 200 : 400);
    const { httpStatus: _ignored, ...payload } = result;
    sendJson(res, code, payload);
  } catch (err) {
    sendJson(res, 500, { ok: false, connected: false, error: String((err && err.message) || err).slice(0, 200) });
  }
  return true;
}

/**
 * OneBot / SnowLuma WebSocket 断连重连退避与僵尸连接心跳看门狗：
 * - 指数退避（含可控抖动）防断网雪崩，稳定连接满 healthyResetMs 后自动归零退避；
 * - 心跳活动超时（zombieTimeoutMs）主动识别半开僵尸 socket，触发强制回收与重连。
 */
export function createWsReconnectWatchdog({
  baseDelayMs = 1000,
  maxDelayMs = 30000,
  factor = 2,
  jitterRatio = 0.2,
  heartbeatIntervalMs = 15000,
  zombieTimeoutMs = 45000,
  healthyResetMs = 20000,
  now = () => Date.now(),
  random = () => Math.random(),
  onReconnect = null,
  onPing = null,
  onZombieDetected = null,
  scheduleTimeout = (fn, ms) => setTimeout(fn, ms),
  clearScheduledTimeout = (t) => clearTimeout(t),
  scheduleInterval = (fn, ms) => setInterval(fn, ms),
  clearScheduledInterval = (t) => clearInterval(t),
} = {}) {
  const safeBase = Math.max(50, Number(baseDelayMs) || 1000);
  const safeMax = Math.max(safeBase, Number(maxDelayMs) || 30000);
  const safeFactor = Math.max(1.1, Number(factor) || 2);
  const safeJitter = Math.max(0, Math.min(0.5, Number(jitterRatio) || 0));
  const safeZombieMs = Math.max(1000, Number(zombieTimeoutMs) || 45000);
  const safeHeartbeatMs = Math.max(200, Number(heartbeatIntervalMs) || 15000);
  const safeHealthyResetMs = Math.max(1000, Number(healthyResetMs) || 20000);

  let state = 'idle'; // idle | connected | reconnecting | stopped
  let attempt = 0;
  let connectedAtMs = null;
  let lastActivityAtMs = null;
  let lastDisconnectReason = '';
  let zombieDetections = 0;
  let reconnectTriggers = 0;
  let reconnectTimer = null;
  let heartbeatTimer = null;

  function clearReconnectTimer() {
    if (reconnectTimer != null) {
      try { clearScheduledTimeout(reconnectTimer); } catch {}
      reconnectTimer = null;
    }
  }

  function clearHeartbeatTimer() {
    if (heartbeatTimer != null) {
      try { clearScheduledInterval(heartbeatTimer); } catch {}
      heartbeatTimer = null;
    }
  }

  function computeNextDelayMs(nextAttempt) {
    const raw = Math.min(safeMax, Math.round(safeBase * Math.pow(safeFactor, Math.max(0, nextAttempt - 1))));
    if (safeJitter <= 0) return raw;
    const delta = Math.round(raw * safeJitter * (2 * Math.max(0, Math.min(1, Number(random()) || 0)) - 1));
    return Math.max(50, Math.min(safeMax, raw + delta));
  }

  function scheduleReconnect(reason = 'disconnected') {
    if (state === 'stopped') return null;
    clearReconnectTimer();
    state = 'reconnecting';
    lastDisconnectReason = String(reason || 'disconnected');
    attempt += 1;
    const delayMs = computeNextDelayMs(attempt);
    reconnectTimer = scheduleTimeout(() => {
      reconnectTimer = null;
      if (state === 'stopped') return;
      reconnectTriggers += 1;
      if (typeof onReconnect === 'function') {
        try { onReconnect({ attempt, delayMs, reason: lastDisconnectReason }); } catch {}
      }
    }, delayMs);
    if (reconnectTimer && typeof reconnectTimer.unref === 'function') reconnectTimer.unref();
    return { attempt, delayMs };
  }

  function markConnected() {
    if (state === 'stopped') return;
    clearReconnectTimer();
    const ts = now();
    state = 'connected';
    connectedAtMs = ts;
    lastActivityAtMs = ts;
    ensureHeartbeatTimer();
  }

  function markActivity() {
    if (state === 'stopped') return;
    const ts = now();
    lastActivityAtMs = ts;
    if (state === 'connected' && connectedAtMs != null && (ts - connectedAtMs) >= safeHealthyResetMs) {
      attempt = 0;
    }
  }

  function markDisconnected(reason = 'socket_closed') {
    if (state === 'stopped') return null;
    const ts = now();
    if (connectedAtMs != null && (ts - connectedAtMs) >= safeHealthyResetMs) {
      attempt = 0;
    }
    connectedAtMs = null;
    clearHeartbeatTimer();
    return scheduleReconnect(reason);
  }

  function tick() {
    if (state !== 'connected') return { ok: true, state, zombie: false };
    const ts = now();
    if (connectedAtMs != null && (ts - connectedAtMs) >= safeHealthyResetMs) {
      attempt = 0;
    }
    const idleMs = lastActivityAtMs != null ? Math.max(0, ts - lastActivityAtMs) : 0;
    if (idleMs >= safeZombieMs) {
      zombieDetections += 1;
      if (typeof onZombieDetected === 'function') {
        try { onZombieDetected({ idleMs, zombieDetections }); } catch {}
      }
      const scheduled = markDisconnected('zombie_heartbeat_timeout');
      return { ok: false, state, zombie: true, idleMs, scheduled };
    }
    if (typeof onPing === 'function') {
      try { onPing({ idleMs }); } catch {}
    }
    return { ok: true, state, zombie: false, idleMs };
  }

  function ensureHeartbeatTimer() {
    if (heartbeatTimer != null || state === 'stopped') return;
    heartbeatTimer = scheduleInterval(() => { tick(); }, safeHeartbeatMs);
    if (heartbeatTimer && typeof heartbeatTimer.unref === 'function') heartbeatTimer.unref();
  }

  function stop() {
    state = 'stopped';
    clearReconnectTimer();
    clearHeartbeatTimer();
  }

  function getState() {
    return {
      state,
      attempt,
      connectedAtMs,
      lastActivityAtMs,
      lastDisconnectReason,
      zombieDetections,
      reconnectTriggers,
    };
  }

  return {
    markConnected,
    markActivity,
    markDisconnected,
    tick,
    stop,
    getState,
    computeNextDelayMs,
  };
}
