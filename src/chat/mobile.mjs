// 手机通道 —— 手机当Agent的声带 + 手机上的轻量聊天页（src/web/phone.html）
// ============================================================================
// ★★ 为什么是**第二个监听**，而不是主 server 上加一条路由
//
//   老版（dsh-tools/dsh-agent-soul/plugins/chat/index.js）自己起 8898，两条理由都要保留：
//     ① 宿主 Web 只绑 127.0.0.1 —— 手机根本连不上；
//     ② 宿主 Web 要鉴权，而那个 token 属于**凭据**（硬线：不读、不复述、不交出）。
//   搬到这个独立软件以后，那两条没有消失，只是换了名字：
//     ① config.host 默认 127.0.0.1（src/config.mjs）—— 这是对的，GUI 本来就只该本机看；
//     ② 新软件没有鉴权层，这一版也**不打算造一个**。
//   所以：主 server 保持 127.0.0.1，手机通道单独绑 0.0.0.0。**两个监听，两种暴露等级。**
//
// ★★★ 0.0.0.0 的代价，必须写在代码里、页面上、README 里：
//     同一个局域网里任何设备都能**打开**这一页。能做的只有两件事：读最近的对话、发一条消息 ——
//     但「发一条消息」会叫醒 agent 循环，而 agent 有自己的工具（run_shell / edit_file）。
//     刻意不做（是「不做」，不是「还没做」）：文件访问 / 命令执行 / 上传 / TTS /
//     改配置 / 写别的会话 / 列会话目录。
//     要关：config.json 里 "chat": { "enabled": false }，或环境变量 AGENT_SOUL_CHAT=off，然后重启。
//
// ★★ 2026-12-02：**加了配对**（src/chat/pairing.mjs），默认 chat.auth = 'pairing'。
//   旧注释不加口令的理由仍然成立 —— 固定口令要落进 config.json，转发一次截图就没了。
//   所以这里不是口令，而是「电脑端生成一次性 6 位配对码 → 手机换一个只属于它的设备凭证」：
//   config.json 里没有任何秘密；凭证只以哈希落盘；电脑端可一键撤销。
//   未配对的手机只能看到配对页，/api/recent 与 /api/send 一律 401。
//   chat.auth = 'off' 只在绑回环地址（127.0.0.1 / ::1）时允许 —— 绑 0.0.0.0 又关认证 → 拒绝启动。
// ★★ 2026-12-02 复核补：**Host 头白名单**（src/web/host-guard.mjs，防 DNS 重绑定）。
//   只认回环名字、本机网卡地址与主机名；反向代理 / 隧道的名字写进 config.chat.allowedHosts。
//   Host 写坏（带空格之类）以前会让 new URL() 在 try 之外抛错 —— 一个请求就能把整个进程带走。
//
// ★★ 老版的四类路由，这一版只搬了两类：
//     搬了：/（手机页）、/api/send（发一条）、最近的对话（老版没有，是这次新加的）；
//     没搬：/api/upload、/api/file、/api/received（文件双向）、/api/audio、/api/tts（声音）、
//           /api/probe、/api/dig（把 ctx 里所有服务的方法名挖出来）—— 后两个是插件期的探测工具，
//           在独立软件里既没有 ctx 也没有意义，搬过来只是多一个信息泄露面。
//   没搬的那些会回 410（不是 404）—— 「刻意关掉」和「没这个路由」必须能分开。

import http from 'node:http';
import { pulseReply } from '../memory/echo-pulse-review.mjs';
import { reviewDelivery } from '../memory/echo-answer-chain.mjs';
import crypto from 'node:crypto';
import fs from 'node:fs';
import path from 'node:path';
import os from 'node:os';
import { fileURLToPath } from 'node:url';
import { FRAME } from '../session/frame.mjs';
// ★ 2026-11-10（G2a）：写面判据只有一份 —— 手机通道也问它，不自己判。
import { readonlyEnabled, classifyHttp, rejection } from '../security/write-manifest.mjs';
import { createChatPairing, presentedChatTokens, chatCookieHeader } from './pairing.mjs';
import { hostAllowed, isOriginAllowedForRequest, rejectHost } from '../web/host-guard.mjs';
// ★ 2026-12：Powertools 请求遥测按来源归类 —— 手机通道的回合记为 source=chat
import { withRequestContext } from '../powertools/telemetry.mjs';
// ★ 2.6 记忆同步（agent-soul-memsync/v1）：/api/memory/status|export|import，默认关，见 README「记忆同步」
import { createMemsync, registerSyncOriginLabels } from './memsync-http.mjs';
import { IMPORT_MAX_BODY_BYTES } from './memsync.mjs';
import { createAcpWsServer, ACP_WS_PATH } from '../acp-server/ws-endpoint.mjs';
import { ACP_PROTOCOL_VERSION, sanitizeOutboundValue, sanitizePublicMessage } from '../acp-server/protocol.mjs';
import { createExtensionsHandler } from '../acp-server/extensions.mjs';

const HERE = path.dirname(fileURLToPath(import.meta.url));
const PHONE_HTML = path.join(HERE, '..', 'web', 'phone.html');
export const REMOTE_ACP_STATE_FILE = 'remote-acp-state.json';

/** 只读加载 <dataDir>/remote-acp-state.json；文件不存在或格式异常时返回 null。 */
export function readRemoteAcpState(dataDir) {
  if (!dataDir) return null;
  const file = path.join(String(dataDir), REMOTE_ACP_STATE_FILE);
  try {
    if (!fs.existsSync(file)) return null;
    const raw = fs.readFileSync(file, 'utf8');
    const parsed = JSON.parse(raw);
    if (!parsed || typeof parsed !== 'object' || typeof parsed.enabled !== 'boolean') return null;
    return {
      enabled: parsed.enabled,
      updatedAt: typeof parsed.updatedAt === 'string' ? parsed.updatedAt : null,
      file,
    };
  } catch {
    return null;
  }
}

/** 原子持久化远程 ACP 开关至 <dataDir>/remote-acp-state.json（不污染仓库 config.json）。 */
export function writeRemoteAcpState(dataDir, enabled) {
  if (!dataDir) {
    const err = new Error('缺少 dataDir，无法持久化 remoteAcp 状态');
    err.code = 'NO_DATADIR';
    throw err;
  }
  const dir = String(dataDir);
  fs.mkdirSync(dir, { recursive: true });
  const file = path.join(dir, REMOTE_ACP_STATE_FILE);
  const updatedAt = new Date().toISOString();
  const payload = JSON.stringify({ enabled: Boolean(enabled), updatedAt }, null, 2) + '\n';
  const tmp = file + '.tmp-' + process.pid + '-' + crypto.randomBytes(4).toString('hex');
  try {
    const fd = fs.openSync(tmp, 'w', 0o600);
    try {
      fs.writeFileSync(fd, payload, 'utf8');
      try { fs.fsyncSync(fd); } catch { /* 某些虚拟文件系统不支持 fsync */ }
    } finally {
      fs.closeSync(fd);
    }
    let lastErr = null;
    for (let i = 0; i < 4; i++) {
      try {
        fs.renameSync(tmp, file);
        lastErr = null;
        break;
      } catch (e) {
        lastErr = e;
        const code = e && e.code;
        if (code !== 'EPERM' && code !== 'EACCES' && code !== 'EBUSY') break;
      }
    }
    if (lastErr) throw lastErr;
  } catch (e) {
    try { if (fs.existsSync(tmp)) fs.unlinkSync(tmp); } catch { /* ignore */ }
    const err = new Error('持久化 remote-acp-state.json 失败：' + String((e && e.message) || e));
    err.code = 'PERSIST_FAILED';
    throw err;
  }
  return { enabled: Boolean(enabled), updatedAt, file };
}

/**
 * 默认值。
 * ★ 为什么不放进 src/config.mjs 的 DEFAULTS：这次的写域不含那个文件（它和 server.mjs 一起，
 *   是别人在改的两份）。放这里的效果一样 —— loadConfig() 是 deepMerge(DEFAULTS, config.json)，
 *   config.json 里写了 chat 组就一定会原样出现在 cfg.chat 上。
 *   ★ 但这意味着**参数页看不见这几项**（CFG_GROUPS 在 server.mjs 里），
 *   这一条要写进 README，不能装作它已经在设置面板里了。
 */
export const CHAT_DEFAULTS = {
  enabled: true,          // ★ 默认开：老版装上就活。关法见上面那行，三种都行
  host: '0.0.0.0',        // ★ 这个默认值就是整个模块的目的，不是随手写的
  auth: 'pairing',        // ★ 2026-12-02：'pairing'（默认）| 'off'（只允许回环地址）
  port: 8898,
  session: null,          // null = 用「最近说过话的那个会话」
  recentLimit: 40,
  maxTextChars: 8000,     // 单条消息进页面的上限（不是发送上限，发送上限见 maxBodyBytes）
  maxBodyBytes: 64 * 1024,
  tailBytes: 512 * 1024,  // 只读 frames.jsonl 的尾部这么多字节，见 tailFrames 的注释
  remoteAcpEnabled: true, // /api/acp/ws 通用 ACP v1 远程灵魂端点开关
  remoteAcpDisabled: false, // 已配对但管理员临时禁用远程灵魂（回 403 REMOTE_DISABLED）
  remoteAcpApprovalTimeoutMs: 5 * 60 * 1000,
};

