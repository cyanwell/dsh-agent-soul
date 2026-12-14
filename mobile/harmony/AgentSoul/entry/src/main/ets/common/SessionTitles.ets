// 会话的本地改名（同安卓 SessionPrefs：只存这台手机，不改引擎里的会话标题）。
// 存在 AppStorage 的一个 JSON 字符串里，由 pages/Index.ets 里的 PersistentStorage.persistProp 落盘。
import { SessionItem } from '../engine/EngineApi';

export const TITLES_KEY: string = 'sessionTitlesLocal';

function readAll(): Record<string, string> {
  const raw = AppStorage.get<string>(TITLES_KEY) ?? '{}';
  try {
    return JSON.parse(raw) as Record<string, string>;
  } catch (e) {
    const empty: Record<string, string> = {};
    return empty;
  }
}

function writeAll(m: Record<string, string>): void {
  AppStorage.setOrCreate<string>(TITLES_KEY, JSON.stringify(m));
}

/** 界面上显示的标题：改过名的用改的，否则用引擎里的标题，都没有就「会话 + id 尾巴」。 */
export function sessionTitle(s: SessionItem): string {
  const m = readAll();
  const local = m[s.id];
  if (local !== undefined && local.length > 0) {
    return local;
  }
  if (s.title !== undefined && s.title.length > 0) {
    return s.title;
  }
  return `会话 ${s.id.substring(Math.max(0, s.id.length - 10))}`;
}

/** 空串 = 恢复原标题。最多 40 字、去掉换行。 */
export function renameSession(id: string, raw: string): void {
  const t = raw.replace(/\n/g, ' ').trim().substring(0, 40);
  const old = readAll();
  const next: Record<string, string> = {};
  for (const k of Object.keys(old)) {
    if (k !== id) {
      next[k] = old[k];
    }
  }
  if (t.length > 0) {
    next[id] = t;
  }
  writeAll(next);
}

/** 会话被删掉时把本地记录一起清掉。 */
export function forgetSession(id: string): void {
  renameSession(id, '');
}
