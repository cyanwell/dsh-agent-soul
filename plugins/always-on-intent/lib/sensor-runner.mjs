/**
 * Isolated Drop-In Sensor Runner (v2.4).
 *
 * Hosts user-supplied `*.mjs` sensor modules discovered in `<pluginDataDir>/sensors/`.
 */

import path from 'node:path';

export function createDropInSensorRunner({
  sensorsDir = '',
  getDesktopSnapshot = () => null,
  isPaused = () => true,
  onSignal = () => {},
  log = () => {},
} = {}) {
  const activeHandles = [];
  const stateDir = sensorsDir ? path.join(sensorsDir, '.state') : '';
  // dispose 之后 reload 一律不再拉起外挂探针（插件停用后残留的路由/回调不能把轮询重新挂上）
  let disposed = false;

  function stopAll() {
    while (activeHandles.length) {
      const h = activeHandles.pop();
      if (h.timer) {
        try { clearInterval(h.timer); } catch {}
      }
      if (typeof h.stop === 'function') {
        try { h.stop(); } catch {}
      }
    }
  }

  function makeCtx(desc) {
    return {
      sensorKey: desc.sensorKey,
      sensorsDir,
      stateDir,
      getDesktopSnapshot,
      isPaused,
      log: (msg, level = 'info') => log(`[sensor:${desc.sensorKey}] ${String(msg || '')}`, level),
      emit: (sig = {}) => {
        if (isPaused()) return false;
        if (!sig || typeof sig !== 'object') return false;
        const kind = String(sig.triggerKind || desc.supportedTriggerKinds[0] || '').trim().toLowerCase();
        if (!kind) return false;
        onSignal({
          triggerId: sig.triggerId || null,
          triggerKind: kind,
          appName: String(sig.appName || 'unknown'),
          appCategory: String(sig.appCategory || 'other'),
          domain: String(sig.domain || desc.domain || 'mixed'),
          signalTags: Array.isArray(sig.signalTags) ? sig.signalTags.map(String) : [...(desc.supportedTags || [])],
          rhythm: String(sig.rhythm || 'steady'),
          dwellSec: Math.max(0, Math.round(Number(sig.dwellSec) || 0)),
          timeBucket: sig.timeBucket || undefined,
          untrustedTitle: String(sig.untrustedTitle || '').slice(0, 140),
          nowMs: Number(sig.nowMs) || Date.now(),
        });
        return true;
      },
    };
  }

  function reload(loadedModules = []) {
    stopAll();
    if (disposed) return 0;
    for (const item of loadedModules || []) {
      const { desc, mod } = item || {};
      if (!desc || !mod || !desc.available || !desc.enabled) continue;

      const ctx = makeCtx(desc);
      const handle = {
        key: desc.sensorKey,
        stop: null,
        timer: null,
        onDesktopSample: typeof mod.onDesktopSample === 'function' ? (s) => mod.onDesktopSample(s, ctx) : null,
      };

      if (typeof mod.start === 'function') {
        try {
          const ret = mod.start(ctx);
          if (typeof ret === 'function') handle.stop = ret;
          else if (ret && typeof ret.stop === 'function') handle.stop = () => ret.stop();
        } catch (e) {
          log(`外挂探针 ${desc.sensorKey} start() 异常（已隔离）：${String(e?.message || e)}`, 'warn');
        }
      }

      if (typeof mod.poll === 'function') {
        const intervalMs = Math.max(5000, Number(desc.pollIntervalMs) || 30_000);
        handle.timer = setInterval(() => {
          try {
            const p = mod.poll(ctx);
            if (p && typeof p.catch === 'function') {
              p.catch((e) => log(`外挂探针 ${desc.sensorKey} poll() 异常：${String(e?.message || e)}`, 'warn'));
            }
          } catch (e) {
            log(`外挂探针 ${desc.sensorKey} poll() 异常：${String(e?.message || e)}`, 'warn');
          }
        }, intervalMs);
        if (typeof handle.timer.unref === 'function') handle.timer.unref();
      }

      activeHandles.push(handle);
    }
    return activeHandles.length;
  }

  function dispatchDesktopSample(sample) {
    if (isPaused() || !sample) return;
    for (const h of activeHandles) {
      if (typeof h.onDesktopSample !== 'function') continue;
      try {
        const p = h.onDesktopSample(sample);
        if (p && typeof p.catch === 'function') {
          p.catch((e) => log(`外挂探针 ${h.key} onDesktopSample 异常：${String(e?.message || e)}`, 'warn'));
        }
      } catch (e) {
        log(`外挂探针 ${h.key} onDesktopSample 异常：${String(e?.message || e)}`, 'warn');
      }
    }
  }

  function dispose() {
    disposed = true;
    stopAll();
  }

  return {
    reload,
    dispatchDesktopSample,
    dispose,
    activeCount: () => activeHandles.length,
  };
}
