/**
 * 沙箱通信协议（HPA §8.2）
 *
 * 一条消息 = 一个 plain object，跨 worker / 子进程都能传（结构化克隆 / IPC JSON）。
 *
 * 宿主 → 沙箱：
 *   { t:'op', id, op:'load'|'activate'|'call'|'deactivate'|'ping', payload }
 *   { t:'reqack', id, ok, error? }        ← 对沙箱登记请求的答复
 *
 * 沙箱 → 宿主：
 *   { t:'ack', id, ok, value?, error? }   ← op 结果
 *   { t:'req', id, kind:'tool'|'route'|'service', def }   ← 请宿主登记资源
 *   { t:'log', args: string[] }
 *   { t:'ready' }
 *
 * ★ 为什么登记要走"请求-答复"而不是单向通知：配额与服务名冲突只有宿主知道，
 *   沙箱必须先拿到 ok/error 才能决定要不要把 handler 留在自己这边。
 */

export const OPS = Object.freeze({
  PING: 'ping',
  LOAD: 'load',
  ACTIVATE: 'activate',
  CALL: 'call',
  DEACTIVATE: 'deactivate',
});

export const MSG = Object.freeze({
  OP: 'op',
  ACK: 'ack',
  REQ: 'req',
  REQACK: 'reqack',
  LOG: 'log',
  READY: 'ready',
});

/**
 * 沙箱错误码：真相在契约层（HPA §9.3 第二层的 SANDBOX_*），这里只做转出，
 * 免得沙箱自己维护一份会和契约漂移的副本。
 *
 * ★ 必须先 import 成本地绑定再导出：`export { X } from` 只转发、不在本模块建绑定，
 *   下面 ackErr / toErrorPayload 用到它时会 ReferenceError，
 *   错误路径就发不出 ack，宿主只能等到 SANDBOX_TIMEOUT，真实错误被吞掉。
 */
import { SANDBOX_ERROR_CODES as SANDBOX_CODES } from '../contract.mjs';
export { SANDBOX_CODES };

export function opMessage(id, op, payload) {
  return { t: MSG.OP, id, op, payload };
}

export function ackOk(id, value) {
  return { t: MSG.ACK, id, ok: true, value: value === undefined ? null : value };
}

export function ackErr(id, error) {
  return { t: MSG.ACK, id, ok: false, error: error || { code: SANDBOX_CODES.SANDBOX_OP_FAILED, message: '沙箱操作失败' } };
}

export function toErrorPayload(e, fallbackCode) {
  if (e && typeof e === 'object') {
    return {
      code: String(e.hpaCode || e.code || fallbackCode || SANDBOX_CODES.SANDBOX_OP_FAILED),
      message: String(e.message || e),
    };
  }
  return { code: fallbackCode || SANDBOX_CODES.SANDBOX_OP_FAILED, message: String(e) };
}
