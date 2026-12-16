// 电脑端（7310）管理手机配对的三个接口 —— 只在主服务上，受主 token 保护（auth.mjs 的 /api/chat 前缀）。
//
//   GET  /api/chat/status     手机通道起没起、局域网地址、已配对设备、有没有未用的配对码
//   POST /api/chat/pair-code  生成一次性 6 位配对码（旧码立即作废）
//   POST /api/chat/revoke     撤销全部已配对设备；带 ?id=<设备 id> 只撤销那一台
//
//   ★ 2.6 记忆同步（agent-soul-memsync/v1）的本机开关：
//   GET  /api/chat/memsync              当前 accept、来源（配对页 / config / 默认）、已收到的手机实例
//   POST /api/chat/memsync              body {accept: off|pull|push|both}，写 <dataDir>/memsync-state.json
//   POST /api/chat/memsync/reset-epoch?instance=<手机实例 ID>
//                                       清掉这个来源记下的 firstRowHash 纪元（手机账本被替换后报 ORIGIN_CHANGED 时用；实例绑定不动）
//
// ★ 只读模式（AGENT_SOUL_READONLY=1）下这些 POST 由 core-entry 外层按 write-manifest 拒绝。
import { chatSettings, buildRemoteAcpStatus } from './mobile.mjs';
import { createMemsync } from './memsync-http.mjs';
import { buildPairingQrPayload } from './pairing.mjs';

const PATHS = new Set(['/api/chat/status', '/api/chat/pair-code', '/api/chat/revoke', '/api/chat/memsync', '/api/chat/memsync/reset-epoch']);

/** 管理口自己的小请求体读取（只装一个 {accept}）。 */
function readSmallJson(req, max = 4096) {
  return new Promise((resolve) => {
    let size = 0;
    let settled = false;
    const chunks = [];
    const done = (v) => { if (!settled) { settled = true; resolve(v); } };
    req.on('data', (c) => {
      if (settled) return;
      size += c.length;
      if (size > max) { done({ error: 'BODY_TOO_LARGE' }); try { req.pause(); } catch {} return; }
      chunks.push(c);
    });
    req.on('end', () => {
      const raw = Buffer.concat(chunks).toString('utf8');
      if (!raw.trim()) return done({ value: {} });
      try { done({ value: JSON.parse(raw) }); } catch { done({ error: 'BAD_JSON' }); }
    });
    req.on('error', () => done({ error: 'READ_ERROR' }));
  });
}

/** 手机通道起着就用它那份（带账本，能给条数）；没起就临时建一份只管开关和状态文件的。 */
function memsyncOf(mobileChat, config) {
  const fromServer = mobileChat && mobileChat.server && mobileChat.server.memsync;
  return fromServer || createMemsync({ config });
}

async function handleMemsyncAdmin(req, res, p, { mobileChat, config }) {
  const ms = memsyncOf(mobileChat, config);
  if (p === '/api/chat/memsync' && req.method === 'GET') return send(res, 200, { ok: true, ...ms.view() });
  if (req.method !== 'POST') return send(res, 405, { ok: false, error: 'METHOD_NOT_ALLOWED' });
  try {
    if (p === '/api/chat/memsync') {
      const b = await readSmallJson(req);
      if (b.error) return send(res, 400, { ok: false, error: b.error });
      const r = ms.setAccept(b.value && b.value.accept);
      return send(res, r.status, r.status === 200 ? { ...r.body, ...ms.view() } : r.body);
    }
    let params = null;
    try { params = new URL(req.url || '/', 'http://localhost').searchParams; } catch {}
    const r = ms.resetEpoch(params ? params.get('instance') : '');
    return send(res, r.status, r.body);
  } catch (e) {
    return send(res, 500, { ok: false, error: (e && e.code) || 'PERSIST_FAILED', hint: 'memsync-state.json 写不进去：' + String((e && e.message) || e).slice(0, 160) });
  }
}

export function isChatAdminPath(p) { return PATHS.has(String(p || '')); }

function send(res, code, obj) {
  const body = JSON.stringify(obj);
  res.writeHead(code, { 'Content-Type': 'application/json; charset=utf-8', 'Cache-Control': 'no-store', 'Content-Length': Buffer.byteLength(body) });
  res.end(body);
}