/** 合并顺序：默认值 ← config.chat ← 环境变量。环境变量放最后，因为它是最不容易改错的那个。 */
export function chatSettings(config) {
  const c = (config && config.chat) || {};
  const envChat = String(process.env.AGENT_SOUL_CHAT || '').trim().toLowerCase();
  const envOff = envChat === 'off' || envChat === '0' || envChat === 'false' || envChat === 'no';
  const envRemoteAcp = String(process.env.AGENT_SOUL_REMOTE_ACP || '').trim().toLowerCase();
  const envRemoteOff = envRemoteAcp === 'off' || envRemoteAcp === '0' || envRemoteAcp === 'false' || envRemoteAcp === 'no';
  const envRemoteOn = envRemoteAcp === 'on' || envRemoteAcp === '1' || envRemoteAcp === 'true' || envRemoteAcp === 'yes';
  const envPort = Number(process.env.AGENT_SOUL_CHAT_PORT || '');
  const envHost = process.env.AGENT_SOUL_CHAT_HOST || '';
  const envAuth = String(process.env.AGENT_SOUL_CHAT_AUTH || '').trim().toLowerCase();
  const num = (v, d) => (Number.isInteger(Number(v)) && Number(v) > 0 ? Number(v) : d);
  // 认证模式只有两个合法值；写错（'none' / 'false' / 拼错）一律按 'pairing' —— 宁可多一道门。
  const rawAuth = envAuth || String(c.auth || '').trim().toLowerCase() || CHAT_DEFAULTS.auth;
  const rc = (c.remoteAcp && typeof c.remoteAcp === 'object') ? c.remoteAcp : {};
  const persistedRemote = readRemoteAcpState(config && config.dataDir);
  let remoteAcpEnabled;
  let remoteAcpSource;
  if (envRemoteOff) {
    remoteAcpEnabled = false;
    remoteAcpSource = 'env';
  } else if (envRemoteOn) {
    remoteAcpEnabled = true;
    remoteAcpSource = 'env';
  } else if (persistedRemote && typeof persistedRemote.enabled === 'boolean') {
    remoteAcpEnabled = persistedRemote.enabled;
    remoteAcpSource = 'state';
  } else if (rc.enabled !== undefined) {
    remoteAcpEnabled = Boolean(rc.enabled);
    remoteAcpSource = 'config';
  } else {
    remoteAcpEnabled = CHAT_DEFAULTS.remoteAcpEnabled;
    remoteAcpSource = 'default';
  }
  const remoteAcpDisabled = rc.disabled === true;
  const remoteAcpApprovalTimeoutMs = num(rc.approvalTimeoutMs, CHAT_DEFAULTS.remoteAcpApprovalTimeoutMs);
  return {
    enabled: envOff ? false : (c.enabled === undefined ? CHAT_DEFAULTS.enabled : Boolean(c.enabled)),
    host: envHost || c.host || CHAT_DEFAULTS.host,
    auth: rawAuth === 'off' ? 'off' : 'pairing',
    port: num(envPort, num(c.port, CHAT_DEFAULTS.port)),
    session: c.session || null,
    recentLimit: num(c.recentLimit, CHAT_DEFAULTS.recentLimit),
    maxTextChars: num(c.maxTextChars, CHAT_DEFAULTS.maxTextChars),
    maxBodyBytes: num(c.maxBodyBytes, CHAT_DEFAULTS.maxBodyBytes),
    tailBytes: num(c.tailBytes, CHAT_DEFAULTS.tailBytes),
    remoteAcp: {
      enabled: remoteAcpEnabled,
      disabled: remoteAcpDisabled,
      approvalTimeoutMs: remoteAcpApprovalTimeoutMs,
    },
    /** 额外允许的 Host 名（反向代理 / 隧道）；本机地址与回环名字不用写。见 src/web/host-guard.mjs */
    allowedHosts: Array.isArray(c.allowedHosts) ? c.allowedHosts.map((x) => String(x)).filter(Boolean) : [],
    /** 显式精确允许的浏览器跨源 Origin（必须含完整协议与端口，例如 https://phone.example.com）；与 allowedHosts 严格分离。 */
    allowedOrigins: Array.isArray(c.allowedOrigins) ? c.allowedOrigins.map((x) => String(x).trim()).filter(Boolean) : [],
    /** 这些值是哪儿来的 —— status 里要能说清「你改的那行到底生效了没有」 */
    sources: {
      enabled: envOff ? 'env' : (c.enabled === undefined ? 'default' : 'config'),
      host: envHost ? 'env' : (c.host ? 'config' : 'default'),
      port: envPort ? 'env' : (c.port ? 'config' : 'default'),
      auth: envAuth ? 'env' : (c.auth ? 'config' : 'default'),
      remoteAcp: remoteAcpSource,
    },
  };
}

/** 回环地址？（auth=off 只允许绑这些） */
export function isLoopbackHost(host) {
  const h = String(host || '').trim().toLowerCase();
  return h === '127.0.0.1' || h === 'localhost' || h === '::1' || h === '[::1]' || h === '::ffff:127.0.0.1';
}

/**
 * 未配对时给的页面：只有一个配对码输入框，不含任何会话数据。
 */
const PAIR_HTML = `<!doctype html><html lang="zh-CN"><head><meta charset="utf-8">
<meta name="viewport" content="width=device-width,initial-scale=1,viewport-fit=cover">
<title>AgentSoul · 手机配对</title>
<style>
body{margin:0;font:16px/1.6 system-ui,-apple-system,"PingFang SC","Microsoft YaHei",sans-serif;background:#0d1117;color:#e6edf3;display:flex;min-height:100vh;align-items:center;justify-content:center}
.box{width:min(92vw,360px);padding:24px;border:1px solid #30363d;border-radius:14px;background:#161b22}
h1{font-size:20px;margin:0 0 8px}p{color:#9da7b3;font-size:14px;margin:0 0 16px}
input{width:100%;box-sizing:border-box;font-size:28px;letter-spacing:10px;text-align:center;padding:10px;border-radius:10px;border:1px solid #30363d;background:#0d1117;color:#e6edf3}
button{margin-top:14px;width:100%;padding:12px;font-size:16px;border:0;border-radius:10px;background:#2f81f7;color:#fff}
#msg{min-height:22px;margin-top:12px;font-size:14px;color:#f0883e}
</style></head><body><form class="box" id="f" autocomplete="off">
<h1>手机配对</h1>
<p>在电脑上打开 AgentSoul → <b>设置 → 手机配对</b>，点「生成配对码」，把 6 位数字填在这里。配对码 10 分钟内有效、只能用一次。</p>
<input id="c" inputmode="numeric" pattern="[0-9]{6}" maxlength="6" placeholder="••••••" autofocus>
<button type="submit">配对</button><div id="msg"></div></form>
<script>
document.getElementById('f').addEventListener('submit',function(e){e.preventDefault();
var code=document.getElementById('c').value.replace(/\\D/g,''),msg=document.getElementById('msg');
if(code.length!==6){msg.textContent='请输入 6 位数字';return}
msg.textContent='配对中…';
fetch('/api/pair',{method:'POST',headers:{'Content-Type':'application/json'},body:JSON.stringify({code:code,label:navigator.userAgent.slice(0,60)})})
.then(function(r){return r.json()}).then(function(j){if(j.ok){location.replace('/')}else{msg.textContent=j.hint||j.error||'配对失败'}})
.catch(function(){msg.textContent='连不上电脑，请确认在同一个局域网'});});
</script></body></html>`;

// ═══════════════════════════════════════════════════════════════════════════
// 读会话
// ═══════════════════════════════════════════════════════════════════════════

/**
 * 从文件尾部读 frames，不读全量。
 *
 * ★★ 为什么不直接用 store.recent() / store.load()：它们把整个 frames.jsonl 读进内存，
 *    还塞进一个 64 条的 LRU。本机实测有一个 308MB 的会话文件 ——
 *    手机每 5 秒刷一次，那等于每 5 秒往堆里灌 308MB。
 *    （store.mjs 里 list() 的注释也在治同一个病：只读头部 4KB 而不是整个文件。）
 *    手机要的是「最近几十条」，读尾部 512KB 足够装下几百条普通消息。
 *
 * ★ 代价说清楚：如果最后一条消息本身就超过 tailBytes，它会读不全 ——
 *   给一个 badLine 计数让调用方知道「尾部第一行是断的，丢了」，不静默假装完整。
 * ★ utf8 从中间切会切出替换字符：因为丢掉的正是第一行，所以不影响后面那些完整行。
 */
