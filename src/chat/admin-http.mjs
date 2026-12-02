// 电脑端（7310）管理手机配对的三个接口 —— 只在主服务上，受主 token 保护（auth.mjs 的 /api/chat 前缀）。
//
//   GET  /api/chat/status     手机通道起没起、局域网地址、已配对设备、有没有未用的配对码
//   POST /api/chat/pair-code  生成一次性 6 位配对码（旧码立即作废）
//   POST /api/chat/revoke     撤销全部已配对设备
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
    return send(res, 200, { ok: true, revoked: pairing.revokeAll() });
  }
  return send(res, 404, { ok: false, error: 'NO_ROUTE' });
}