/** 构造手机配对与远程 ACP 状态只读快照（100% 向后兼容 /api/chat/status 与 /api/pairing/status，严禁泄露任何配对码或凭证）。 */
export function buildChatStatusPayload({ mobileChat, config } = {}) {
  const S = chatSettings(config);
  const started = Boolean(mobileChat && mobileChat.started);
  const pairing = started ? mobileChat.pairing : null;
  const urls = started ? (mobileChat.urls || []) : [];
  const v = pairing ? pairing.view() : { devices: [], pendingCode: null };
  return {
    ok: true,
    enabled: S.enabled,
    started,
    reason: started ? null : (mobileChat && mobileChat.reason) || (S.enabled ? 'STARTING' : 'OFF_BY_CONFIG'),
    hint: started ? null : (mobileChat && mobileChat.hint) || (S.enabled ? '手机通道还在启动' : 'config.json 里 chat.enabled=false（或 AGENT_SOUL_CHAT=off）'),
    auth: S.auth,
    port: started ? mobileChat.port : S.port,
    urls,
    devices: v.devices,
    pendingCode: v.pendingCode,
    lastBurnedAt: v.lastBurnedAt || null,
    ...(v.loadError ? { loadError: v.loadError } : {}),
    memorySync: (() => { try { return memsyncOf(mobileChat, config).view(); } catch { return null; } })(),
    remoteAcp: buildRemoteAcpStatus({ mobileChat, config }),
  };
}

/**
 * @param {{ mobileChat: object|null, config: object }} deps
 */
export function handleChatAdmin(req, res, p, { mobileChat, config } = {}) {
  const S = chatSettings(config);
  const started = Boolean(mobileChat && mobileChat.started);
  const pairing = started ? mobileChat.pairing : null;
  const urls = started ? (mobileChat.urls || []) : [];

  if (p === '/api/chat/memsync' || p === '/api/chat/memsync/reset-epoch') {
    return handleMemsyncAdmin(req, res, p, { mobileChat, config })
      .catch(() => { try { if (!res.headersSent) send(res, 500, { ok: false, error: 'INTERNAL' }); else res.end(); } catch {} });
  }

  if (p === '/api/chat/status' && req.method === 'GET') {
    return send(res, 200, buildChatStatusPayload({ mobileChat, config }));
  }

  if (req.method !== 'POST') return send(res, 405, { ok: false, error: 'METHOD_NOT_ALLOWED' });
  if (!started) return send(res, 409, { ok: false, error: 'CHAT_NOT_RUNNING', hint: (mobileChat && mobileChat.hint) || '手机通道没有在运行' });
  if (!pairing) return send(res, 409, { ok: false, error: 'PAIRING_OFF', hint: 'chat.auth=off（仅回环地址），不需要配对' });

  if (p === '/api/chat/pair-code') {
    const c = pairing.newCode();
    const qrPayload = buildPairingQrPayload({
      code: c.code,
      expiresAt: c.expiresAt,
      urls,
    });
    return send(res, 200, { ok: true, ...c, urls, qrPayload });
  }
  if (p === '/api/chat/revoke') {
    let params = null;
    try { params = new URL(req.url || '/', 'http://localhost').searchParams; } catch {}
    const id = params ? String(params.get('id') || '').trim() : '';
    if (params && params.has('id') && !id) return send(res, 400, { ok: false, error: 'EMPTY_ID', hint: '要撤销全部设备就不要带 id 参数' });
    try {
      const acpWs = mobileChat && mobileChat.server && mobileChat.server.acpWsServer;
      if (id) {
        if (!pairing.revoke(id)) {
          return send(res, 404, { ok: false, error: 'NO_SUCH_DEVICE', id });
        }
        // P0-19: 同步立即踢断该设备所有存量 ACP WS 连接
        try {
          if (acpWs && typeof acpWs.revokeDeviceConnections === 'function') {
            acpWs.revokeDeviceConnections(id, 'device revoked');
          }
        } catch { /* ignore */ }
        return send(res, 200, { ok: true, revoked: 1, id });
      }
      const revoked = pairing.revokeAll();
      try {
        if (acpWs && typeof acpWs.closeAllRemoteConnections === 'function') {
          acpWs.closeAllRemoteConnections('all devices revoked');
        }
      } catch { /* ignore */ }
      return send(res, 200, { ok: true, revoked });
    } catch {
      return send(res, 500, { ok: false, error: 'PERSIST_FAILED', hint: '设备文件写不进去，撤销没有生效（设备仍然有效）。检查磁盘空间与 <dataDir> 的权限后重试。' });
    }
  }
  return send(res, 404, { ok: false, error: 'NO_ROUTE' });
}