export function tailFrames(file, maxBytes) {
  const st = fs.statSync(file);
  const from = Math.max(0, st.size - Math.max(4096, maxBytes | 0));
  const len = st.size - from;
  if (len <= 0) return { frames: [], truncatedHead: false, badLines: 0 };

  const buf = Buffer.allocUnsafe(len);
  const fd = fs.openSync(file, 'r');
  try { fs.readSync(fd, buf, 0, len, from); } finally { fs.closeSync(fd); }

  let text = buf.toString('utf8');
  let truncatedHead = false;
  if (from > 0) {
    const nl = text.indexOf('\n');
    if (nl < 0) return { frames: [], truncatedHead: true, badLines: 0 };
    text = text.slice(nl + 1);       // 第一行是半截的，扔掉
    truncatedHead = true;
  }
  const frames = [];
  let badLines = 0;
  for (const line of text.split('\n')) {
    if (!line.trim()) continue;
    try { frames.push(JSON.parse(line)); } catch { badLines++; }
  }
  return { frames, truncatedHead, badLines };
}

/**
 * 选一个会话。三级优先：?session= → config.chat.session → 最近 mtime 的那个。
 *
 * ★ 为什么最后一级是「最近 mtime」而不是「第一个」：store.list() 本来就按 mtime 倒序，
 *   而手机要看的正是「刚刚说过话的那条」。不用问用户，猜错了他也能用 ?session= 指定。
 * ★ 校验只用 stat，不 load —— 理由同上。
 */
export function resolveSession(store, want, configured) {
  const has = (id) => {
    if (!id) return false;
    try { return fs.statSync(path.join(store.dir(String(id)), 'frames.jsonl')).isFile(); }
    catch { return false; }
  };
  if (want) {
    return has(want)
      ? { id: String(want), via: 'query' }
      : { id: null, via: 'query', reason: '会话不存在：' + want };
  }
  if (configured) {
    return has(configured)
      ? { id: String(configured), via: 'config' }
      : { id: null, via: 'config', reason: 'config.chat.session 指向的会话不存在：' + configured };
  }
  let metas = [];
  try { metas = store.list(); } catch { metas = []; }
  if (!metas.length) return { id: null, via: 'recent', reason: '还没有任何会话 —— 先在主界面里建一个，再回来' };
  return { id: metas[0].id, via: 'recent', mtime: metas[0].mtime };
}

/** 手机上值得看的帧。tool_call / tool_result 默认不发 —— 手机上那是一堆噪声，不是对话。 */
const PHONE_TYPES = new Set([FRAME.USER, FRAME.ASSISTANT, FRAME.ERROR]);

/** 一帧 → 手机能画的一条。★ 字段名故意用 type（而不是 role）：它就是帧类型，别在中间再发明一层名字。 */
function toItem(f, maxChars) {
  const raw = f.type === FRAME.ERROR ? (f.message || '') : (f.text || '');
  const text = String(raw);
  return {
    seq: f.seq,
    t: f.t,
    type: f.type,
    text: text.length > maxChars ? text.slice(0, maxChars) : text,
    truncated: text.length > maxChars,
    ...(f.type === FRAME.USER ? { mine: true } : {}),
  };
}

/**
 * 从尾部帧里挑出要发的一页。
 * @param after 只发 seq > after（增量轮询用）
 * @param before 只发 seq < before（往上翻历史用），取最后 limit 条
 */
function pickItems(frames, { limit, after, before, raw, maxChars }) {
  const pool = frames.filter((f) => (raw ? true : PHONE_TYPES.has(f.type)));
  let picked;
  if (after != null) picked = pool.filter((f) => f.seq > after);
  else if (before != null) picked = pool.filter((f) => f.seq < before).slice(-limit);
  else picked = pool.slice(-limit);
  return picked.map((f) => toItem(f, maxChars));
}

// ═══════════════════════════════════════════════════════════════════════════
// HTTP 小工具
// ═══════════════════════════════════════════════════════════════════════════

function json(res, code, obj) {
  const body = JSON.stringify(obj);
  res.writeHead(code, {
    'Content-Type': 'application/json; charset=utf-8',
    'Content-Length': Buffer.byteLength(body),
    'Cache-Control': 'no-store',
    'X-Content-Type-Options': 'nosniff',
  });
  res.end(body);
}

/**
 * 读 JSON 请求体，带上限。
 * ★ 为什么要有上限：这是**没有认证**的端口。一个不离手的 60MB 上传能把进程的堆按秒撑爆，
 *   而这条通道本来只需要装一条聊天消息。超了直接 413，不给「慢慢读完再判断」的机会。
 * ★ destroy 之后 'end' 不会再触发，所以用 settled 标记保证只 resolve 一次。
 */
function readJsonBody(req, maxBytes) {
  return new Promise((resolve) => {
    let size = 0;
    let settled = false;
    const chunks = [];
    const done = (v) => { if (!settled) { settled = true; resolve(v); } };
    req.on('data', (c) => {
      if (settled) return;
      size += c.length;
      // ★ 不能 req.destroy()：那是在**写响应之前**把 socket 掐了，客户端只会看到「网络错误」，
      //   而它需要知道的恰恰是「太大了」。先停读（pause，靠背压让对端自己憋住），
      //   再回一个带 Connection: close 的 413 —— 这一条是自检实跑抓出来的。
      if (size > maxBytes) {
        done({ error: 'BODY_TOO_LARGE', bytes: size, limit: maxBytes });
        try { req.pause(); } catch {}
        return;
      }
      chunks.push(c);
    });
    req.on('end', () => {
      if (settled) return;
      const raw = Buffer.concat(chunks).toString('utf8');
      if (!raw.trim()) return done({ error: 'EMPTY_BODY' });
      try { done({ value: JSON.parse(raw) }); } catch (e) { done({ error: 'BAD_JSON', message: String((e && e.message) || e) }); }
    });
    req.on('error', () => done({ error: 'READ_ERROR' }));
  });
}

/** 读原始请求体（记忆同步要对原始字节算 sha256 做整页幂等），带上限；语义同 readJsonBody。 */
function readRawBody(req, maxBytes) {
  return new Promise((resolve) => {
    let size = 0;
    let settled = false;
    const chunks = [];
    const done = (v) => { if (!settled) { settled = true; resolve(v); } };
    req.on('data', (c) => {
      if (settled) return;
      size += c.length;
      if (size > maxBytes) {
        done({ error: 'BODY_TOO_LARGE', bytes: size, limit: maxBytes });
        try { req.pause(); } catch {}
        return;
      }
      chunks.push(c);
    });
    req.on('end', () => done({ value: Buffer.concat(chunks) }));
    req.on('error', () => done({ error: 'READ_ERROR' }));
  });
}

/** 局域网地址 —— 手机要手打这个，所以必须在启动日志和 status 里给出来，不能让他自己去 ipconfig 查。 */
export function lanUrls(port) {
  const out = [];
  for (const list of Object.values(os.networkInterfaces())) {
    for (const a of list || []) {
      if (a && a.family === 'IPv4' && !a.internal) out.push('http://' + a.address + ':' + port + '/');
    }
  }
  return out;
}

const hostForUrl = (a) => (String(a).includes(':') ? '[' + a + ']' : String(a));

/** 按真正绑上的地址给出能打开的 URL。 */
export function reachableUrls(address, port) {
  const a = String(address || '');
  if (!a || a === '0.0.0.0' || a === '::') return lanUrls(port);
  return ['http://' + hostForUrl(a) + ':' + port + '/'];
}

/** 自证用的地址：通配地址走 127.0.0.1，其余就用绑上的那个。 */
function selfCheckHost(address) {
  const a = String(address || '');
  if (!a || a === '0.0.0.0' || a === '::') return '127.0.0.1';
  return hostForUrl(a);
}

// ═══════════════════════════════════════════════════════════════════════════
// 投递：把一条消息放进会话，再叫 agent 循环把它消化掉
// ═══════════════════════════════════════════════════════════════════════════

/**
 * 每个会话一条串行队列。
 *
 * ★ 为什么必须串行：同一个会话同时跑两个 turn，两边各自读「最近 N 帧」再各自 append，
 *   帧序会交错（user, user, assistant, assistant），而 #framesToMessages 是按顺序喂给模型的 ——
 *   两个答案会互相看不见对方那半句上下文。手机连点两下就会踩到。
 * ★ 为什么排队而不是拒绝：手机上连发两条是常态（想到就发），拒一条他就得重打。
 *   队列满（默认 8）才拒，拒的时候明说「没存」—— 不能既没跑又让人以为跑了。
 */
