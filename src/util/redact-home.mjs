// 不要 token 的只读口里，路径中的用户目录换成 ~（2026-12-02 复核补）
// Windows 上大小写与斜杠方向都不敏感。
import os from 'node:os';

export function redactHome(s, home = os.homedir()) {
  const text = String(s == null ? '' : s);
  if (!home) return text;
  const esc = (x) => x.replace(/[.*+?^${}()|[\]\\]/g, '\\$&');
  const variants = new Set([home, home.replace(/\\/g, '/'), home.replace(/\//g, '\\')]);
  let out = text;
  for (const v of variants) out = out.replace(new RegExp(esc(v), process.platform === 'win32' ? 'gi' : 'g'), '~');
  return out;
}
