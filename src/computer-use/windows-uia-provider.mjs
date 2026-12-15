import { spawn as nodeSpawn } from 'node:child_process';
import { fileURLToPath } from 'node:url';

const DEFAULT_SCRIPT_PATH = fileURLToPath(new URL('./windows-uia-provider.ps1', import.meta.url));

const VIRTUAL_KEYS = new Map([
  ['CTRL', 0x11], ['CONTROL', 0x11], ['ALT', 0x12], ['SHIFT', 0x10], ['WIN', 0x5b], ['META', 0x5b],
  ['ENTER', 0x0d], ['TAB', 0x09], ['ESC', 0x1b], ['ESCAPE', 0x1b], ['SPACE', 0x20], ['BACKSPACE', 0x08], ['DELETE', 0x2e],
  ['HOME', 0x24], ['END', 0x23], ['PAGEUP', 0x21], ['PAGEDOWN', 0x22], ['UP', 0x26], ['DOWN', 0x28], ['LEFT', 0x25], ['RIGHT', 0x27],
]);

function virtualKey(name) {
  const key = String(name).trim().toUpperCase();
  if (VIRTUAL_KEYS.has(key)) return VIRTUAL_KEYS.get(key);
  if (/^[A-Z0-9]$/u.test(key)) return key.charCodeAt(0);
  const functionKey = /^F([1-9]|1[0-2])$/u.exec(key);
  if (functionKey) return 0x70 + Number(functionKey[1]) - 1;
  throw new TypeError(`unsupported hotkey key: ${key}`);
}

function positiveHwnd(hwnd) {
  const value = String(hwnd ?? '').trim();
  if (!/^\d{1,20}$/u.test(value) || BigInt(value) <= 0n) throw new TypeError('hwnd must be a positive decimal window handle');
  return value;
}

function expectedWindowArgs(expectedWindow) {
  if (!expectedWindow) return {};
  const pid = Number(expectedWindow.pid);
  const processName = String(expectedWindow.processName ?? '').trim();
  if (!Number.isInteger(pid) || pid <= 0 || !processName) throw new TypeError('expectedWindow must include a positive pid and process name');
  return { expectedPid: pid, expectedProcessName: processName };
}

function assertSignal(signal) {
  if (signal?.aborted) throw signal.reason ?? Object.assign(new Error('operation aborted'), { name: 'AbortError' });
}

/** A down attempt always gets a matching up, including when the action rejects. */
export async function toggleMouse(button, dispatch, action = async () => undefined) {
  let failure;
  try {
    await dispatch(button, 'down');
    return await action();
  } catch (error) {
    failure = error;
    throw error;
  } finally {
    try {
      await dispatch(button, 'up');
    } catch (releaseError) {
      if (failure) throw new AggregateError([failure, releaseError], 'mouse action and release both failed');
      throw releaseError;
    }
  }
}

export class WindowsUIAProvider {
  #spawn;
  #platform;
  #executable;
  #timeoutMs;
  #scriptPath;
  #invokeImpl;
  #heldMouse = new Set();
  #heldKeys = new Set();
  #heldUnicode = new Set();
  #actionTail = Promise.resolve();

  constructor({ platform = process.platform, executable = 'powershell.exe', timeoutMs = 45_000, spawnImpl = nodeSpawn, invokeImpl, scriptPath = DEFAULT_SCRIPT_PATH } = {}) {
    this.#platform = platform;
    this.#executable = executable;
    this.#timeoutMs = Math.max(1000, Number(timeoutMs) || 45_000);
    this.#scriptPath = scriptPath;
    this.#spawn = spawnImpl;
    this.#invokeImpl = invokeImpl;
  }

  get name() { return 'windows-uia'; }

  async listWindows({ signal } = {}) {
    const result = await this.#invoke('listWindows', {}, signal);
    return Array.isArray(result.windows) ? result.windows : [];
  }

  async captureWindow(hwnd, { dryRun = false, signal, expectedWindow } = {}) {
    const id = positiveHwnd(hwnd);
    if (dryRun) return { ok: true, dryRun: true, operation: 'captureWindow', hwnd: id };
    return this.#invoke('captureWindow', { hwnd: id, ...expectedWindowArgs(expectedWindow) }, signal);
  }

  async inspectUiTree(hwnd, maxDepth = 5, { dryRun = false, maxElements = 400, signal, expectedWindow } = {}) {
    const id = positiveHwnd(hwnd);
    const depth = Math.max(0, Math.min(12, Math.trunc(Number(maxDepth) || 0)));
    if (dryRun) return { ok: true, dryRun: true, operation: 'inspectUiTree', hwnd: id, maxDepth: depth };
    return this.#invoke('inspectUiTree', { hwnd: id, maxDepth: depth, maxElements, ...expectedWindowArgs(expectedWindow) }, signal);
  }

