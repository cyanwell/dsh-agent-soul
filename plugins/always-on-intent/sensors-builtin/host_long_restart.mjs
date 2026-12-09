/**
 * Drop-in Sensor #1: Host Long-Interval Restart / Overnight Resume (`host_long_restart`).
 *
 * Detects when AgentSoul / PC starts up after a long offline gap (default >= 6 hours),
 * simulating overnight rest or returning home after a workday.
 * Writes a tiny timestamp heartbeat to `data/sensors/.state/host_heartbeat.json` (zero PII).
 */

import fs from 'node:fs';
import path from 'node:path';

const GAP_THRESHOLD_SEC = 6 * 3600;

export const meta = {
  sensorKey: 'host_long_restart',
  label: '宿主长间隔重启探针（隔夜/长时间离线重启）',
  domain: 'life',
  privacyNote: '仅记录本机上次活跃时间戳与重启间隔秒数，不采集任何内容',
  supportedTriggerKinds: ['sensor:host_overnight_restart'],
  supportedTags: ['overnight_restart', 'host_restart', 'fresh_session'],
  pollIntervalMs: 60_000,
  enabledByDefault: true,
};

function computeTimeBucket(d = new Date()) {
  const h = d.getHours();
  if (h < 6) return 'late_night';
  if (h < 12) return 'morning';
  if (h < 14) return 'noon';
  if (h < 18) return 'afternoon';
  if (h < 23) return 'evening';
  return 'late_night';
}

function readHeartbeat(file) {
  try {
    if (!fs.existsSync(file)) return null;
    return JSON.parse(fs.readFileSync(file, 'utf8'));
  } catch {
    return null;
  }
}

function writeHeartbeat(file, nowMs) {
  try {
    fs.mkdirSync(path.dirname(file), { recursive: true });
    const tmp = file + '.tmp';
    fs.writeFileSync(tmp, JSON.stringify({ lastAliveMs: nowMs, updatedAt: new Date(nowMs).toISOString() }), 'utf8');
    fs.renameSync(tmp, file);
  } catch {}
}

export async function probe({ sensorsDir }) {
  const hbPath = path.join(sensorsDir, '.state', 'host_heartbeat.json');
  const prev = readHeartbeat(hbPath);
  if (!prev?.lastAliveMs) {
    return { available: true, liveSample: '首次运行：已就绪，将从本次心跳开始记录离线间隔（阈值 ≥ 6h）' };
  }
  const gapMin = Math.max(0, Math.round((Date.now() - Number(prev.lastAliveMs)) / 60_000));
  return {
    available: true,
    liveSample: `上次宿主心跳距今 ${gapMin} 分钟（触发阈值 ≥ ${GAP_THRESHOLD_SEC / 3600} 小时）`,
  };
}

export function start(ctx) {
  const hbPath = path.join(ctx.stateDir || path.join(ctx.sensorsDir, '.state'), 'host_heartbeat.json');
  const nowMs = Date.now();
  const prev = readHeartbeat(hbPath);

  let pendingRestartGapSec = 0;
  if (prev?.lastAliveMs) {
    const gapSec = Math.round((nowMs - Number(prev.lastAliveMs)) / 1000);
    if (gapSec >= GAP_THRESHOLD_SEC) {
      pendingRestartGapSec = gapSec;
    }
  }
  writeHeartbeat(hbPath, nowMs);

  let emitted = false;
  const tryEmit = () => {
    if (emitted || pendingRestartGapSec < GAP_THRESHOLD_SEC) return;
    const hours = (pendingRestartGapSec / 3600).toFixed(1);
    const ok = ctx.emit({
      triggerKind: 'sensor:host_overnight_restart',
      appName: 'agentsoul',
      appCategory: 'other',
      domain: 'life',
      signalTags: ['overnight_restart', 'host_restart', 'fresh_session'],
      rhythm: 'steady',
      dwellSec: Math.min(86400, pendingRestartGapSec),
      timeBucket: computeTimeBucket(new Date()),
      untrustedTitle: `AgentSoul host restarted after ${hours}h offline gap`,
    });
    if (ok) emitted = true;
  };

  const bootTimer = setTimeout(tryEmit, 3000);
  if (typeof bootTimer.unref === 'function') bootTimer.unref();

  return () => clearTimeout(bootTimer);
}

export async function poll(ctx) {
  const hbPath = path.join(ctx.stateDir || path.join(ctx.sensorsDir, '.state'), 'host_heartbeat.json');
  writeHeartbeat(hbPath, Date.now());
}
