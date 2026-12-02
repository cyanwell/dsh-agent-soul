// 电脑端（7310）管理手机配对的三个接口 —— 只在主服务上，受主 token 保护（auth.mjs 的 /api/chat 前缀）。
//
//   GET  /api/chat/status     手机通道起没起、局域网地址、已配对设备、有没有未用的配对码
//   POST /api/chat/pair-code  生成一次性 6 位配对码（旧码立即作废）
//   POST /api/chat/revoke     撤销全部已配对设备；带 ?id=<设备 id> 只撤销那一台
//
// ★ 只读模式（AGENT_SOUL_READONLY=1）下两个 POST 由 core-entry 外层按 write-manifest 拒绝。
//
// ★ 为什么放在 7310 而不是 8898：生成配对码 = 授权一台新设备。这个动作必须只有「坐在电脑前的人」能做，
//   所以它在只绑 127.0.0.1、又要主 token 的那个监听上；手机端口上只有「兑换」。
import { chatSettings } from './mobile.mjs';

const PATHS = new Set(['/api/chat/status', '/api/chat/pair-code', '/api/chat/revoke']);

export function isChatAdminPath(p) { return PATHS.has(String(p || '')); }

function send(res, code, obj) {
  const body = JSON.stringify(obj);
  res.writeHead(code, { 'Content-Type': 'application/json; charset=utf-8', 'Cache-Control': 'no-store', 'Content-Length': Buffer.byteLength(body) });
  res.end(body);
}

/**
 * @param {{ mobileChat: object|null, config: object }} deps  mobileChat = startMobileChat() 的返回值（可能还没起 / 没起成）
 */
export function handleChatAdmin(req, res, p, { mobileChat, config } = {}) {
  const S = chatSettings(config);
  const started = Boolean(mobileChat && mobileChat.started);
  const pairing = started ? mobileChat.pairing : null;
  const urls = started ? (mobileChat.urls || []) : [];

  if (p === '/api/chat/status' && req.method === 'GET') {
    const v = pairing ? pairing.view() : { devices: [], pendingCode: null };
    return send(res, 200, {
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
    });
  }

  if (req.method !== 'POST') return send(res, 405, { ok: false, error: 'METHOD_NOT_ALLOWED' });
  if (!started) return send(res, 409, { ok: false, error: 'CHAT_NOT_RUNNING', hint: (mobileChat && mobileChat.hint) || '手机通道没有在运行' });
  if (!pairing) return send(res, 409, { ok: false, error: 'PAIRING_OFF', hint: 'chat.auth=off（仅回环地址），不需要配对' });

  if (p === '/api/chat/pair-code') {
    const c = pairing.newCode();
    return send(res, 200, { ok: true, ...c, urls });
  }
  if (p === '/api/chat/revoke') {
    let params = null;
    try { params = new URL(req.url || '/', 'http://localhost').searchParams; } catch {}
    const id = params ? String(params.get('id') || '').trim() : '';
    // ★ 第二轮复核修：带了 id 参数但是空的（脚本拼 ?id=$id 时变量没取到）以前会落到「撤销全部」—— 现在是 400
    if (params && params.has('id') && !id) return send(res, 400, { ok: false, error: 'EMPTY_ID', hint: '要撤销全部设备就不要带 id 参数' });
    try {
      if (id) {
        return pairing.revoke(id)
          ? send(res, 200, { ok: true, revoked: 1, id })
          : send(res, 404, { ok: false, error: 'NO_SUCH_DEVICE', id });
      }
      return send(res, 200, { ok: true, revoked: pairing.revokeAll() });
    } catch (e) {
      // 先落盘后改内存（pairing.mjs）：写不进去 = 什么都没变，设备仍然有效 —— 必须如实说
      return send(res, 500, { ok: false, error: 'PERSIST_FAILED', hint: '设备文件写不进去，撤销没有生效（设备仍然有效）。检查磁盘空间与 <dataDir> 的权限后重试。' });
    }
  }
  return send(res, 404, { ok: false, error: 'NO_ROUTE' });
}
