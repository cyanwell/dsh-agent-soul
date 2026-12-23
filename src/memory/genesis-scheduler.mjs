import os from 'node:os';
import fs from 'node:fs';
import path from 'node:path';
import { Worker } from 'node:worker_threads';
import { execFile } from 'node:child_process';
import { promisify } from 'node:util';
import { createResearch } from './genesis-research.mjs';

const exec = promisify(execFile);
const presence = new Map();
export function notePresence(dir, { tray, onBattery }) {
  if (typeof tray !== 'boolean' || typeof onBattery !== 'boolean') return false;
  presence.set(dir, { tray, onBattery, at:Date.now() });
  return true;
}
function cpuSample() {
  const times = os.cpus().map(c => c.times);
  return { idle:times.reduce((n,t) => n+t.idle,0),
    total:times.reduce((n,t) => n+Object.values(t).reduce((a,b) => a+b,0),0) };
}
async function onAcPower() {
  if (process.platform !== 'win32') return false;
  const { stdout } = await exec('powershell.exe', ['-NoProfile','-NonInteractive','-Command',
    'Add-Type -AssemblyName System.Windows.Forms; [System.Windows.Forms.SystemInformation]::PowerStatus.PowerLineStatus.ToString()'],
    { windowsHide:true, timeout:5000 });
  return stdout.trim() === 'Online';
}

export async function executeUnit(research, task, busy) {
  let worker, tmp;
  let outcome = 'error';
  try {
    // Worker.terminate() can bypass the evaluator's own finally block.
    tmp = fs.mkdtempSync(path.join(os.tmpdir(),'genesis-unit-'));
    worker = new Worker(new URL('./genesis-trial.mjs', import.meta.url), {
      env:{ ...process.env, TEMP:tmp, TMP:tmp, TMPDIR:tmp },
      workerData:{ genesisTrial:task }, execArgv:[], resourceLimits:{ maxOldGenerationSizeMb:256 },
    });
    outcome = await new Promise(resolve => {
      const timer = setTimeout(() => resolve('error'), 12000);
      const watch = setInterval(() => {
        try {
          if (busy() || !research.current(task.id)) resolve('yield');
        } catch { resolve('yield'); }
      }, 150);
      worker.once('message', resolve);
      worker.once('error', () => resolve('error'));
      worker.once('exit', () => { clearInterval(watch); clearTimeout(timer); resolve('yield'); });
    });
  } finally {
    try {
      await worker?.terminate();
      research.finish(task.id, busy() ? 'yield' : outcome);
    } finally {
      if (tmp) await fs.promises.rm(tmp,{recursive:true,force:true,maxRetries:4});
    }
  }
}

export function startResearch(dir, { independent=false, busy=()=>false, liveSession } = {}) {
  const research = createResearch(dir);
  let prior = cpuSample(), stopped = false, running = false, lastBusy = Date.now();
  let lastMaintenance = 0;
  async function tick() {
    if (running || stopped) return;
    running = true;
    try {
      if (Date.now()-lastMaintenance > 60000) {
        research.maintain();
        lastMaintenance = Date.now();
      }
      const state = research.state();
      if (!state.enabled || (independent && state.mode !== 'independent')) {
        if (independent) stop();
        return;
      }
      const live = liveSession ? liveSession(state.sessionId) : true;
      if (live !== true) {
        if (live !== false) return;
        research.action({ action:'revoke', sessionId:state.sessionId, revision:state.revision });
        return;
      }
      if (state.paused || state.ready || !state.pending) return;
      const now = Date.now();
      const current = cpuSample();
      const idle = (current.idle-prior.idle)/Math.max(1,current.total-prior.total);
      prior = current;
      if (busy()) {
        lastBusy = now;
        if (!independent && research.state().mode === 'independent') research.foreground();
      }
      if (idle < 0.5 || os.freemem() < 1.5*1024**3 || now-lastBusy < 30000) return;
      const p = presence.get(dir);
      if (independent) {
        if (state.mode !== 'independent' || research.blocked() || !await onAcPower()) return;
      } else if (p?.onBattery) return;
      if (stopped || busy()) return;
      const task = research.claim(independent, mode => independent ||
        (p && Date.now()-p.at < 75000 && (mode === 'tray' || !p.tray)));
      if (!task) return;
      await executeUnit(research, task, () => {
        const newest = presence.get(dir);
        return stopped || busy() || (independent && research.blocked()) || (!independent &&
          (newest?.onBattery || (newest?.tray && task.mode === 'energy')));
      });
    } catch { /* unavailable database or power telemetry: defer to the next tick */ }
    finally { running = false; }
  }
  const timer = setInterval(tick, 10000);
  if (!independent) timer.unref();
  function stop() { stopped = true; clearInterval(timer); presence.delete(dir); }
  return stop;
}