function makeTurnQueue({ store, loop, onError }) {
  const running = new Map();   // sid -> Promise
  const pending = new Map();   // sid -> string[]
  const MAXPENDING = 8;

  const runOne = async (sid, text) => {
    try {
      await withRequestContext({ source: 'chat' }, () => loop.turn(sid, () => {}));
      return { ok: true };
    } catch (e) {
      const msg = String((e && e.message) || e);
      try { store.append(sid, FRAME.ERROR, { message: '手机通道投递失败：' + msg }); } catch {}
      onError && onError(msg);
      return { ok: false, error: msg };
    }
  };

  const drain = (sid) => {
    const q = pending.get(sid) || [];
    if (!q.length) { pending.delete(sid); running.delete(sid); return; }
    const next = q.shift();
    if (!q.length) pending.delete(sid);
    const p = runOne(sid, next).finally(() => drain(sid));
    running.set(sid, p);
  };

  return {
    /** @returns {{state:'started'|'queued'|'rejected', pending:number}} */
    push(sid, text) {
      if (running.has(sid)) {
        const q = pending.get(sid) || [];
        if (q.length >= MAXPENDING) return { state: 'rejected', pending: q.length, limit: MAXPENDING };
        q.push(text);
        pending.set(sid, q);
        return { state: 'queued', pending: q.length };
      }
      const p = runOne(sid, text).finally(() => drain(sid));
      running.set(sid, p);
      return { state: 'started', pending: 0 };
    },
    busy(sid) { return running.has(sid); },
    /** 自检要能等「投递真的跑完」—— 不给它一个钩子就只能 sleep，那是猜。 */
    async idle(sid) {
      for (let i = 0; i < 600; i++) {
        if (!running.has(sid)) return true;
        await new Promise((r) => setTimeout(r, 25));
      }
      return false;
    },
  };
}

// ═══════════════════════════════════════════════════════════════════════════
// 服务
// ═══════════════════════════════════════════════════════════════════════════

/** 老版有、这一版刻意关掉的路由 —— 回 410 而不是 404，「不做」和「没有」要分得开。 */
const REMOVED = new Map([
  ['/api/upload', '上传（老版走 base64 写进 70-收到）'],
  ['/api/file', '取文件（电脑 → 手机）'],
  ['/api/received', '列 70-收到 目录'],
  ['/api/audio', '语音文件'],
  ['/api/tts', '语音合成'],
  ['/api/tts/health', '语音服务健康检查'],
  ['/api/inbox', '老版的内存收件箱（这一版直接读会话本身，不再另存一份）'],
  ['/api/probe', '服务方法探测（插件期工具）'],
  ['/api/dig', '对象结构探测（插件期工具）'],
]);

/** 路由清单（/api/status 与 404 共用一份）。 */
const ROUTES = Object.freeze([
  'GET /', 'POST /api/pair', 'GET /api/recent', 'POST /api/send', 'GET /api/status',
  'GET /api/memory/status', 'GET /api/memory/export', 'POST /api/memory/import',
  'POST /api/memory/recall', 'GET /api/pointer/open',
  'GET /api/memory/pulse', 'POST /api/memory/pulse',
  'WS ' + ACP_WS_PATH,
]);

