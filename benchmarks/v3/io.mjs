import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { createHash, randomUUID } from 'node:crypto';

export const root = path.dirname(fileURLToPath(import.meta.url));
export const here = name => path.join(root, name);
export const main = url => !!process.argv[1] && path.resolve(process.argv[1]) === fileURLToPath(url);
export const hash = value => createHash('sha256').update(value).digest('hex');
export const read = file => fs.readFileSync(file, 'utf8').replace(/^\uFEFF/, '');
export const pretty = value => JSON.stringify(value, null, 2) + '\n';
export const requireThat = (ok, message) => { if (!ok) throw new Error(message); };
export function atomic(file, text) {
  const tmp = file + '.' + randomUUID() + '.tmp';
  try {
    fs.writeFileSync(tmp, text, { flag: 'wx' });
    fs.renameSync(tmp, file);
  } finally { fs.rmSync(tmp, { force: true }); }
}
export function canonical(value) {
  if (Array.isArray(value)) return '[' + value.map(canonical).join(',') + ']';
  if (value && typeof value === 'object') {
    return '{' + Object.keys(value).sort().map(k => JSON.stringify(k) + ':' + canonical(value[k])).join(',') + '}';
  }
  return JSON.stringify(value);
}

// JSON.parse accepts repeated names, even escaped aliases, and can overflow to Infinity.
export function parse(text) {
  let obj;
  try { obj = JSON.parse(text); } catch { throw new Error('无效 JSON，请检查语法或非数值字面量'); }
  const sets = [];
  for (const match of text.matchAll(/"(?:\\.|[^"\\])*"\s*:?|[{}]/g)) {
    const token = match[0];
    if (token === '{') sets.push(new Set());
    else if (token === '}') sets.pop();
    else if (token.endsWith(':')) {
      const name = JSON.parse(token.slice(0, -1));
      requireThat(!sets.at(-1).has(name), '同一对象出现重复键');
      sets.at(-1).add(name);
    }
  }
  return obj;
}
export const json = file => parse(read(file));
export function cli(fn) {
  Promise.resolve().then(fn).catch(err => {
    console.error('FAIL  ' + err.message);
    process.exitCode = 1;
  });
}
