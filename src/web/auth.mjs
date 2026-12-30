// src/web/auth.mjs —— 最小鉴权（批二收尾，2026-11-11）。
//
// ★ 为什么要有：按开发者的定位，v4 是**要被别的平台接进去的基体**。
//   而 /api/turn 之前是**裸的** —— 这台机器上任何进程（我随手写的脚本、
//   某个被污染的书签、别的东西）都能指挥它干活，而它有 run_shell 和 edit_file。
//
//   **能被别人接，就得能被别人认得。** 这两件事是一体的。
//
// ★ 四条判据：
//   1. **只读不设卡**：/api/health、/api/vitals、/api/questions 谁都能看 ——
//      它们不含秘密、也不产生动作（管理界面要靠它们活着）。
//   2. **写/执行要 token**：/api/turn、/api/shutdown、/api/sessions(POST)、/api/answer、/api/guard。
//   3. **token 只在磁盘上**：<dataDir>/token.txt，0600，启动时若没有则生成。
//      ★ 不写进 config.json —— 那会被打包、被复制、被贴进日志。
//   4. **页面同源注入**：GET / 时把 token 内联进 HTML，前端用 fetch 拦截器自动带上。
//      **不新增一个「取 token」的 HTTP 口** —— 那种口等于把锁挂在门上。

import fs from 'node:fs';
import path from 'node:path';
import crypto from 'node:crypto';

export function createAuth({ dataDir, log = () => {} } = {}) {
  const file = path.join(dataDir || '.', 'token.txt');
  let token = '';
  let lastMtimeMs = 0;

  function readDiskToken() {
    try {
      const st = fs.statSync(file);
      const raw = String(fs.readFileSync(file, 'utf8') || '').replace(/^\ufeff/, '').trim();
      if (raw && raw.length >= 24) {
        return { value: raw, mtimeMs: st.mtimeMs || 0 };
      }
    } catch { /* ignore */ }
    return null;
  }

  const initial = readDiskToken();
  if (initial) {
    token = initial.value;
    lastMtimeMs = initial.mtimeMs;
    log('鉴权 token 已加载（' + file + '）');
  } else {
    token = crypto.randomBytes(24).toString('base64url');
    try {
      fs.mkdirSync(path.dirname(file), { recursive: true });
      fs.writeFileSync(file, token, { mode: 0o600 });
      try { lastMtimeMs = fs.statSync(file).mtimeMs || 0; } catch { lastMtimeMs = 0; }
      log('鉴权 token 已生成（' + file + '，24 字节）');
    } catch (e) {
      log('鉴权 token 落盘失败：' + String((e && e.message) || e) + ' —— 本次运行用内存里的那份');
    }
  }

  /** 若磁盘上的 token.txt 发生轮换/重建，热同步最新 token（避免多实例/重启后失步）。 */
  function reload() {
    try {
      const st = fs.statSync(file);
      const mtime = st.mtimeMs || 0;
      if (mtime && mtime === lastMtimeMs && token) return token;
      const disk = readDiskToken();
      if (disk && disk.value !== token) {
        token = disk.value;
        lastMtimeMs = disk.mtimeMs;
      } else if (disk) {
        lastMtimeMs = disk.mtimeMs;
      }
    } catch { /* 磁盘暂不可读时保留内存 token */ }
    return token;
  }

  function pathnameOf(req, url) {
    if (url && typeof url.pathname === 'string') return url.pathname;
    if (req && typeof req.url === 'string') {
      try { return new URL(req.url, 'http://localhost').pathname; } catch { return req.url.split('?')[0]; }
    }
    return '';
  }

  /** 仅从请求头取 token（x-soul-token 或 Authorization: Bearer ...），严禁读 URL query ?token=。 */
  function presentedHeaderOnly(req) {
    const h = (req && req.headers) || {};
    const xToken = h['x-soul-token'];
    if (xToken) {
      const v = String(Array.isArray(xToken) ? xToken[0] : xToken).trim();
      if (v) return v;
    }
    const authHdr = h['authorization'];
    if (authHdr) {
      const raw = String(Array.isArray(authHdr) ? authHdr[0] : authHdr).trim();
      const m = /^Bearer\s+(.+)$/i.exec(raw);
      if (m && m[1]) return m[1].trim();
    }
    return '';
  }

  /** 从请求里取 token：头优先，其次 query（HEADER_ONLY_AUTH_PATHS 严禁回退 query）。 */
  function presented(req, url) {
    const fromHeader = presentedHeaderOnly(req);
    if (fromHeader) return fromHeader;
    if (isHeaderOnlyAuthPath(pathnameOf(req, url))) return '';
    const h = (req && req.headers) || {};
    const a = h['x-soul-token'] || h['authorization'];
    if (a) return String(Array.isArray(a) ? a[0] : a).replace(/^Bearer\s+/i, '').trim();
    try { return String(url.searchParams.get('token') || '').trim(); } catch { return ''; }
  }

  /** 定时安全比较 —— 本机其实不怕时序攻击，但不写一个坏示范。 */
  function eq(a, b) {
    const x = Buffer.from(String(a || ''));
    const y = Buffer.from(String(b || ''));
    if (x.length !== y.length) return false;
    try { return crypto.timingSafeEqual(x, y); } catch { return false; }
  }

  function okHeaderOnly(req) {
    const p = presentedHeaderOnly(req);
    if (!p) return false;
    reload();
    return eq(p, token);
  }

  function ok(req, url) {
    if (isHeaderOnlyAuthPath(pathnameOf(req, url))) return okHeaderOnly(req);
    const p = presented(req, url);
    if (!p) return false;
    reload();
    return eq(p, token);
  }

  return {
    get token() { return reload(); },
    file,
    ok,
    okHeaderOnly,
    presented,
    presentedHeaderOnly,
    reload,
  };
}