export function createMobileServer({
  store,
  loop,
  config,
  log = () => {},
  pairing = null,
  harnessRuntime = null,
  questionStore = null,
  ledgerService = null,
  docRoots = null,
}) {
  const S = chatSettings(config);
  // ★ 记忆同步要知道「是哪台配对设备」（实例绑定），所以这里保留 verify() 返回的设备对象，不只取布尔值。
  //   auth=off（只允许回环）时没有设备，统一记成 loopback。
  const authDevice = (req) => (S.auth === 'off'
    ? { id: 'loopback', label: 'loopback' }
    : (pairing ? pairing.verify(presentedChatTokens(req)) : null));
  const memsync = createMemsync({ config, ledgerService, log });
  const federatedExt = createExtensionsHandler({
    store,
    ledgerService: ledgerService || globalThis.__ledgerService || null,
    config,
    docRoots,
  });
  const pairingRequired = (res) => json(res, 401, {
    ok: false, error: 'PAIRING_REQUIRED',
    hint: '这台设备还没配对。在电脑上打开 AgentSoul → 设置 → 手机配对，生成 6 位配对码，再在手机上打开本页输入。',
  });
  const extraRedactDirs = [
    ...(config && config.dataDir ? [String(config.dataDir)] : []),
    ...(Array.isArray(docRoots) ? docRoots : []),
  ].filter(Boolean);
  const hostOpts = () => {
    const addr = server.address() || {};
    return { port: addr.port || S.port, includeLan: !isLoopbackHost(addr.address || S.host), extra: S.allowedHosts };
  };
  // P0-24: 严格 (scheme, hostname, effectivePort) 三元组同源策略，不复用不限端口的 allowedHosts
  const crossOrigin = (req) => !isOriginAllowedForRequest(req, { allowedOrigins: S.allowedOrigins });
  const queue = loop && typeof loop.turn === 'function' ? makeTurnQueue({ store, loop, onError: (m) => log('turn 失败：' + m) }) : null;
  const state = {
    startedAt: new Date().toISOString(),
    sends: 0,
    turnsStarted: 0,
    turnErrors: 0,
    lastSendAt: null,
    lastSendSeq: null,
    lastError: null,
  };

  const server = http.createServer(async (req, res) => {
    // Host 先过白名单（防 DNS 重绑定）；URL 用固定 base 解析并放入 try，坏 Host 不崩进程
    if (!hostAllowed(req.headers.host, hostOpts())) return rejectHost(res);
    let url;
    try { url = new URL(req.url || '/', 'http://phone.local'); }
    catch { return json(res, 400, { ok: false, error: 'BAD_URL' }); }
    const p = url.pathname;

    // ★★ 2026-11-10（G2a）：**这台监听也是写面，而且原先完全没有门。**
    //   POST /api/send 会 store.append 一帧、再跑整轮（mobile.mjs:446 起）——
    //   写面冻结如果只盖 7310，那一句「manifest 之外默认拒绝」就是假的。
    //   判据仍然是同一份（src/security/write-manifest.mjs），不另开一张表：
    //   手机通道只有一条 POST，它落进「manifest 里没有这条 POST」→ 默认拒绝。
    //   ★ 行为边界（只读模式才有）：非 GET/HEAD 一律 403 + reason=UNAVAILABLE；
    //     已下线路由此刻也回 403 而不是 410 —— 只读模式本来就不该指望任何写动作有区分度。
    //   ★ 没有 AGENT_SOUL_READONLY=1 时这一段不执行，8901 的行为一个字都不变。
    if (readonlyEnabled() && !(req.method === 'POST' && p === '/api/memory/recall')) {
      const v = classifyHttp(req.method, p);
      if (v.verdict !== 'read' && v.verdict !== 'control' && v.verdict !== 'delegate') {
        return json(res, 403, rejection('http', v, { method: req.method, path: p, via: 'chat-8901' }));
      }
    }

    try {
      const device = authDevice(req);
      const authed = Boolean(device);

      // —— 配对：用电脑上生成的 6 位码换设备凭证（未配对设备唯一能用的写口）——
      if (p === '/api/pair' && req.method === 'POST') {
        if (crossOrigin(req)) return json(res, 403, { ok: false, error: 'CROSS_ORIGIN' });
        if (S.auth === 'off') return json(res, 409, { ok: false, error: 'AUTH_OFF', hint: 'chat.auth=off（仅回环地址），不需要配对' });
        if (!pairing) return json(res, 503, { ok: false, error: 'PAIRING_UNAVAILABLE' });
        const body = await readJsonBody(req, 4096);
        if (body.error) return json(res, 400, { ok: false, error: body.error });
        let r;
        try {
          r = pairing.redeem(body.value && body.value.code, body.value && body.value.label, {
            remote: (req.socket && req.socket.remoteAddress) || 'unknown',
          });
        } catch (e) {
          log('配对写盘失败：' + String((e && e.message) || e));
          return json(res, 500, { ok: false, error: 'PERSIST_FAILED', hint: '电脑上的设备文件写不进去（磁盘满 / 权限 / 被占用）。配对码仍有效，稍后再试。' });
        }
        if (!r.ok) return json(res, 403, r);
        res.setHeader('Set-Cookie', chatCookieHeader(r.token));
        return json(res, 200, { ok: true, device: r.device });
      }

      // —— 手机页：每次请求重新读盘 ⇒ 改页面不用重启 ——
      // （老版这条经验保留：改 HTML 要重启一次服务，体验差得离谱。）
      if (req.method === 'GET' && (p === '/' || p === '/index.html') && !authed) {
        res.writeHead(200, {
          'Content-Type': 'text/html; charset=utf-8',
          'Content-Length': Buffer.byteLength(PAIR_HTML),
          'Cache-Control': 'no-store',
          'X-Content-Type-Options': 'nosniff',
          'Referrer-Policy': 'no-referrer',
        });
        return res.end(PAIR_HTML);
      }
      if (req.method === 'GET' && (p === '/' || p === '/index.html')) {
        let html;
        try { html = fs.readFileSync(PHONE_HTML, 'utf8'); }
        catch (e) {
          try { log('读取手机页失败：' + sanitizePublicMessage((e && e.message) || e, 240, extraRedactDirs)); } catch {}
          return json(res, 500, {
            ok: false, error: 'MOBILE_PAGE_MISSING',
            path: 'src/web/phone.html',
            hint: '页面文件和 src/chat/mobile.mjs 是配套的，缺一个这个端口就只剩 JSON 接口。',
          });
        }
        res.writeHead(200, {
          'Content-Type': 'text/html; charset=utf-8',
          'Content-Length': Buffer.byteLength(html),
          'Cache-Control': 'no-store',
          'X-Content-Type-Options': 'nosniff',
          'Referrer-Policy': 'no-referrer',
        });
        return res.end(html);
      }

      // —— 最近的消息 ——
      if (p === '/api/recent' && req.method === 'GET') {
        if (!authed) return pairingRequired(res);
        const r = resolveSession(store, url.searchParams.get('session'), S.session);
        if (!r.id) {
          return json(res, 200, {
            ok: true, session: null, items: [], hasMore: false,
            hint: r.reason || '没有可读的会话',
            howToFix: '在主界面里发一句话就有会话了；或在 config.json 写 "chat": { "session": "<会话 id>" }',
          });
        }
        const file = path.join(store.dir(r.id), 'frames.jsonl');
        const tail = tailFrames(file, S.tailBytes);
        const rawLimit = url.searchParams.get('limit');
        const parsedLimit = (rawLimit === null || rawLimit === undefined || String(rawLimit).trim() === '') ? NaN : Number(rawLimit);
        const limit = Number.isFinite(parsedLimit) && parsedLimit > 0
          ? Math.min(200, Math.max(1, Math.floor(parsedLimit)))
          : Math.min(200, Math.max(1, S.recentLimit));
        const afterRaw = url.searchParams.get('after');
        const beforeRaw = url.searchParams.get('before');
        const after = afterRaw != null && afterRaw !== '' ? Number(afterRaw) : null;
        const before = beforeRaw != null && beforeRaw !== '' ? Number(beforeRaw) : null;
        const items = pickItems(tail.frames, {
          limit, after: Number.isFinite(after) ? after : null, before: Number.isFinite(before) ? before : null,
          raw: url.searchParams.get('raw') === '1', maxChars: S.maxTextChars,
        });
        const oldest = tail.frames.length ? tail.frames[0].seq : 0;
        return json(res, 200, {
          ok: true,
          session: r.id,
          via: r.via,
          items,
          count: items.length,
          // ★ 只要第一帧的 seq > 1，上面就一定还有（可能是被 tailBytes 截掉的，也可能是被 limit 挡住的）。
          //   不去区分这两者：「上面还有更早的」对页面是同一件事 —— 往上翻，翻到没有为止。
          hasMore: oldest > 1,
          tail: { truncatedHead: tail.truncatedHead, badLines: tail.badLines, bytes: S.tailBytes },
        });
      }

      // —— 发一条 ——
      if (p === '/api/send' && req.method === 'POST') {
        // ★ CSRF：别的网页可以让你的浏览器往这里 POST（form 提交不需要同源，只是读不到响应）。
        //   而这条路由是能叫醒 agent 的 —— 不是「读」，是「动」。
        //   它挡的是「你随手打开一个网页，那个网页替我发了条消息」；认证另由配对凭证负责（下一行）。
        if (crossOrigin(req)) {
          return json(res, 403, {
            ok: false, error: 'CROSS_ORIGIN',
            hint: '这个端口只接受本页面自己发来的 POST。脚本调用请带 X-Chat-Token 头（不带 Origin）。',
          });
        }
        if (!authed) return pairingRequired(res);

        const r0 = resolveSession(store, url.searchParams.get('session'), S.session);
        if (!r0.id) {
          return json(res, 409, { ok: false, error: 'NO_SESSION', hint: r0.reason || '没有可写的会话' });
        }

        const body = await readJsonBody(req, S.maxBodyBytes);
        if (body.error === 'BODY_TOO_LARGE') {
          res.setHeader('Connection', 'close');   // 体没读完，这条连接不能复用
          return json(res, 413, {
            ok: false, error: 'BODY_TOO_LARGE', bytes: body.bytes, limit: body.limit,
            hint: '这条通道只收聊天消息，上限 ' + body.limit + ' 字节。文件不走这里 —— 这个端口刻意不提供文件上传。',
          });
        }
        if (body.error) return json(res, 400, { ok: false, error: body.error, detail: body.message });

        const text = String((body.value && body.value.text) || '').trim();
        if (!text) return json(res, 400, { ok: false, error: 'EMPTY_TEXT', hint: 'text 不能为空' });

        let frame;
        try {
          frame = store.append(r0.id, FRAME.USER, { text });
        } catch (e) {
          try { log('写入会话帧失败：' + sanitizePublicMessage((e && e.message) || e, 240, extraRedactDirs)); } catch {}
          return json(res, 500, { ok: false, error: 'APPEND_FAILED', hint: '消息没写进会话 —— 这次发送真的失败了，可以重试。' });
        }

        state.sends++;
        state.lastSendAt = new Date().toISOString();
        state.lastSendSeq = frame.seq;

        // ★ 没有 loop 时**不假装投进去了**。老版在这一步上栽过：一条非法消息被塞进运行中的会话，
        //   返回 undefined 被当成成功，真正的代价是目标会话那一轮直接失败。
        if (!queue) {
          return json(res, 200, {
            ok: true, stored: true, turned: false, seq: frame.seq, session: r0.id,
            hint: '消息已存进会话，但这里没有接 agent 循环（没注入 loop），所以不会有回复。',
          });
        }

        const q = queue.push(r0.id, text);
        if (q.state === 'rejected') {
          return json(res, 429, {
            ok: false, error: 'QUEUE_FULL', pending: q.pending, limit: q.limit,
            hint: '这个会话还有 ' + q.pending + ' 条没跑完。这条**没有存**，等一会儿再发。',
          });
        }
        state.turnsStarted++;
        return json(res, 200, {
          ok: true, stored: true, turned: true, turn: q.state, pending: q.pending,
          seq: frame.seq, session: r0.id,
          ...(q.state === 'queued' ? { hint: '上一轮还在跑，这条排在第 ' + q.pending + ' 个；它的内容已经进会话，前一轮结束后就会轮到自己。' } : {}),
        });
      }

      // —— 状态：这一页能看见自己的边界 ——
      if (p === '/api/status' && req.method === 'GET') {
        const addr = server.address() || {};
        if (!authed) {
          return json(res, 200, { ok: true, service: 'agent-soul mobile chat', auth: { mode: S.auth, paired: false } });
        }
        return json(res, 200, {
          ok: true,
          service: 'agent-soul mobile chat',
          at: new Date().toISOString(),
          startedAt: state.startedAt,
          uptimeSec: Math.round(process.uptime()),
          bind: { host: addr.address || S.host, port: addr.port != null ? addr.port : S.port, sources: S.sources },
          urls: reachableUrls(addr.address || S.host, addr.port != null ? addr.port : S.port),
          auth: S.auth === 'off'
            ? { mode: 'off', paired: true, note: '认证已关（只允许回环地址）' }
            : { mode: 'pairing', paired: true, devices: pairing ? pairing.view().devices.length : 0, note: '电脑端「设置 → 手机配对」可生成配对码 / 撤销单台或全部设备' },
          exposure: [
            '读最近的消息（当前会话）',
            '发一条消息（会叫醒 agent 循环，agent 有自己的工具）',
          ],
          notProvided: [
            '文件读写 / 上传 / 下载', '命令执行', '语音合成与音频',
            '改配置', '列会话目录', '写指定会话以外的任何会话',
          ],
          howToDisable: 'config.json 里写 "chat": { "enabled": false }，或设环境变量 AGENT_SOUL_CHAT=off，然后重启（这个键在设置面板里看不见，见 src/chat/README.md）',
          routes: [...ROUTES],
          remoteAcp: acpWsServer.status(),
          memorySync: { accept: memsync.acceptNow().accept, ledgerAttached: Boolean(ledgerService) },
          federatedMemory: {
            enabled: true,
            authority: 'pc',
            recallPath: '/api/memory/recall',
            pointerOpenPath: '/api/pointer/open',
          },
          stats: {
            sends: state.sends, turnsStarted: state.turnsStarted, turnErrors: state.turnErrors,
            lastSendAt: state.lastSendAt, lastSendSeq: state.lastSendSeq, lastError: state.lastError,
            loopAttached: Boolean(queue),
          },
          settings: {
            session: S.session, recentLimit: S.recentLimit,
            maxTextChars: S.maxTextChars, maxBodyBytes: S.maxBodyBytes, tailBytes: S.tailBytes,
          },
        });
      }

      // —— 记忆同步（agent-soul-memsync/v1，协议第 5 节）——
      //   三条都要配对凭证；accept 默认 off（pull = 手机从电脑拉 → export；push = 手机推给电脑 → import）。
      //   只读部署：import 在上面的写面清单那一段就被拒了（POST /api/memory/import 登记在 HTTP_WRITE_ROUTES），
      //   status / export 是 GET，照常可用。
      if (p === '/api/memory/status' && req.method === 'GET') {
        if (!authed) return pairingRequired(res);
        const r = memsync.status({ instance: url.searchParams.get('instance') || '' });
        return json(res, r.status, r.body);
      }
      if (p === '/api/memory/export' && req.method === 'GET') {
        if (!authed) return pairingRequired(res);
        const r = memsync.exportPage({ after: url.searchParams.get('after'), limit: url.searchParams.get('limit') });
        return json(res, r.status, r.body);
      }
      if (p === '/api/memory/import' && req.method === 'POST') {
        // CSRF 与 /api/send 同一条：带了别的来源的 Origin 一律 403
        if (crossOrigin(req)) {
          res.setHeader('Connection', 'close');
          return json(res, 403, { ok: false, error: 'CROSS_ORIGIN', hint: '这个端口只接受本页面自己发来的 POST。脚本调用请带 X-Chat-Token 头（不带 Origin）。' });
        }
        if (!authed) { res.setHeader('Connection', 'close'); return pairingRequired(res); }
        // accept 不含 push：不读请求体直接拒
        const a = memsync.acceptNow();
        if (a.accept !== 'push' && a.accept !== 'both') {
          res.setHeader('Connection', 'close');
          return json(res, 403, {
            ok: false, error: 'MEMSYNC_DISABLED',
            hint: '电脑端没开「手机推给电脑」。用电脑浏览器打开 AgentSoul 网页面板的「手机配对」页（/pairing），在「记忆同步」里打开，选 push 或 both（桌面版的设置里没有这个开关）。',
          });
        }
        const body = await readRawBody(req, IMPORT_MAX_BODY_BYTES);
        if (body.error === 'BODY_TOO_LARGE') {
          res.setHeader('Connection', 'close');
          return json(res, 413, {
            ok: false, error: 'BODY_TOO_LARGE', hint: '一页最多 ' + body.limit + ' 字节（导出端应把一页压在 48KB 以内）。',
            bytes: body.bytes, limit: body.limit,
          });
        }
        if (body.error) return json(res, 400, { ok: false, error: 'MEMSYNC_BAD_PAGE', hint: '请求体没读完（' + body.error + '）' });
        const r = await memsync.importPage({ raw: body.value, device });
        return json(res, r.status, r.body);
      }

      // —— v4.3 联邦只读记忆召回（以 PC 端为主库，只读、零写盘、2500ms 硬超时保护、出站隐私脱敏）——
      if(p==='/api/memory/pulse'){
        if(!['GET','POST'].includes(req.method))return json(res,405,{ok:false,error:'METHOD_NOT_ALLOWED'});
        if(crossOrigin(req))return json(res,403,{ok:false,error:'CROSS_ORIGIN'});
        if(!authed || !device?.id)return pairingRequired(res);
        let command=null;
        if(req.method==='POST'){
          const body=await readJsonBody(req,64*1024);
          if(body.error||!body.value)return json(res,400,{ok:false,error:'INVALID_REQUEST'});
          command=body.value;
        }
        res.setHeader('Cache-Control','no-store');
        const reply=pulseReply(loop?.__echoKernel?.pulseReview,command,{mobile:true,device:'mobile:'+device.id});
        return json(res,reply.status,reply.body);
      }
      if (p === '/api/memory/recall' && req.method === 'POST') {
        if (crossOrigin(req)) {
          return json(res, 403, {
            ok: false, error: 'CROSS_ORIGIN',
            hint: '这个端口只接受本页面或原生客户端发来的 POST。脚本/移动端调用请带 X-Chat-Token 或 Authorization: Bearer 头（不带 Origin）。',
          });
        }
        if (!authed) return pairingRequired(res);
        const body = await readJsonBody(req, 16 * 1024);
        if (body.error === 'BODY_TOO_LARGE') {
          res.setHeader('Connection', 'close');
          return json(res, 413, { ok: false, error: 'BODY_TOO_LARGE', bytes: body.bytes, limit: body.limit });
        }
        if (body.error) return json(res, 400, { ok: false, error: body.error, detail: body.message });
        const v = body.value && typeof body.value === 'object' ? body.value : {};
        const query = typeof v.query === 'string' ? v.query.trim() : '';
        if (!query) return json(res, 400, { ok: false, error: 'INVALID_QUERY', hint: 'query 必须是非空字符串' });
        const rawLim = Number(v.limit);
        const limit = Number.isFinite(rawLim) && rawLim > 0 ? Math.min(20, Math.max(1, Math.floor(rawLim))) : 6;
        const rawMode = String(v.mode || 'hybrid').trim().toLowerCase();
        const mode = ['hybrid', 'lexical', 'all', 'any'].includes(rawMode) ? rawMode : 'hybrid';
        const includeNonDialogue = v.includeNonDialogue === true;
        const t0 = Date.now();
        try {
          const out = await federatedExt.handleEchoSearchHybrid(
            { query, limit, mode, includeNonDialogue, surfaces: ['sessions', 'ledger'] },
            { timeoutMs: 2500, includeNonDialogue, allowDocPointers: false },
          );
          const items = (out.items || [])
            .filter((it) => it && typeof it.ptr === 'string' && !it.ptr.startsWith('file:'))
            .map((it) => {
              const normScore = Number.isFinite(Number(it.normalizedScore))
                ? Number(it.normalizedScore)
                : (Number.isFinite(Number(it.score)) ? Number(it.score) : 0);
              const rawScore = Number.isFinite(Number(it.rawScore))
                ? Number(it.rawScore)
                : (Number.isFinite(Number(it.score)) ? Number(it.score) : 0);
              return {
                ptr: String(it.ptr || ''),
                snippet: String(it.snippet || ''),
                score: normScore,
                rawScore,
                normalizedScore: normScore,
                source: String(it.source || 'sessions'),
                channels: Array.isArray(it.channels) ? it.channels : ['fts'],
                t: it.t || null,
                attributedTo: 'pc',
              };
            });
          // Do not change manual mobile search, even for older clients.
          // Candidates retain identity, order and score. An empty body is
          // already ignored by the phone's automatic prompt assembler.
          const automatic=v.delivery==='automatic';
          const checked=automatic?reviewDelivery(query,items,{limit:200}):null;
          const results=checked?checked.items.map(it=>it.hintOnly?{...it,snippet:''}:it):items;
          return json(res, 200, sanitizeOutboundValue({
            ok: true,
            authority: 'pc',
            mode: out.mode || mode,
            crag: out.crag || null,
            ...(checked?{deliveryReview:checked.report}:{}),
            items:results,
            ms: Date.now() - t0,
          }, { extraDirs: extraRedactDirs }));
        } catch (e) {
          try { log('联邦召回异常：' + sanitizePublicMessage((e && e.message) || e, 240, extraRedactDirs)); } catch {}
          return json(res, 500, { ok: false, error: 'RECALL_FAILED', hint: '联邦记忆检索暂时不可用' });
        }
      }

      // —— v4.3 联邦只读门牌查看（仅允许 log:/v4log:/idx:/墨:，严防路径穿越，零写盘、不暴露本机绝对路径）——
      if (p === '/api/pointer/open' && req.method === 'GET') {
        if (!authed) return pairingRequired(res);
        const ptr = String(url.searchParams.get('ptr') || '').trim();
        if (!ptr) return json(res, 400, { ok: false, error: 'INVALID_POINTER', hint: '缺少 ptr 参数' });
        const rawCtx = url.searchParams.get('context');
        const ctxNum = rawCtx != null && rawCtx !== '' ? Number(rawCtx) : 1;
        const context = Number.isInteger(ctxNum) ? Math.max(0, Math.min(20, ctxNum)) : 1;
        try {
          const opened = federatedExt.openFederatedPointer(ptr, context);
          return json(res, 200, sanitizeOutboundValue({
            ok: true,
            authority: 'pc',
            ptr: opened.ptr,
            text: opened.text,
            meta: opened.meta,
          }, { extraDirs: extraRedactDirs }));
        } catch (e) {
          const code = (e && e.dataCode) || '';
          const safeHint = sanitizePublicMessage((e && e.message) || '', 200, extraRedactDirs);
          if (code === 'INVALID_POINTER') {
            return json(res, 400, { ok: false, error: code, hint: safeHint || '门牌不合法' });
          }
          if (code === 'FORBIDDEN_PATH') {
            return json(res, 403, { ok: false, error: code, hint: safeHint || '无权访问该门牌' });
          }
          if (code === 'AMBIGUOUS_POINTER') {
            return json(res, 409, { ok: false, error: code, hint: safeHint || '门牌存在多个候选来源，存在歧义' });
          }
          if (code === 'NOT_FOUND') {
            return json(res, 404, { ok: false, error: 'NOT_FOUND', hint: safeHint || '未找到门牌' });
          }
          try { log('门牌读取异常：' + safeHint); } catch {}
          return json(res, 500, { ok: false, error: 'POINTER_OPEN_FAILED', hint: '门牌读取失败' });
        }
      }

      if (p === ACP_WS_PATH) {
        if (!S.remoteAcp.enabled) return json(res, 404, { code: 'NOT_FOUND' });
        return json(res, 426, { code: 'UPGRADE_REQUIRED', message: '请使用 WebSocket 升级连接 ' + ACP_WS_PATH });
      }

      // —— 刻意关掉的老路由 ——
      if (REMOVED.has(p)) {
        return json(res, 410, {
          ok: false, error: 'GONE', route: p, was: REMOVED.get(p),
          hint: '这个能力在这一版是**刻意不做**，不是还没做。它会把「局域网端口」变成文件/执行入口。',
        });
      }

      return json(res, 404, {
        ok: false, error: 'NO_ROUTE', path: p,
        routes: [...ROUTES],
      });
    } catch (e) {
      const msg = sanitizePublicMessage((e && e.message) || e, 240, extraRedactDirs);
      try { log('handler 异常：' + msg); } catch {}
      if (!res.headersSent) return json(res, 500, { ok: false, error: 'INTERNAL', hint: '服务内部异常' });
      try { res.end(); } catch {}
    }
  });

  const acpWsServer = createAcpWsServer({
    store,
    harnessRuntime: harnessRuntime || globalThis.__harnessRuntime || null,
    loop,
    questionStore: questionStore || globalThis.__questionStore || null,
    ledgerService: ledgerService || globalThis.__ledgerService || null,
    config,
    pairing,
    authMode: S.auth,
    endpointEnabled: () => S.remoteAcp.enabled,
    remoteDisabled: () => S.remoteAcp.disabled,
    getHostOpts: hostOpts,
    getAllowedOrigins: () => S.allowedOrigins,
    docRoots,
    approvalTimeoutMs: S.remoteAcp.approvalTimeoutMs,
    log,
  });

  server.on('upgrade', (req, socket) => {
    try {
      const handled = acpWsServer.handleUpgrade(req, socket);
      if (!handled) {
        socket.end('HTTP/1.1 404 Not Found\r\nContent-Type: application/json\r\nConnection: close\r\n\r\n{"code":"NOT_FOUND"}');
      }
    } catch (e) {
      try { log('upgrade 异常：' + String((e && e.message) || e)); } catch {}
      try { socket.destroy(); } catch {}
    }
  });

  const getAcpStatus = () => {
    const addr = server.address() || {};
    const urls = reachableUrls(addr.address || S.host, addr.port != null ? addr.port : S.port);
    let memsyncEnabled = false;
    try { memsyncEnabled = memsync.acceptNow().accept !== 'off'; } catch { memsyncEnabled = false; }
    return acpWsServer.getAcpStatus({ lanUrls: urls, memsyncEnabled });
  };

  const setRemoteAcpEnabledOnServer = (enabled) => {
    const next = Boolean(enabled);
    let persisted = false;
    if (config && config.dataDir) {
      writeRemoteAcpState(config.dataDir, next);
      persisted = true;
    }
    S.remoteAcp.enabled = next;
    S.sources.remoteAcp = persisted ? 'state' : 'runtime';
    if (config && typeof config === 'object') {
      if (!config.chat || typeof config.chat !== 'object') config.chat = {};
      if (!config.chat.remoteAcp || typeof config.chat.remoteAcp !== 'object') config.chat.remoteAcp = {};
      config.chat.remoteAcp.enabled = next;
    }
    // P0-19: 禁用远程 ACP 时同步断开所有存量远端 WS 连接
    if (!next) {
      try { acpWsServer.closeAllRemoteConnections('remote acp disabled'); } catch { /* ignore */ }
    }
    return { persisted, remoteAcp: getAcpStatus() };
  };

  // 自检需要它；也给将来接进 index.mjs 用
  server.chatState = () => ({ ...state, settings: S, remoteAcp: acpWsServer.status() });
  server.chatQueue = queue;
  server.chatSettings = S;
  server.memsync = memsync;   // 7310 管理口（admin-http.mjs）读同步状态用
  server.acpWsServer = acpWsServer;
  server.getAcpStatus = getAcpStatus;
  server.setRemoteAcpEnabled = setRemoteAcpEnabledOnServer;
  return server;
}