  async focusWindow(hwnd, { dryRun = false, signal, expectedWindow } = {}) {
    const id = positiveHwnd(hwnd);
    if (dryRun) return { ok: true, dryRun: true, operation: 'focusWindow', hwnd: id };
    return this.#serialize(async () => {
      assertSignal(signal);
      return this.#invoke('focusWindow', { hwnd: id, ...expectedWindowArgs(expectedWindow) }, signal);
    });
  }

  async clickPoint(hwnd, x, y, { button = 'left', dryRun = false, signal, expectedWindow } = {}) {
    const id = positiveHwnd(hwnd);
    const point = validPoint(x, y);
    if (!['left', 'right', 'middle'].includes(button)) throw new TypeError('button must be left, right, or middle');
    if (dryRun) return { ok: true, dryRun: true, operation: 'clickPoint', hwnd: id, ...point, button };
    return this.#serialize(async () => {
      assertSignal(signal);
      const dispatch = async (_button, direction) => {
        if (direction === 'down') this.#heldMouse.add(button);
        const result = await this.#invoke('toggleMouse', { hwnd: id, button, direction, ...point, ...expectedWindowArgs(expectedWindow) }, direction === 'down' ? signal : undefined);
        if (direction === 'up') this.#heldMouse.delete(button);
        return result;
      };
      try {
        await this.#invoke('movePointer', { hwnd: id, ...point, ...expectedWindowArgs(expectedWindow) }, signal);
        return await toggleMouse(button, dispatch, async () => ({ ok: true, hwnd: id, ...point, button }));
      } finally {
        if (this.#heldMouse.has(button)) {
          await this.#releaseInputs().catch(() => {});
        }
      }
    });
  }

  async typeText(hwnd, text, { dryRun = false, signal, expectedWindow } = {}) {
    const id = positiveHwnd(hwnd);
    const value = String(text ?? '');
    if (value.length > 20_000) throw new RangeError('text exceeds the 20000 UTF-16 code unit limit');
    if (dryRun) return { ok: true, dryRun: true, operation: 'typeText', hwnd: id, characterCount: value.length };
    return this.#serialize(async () => {
      assertSignal(signal);
      for (let index = 0; index < value.length; index++) this.#heldUnicode.add(value.charCodeAt(index));
      try { return await this.#invoke('typeText', { hwnd: id, text: value, ...expectedWindowArgs(expectedWindow) }, signal); }
      finally {
        if (signal?.aborted) await this.#releaseInputs().catch(() => {});
        else this.#heldUnicode.clear();
      }
    });
  }

  async pressHotkey(hwnd, keys, { dryRun = false, signal, expectedWindow } = {}) {
    const id = positiveHwnd(hwnd);
    if (!Array.isArray(keys) || keys.length === 0 || keys.length > 8) throw new TypeError('keys must contain between one and eight key names');
    const names = keys.map((key) => String(key).trim().toUpperCase());
    const codes = names.map(virtualKey);
    if (dryRun) return { ok: true, dryRun: true, operation: 'pressHotkey', hwnd: id, keys: names };
    return this.#serialize(async () => {
      assertSignal(signal);
      for (const code of codes) this.#heldKeys.add(code);
      try { return await this.#invoke('pressHotkey', { hwnd: id, keys: codes, names, ...expectedWindowArgs(expectedWindow) }, signal); }
      finally {
        if (signal?.aborted) await this.#releaseInputs().catch(() => {});
        else this.#heldKeys.clear();
      }
    });
  }

  async scroll(hwnd, x, y, delta, { dryRun = false, signal, expectedWindow } = {}) {
    const id = positiveHwnd(hwnd);
    const point = validPoint(x, y);
    const amount = Math.trunc(Number(delta));
    if (!Number.isFinite(amount) || amount === 0 || Math.abs(amount) > 12_000) throw new RangeError('delta must be a non-zero wheel delta no greater than 12000');
    if (dryRun) return { ok: true, dryRun: true, operation: 'scroll', hwnd: id, ...point, delta: amount };
    return this.#serialize(async () => {
      assertSignal(signal);
      return this.#invoke('scroll', { hwnd: id, ...point, delta: amount, ...expectedWindowArgs(expectedWindow) }, signal);
    });
  }

  async releaseInputs() {
    return this.#releaseInputs();
  }

  async dispose() {
    await this.#releaseInputs();
  }

  async #releaseInputs() {
    const mouse = [...this.#heldMouse];
    const keys = [...this.#heldKeys];
    const unicode = [...this.#heldUnicode];
    if (mouse.length === 0 && keys.length === 0 && unicode.length === 0) return { ok: true, releasedMouse: [], releasedKeys: [], releasedUnicode: [] };
    const result = await this.#invoke('releaseInputs', { mouse, keys, unicode });
    this.#heldMouse.clear();
    this.#heldKeys.clear();
    this.#heldUnicode.clear();
    return result;
  }

  #serialize(action) {
    const run = this.#actionTail.then(action, action);
    this.#actionTail = run.catch(() => undefined);
    return run;
  }

  async #invoke(operation, args, signal) {
    assertSignal(signal);
    if (this.#invokeImpl) return this.#invokeImpl(operation, args, signal);
    if (this.#platform !== 'win32') {
      const error = new Error('Windows UI Automation provider is available only on Windows');
      error.code = 'CUA_WINDOWS_ONLY';
      throw error;
    }
    const timeoutController = new AbortController();
    const timeoutError = Object.assign(new Error('Windows UI Automation operation timed out'), { code: 'CUA_OPERATION_TIMEOUT' });
    const timer = setTimeout(() => timeoutController.abort(timeoutError), this.#timeoutMs);
    timer.unref?.();
    const processSignal = signal ? AbortSignal.any([signal, timeoutController.signal]) : timeoutController.signal;
    let child;
    try {
      child = this.#spawn(this.#executable, [
        '-NoLogo', '-NoProfile', '-NonInteractive', '-ExecutionPolicy', 'Bypass', '-File', this.#scriptPath,
      ], {
        windowsHide: true,
        shell: false,
        stdio: ['pipe', 'pipe', 'pipe'],
        env: process.env,
        signal: processSignal,
      });
    } catch (error) {
      clearTimeout(timer);
      throw error;
    }

    const stdout = [];
    const stderr = [];
    let stderrBytes = 0;
    let outputBytes = 0;
    child.stdin.on('error', () => {});
    child.stdin.end(JSON.stringify({ operation, ...args }));
    child.stdout.on('data', (chunk) => {
      outputBytes += chunk.length;
      if (outputBytes <= 32 * 1024 * 1024) stdout.push(chunk);
      else child.kill();
    });
    child.stderr.on('data', (chunk) => {
      if (stderrBytes < 32 * 1024) { stderr.push(chunk); stderrBytes += chunk.length; }
    });
    let spawnError;
    child.on('error', (error) => { spawnError = error; });
    const code = await new Promise((resolve) => child.once('close', resolve));
    clearTimeout(timer);
    if (timeoutController.signal.aborted) throw timeoutController.signal.reason ?? timeoutError;
    if (signal?.aborted) throw signal.reason ?? Object.assign(new Error('operation aborted'), { name: 'AbortError' });
    if (spawnError) throw spawnError;
    if (outputBytes > 32 * 1024 * 1024) throw Object.assign(new Error('provider output exceeded its safety limit'), { code: 'CUA_OUTPUT_LIMIT' });
    const output = Buffer.concat(stdout).toString('utf8').trim().split(/\r?\n/u).filter(Boolean).at(-1);
    let parsed;
    try { parsed = JSON.parse(output ?? ''); } catch {
      const diagnostic = Buffer.concat(stderr).toString('utf8')
        .replace(/[A-Z]:\\[^\r\n\s"']+/giu, '[PATH]')
        .trim().slice(-500);
      throw Object.assign(new Error(diagnostic
        ? `Windows UI Automation returned an invalid response: ${diagnostic}`
        : `Windows UI Automation returned an invalid response (stdoutBytes=${outputBytes}, stderrBytes=${Buffer.concat(stderr).length}, exitCode=${code})`), { code: 'CUA_INVALID_PROVIDER_RESPONSE' });
    }
    if (code !== 0 || parsed?.ok === false) {
      throw Object.assign(new Error(parsed?.error ?? 'Windows UI Automation operation failed'), { code: 'CUA_WINDOWS_OPERATION_FAILED' });
    }
    return parsed;
  }
}

function validPoint(x, y) {
  const pointX = Math.trunc(Number(x));
  const pointY = Math.trunc(Number(y));
  if (!Number.isFinite(pointX) || !Number.isFinite(pointY) || Math.abs(pointX) > 100_000 || Math.abs(pointY) > 100_000) {
    throw new RangeError('x and y must be finite desktop coordinates within 100000 pixels');
  }
  return { x: pointX, y: pointY };
}

export function createWindowsUIAProvider(options) {
  return new WindowsUIAProvider(options);
}

