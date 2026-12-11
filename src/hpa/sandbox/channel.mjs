/**
 * 通道沙箱 —— worker / 子进程共用的那半（HPA §8.2）
 *
 * 把"怎么开一个隔离执行环境"抽象成 transport，剩下的请求/答复、超时、崩溃收敛
 * 都在这里，worker 与 process 只是换一条传输线。
 *
 * transport 接口：
 *   start({onMessage, onError, onClose})
 *   send(msg)
 *   close()
 */

import { MSG, OPS, opMessage, SANDBOX_CODES } from './protocol.mjs';

function hpaError(code, message) {
  const e = new Error(message);
  e.hpaCode = code;
  return e;
}

export class ChannelSandbox {
  /**
   * @param {object} opts
   * @param {string} opts.pluginId
   * @param {string} opts.entry 插件模块路径（在沙箱里 import）
   * @param {object} opts.transport {start,send,close}
   * @param {number} [opts.timeoutMs] 单次跨边界调用超时
   * @param {(kind:string, def:object) => Promise<object>} [opts.onRegister] 登记请求的处理者
   * @param {(args:string[]) => void} [opts.onLog]
   */
  constructor(opts = {}) {
    this.pluginId = opts.pluginId;
    this.entry = opts.entry;
    this.timeoutMs = Number(opts.timeoutMs) > 0 ? Number(opts.timeoutMs) : 10000;
    this.onRegister = typeof opts.onRegister === 'function' ? opts.onRegister : null;
    this.onLog = typeof opts.onLog === 'function' ? opts.onLog : null;
    this.transport = opts.transport;

    this._pending = new Map();
    this._seq = 0;
    this._closed = false;
    this._crashedWith = null;
    this._resolveReady = null;
    this._rejectReady = null;
    this._awaitingReady = false;
  }

  /** 根据是否有在飞操作（等待 ready 或 pending RPC）动态 ref/unref 传输层，既防提前退出又防空闲挂死 */
  _syncTransportRef() {
    if (!this.transport) return;
    const busy = !this._closed && (this._awaitingReady || this._pending.size > 0);
    try {
      if (busy) {
        if (typeof this.transport.ref === 'function') this.transport.ref();
      } else if (typeof this.transport.unref === 'function') {
        this.transport.unref();
      }
    } catch { /* ignore */ }
  }

  /** 起传输线并等沙箱报 ready */
  async start() {
    this._awaitingReady = true;
    const ready = new Promise((resolve, reject) => {
      this._resolveReady = resolve;
      this._rejectReady = reject;
    });

    this.transport.start({
      onMessage: (m) => this._onMessage(m),
      onError: (e) => this._fail(e),
      onClose: () => this._close(SANDBOX_CODES.SANDBOX_TERMINATED),
    });
    this._syncTransportRef();

    try {
      await ready;
    } finally {
      this._awaitingReady = false;
      this._syncTransportRef();
    }
    return this;
  }

  /** 发一个 op 并等答复 */
  request(op, payload = {}) {
    if (this._closed) {
      return Promise.reject(hpaError(
        this._crashedWith || SANDBOX_CODES.SANDBOX_TERMINATED,
        this._crashedWith ? `沙箱已崩溃：${this._crashedWith}` : '沙箱已关闭'
      ));
    }
    const id = 'o' + (++this._seq);
    return new Promise((resolve, reject) => {
      const timer = setTimeout(() => {
        this._pending.delete(id);
        this._syncTransportRef();
        reject(hpaError(SANDBOX_CODES.SANDBOX_TIMEOUT, `沙箱操作 ${op} 超时（${this.timeoutMs}ms）`));
      }, this.timeoutMs);
      if (timer.unref) timer.unref();

      this._pending.set(id, { resolve, reject, timer });
      this._syncTransportRef();

      try {
        this._send(opMessage(id, op, payload));
      } catch (e) {
        this._pending.delete(id);
        clearTimeout(timer);
        this._syncTransportRef();
        reject(hpaError(SANDBOX_CODES.SANDBOX_CRASHED, `发给沙箱失败：${(e && e.message) || e}`));
      }
    });
  }