/**
 * 绑完自问一句：「刚才那个 0.0.0.0 真的在收流量吗？」
 *
 * ★★★ 为什么必须有这一步（2026-11-07 实测踩到）：
 *   **Windows 允许 0.0.0.0:P 与 127.0.0.1:P 同时 bind**，而某个地址上更具体的那个监听
 *   会优先接走本机连接。于是会发生最难查的那种事：
 *   - 手机（走局域网 IP）连到**我**，一切正常；
 *   - 电脑上打开 127.0.0.1:P 看到的是**别人的页面**（实测 8899 被老版 TTS 服务占着，
 *     回的是 {"ok":false,"err":"not found"}）。
 *   本机看着坏了、手机看着好了 —— 或者反过来，谁都不会想到是"两个进程绑了同一个端口号"。
 *
 *   所以这里用 127.0.0.1 打自己一刀：应答里没有自己那个 service 标记 → 说出来。
 *   ★ 只警告、不阻断：手机那条路确实还能用，硬失败反而是把能用的东西一起关掉。
 */
async function verifyMyself(port, address) {
  const t0 = Date.now();
  const ctrl = new AbortController();
  const timer = setTimeout(() => { try { ctrl.abort(); } catch {} }, 900);
  const target = selfCheckHost(address);
  try {
    const r = await fetch('http://' + target + ':' + port + '/api/status', { signal: ctrl.signal });
    const j = await r.json().catch(() => null);
    const mine = Boolean(j && j.service === 'agent-soul mobile chat');
    return {
      ok: mine, ms: Date.now() - t0, status: r.status,
      answeredBy: mine ? 'self' : ((j && (j.service || j.err || j.error)) || 'unknown'),
      ...(mine ? {} : {
        hint: '127.0.0.1:' + port + ' 上没有我的应答。多半是另一个进程绑了 127.0.0.1:' + port +
          '（Windows 允许它和 0.0.0.0:' + port + ' 共存，且更具体的那个先接本机连接）。' +
          '换端口最省事：config.chat.port 或 AGENT_SOUL_CHAT_PORT。手机走局域网地址不受影响。',
      }),
    };
  } catch (e) {
    return {
      ok: false, ms: Date.now() - t0,
      error: String((e && e.message) || e),
      hint: '从 127.0.0.1 连不上自己。可能是本机防火墙拦了回环，也可能是端口被别人抢了。手机侧仍可能连得上。',
    };
  } finally { clearTimeout(timer); }
}