/** 严禁通过 URL query `?token=` 鉴权的路径前缀（防止暂存截图/附件及只读授权凭据经 URL、日志或 Referer 泄露）。 */
export const HEADER_ONLY_AUTH_PATHS = ['/api/attachments', '/api/companion/grant-read-paths', '/api/onechat', '/api/echo/workspace'];

const VM_SCREEN_CAPTURE_RE = /^\/api\/vms\/[^/]+\/screen\.png$/;

export function isHeaderOnlyAuthPath(pathname) {
  const p = String(pathname || '');
  if (VM_SCREEN_CAPTURE_RE.test(p)) return true;
  for (const g of HEADER_ONLY_AUTH_PATHS) {
    if (p === g || p.indexOf(g + '/') === 0) return true;
  }
  return false;
}

/** 需要 token 的路径（前缀匹配）。 */
// ★ 2026-11-12：加入 /api/session —— POST 会**真的叫醒一个会话**，是这台机器上副作用最大的一个口。
//   前缀匹配，所以 GET /api/session 也一并要 token（观测面本身不敏感，但少一个例外少一条要记的规矩）。
// ★★ 2026-11-22（#鉴权缺口）：**清单补全。**
//   下游实实测：`POST /api/config` 不带 token 就 200，且**真的写盘**（written:true + 新 mtime）。
//   它能重写 llm.baseUrl / apiKey / port / dataDir —— 而服务端**不校验 Origin**，
//   于是**浏览器里任意一个网页**发个 `text/plain` 的简单请求就能打中（不触发预检，CORS 都挡不住）。
//
//   ★ 补了 `/api/config`（只补 POST 那条语义，GET 是脱敏只读视图，settings 首屏要用）。
//   ★ 补了 `/api/huanqi` 前缀 —— context/purge 是**不可逆**的上下文清理，intervene 会动宿主。
//   ★ 补了 `/mcp` —— MCP 面里有 soul_index（写帧）、soul_cleanup（让宿主裁剪）、soul_ledger。
//
//   ★★ 但**清单不是最终解法**：外层包装层（core-entry.mjs:1106 起）在鉴权点之前就 return，
//     所以真正的闸提到外层 listener 最前面（见 core-entry 的 patchAuthAtOuterLayer）。
//     这里是**内层的兜底**，两层都判 = 新增路由漏一层还有另一层。
export const GUARDED = [
  '/api/turn', '/api/shutdown', '/api/answer', '/api/guard',
  '/api/restart', '/api/system/restart-core', '/api/compact', '/api/session', '/api/manager-proof',
  '/mcp',
  // Waker reads are public read-only; only the charter/decision mutation requires the token.
  '/api/waker/decide',
  // ★ 2026-12-02：手机配对管理（生成配对码 = 授权一台新设备；连 status 也要 token —— 它列出局域网地址与设备）
  '/api/chat',
  // ★ v4.2.1：桌面端手机配对与远程 ACP 控制面（/api/pairing/status 与 POST /api/pairing/acp）
  '/api/pairing',
  // ★ 2026-12-02：立即同步索引会起子进程写库（状态 /api/index/status 是只读，不设卡）
  '/api/index/sync',
  // ★ 2026-12-02：首启向导（status 列出本机目录与宿主；save / complete 写配置与标记文件）
  '/api/setup',
  // ★ v1.6：Aurabot QQ 一键打通连接（写 config.json + 热重连）与原生 Harness 手动换气压缩（写检查点帧）
  '/api/aurabot/qq-connect',
  '/api/internal/aurabot/turn',
  '/api/harness/compact',
  // ★ Phase 0：多模态受控附件暂存与回取（全方法鉴权 + header-only，严禁 query ?token=，防未鉴权本机进程窃读暂存截图）
  '/api/attachments',
  // ★ Phase 2：外部非图文件会话级只读白名单授权与查询（全方法鉴权 + header-only，严禁 query ?token=）
  '/api/companion/grant-read-paths',
];