  // ── 语义化包装 ──
  load() { return this.request(OPS.LOAD, { pluginId: this.pluginId, entry: this.entry }); }
  activate(config = {}) { return this.request(OPS.ACTIVATE, { config }); }
  callTool(name, args = {}) { return this.request(OPS.CALL, { name, args, kind: 'tool' }); }
  callRoute(path, payload = {}) { return this.request(OPS.CALL, { name: path, args: payload, kind: 'route' }); }
  deactivate() { return this.request(OPS.DEACTIVATE, {}); }
  ping() { return this.request(OPS.PING, {}); }

  /** 关掉隔离环境（崩溃也走这里收尾） */
  async terminate() {
    if (this._closed) return;
    this._closed = true;
    this._close(SANDBOX_CODES.SANDBOX_TERMINATED, true);
    try { await this.transport.close(); } catch { /* 忽略 */ }
  }

  /** 观测 */
  get alive() {
    return !this._closed;
  }

  // ── 内部 ──
  _send(msg) {
    this.transport.send(msg);
  }

  _onMessage(m) {
    if (!m || typeof m !== 'object') return;

    if (m.t === MSG.READY) {
      this._awaitingReady = false;
      const res = this._resolveReady;
      this._resolveReady = null;
      this._rejectReady = null;
      this._syncTransportRef();
      if (res) res();
      return;
    }

    if (m.t === MSG.ACK) {
      const p = this._pending.get(m.id);
      if (!p) return;
      this._pending.delete(m.id);
      clearTimeout(p.timer);
      this._syncTransportRef();
      if (m.ok) p.resolve(m.value === undefined ? null : m.value);
      else p.reject(hpaError((m.error && m.error.code) || SANDBOX_CODES.SANDBOX_OP_FAILED, (m.error && m.error.message) || '沙箱操作失败'));
      return;
    }

    if (m.t === MSG.LOG) {
      try { if (this.onLog) this.onLog(m.args || []); } catch { /* 日志不许影响主流程 */ }
      return;
    }

    if (m.t === MSG.REQ) {
      // 沙箱要登记资源：交给宿主决定（配额/冲突只有宿主知道）
      Promise.resolve()
        .then(() => (this.onRegister ? this.onRegister(m.kind, m.def || {}) : { ok: true }))
        .then((r) => {
          const ok = !(r && r.ok === false);
          this._send({
            t: MSG.REQACK,
            id: m.id,
            ok,
            error: ok ? undefined : { code: (r && r.code) || 'REGISTER_FAILED', message: (r && r.message) || '宿主拒绝登记' },
          });
        })
        .catch((e) => {
          this._send({
            t: MSG.REQACK,
            id: m.id,
            ok: false,
            error: { code: 'REGISTER_FAILED', message: String((e && e.message) || e) },
          });
        });
    }
  }

  _fail(e) {
    const message = String((e && e.message) || e);
    this._crash(SANDBOX_CODES.SANDBOX_CRASHED, message);
  }

  _close(code, keepReason = false) {
    this._crash(code, keepReason ? this._crashedWith : '沙箱进程已退出');
  }

  /** 收敛：所有在飞的请求一起失败，ready 也失败 */
  _crash(code, message) {
    this._closed = true;
    this._awaitingReady = false;
    if (!this._crashedWith) this._crashedWith = message || code;
    if (this._rejectReady) {
      this._rejectReady(hpaError(code, message || '沙箱不可用'));
      this._rejectReady = null;
      this._resolveReady = null;
    }
    for (const [id, p] of this._pending) {
      this._pending.delete(id);
      clearTimeout(p.timer);
      p.reject(hpaError(code, message || '沙箱不可用'));
    }
    this._syncTransportRef();
  }
}