/**
 * 起这个监听。
 * ★ 为什么单独立一个函数而不是让调用方自己 listen：要在返回之前就知道
 *   「端口被占了」还是「起来了」。异步 listen 的错误不接住的话，会变成进程级的 uncaught。
 *   ★ 端口冲突在手机这个场景特别常见 —— 老插件可能还在跑同一个 8898。
 *   这里把 EADDRINUSE 翻成一句人话，让调用方能直接报给用户。
 */
export async function startMobileChat({
  store,
  loop,
  config,
  log = () => {},
  port,
  host,
  pairing = null,
  harnessRuntime = null,
  questionStore = null,
  ledgerService = null,
  docRoots = null,
} = {}) {
  // 召回导入行的来源标签不依赖手机通道是否开着（手机通道关了，之前同步进来的行也要标「来自 <手机>」）
  registerSyncOriginLabels(config && config.dataDir);
  const S = chatSettings(config);
  if (port) S.port = Number(port);
  if (host) S.host = host;
  if (!S.enabled) {
    return { started: false, reason: 'OFF_BY_CONFIG', settings: S, hint: 'config.chat.enabled=false 或 AGENT_SOUL_CHAT=off —— 手机通道没起。' };
  }
  if (!store) {
    return { started: false, reason: 'NO_STORE', settings: S, hint: '没有 SessionStore 就没法读会话，不起服务。' };
  }
  // ★ fail-closed：局域网可达又关认证 = 局域网里任何人都能叫醒 agent。这个组合不允许起。
  if (S.auth === 'off' && !isLoopbackHost(S.host)) {
    return {
      started: false, reason: 'AUTH_OFF_ON_LAN', settings: S,
      hint: 'chat.auth=off 只允许绑 127.0.0.1 / ::1；绑 ' + S.host + ' 时必须用配对（删掉 chat.auth 或设为 "pairing"）。',
    };
  }
  if (S.auth === 'pairing' && !pairing) {
    const dataDir = config && config.dataDir;
    if (!dataDir) {
      return { started: false, reason: 'NO_DATADIR', settings: S, hint: '配对凭证要存在 <dataDir>/chat-devices.json，没有 dataDir 就不起服务。' };
    }
    pairing = createChatPairing({ dataDir, log });
  }
  const server = createMobileServer({
    store, loop, config, log, pairing, harnessRuntime, questionStore, ledgerService, docRoots,
  });
  await new Promise((resolve, reject) => {
    const onErr = (e) => { server.off('listening', onOk); reject(e); };
    const onOk = () => { server.off('error', onErr); resolve(); };
    server.once('error', onErr);
    server.once('listening', onOk);
    server.listen(S.port, S.host);
  }).catch((e) => {
    const code = (e && e.code) || '';
    if (code === 'EADDRINUSE') {
      const err = new Error('端口 ' + S.port + ' 已被占用（可能是老版 chat 插件还在跑）。改 config.chat.port，或设 AGENT_SOUL_CHAT_PORT。');
      err.code = code;
      throw err;
    }
    if (code === 'EACCES') {
      const err = new Error('没有权限绑 ' + S.host + ':' + S.port + '（' + code + '）。换个端口，或检查防火墙/保留端口。');
      err.code = code;
      throw err;
    }
    throw e;
  });
  const addr = server.address();
  // ★ 绑定成功 ≠ 在收流量（见 verifyMyself 的注释）。这一步只花一次本地请求。
  const selfCheck = await verifyMyself(addr.port, addr.address);
  return {
    started: true, server, settings: S, host: addr.address, port: addr.port,
    urls: reachableUrls(addr.address, addr.port),
    selfCheck, pairing,
    getAcpStatus: () => server.getAcpStatus(),
    setRemoteAcpEnabled: (enabled) => server.setRemoteAcpEnabled(enabled),
    stop: () => {
      try { if (server.acpWsServer) server.acpWsServer.dispose(); } catch {}
      try { server.close(); } catch {}
    },
    ...(selfCheck.ok ? {} : { warning: selfCheck.hint }),
  };
}