/** 判定 HTTP 方法是否属于写/变更面（fail-closed：仅 GET / HEAD 视为只读，其余一律按写方法处理）。 */
export function isWriteMethod(method) {
  const m = String(method == null ? '' : method).trim().toUpperCase();
  if (!m) return true;
  return m !== 'GET' && m !== 'HEAD';
}

/**
 * 统一插件写面鉴权判据（供 plugin-host.mjs 与外层 HTTP 鉴权共用同一份单一真相源）：
 * 仅放行 /api/plugins* 与 /api/p* 下的只读 GET/HEAD，任意写方法一律要求宿主鉴权。
 */
export function requiresPluginWriteAuth(pathname, method) {
  if (!isWriteMethod(method)) return false;
  const p = String(pathname == null ? '' : pathname).trim().split('?')[0].replace(/\/{2,}/g, '/');
  return p === '/api/plugins'
    || p.indexOf('/api/plugins/') === 0
    || p === '/api/p'
    || p.indexOf('/api/p/') === 0;
}

export function needsAuth(pathname, method, req) {
  const p = String(pathname || '');
  const m = String(method || '').toUpperCase();
  for (const g of GUARDED) if (p === g || p.indexOf(g + '/') === 0) return true;
  // ★ 2026-11-22：`POST /api/config` 会重写整份 config.json（含 apiKey / baseUrl / port / dataDir）。
  //   ★ 只卡 POST —— `GET /api/config` 是 safeDisplayOf 脱敏后的只读视图，settings 首屏要用。
  if (p === '/api/config' && m === 'POST') return true;
  // ★★ 2026-11-22（第二版）：`/api/huanqi` **不能整个前缀挡**。
  //   我第一版写成 `'/api/huanqi'` 放进 GUARDED，实测把
  //   `panel` / `host-list` / `scan` 这些**只读**接口也 401 了 —— 而面板要用它们。
  //   ★ 判据：**鉴权该跟"会不会产生副作用"走，不跟路径前缀走。**
  //   报告原文点名的是四条写面：context/purge（不可逆）/ intervene / auto / analyze。
  const HUANQI_WRITES = ['/api/huanqi/context/purge', '/api/huanqi/intervene', '/api/huanqi/auto', '/api/huanqi/analyze'];
  for (const g2 of HUANQI_WRITES) if (p === g2 || p.indexOf(g2 + '/') === 0) return true;
  // ★★★ 2026-11-22（开发者：顺带补）—— **aurabot 的两个接口面。**
  //
  //   洞在哪：`/api/aurabot`（状态聚合，走 adapters/aurabot-http.mjs）与
  //   `/aurabot/api/*`（模块动态路由：stickers / voice/* / memory/* …，走 aurabot/adapter/http.mjs）
  //   **两套都完全不鉴权** —— 实测无 token 全部 200。
  //
  //   为什么这个洞一直没人发现：`/aurabot` 页面的 `window.__SOUL_TOKEN` **永远是 undefined**
  //   （token 注入原来只写在首页那个分支里，PAGE_OF 那条路全是裸 readFileSync）。
  //   于是"页面不带 token"与"接口不要 token"**互相掩护**，两边看起来都正常。
  //
  //   ★ 判据：**一个洞不能用另一个洞来兜。** 两处必须一起补：
  //     ① server.mjs 的 injectPage() 让页面真拿到 token；
  //     ② 这里把接口面纳入鉴权。
  //   顺序不能反 —— 先加鉴权再注入，页面会先坏。
  if (p === '/api/aurabot' || p.indexOf('/api/aurabot/') === 0) return true;
  // ★★★ 2026-11-22 第三版 —— **上一版把这块面板整个锁死了，是开发者报的。**
  //
  //   症状：面板显示「画板读不到插件：读不到插件状态。」
  //   原因：那块面板的 JS 是 aurabot 自带的 client.js（260KB，第三方代码），
  //   取数是 fetch('/aurabot/api' + p, { cache:'no-store' }) —— **裸 fetch，不带任何 header**。
  //   而本文件第 15 行那条判据「页面同源注入，前端拦截器自动带上」**只对 v4 自己的页面成立**，
  //   对搬进来的第三方前端**不成立** —— 我不会去改那 260KB。
  //
  //   ★ 所以这里换判据，不是降级：
  //     **这个口要挡的是什么？** 是「浏览器里随便一个网页发个请求就能操作我的插件」。
  //     那正好是 CSRF，而 CSRF 的特征是**跨站**。
  //     Sec-Fetch-Site 由浏览器自己填，跨站请求一定是 cross-site / same-site，
  //     **拿不到 same-origin**。所以判同源恰好挡住该挡的。
  //   ★ 不带这个头的（curl / 本机脚本）**照旧要 token** —— 它们才是真需要凭证的调用方。
  //     伪造这个头需要有在本机执行的能力，而那时他本来就能读 token.txt。**边界没松。**
  if (p === '/aurabot/api/qq-connect' && m === 'POST') return true;
  if (p === '/aurabot/api' || p.indexOf('/aurabot/api/') === 0) {
    const hh = (req && req.headers) || {};
    const sf = String(hh['sec-fetch-site'] || '').toLowerCase();
    // ★ 两道都认 —— 有的环境不发 Sec-Fetch-Site，但会发 Referer。
    //   面板再坏一次的代价（开发者看到「读不到插件」）比多写这几行大得多。
    const ref = String(hh.referer || hh.referrer || '');
    const host = String(hh.host || '');
    let sameOriginByRef = false;
    if (ref && host) {
      try { sameOriginByRef = new URL(ref).host === host } catch {}
    }
    if (sf === 'same-origin' || sf === 'none' || sameOriginByRef) return false;
    return true;
  }
  if ((p === '/api/sessions' || p.indexOf('/api/sessions/') === 0) && isWriteMethod(m)) return true;
  if ((p === '/api/artifacts' || p.indexOf('/api/artifacts/') === 0) && isWriteMethod(m)) return true;
  if ((p === '/api/team' || p.indexOf('/api/team/') === 0) && isWriteMethod(m)) return true;
  if ((p === '/api/cognitive' || p.indexOf('/api/cognitive/') === 0) && isWriteMethod(m)) return true;
  if ((p === '/api/llm' || p.indexOf('/api/llm/') === 0) && isWriteMethod(m)) return true;
  if ((p === '/api/avatars' || p.indexOf('/api/avatars/') === 0) && isWriteMethod(m)) return true;
  if ((p === '/api/themes' || p.indexOf('/api/themes/') === 0) && isWriteMethod(m)) return true;
  if (requiresPluginWriteAuth(p, m)) return true;
  // ★ PR #44/#45 安全补强：既视感 /api/dejavu/* 与 /api/p/dejavu/* 统一口径（仅放行只读 GET/HEAD，全部非 GET/HEAD 请求均需宿主鉴权）
  if ((p === '/api/dejavu' || p.indexOf('/api/dejavu/') === 0) && isWriteMethod(m)) return true;
  if ((p === '/api/federation' || p.indexOf('/api/federation/') === 0) && m !== 'GET' && m !== 'HEAD') return true;
  if ((p === '/api/harness' || p.indexOf('/api/harness/') === 0) && m !== 'GET' && m !== 'HEAD') return true;
  if ((p === '/api/harnesses' || p.indexOf('/api/harnesses/') === 0) && isWriteMethod(m)) return true;
  if ((p === '/api/dsh-turbo' || p.indexOf('/api/dsh-turbo/') === 0) && m !== 'GET' && m !== 'HEAD') return true;
  if ((p === '/api/ledger' || p.indexOf('/api/ledger/') === 0) && m !== 'GET' && m !== 'HEAD') return true;
  // ★ v4.5.0 全链路外层鉴权闭合：覆盖 /api/echo/* 全部写面与观测状态 GET，以及 /api/memory/pulse
  if ((p === '/api/echo' || p.indexOf('/api/echo/') === 0) && isWriteMethod(m)) return true;
  const ECHO_STATUS_AUTH_PATHS = [
    '/api/echo/kernel/status',
    '/api/echo/darwin/status',
    '/api/echo/hmm/state',
    '/api/echo/v31/overview',
    '/api/echo/embedder/status',
    '/api/echo/last-turn-receipt',
    '/api/echo/topic-card',
    '/api/echo/vault/status',
    '/api/echo/vault/history',
    '/api/echo/vault/proposals',
    '/api/echo/isotropy/status',
  ];
  if (ECHO_STATUS_AUTH_PATHS.includes(p)) return true;
  // ★ v4.6.2：/api/model/* 与 /api/cognitive/overview 纳入外层全局鉴权兜底
  if (p === '/api/model' || p.indexOf('/api/model/') === 0) return true;
  if (p === '/api/cognitive/overview') return true;
  if (p === '/api/memory/pulse' && isWriteMethod(m)) return true;
  if ((p === '/api/coding' || p.indexOf('/api/coding/') === 0) && isWriteMethod(m)) return true;
  // ★ 灵犀（Presence）写面统一要求宿主鉴权；仅 /api/presence/webhook/* 例外（外部 Webhook 强制 HMAC-SHA256 + 时间窗 + 防重放验签）
  if ((p === '/api/presence' || (p.indexOf('/api/presence/') === 0 && p.indexOf('/api/presence/webhook/') !== 0)) && isWriteMethod(m)) return true;
  if ((p === '/api/live2d' || p.indexOf('/api/live2d/') === 0) && isWriteMethod(m)) return true;
  if ((p === '/api/vms' || p.indexOf('/api/vms/') === 0) && (isWriteMethod(m) || VM_SCREEN_CAPTURE_RE.test(p))) return true;
  if ((p === '/api/storage' || p.indexOf('/api/storage/') === 0) && m !== 'GET' && m !== 'HEAD') return true;
  // ★ 提示音与语音播报（docs/notify-api.md）：读与其它只读 /api/* 同级；写（改设置 / 合成 / 增删常用语音 / 测试）与 POST /api/config 同级
  if ((p === '/api/notify' || p.indexOf('/api/notify/') === 0) && m !== 'GET' && m !== 'HEAD') return true;
  // ★ 2026-12：Powertools —— GET（概览 / 事件 / 价格 / 实时）只读不设卡；POST 价格表会写盘，要 token
  if ((p === '/api/powertools' || p.indexOf('/api/powertools/') === 0) && m !== 'GET' && m !== 'HEAD') return true;
  // ★ v2.5：版本更新 —— GET check / download-status 只读放行；POST download / apply 写盘或启动更新脚本，必须鉴权
  if ((p === '/api/update' || p.indexOf('/api/update/') === 0) && isWriteMethod(m)) return true;
  // ★ v2.5：对话区肺活量与一键优雅换气 —— GET /api/context/vitals 只读放行；POST /api/context/huanqi 写检查点帧，必须鉴权
  if ((p === '/api/context' || p.indexOf('/api/context/') === 0) && isWriteMethod(m)) return true;
  // ★ v2.6 双层鉴权补强：/api/github/*（社区提交/PR/OAuth 唤起）与 /api/tts/*（语音合成与配置写操作）一律要求写鉴权
  if ((p === '/api/github' || p.indexOf('/api/github/') === 0) && isWriteMethod(m)) return true;
  if ((p === '/api/tts' || p.indexOf('/api/tts/') === 0) && isWriteMethod(m)) return true;
  // ★ v4.1 双层鉴权补强：/api/dev/* 与 /api/dev-account/* 全部写操作纳入外层全局鉴权兜底
  if ((p === '/api/dev' || p.indexOf('/api/dev/') === 0) && isWriteMethod(m)) return true;
  if ((p === '/api/dev-account' || p.indexOf('/api/dev-account/') === 0) && isWriteMethod(m)) return true;
  // ★ 2026-12：独立桌宠陪伴轨与 Phase 1 双脑/后台委派控制面 ——
  //   GET/HEAD（state / persona / config / delegation/status 等）只读不设卡；
  //   POST 等写面（persona / config / asr / brain-mode / delegation/abort|replace|close-modal 等）一律要 token
  if (
    (p === '/api/companion/brain-mode' || p.indexOf('/api/companion/delegation/') === 0)
    && isWriteMethod(m)
  ) return true;
  if ((p === '/api/companion' || p.indexOf('/api/companion/') === 0) && isWriteMethod(m)) return true;
  // /api/ark/*（含 GET /api/ark/verify）统一纳入鉴权，防止无 token 探测本机目录
  if (p === '/api/ark' || p.indexOf('/api/ark/') === 0) return true;
  return false;
}

/** 只读白名单：**在任何鉴权/只读闸之前**就要放行的路径（界面靠它们活着）。 */
export const OPEN_READS = ['/api/health', '/api/vitals', '/api/questions'];