/** 聚合干净只读的 remoteAcp 遥测对象（即使手机通道尚未启动也可安全调用，严禁泄露任何凭据）。 */
export function buildRemoteAcpStatus({ mobileChat = null, config = null } = {}) {
  if (mobileChat && typeof mobileChat.getAcpStatus === 'function') {
    return mobileChat.getAcpStatus();
  }
  if (mobileChat && mobileChat.server && typeof mobileChat.server.getAcpStatus === 'function') {
    return mobileChat.server.getAcpStatus();
  }
  const S = chatSettings(config);
  const urls = Array.isArray(mobileChat && mobileChat.urls)
    ? mobileChat.urls.map((u) => String(u)).filter(Boolean)
    : reachableUrls(S.host, (mobileChat && mobileChat.port) || S.port);
  let memsyncEnabled = false;
  try {
    const ms = (mobileChat && mobileChat.server && mobileChat.server.memsync) || createMemsync({ config });
    memsyncEnabled = ms.acceptNow().accept !== 'off';
  } catch { memsyncEnabled = false; }
  return {
    enabled: Boolean(S.remoteAcp.enabled && !S.remoteAcp.disabled),
    wsPath: ACP_WS_PATH,
    protocolVersion: ACP_PROTOCOL_VERSION,
    activeConnections: 0,
    activeSessions: 0,
    pendingApprovals: 0,
    lanUrls: urls,
    memsyncEnabled,
  };
}

/** 热切换 remoteAcp.enabled 并原子落盘（实时生效于运行中的手机通道与新 WS 握手）。 */
export function setRemoteAcpEnabled({ mobileChat = null, config = null, enabled } = {}) {
  if (typeof enabled !== 'boolean') {
    const err = new Error('enabled 必须是布尔值');
    err.code = 'INVALID_ENABLED';
    throw err;
  }
  if (mobileChat && typeof mobileChat.setRemoteAcpEnabled === 'function') {
    return mobileChat.setRemoteAcpEnabled(enabled);
  }
  if (mobileChat && mobileChat.server && typeof mobileChat.server.setRemoteAcpEnabled === 'function') {
    return mobileChat.server.setRemoteAcpEnabled(enabled);
  }
  let persisted = false;
  if (config && config.dataDir) {
    writeRemoteAcpState(config.dataDir, enabled);
    persisted = true;
  }
  if (config && typeof config === 'object') {
    if (!config.chat || typeof config.chat !== 'object') config.chat = {};
    if (!config.chat.remoteAcp || typeof config.chat.remoteAcp !== 'object') config.chat.remoteAcp = {};
    config.chat.remoteAcp.enabled = enabled;
  }
  return { persisted, remoteAcp: buildRemoteAcpStatus({ mobileChat, config }) };
}

// ═══════════════════════════════════════════════════════════════════════════
// 独立起法：node src/chat/mobile.mjs [--port 8898] [--host 0.0.0.0]
// ═══════════════════════════════════════════════════════════════════════════

/**
 * 单独跑起来的入口。
 *
 * ★ 为什么不写成「必须由 index.mjs 起」：手机通道要能在主程序没开的时候单独调。
 *   ★ 但两个进程同时写同一个会话目录是有代价的（store 里那个 stamp 检测就是为这个留的）——
 *   所以这里会**打印一行警告**，告诉使用者「主程序如果在跑，两边一起写同一个会话会出现帧序交错」。
 *   ★ 接线到 index.mjs 只要一行：见 src/chat/README.md「怎么接进主进程」。
 */
async function main() {
  const argv = process.argv.slice(2);
  const arg = (name, dflt) => {
    const i = argv.indexOf('--' + name);
    return i >= 0 && argv[i + 1] ? argv[i + 1] : dflt;
  };
  const { loadConfig } = await import('../config.mjs');
  const { SessionStore } = await import('../session/store.mjs');
  const { LlmClient } = await import('../llm/client.mjs');
  const { ToolRegistry } = await import('../tools/registry.mjs');
  const { AgentLoop } = await import('../agent/loop.mjs');

  const config = loadConfig();
  const store = new SessionStore(config.dataDir);
  const tools = new ToolRegistry();
  const llm = new LlmClient(config.llm);
  const loop = new AgentLoop({ store, llm, tools, config });

  const hasKey = Boolean(config.llm && config.llm.apiKey);
  const r = await startMobileChat({
    store, loop, config,
    port: arg('port'), host: arg('host'),
    log: (m) => console.log('[chat] ' + m),
  });
  if (!r.started) {
    console.log('[chat] 没起：' + r.reason + (r.hint ? ' —— ' + r.hint : ''));
    process.exit(0);
  }

  console.log('[chat] 手机通道已监听 ' + r.host + ':' + r.port + '  （0.0.0.0 才是重点：127.0.0.1 手机连不上）');
  console.log('[chat] 手机上打开：' + (r.urls[0] || 'http://<本机局域网IP>:' + r.port + '/'));
  if (r.pairing) {
    const c = r.pairing.newCode();
    console.log('[chat] ★ 需要配对：手机上输入配对码 ' + c.code + '（' + Math.round(c.ttlSec / 60) + ' 分钟内有效、只能用一次）');
  } else {
    console.log('[chat] ★ 认证已关（chat.auth=off，只允许回环地址）');
  }
  console.log('[chat] ★ 不给文件、不给执行；关掉：config.json 的 chat.enabled=false 或 AGENT_SOUL_CHAT=off');
  console.log('[chat] agent 循环：' + (hasKey ? '已接（轮次会真的调用模型）' : '已接但**没有 API key** —— 消息会存进会话，模型调用会失败并落一条 error 帧'));
  if (r.selfCheck && r.selfCheck.ok) console.log('[chat] 自证：127.0.0.1:' + r.port + ' 应答的是我自己（' + r.selfCheck.ms + 'ms）');
  else console.log('[chat] ★★ 警告：' + ((r.selfCheck && r.selfCheck.hint) || (r.warning || '本机自证失败')));

  const bye = () => { try { store.closeAll(); } catch {} process.exit(0); };
  process.on('SIGINT', bye);
  process.on('SIGTERM', bye);
}

const isMain = (() => {
  try { return process.argv[1] && path.resolve(process.argv[1]) === fileURLToPath(import.meta.url); }
  catch { return false; }
})();
if (isMain) {
  main().catch((e) => {
    console.error('[chat] 起不来：' + String((e && e.message) || e));
    process.exit(1);
  });
}
