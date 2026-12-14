#!/usr/bin/env node
// FFI 导出覆盖检查：列出 soul-ffi 经 UniFFI 导出的每个方法和顶层函数，标出安卓、iOS、鸿蒙三端 App 有没有调用。
//
// 用法（在 mobile/ 下）：
//   node tools/ffi-coverage.mjs                         # 打印 Markdown 报告
//   node tools/ffi-coverage.mjs --out <文件.md>          # 写到文件
//   node tools/ffi-coverage.mjs --map <映射.json>        # 给接口补界面编号和说明
//   node tools/ffi-coverage.mjs --json                  # 打印 JSON（含全部调用处）
//   node tools/ffi-coverage.mjs --sites                 # 打印每个接口在各端的全部调用处，方便抽查
//   node tools/ffi-coverage.mjs --root <mobile 目录>     # 查别的检出（默认是本脚本上一级）
//   node tools/ffi-coverage.mjs --rev <标签>             # 报告里写的快照号（默认读 git；导出的目录不是仓库时用）
//
// 映射文件格式：{ "SoulEngine.start_turn": { "g": "G06", "note": "…" }, "heartbeat": { … } }，
// 键可以写「对象.Rust 名」或只写 Rust 名。
//
// 不引依赖；只读源码，不跑构建。生成的绑定文件、测试、不引用绑定模块的文件都不计。

import fs from 'node:fs';
import path from 'node:path';
import { execFileSync } from 'node:child_process';
import { fileURLToPath } from 'node:url';

const HERE = path.dirname(fileURLToPath(import.meta.url));

// ---------- 参数 ----------
const argv = process.argv.slice(2);
const opt = { root: path.resolve(HERE, '..'), map: null, out: null, json: false, sites: false, rev: null };
for (let i = 0; i < argv.length; i++) {
  const a = argv[i];
  if (a === '--root') opt.root = path.resolve(argv[++i]);
  else if (a === '--rev') opt.rev = argv[++i];
  else if (a === '--map') opt.map = path.resolve(argv[++i]);
  else if (a === '--out') opt.out = path.resolve(argv[++i]);
  else if (a === '--json') opt.json = true;
  else if (a === '--sites') opt.sites = true;
  else if (a === '-h' || a === '--help') {
    console.log(fs.readFileSync(fileURLToPath(import.meta.url), 'utf8').split('\n').filter((l) => l.startsWith('//')).join('\n'));
    process.exit(0);
  } else {
    console.error(`不认识的参数：${a}（--help 看用法）`);
    process.exit(2);
  }
}

// ---------- 三端的扫描规则 ----------
// uses：这个文件算不算「用绑定的代码」。不引用绑定模块的文件（界面层自己的协议、Fake 引擎）不计，
// 免得界面层同名的包装方法被当成 FFI 调用。
const PLATFORMS = [
  {
    key: 'android',
    label: '安卓',
    lang: 'kotlin',
    dirs: ['android/app/src/main'],
    exts: ['.kt', '.java'],
    uses: (text) => /^\s*import\s+dev\.agentsoul\.mobile\.core(?:\.|\s|$)/m.test(text),
    adapter: false, // 安卓界面层直接调引擎，没有单独的适配层
    rule: '`android/app/src/main` 下 `import dev.agentsoul.mobile.core…` 的 .kt / .java',
  },
  {
    key: 'ios',
    label: 'iOS',
    lang: 'swift',
    dirs: ['ios/AgentSoul/AgentSoul', 'ios/SoulCore/Sources/SoulCore'],
    exts: ['.swift'],
    // SoulCore 包装层和生成的绑定同一个模块，不用 import。
    uses: (text, rel) => rel.startsWith('ios/SoulCore/Sources/') || /^\s*(?:@testable\s+)?import\s+SoulCore\b/m.test(text),
    adapter: true, // LiveEngine + SoulCore 包装层；界面走 EngineApi 协议
    adapterDirs: ['ios/AgentSoul/AgentSoul/Engine/', 'ios/SoulCore/'],
    rule: '`ios/AgentSoul/AgentSoul` 下 `import SoulCore` 的文件，加上 `ios/SoulCore/Sources/SoulCore` 包装层',
  },
  {
    key: 'harmony',
    label: '鸿蒙',
    lang: 'ets',
    dirs: ['harmony/AgentSoul'],
    exts: ['.ets', '.ts'],
    uses: (text) => /from\s+['"]@agentsoul\/soulcore['"]/.test(text),
    adapter: true, // LiveEngine；界面走 EngineApi 接口
    adapterDirs: ['harmony/AgentSoul/entry/src/main/ets/engine/'],
    rule: '`harmony/AgentSoul` 下 `from \'@agentsoul/soulcore\'` 的 .ets / .ts',
  },
];
const SKIP_DIRS = new Set([
  'build', '.gradle', '.kotlin', '.idea', '.hvigor', 'oh_modules', 'node_modules', '.build', 'DerivedData',
  'test', 'tests', 'androidTest', 'ohosTest', 'Tests', 'xcuserdata', 'generated',
]);
// 这些接收者上的同名调用不算（日志、标准库、系统 API）。
const IGNORE_RECEIVERS = new Set([
  'hilog', 'console', 'logger', 'Logger', 'log', 'Log', 'Timber', 'os_log', 'fs', 'fileIo', 'Math', 'JSON',
  'Object', 'Array', 'Promise', 'Date', 'String', 'Number', 'router', 'promptAction', 'Intent', 'Uri', 'Thread',
  'Dispatchers', 'FileManager', 'UserDefaults', 'NotificationCenter', 'URLSession', 'Task', 'DispatchQueue',
]);

// ---------- 小工具 ----------
const posix = (p) => p.split(path.sep).join('/');
const rel = (p) => posix(path.relative(opt.root, p));
const isIdent = (ch) => ch !== undefined && /[\w$]/.test(ch);
const lowerCamel = (s) => s.replace(/_+([a-z0-9])/g, (_, c) => c.toUpperCase());
const esc = (s) => s.replace(/[.*+?^${}()|[\]\\]/g, '\\$&');

function walk(dir, exts, out = []) {
  let entries;
  try {
    entries = fs.readdirSync(dir, { withFileTypes: true });
  } catch {
    return out;
  }
  for (const e of entries) {
    const full = path.join(dir, e.name);
    if (e.isSymbolicLink()) continue;
    if (e.isDirectory()) {
      if (!SKIP_DIRS.has(e.name) && !e.name.endsWith('Tests')) walk(full, exts, out);
    } else if (exts.includes(path.extname(e.name))) out.push(full);
  }
  return out.sort();
}

function lineIndex(text) {
  const starts = [0];
  for (let i = 0; i < text.length; i++) if (text[i] === '\n') starts.push(i + 1);
  return (pos) => {
    let lo = 0;
    let hi = starts.length - 1;
    while (lo < hi) {
      const mid = (lo + hi + 1) >> 1;
      if (starts[mid] <= pos) lo = mid;
      else hi = mid - 1;
    }
    return lo + 1;
  };
}

// 去掉注释（code），再把字符串内容也抹成空格（masked）。两者和原文等长，换行保留，位置能对上。
function mask(src, lang) {
  const n = src.length;
  const code = src.split('');
  const masked = src.split('');
  const blank = (arr, a, b) => {
    for (let k = a; k < b; k++) if (arr[k] !== '\n' && arr[k] !== '\r') arr[k] = ' ';
  };
  const nested = lang !== 'ets';
  let i = 0;
  while (i < n) {
    const c = src[i];
    const d = src[i + 1];
    if (c === '/' && d === '/') {
      let j = src.indexOf('\n', i);
      if (j < 0) j = n;
      blank(code, i, j);
      blank(masked, i, j);
      i = j;
      continue;
    }
    if (c === '/' && d === '*') {
      let depth = 1;
      let j = i + 2;
      while (j < n && depth > 0) {
        if (nested && src[j] === '/' && src[j + 1] === '*') {
          depth++;
          j += 2;
        } else if (src[j] === '*' && src[j + 1] === '/') {
          depth--;
          j += 2;
        } else j++;
      }
      blank(code, i, j);
      blank(masked, i, j);
      i = j;
      continue;
    }
    const end = stringEnd(src, i, lang);
    if (end > i) {
      blank(masked, i + 1, end - 1);
      i = end;
      continue;
    }
    i++;
  }
  return { code: code.join(''), masked: masked.join('') };
}

function scanQuoted(src, i, q) {
  // 从 i（开引号之后）找到没被转义的 q，返回 q 之后的位置。
  let j = i;
  while (j < src.length) {
    if (src[j] === '\\') {
      j += 2;
      continue;
    }
    if (src.startsWith(q, j)) return j + q.length;
    j++;
  }
  return src.length;
}

function charLiteralEnd(src, i) {
  // Rust / Kotlin 的字符字面量；Rust 的生命周期 'a 不算。
  if (src[i + 1] === '\\') {
    const j = src.indexOf("'", i + 2);
    return j < 0 ? i : j + 1;
  }
  if (src[i + 2] === "'") return i + 3;
  const cp = src.codePointAt(i + 1);
  if (cp !== undefined && cp > 0xffff && src[i + 3] === "'") return i + 4;
  return i;
}

function stringEnd(src, i, lang) {
  const c = src[i];
  if (lang === 'rust') {
    if ((c === 'r' || (c === 'b' && src[i + 1] === 'r')) && !isIdent(src[i - 1])) {
      let j = i + (c === 'b' ? 2 : 1);
      let hashes = 0;
      while (src[j] === '#') {
        hashes++;
        j++;
      }
      if (src[j] === '"') {
        const close = '"' + '#'.repeat(hashes);
        const k = src.indexOf(close, j + 1);
        return k < 0 ? src.length : k + close.length;
      }
      return i;
    }
    if (c === '"') return scanQuoted(src, i + 1, '"');
    if (c === "'") return charLiteralEnd(src, i);
    return i;
  }
  if (lang === 'kotlin') {
    if (src.startsWith('"""', i)) {
      const k = src.indexOf('"""', i + 3);
      return k < 0 ? src.length : k + 3;
    }
    if (c === '"') return scanQuoted(src, i + 1, '"');
    if (c === "'") return charLiteralEnd(src, i);
    return i;
  }
  if (lang === 'swift') {
    if (c === '#' && src[i + 1] === '"') {
      const k = src.indexOf('"#', i + 2);
      return k < 0 ? src.length : k + 2;
    }
    if (src.startsWith('"""', i)) {
      const k = src.indexOf('"""', i + 3);
      return k < 0 ? src.length : k + 3;
    }
    if (c === '"') return scanQuoted(src, i + 1, '"');
    return i;
  }
  // ets / ts
  if (c === '"' || c === "'" || c === '`') return scanQuoted(src, i + 1, c);
  return i;
}

function matchClose(masked, open, oc = '{', cc = '}') {
  let depth = 0;
  for (let i = open; i < masked.length; i++) {
    if (masked[i] === oc) depth++;
    else if (masked[i] === cc) {
      depth--;
      if (depth === 0) return i;
    }
  }
  return masked.length;
}

function skipWsAndAttrs(masked, p) {
  for (;;) {
    while (p < masked.length && /\s/.test(masked[p])) p++;
    if (masked[p] === '#' && masked[p + 1] === '[') {
      p = matchClose(masked, p + 1, '[', ']') + 1;
      continue;
    }
    return p;
  }
}

// ---------- 读 soul-ffi 的导出 ----------
function fnsInBody(code, masked, start, end) {
  const out = [];
  let depth = 0;
  let segStart = start;
  for (let i = start; i < end; i++) {
    const ch = masked[i];
    if (ch === '{') {
      depth++;
      continue;
    }
    if (ch === '}') {
      depth--;
      if (depth === 0) segStart = i + 1;
      continue;
    }
    if (depth !== 0) continue;
    if (ch === ';') {
      segStart = i + 1;
      continue;
    }
    if (masked.startsWith('fn', i) && !isIdent(masked[i - 1]) && /\s/.test(masked[i + 2] || '')) {
      const m = /^fn\s+(\w+)/.exec(masked.slice(i, i + 200));
      if (m) out.push({ name: m[1], head: code.slice(segStart, i), pos: i });
    }
  }
  return out;
}

function parseExports(root) {
  const dir = path.join(root, 'crates', 'soul-ffi', 'src');
  if (!fs.existsSync(dir)) throw new Error(`找不到 ${rel(dir)}，--root 要指向 mobile 目录`);
  const items = [];
  const warnings = [];
  for (const file of walk(dir, ['.rs'])) {
    const src = fs.readFileSync(file, 'utf8');
    const { code, masked } = mask(src, 'rust');
    const lineOf = lineIndex(src);
    const re = /#\s*\[\s*uniffi\s*::\s*export\b/g;
    let m;
    while ((m = re.exec(masked))) {
      const attrEnd = matchClose(masked, masked.indexOf('[', m.index), '[', ']') + 1;
      const attr = code.slice(m.index, attrEnd);
      const p = skipWsAndAttrs(masked, attrEnd);
      const rest = masked.slice(p, p + 400);
      const where = `${rel(file)}:${lineOf(p)}`;
      let mm;
      if ((mm = /^(?:pub(?:\s*\([^)]*\))?\s+)?(?:unsafe\s+)?impl\b\s*(?:<[^{]*?>\s*)?([\w:]+)(?:\s*<[^{]*?>)?(?:\s+for\s+([\w:]+))?/.exec(rest))) {
        const object = (mm[2] || mm[1]).split('::').pop();
        const open = masked.indexOf('{', p);
        const close = matchClose(masked, open);
        for (const f of fnsInBody(code, masked, open + 1, close)) {
          const mods = f.head.slice(f.head.lastIndexOf(']') + 1);
          const ctor = /#\s*\[\s*uniffi\s*::\s*constructor\b/.test(f.head);
          // `name = "…"` 改的是对外的（Rust 风格）名字，绑定里照样再转驼峰
          const rename = /#\s*\[\s*uniffi\s*::\s*(?:method|constructor)\s*\([^\]]*?\bname\s*=\s*"([^"]+)"/.exec(f.head);
          const name = rename ? rename[1] : f.name;
          items.push({
            kind: ctor ? 'constructor' : 'method',
            object,
            name,
            rustFn: f.name,
            foreign: lowerCamel(name),
            async: /\basync\b/.test(mods),
            pub: /\bpub\b/.test(mods),
            file: rel(file),
            line: lineOf(f.pos),
          });
        }
      } else if ((mm = /^(?:pub(?:\s*\([^)]*\))?\s+)?(async\s+)?(?:unsafe\s+)?fn\s+(\w+)/.exec(rest))) {
        const rename = /\bname\s*=\s*"([^"]+)"/.exec(attr);
        const name = rename ? rename[1] : mm[2];
        items.push({
          kind: 'function',
          object: '',
          name,
          rustFn: mm[2],
          foreign: lowerCamel(name),
          async: !!mm[1],
          pub: true,
          file: rel(file),
          line: lineOf(p),
        });
      } else if ((mm = /^(?:pub(?:\s*\([^)]*\))?\s+)?(?:unsafe\s+)?trait\s+(\w+)/.exec(rest))) {
        const open = masked.indexOf('{', p);
        const close = matchClose(masked, open);
        for (const f of fnsInBody(code, masked, open + 1, close)) {
          items.push({
            kind: 'callback',
            object: mm[1],
            name: f.name,
            foreign: lowerCamel(f.name),
            async: /\basync\b/.test(f.head),
            pub: true,
            file: rel(file),
            line: lineOf(f.pos),
          });
        }
      } else {
        warnings.push(`${where}：#[uniffi::export] 后面的条目不认识，已跳过`);
      }
    }
  }
  for (const it of items) if (it.kind === 'method' && !it.pub) warnings.push(`${it.file}:${it.line}：${it.object}.${it.name} 不是 pub，但在导出块里`);
  return { items, warnings };
}

// ---------- 扫三端 ----------
// 点号前面跟这些词时是 Swift / Kotlin 的隐式成员（`case .state(`、`return .heartbeat(`），不是对象上的调用。
const IMPLICIT_BEFORE = new Set(['case', 'return', 'try', 'await', 'in', 'else', 'throw', 'yield', 'is', 'as', 'if', 'guard', 'where', 'when']);

// 返回点号前的接收者：标识符、'<表达式>'，或 null（没有接收者，即隐式成员）。
function receiverBefore(code, dot) {
  let j = dot - 1;
  while (j >= 0 && (code[j] === '?' || code[j] === '!')) j--;
  while (j >= 0 && /\s/.test(code[j])) j--; // 跨行的链式调用
  if (code[j] === ')' || code[j] === ']' || code[j] === '>') return '<表达式>';
  if (!isIdent(code[j])) return null;
  let k = j;
  while (k >= 0 && isIdent(code[k])) k--;
  const id = code.slice(k + 1, j + 1);
  return IMPLICIT_BEFORE.has(id) ? null : id;
}

// 在同一文件里猜接收者的类型：`x: Type`、`x = Type(`、`x = new Type(`、`x = Type.open(`。只认 FFI 对象名。
function receiverTypes(code, recv, objects) {
  const found = new Set();
  if (!recv || recv === '<表达式>') return found;
  const r = esc(recv);
  const res = [
    new RegExp(`(?<![\\w$.])${r}\\s*:\\s*(?:[\\w]+\\.)*(\\w+)`, 'g'),
    new RegExp(`(?<![\\w$.])${r}\\s*=\\s*(?:new\\s+)?(?:try\\s+)?(?:await\\s+)?(\\w+)\\s*[.(]`, 'g'),
  ];
  for (const re of res) {
    let m;
    while ((m = re.exec(code))) if (objects.has(m[1])) found.add(m[1]);
  }
  return found;
}

// 一个文件里的函数 / 方法定义：[{ name, pos, cls, top }]，按位置排。用来找「FFI 调用在哪个适配层方法里」、再往上追谁调了它。
// cls 是所在的类型名（构造器要靠它找 `new 类名(`），top 表示顶层函数（别的文件可以不带接收者直接调）。
const KEYWORDS = new Set(['if', 'for', 'while', 'switch', 'catch', 'return', 'function', 'await', 'new', 'typeof', 'super', 'this', 'else', 'do', 'try']);
function definitions(masked, lang) {
  const types = [];
  const tre = lang === 'ets' ? /\b(?:class|struct)\s+(\w+)/g : /\b(?:class|struct|actor|extension|object|enum)\s+(\w+)/g;
  let m;
  while ((m = tre.exec(masked))) {
    const open = masked.indexOf('{', m.index);
    if (open < 0) continue;
    // 类型头里出现 `;` 或 `=` 说明没有类体（Kotlin 的 `class A(...)` 之类），跳过
    if (/[;=]/.test(masked.slice(m.index, open))) continue;
    types.push({ name: m[1], start: open, end: matchClose(masked, open) });
  }
  const clsAt = (pos) => {
    let best = null;
    for (const t of types) if (t.start < pos && pos < t.end && (!best || t.start > best.start)) best = t;
    return best ? best.name : null;
  };
  const defs = [];
  const push = (name, pos) => {
    const cls = clsAt(pos);
    defs.push({ name, pos, cls, top: cls === null });
  };
  if (lang === 'swift') {
    const re = /\bfunc\s+(\w+)|\b(init|deinit)\b\s*[?!]?\s*[(<{]/g;
    while ((m = re.exec(masked))) push(m[1] || m[2], m.index);
  } else if (lang === 'kotlin') {
    const re = /\bfun\s+(?:<[^>]*>\s*)?(?:[\w.]+\.)?(\w+)\s*\(/g;
    while ((m = re.exec(masked))) push(m[1], m.index);
  } else {
    const re = /^[ \t]*(?:(?:public|private|protected|static|async|override|export|default|function|get|set)\s+)*(\w+)\s*(?:<[^>()]*>)?\s*\(/gm;
    while ((m = re.exec(masked))) {
      if (KEYWORDS.has(m[1])) continue;
      const open = masked.indexOf('(', m.index + m[0].length - 1);
      const close = matchClose(masked, open, '(', ')');
      // 定义：参数表后面跟可选的返回类型，再跟 `{`；语句调用后面是 `;`。
      if (/^\s*(?::\s*[^;{}]+?)?\s*\{/.test(masked.slice(close + 1, close + 300))) push(m[1], masked.indexOf(m[1], m.index));
    }
  }
  return defs.sort((a, b) => a.pos - b.pos);
}
const enclosing = (defs, pos) => {
  let found = null;
  for (const d of defs) {
    if (d.pos < pos) found = d;
    else break;
  }
  return found;
};
const CTOR_NAMES = new Set(['init', 'constructor']);
// 框架回调：由系统调，算用到。
const LIFECYCLE_NAMES = new Set(['aboutToAppear', 'aboutToDisappear', 'onCreate', 'onDestroy', 'onWindowStageCreate', 'onForeground', 'onBackground', 'onPageShow', 'build', 'body']);

function scanPlatform(pl, items, busDecl) {
  const files = [];
  for (const d of pl.dirs) walk(path.join(opt.root, d), pl.exts, files);
  const used = [];
  const all = []; // 所有非生成、非 Fake、非预览的源文件，用来追适配层方法有没有人用
  for (const f of files) {
    const text = fs.readFileSync(f, 'utf8');
    const head = text.slice(0, 2000);
    if (/autogenerated|auto-generated|generated by/i.test(head) && /uniffi/i.test(head)) continue;
    const r = rel(f);
    const { code, masked } = mask(text, pl.lang);
    const entry = { rel: r, code, masked, lineOf: lineIndex(text), defs: null };
    if (!/^(Fake|Previews?\b)/.test(path.basename(f))) all.push(entry);
    if (pl.uses(text, r)) used.push(entry);
  }
  const defsOf = (u) => (u.defs ??= definitions(u.masked, pl.lang));
  const isAdapter = (r) => (pl.adapterDirs || []).some((d) => r.startsWith(d));
  const objects = new Set(items.filter((it) => it.object).map((it) => it.object));

  // 谁调了定义 d（在文件 u 里）：返回 [{ o, pos }]。
  function callers(u, d) {
    const out = [];
    const notDef = (o, pos) => {
      if (defsOf(o).some((x) => x.pos === pos)) return false;
      return !/(?:func|fun|function|class|struct|actor|extension|object|enum|interface)\s+$/.test(o.code.slice(Math.max(0, pos - 12), pos));
    };
    if (CTOR_NAMES.has(d.name)) {
      if (!d.cls) return out;
      const re = new RegExp(pl.lang === 'ets' ? `\\bnew\\s+${esc(d.cls)}\\s*\\(` : `(?<![\\w$.])${esc(d.cls)}\\s*\\(`, 'g');
      for (const o of all) {
        re.lastIndex = 0;
        let m;
        while ((m = re.exec(o.code))) if (notDef(o, m.index)) out.push({ o, pos: m.index });
      }
      return out;
    }
    const dotted = new RegExp(`(?:\\.|::)${esc(d.name)}\\s*\\(`, 'g');
    const bare = new RegExp(`(?<![\\w$.])${esc(d.name)}\\s*\\(`, 'g');
    for (const o of all) {
      dotted.lastIndex = 0;
      let m;
      while ((m = dotted.exec(o.code))) {
        const recv = receiverBefore(o.code, m.index);
        if (recv === null || IGNORE_RECEIVERS.has(recv)) continue;
        // 包装方法常和 FFI 方法同名：接收者看得出是 FFI 对象（`this.engine.status(`）的是 FFI 调用，不是在调包装方法。
        if (receiverTypes(o.code, recv, objects).size > 0) continue;
        out.push({ o, pos: m.index });
      }
      // 不带接收者的调用：同文件里的方法互调，或者别的文件调顶层函数。
      if (o === u || d.top) {
        bare.lastIndex = 0;
        while ((m = bare.exec(o.code))) if (notDef(o, m.index)) out.push({ o, pos: m.index });
      }
    }
    return out;
  }

  // 从适配层定义 d 往上追，直到碰到适配层以外的调用者（界面、EntryAbility 等）；最多 8 层。
  const reachCache = new Map();
  function reach(u, d, depth = 0, seen = new Set()) {
    const ck = `${u.rel}#${d.pos}`;
    if (reachCache.has(ck)) return reachCache.get(ck);
    if (LIFECYCLE_NAMES.has(d.name)) return { file: u.rel, line: u.lineOf(d.pos), via: d.name };
    if (depth > 8 || seen.has(ck)) return null;
    seen.add(ck);
    let hit = null;
    const cs = callers(u, d);
    for (const c of cs) {
      if (!isAdapter(c.o.rel)) {
        hit = { file: c.o.rel, line: c.o.lineOf(c.pos), via: d.name };
        break;
      }
    }
    if (!hit) {
      for (const c of cs) {
        const d2 = enclosing(defsOf(c.o), c.pos);
        if (!d2 || (c.o === u && d2.pos === d.pos)) continue;
        hit = reach(c.o, d2, depth + 1, seen);
        if (hit) break;
      }
    }
    if (depth === 0 || hit) reachCache.set(ck, hit);
    return hit;
  }
  const callable = items.filter((it) => it.kind !== 'callback');
  const sites = new Map(callable.map((it) => [key(it), []]));
  // 同名方法（不同对象）只编一次正则。
  const byForeign = new Map();
  for (const it of callable) {
    let re;
    if (it.kind === 'constructor' && it.name === 'new') re = new RegExp(`(?<![\\w$.])${esc(it.object)}\\s*\\(`, 'g');
    else if (it.kind === 'constructor') re = new RegExp(`(?<![\\w$])${esc(it.object)}(?:\\.Companion)?\\.\`?${esc(it.foreign)}\`?\\s*\\(`, 'g');
    else if (it.kind === 'function') re = new RegExp(`(?<![\\w$.]|\\bfun\\s|\\bfunc\\s|\\bfunction\\s)${esc(it.foreign)}\\s*\\(`, 'g');
    else re = new RegExp(`(?:\\.\`?${esc(it.foreign)}\`?\\s*\\(|::${esc(it.foreign)}(?![\\w$]))`, 'g');
    const k = `${it.kind === 'method' ? 'm' : key(it)}:${it.foreign}`;
    if (!byForeign.has(k)) byForeign.set(k, { re, items: [] });
    byForeign.get(k).items.push(it);
  }
  for (const { re, items: group } of byForeign.values()) {
    for (const u of used) {
      re.lastIndex = 0;
      let m;
      while ((m = re.exec(u.code))) {
        let recv = '';
        let types = new Set();
        if (m[0].startsWith('.') && group[0].kind === 'method') {
          recv = receiverBefore(u.code, m.index);
          if (recv === null || IGNORE_RECEIVERS.has(recv)) continue;
          types = receiverTypes(u.code, recv, objects);
        }
        let wrapper = null;
        let upper = null;
        if (pl.adapter) {
          const d = enclosing(defsOf(u), m.index);
          wrapper = d ? d.name : null;
          if (!isAdapter(u.rel)) upper = { file: u.rel, line: u.lineOf(m.index), via: '直接' };
          else upper = d ? reach(u, d) : null;
        }
        for (const it of group) {
          // 能看出接收者是别的 FFI 对象时，不算到这个对象上（同名方法，如两个队列的 nextBatch）。
          if (types.size > 0 && !types.has(it.object)) continue;
          sites.get(key(it)).push({ file: u.rel, line: u.lineOf(m.index), recv, type: [...types].join('/'), wrapper, upper });
        }
      }
    }
  }
  // 回调接口：端上有没有实现。
  const impls = new Map();
  const traits = [...new Set(items.filter((it) => it.kind === 'callback').map((it) => it.object))];
  for (const t of traits) {
    impls.set(t, []);
    for (const u of used) {
      const hdr = pl.lang === 'ets'
        ? new RegExp(`\\bclass\\s+\\w+[^{]*?\\bimplements\\s+(?:[\\w.<>]+\\s*,\\s*)*${esc(t)}\\b`, 'g')
        : pl.lang === 'swift'
          ? new RegExp(`\\b(?:class|struct|actor|extension|enum)\\s+[\\w.]+[^{=]*?:\\s*(?:[\\w.<>@]+\\s*,\\s*)*${esc(t)}\\b`, 'g')
          : new RegExp(`(?:\\bobject\\s*:|\\)\\s*:|\\bclass\\s+\\w+\\s*:)\\s*(?:[\\w.<>()]+\\s*,\\s*)*${esc(t)}\\b`, 'g');
      let m;
      while ((m = hdr.exec(u.code))) impls.get(t).push({ file: u.rel, line: u.lineOf(m.index) });
    }
  }
  // 经事件总线：适配层把 FFI 的结果发到 App 自己的总线上，界面读总线的字段（映射文件 `_bus` 声明「字段 → FFI 方法」）。
  // 只在适配层以外、非 Fake / 预览的文件里找；iOS 认 `.字段` 和 `字段(`，鸿蒙认整词（AppStorage 键多半写成字符串字面量）。
  const busUses = new Map();
  const busMap = (busDecl || {})[pl.key] || {};
  for (const [field, methods] of Object.entries(busMap)) {
    const re = pl.lang === 'swift' ? new RegExp(`(?:\\.${esc(field)}\\b|(?<![\\w$.])${esc(field)}\\s*\\()`, 'g') : new RegExp(`(?<![\\w$])${esc(field)}(?![\\w$])`, 'g');
    for (const o of all) {
      if (isAdapter(o.rel)) continue;
      re.lastIndex = 0;
      const m = re.exec(o.code);
      if (!m) continue;
      for (const name of [].concat(methods)) {
        if (!busUses.has(name)) busUses.set(name, []);
        busUses.get(name).push({ file: o.rel, line: o.lineOf(m.index), field });
      }
    }
  }
  return { files: used.map((u) => u.rel), sites, impls, busUses };
}

// 某端对某接口的状态：'ui'（界面或服务层直接用到了）、'bus'（适配层调了，界面经事件总线读它的结果）、
// 'adapter'（只在适配层里调，界面没用）、'none'。
function stateOf(pl, sites, bus = []) {
  if (sites.length === 0) return 'none';
  if (!pl.adapter) return 'ui';
  if (sites.some((s) => s.upper)) return 'ui';
  return bus.length > 0 ? 'bus' : 'adapter';
}
const isUsed = (s) => s === 'ui' || s === 'bus';

const key = (it) => (it.object ? `${it.object}.${it.name}` : it.name);

// ---------- 版本信息 ----------
function gitInfo(root) {
  if (opt.rev) return { rev: opt.rev, dirty: false };
  try {
    const rev = execFileSync('git', ['-C', root, 'log', '-1', '--format=%h'], { encoding: 'utf8', stdio: ['ignore', 'pipe', 'ignore'] }).trim();
    const dirty = execFileSync('git', ['-C', root, 'status', '--porcelain', '--', '.'], { encoding: 'utf8', stdio: ['ignore', 'pipe', 'ignore'] }).trim();
    return { rev, dirty: dirty.length > 0 };
  } catch {
    return { rev: '未知', dirty: false };
  }
}

function localDate() {
  const d = new Date();
  const p = (n) => String(n).padStart(2, '0');
  return `${d.getFullYear()}-${p(d.getMonth() + 1)}-${p(d.getDate())}`;
}

function ffiVersion(root) {
  try {
    const lib = fs.readFileSync(path.join(root, 'crates', 'soul-ffi', 'src', 'lib.rs'), 'utf8');
    const m = /FFI_API_VERSION\s*:\s*u32\s*=\s*(\d+)/.exec(lib);
    return m ? Number(m[1]) : null;
  } catch {
    return null;
  }
}

// ---------- 主流程 ----------
const { items, warnings } = parseExports(opt.root);
const mapping = opt.map ? JSON.parse(fs.readFileSync(opt.map, 'utf8').replace(/^\uFEFF/, '')) : {};
const mapOf = (it) => mapping[key(it)] || mapping[it.name] || {};
const scans = Object.fromEntries(PLATFORMS.map((pl) => [pl.key, scanPlatform(pl, items, mapping._bus)]));
const git = gitInfo(opt.root);
const ver = ffiVersion(opt.root);

const callable = items.filter((it) => it.kind !== 'callback');
const callbacks = items.filter((it) => it.kind === 'callback');
const PL = Object.fromEntries(PLATFORMS.map((pl) => [pl.key, pl]));
const sitesOf = (it, p) => scans[p].sites.get(key(it));
const busOf = (it, p) => (it.object === 'SoulEngine' && scans[p].busUses.get(it.name)) || [];
const st = (it, p) => stateOf(PL[p], sitesOf(it, p), busOf(it, p));
const short = (s) => `${path.posix.basename(s.file)}:${s.line}`;

if (opt.json) {
  const out = {
    rev: git.rev,
    dirty: git.dirty,
    ffiApiVersion: ver,
    warnings,
    platforms: Object.fromEntries(PLATFORMS.map((pl) => [pl.key, { files: scans[pl.key].files, adapter: pl.adapter }])),
    exports: callable.map((it) => ({
      ...it,
      ...mapOf(it),
      state: Object.fromEntries(PLATFORMS.map((pl) => [pl.key, st(it, pl.key)])),
      calls: Object.fromEntries(PLATFORMS.map((pl) => [pl.key, sitesOf(it, pl.key)])),
      bus: Object.fromEntries(PLATFORMS.map((pl) => [pl.key, busOf(it, pl.key)])),
    })),
    callbacks: callbacks.map((it) => ({
      ...it,
      impls: Object.fromEntries(PLATFORMS.map((pl) => [pl.key, scans[pl.key].impls.get(it.object)])),
    })),
  };
  console.log(JSON.stringify(out, null, 2));
  process.exit(0);
}

if (opt.sites) {
  for (const it of callable) {
    console.log(`${key(it)}  (${it.foreign})  ${it.file}:${it.line}`);
    for (const pl of PLATFORMS) {
      for (const s of sitesOf(it, pl.key)) {
        let extra = s.recv ? `  接收者 ${s.recv}` : '';
        if (s.type) extra += `（${s.type}）`;
        if (pl.adapter) extra += s.upper ? `  在 ${s.wrapper ?? '顶层'} 里 → ${s.upper.line ? short(s.upper) : s.upper.via}` : `  在 ${s.wrapper ?? '顶层'} 里，没人用`;
        console.log(`  ${pl.label}  ${s.file}:${s.line}${extra}`);
      }
      for (const b of busOf(it, pl.key)) console.log(`  ${pl.label}  经总线 ${b.field}：${b.file}:${b.line}`);
    }
  }
  for (const w of warnings) console.log(`警告：${w}`);
  process.exit(0);
}

// ---------- Markdown ----------
const cell = (it, p) => {
  const s = sitesOf(it, p);
  const state = st(it, p);
  if (state === 'none') return '—';
  const n = s.length > 1 ? ` 等 ${s.length} 处` : '';
  if (state === 'adapter') return `仅适配层 ${short(s[0])}${n}`;
  if (state === 'bus') {
    const b = busOf(it, p)[0];
    return `经总线 ${short(s[0])} ⇢ ${short(b)}（${b.field}）${n}`;
  }
  if (!PL[p].adapter) return `✓ ${short(s[0])}${n}`;
  const first = s.find((x) => x.upper);
  const up = first.upper.line ? ` → ${short(first.upper)}` : '';
  return `✓ ${short(first)}${up}${n}`;
};
const brief = (it, p) => ({ ui: '有', bus: '经总线', adapter: '仅适配层', none: '—' })[st(it, p)];
const label = (it) => {
  const base = it.kind === 'function' ? `\`${it.name}\`（顶层）` : `\`${it.object}.${it.name}\`${it.kind === 'constructor' ? '（构造）' : ''}`;
  return it.rustFn && it.rustFn !== it.name ? `${base}（Rust 函数 \`${it.rustFn}\`）` : base;
};
const gcol = (it) => mapOf(it).g || '';
const note = (it) => (mapOf(it).note || '').replace(/\|/g, '\\|');
const gsort = (a, b) => {
  const ga = gcol(a) || '~';
  const gb = gcol(b) || '~';
  return ga === gb ? key(a).localeCompare(key(b)) : ga.localeCompare(gb, 'en', { numeric: true });
};
const defAt = (it) => `\`${it.file.replace(/^crates\/soul-ffi\/src\//, '')}:${it.line}\``;

const all3 = PLATFORMS.map((pl) => pl.key);
const countState = (p, s) => callable.filter((it) => st(it, p) === s).length;
const objs = [...new Set(callable.map((it) => it.object))];
const byObj = objs.map((o) => `${o ? `\`${o}\`` : '顶层函数'} ${callable.filter((it) => it.object === o).length} 个`).join('、');
const used = (it, p) => isUsed(st(it, p));
const gaps = callable.filter((it) => used(it, 'android') && (!used(it, 'ios') || !used(it, 'harmony'))).sort(gsort);
const gapBoth = gaps.filter((it) => !used(it, 'ios') && !used(it, 'harmony'));
const gapIos = gaps.filter((it) => !used(it, 'ios') && used(it, 'harmony'));
const gapHm = gaps.filter((it) => used(it, 'ios') && !used(it, 'harmony'));
const gapAdapterHm = gaps.filter((it) => st(it, 'harmony') === 'adapter').length;
const gapAdapterIos = gaps.filter((it) => st(it, 'ios') === 'adapter').length;
const none = callable.filter((it) => all3.every((p) => st(it, p) === 'none')).sort(gsort);
const notAndroid = callable.filter((it) => st(it, 'android') === 'none' && (st(it, 'ios') !== 'none' || st(it, 'harmony') !== 'none'));
const allThree = callable.filter((it) => all3.every((p) => used(it, p)));

const L = [];
L.push('# FFI 导出覆盖：三端 App 调了哪些引擎接口');
L.push('');
L.push('> 由 `mobile/tools/ffi-coverage.mjs` 生成，正文不要手改；界面编号和说明在映射文件里改，改完重跑。');
L.push(`> 快照：\`${git.rev}\`${git.dirty ? '（工作区有未提交改动）' : ''}，FFI 接口版本 ${ver ?? '未知'}。生成日期 ${localDate()}。`);
L.push('');
L.push('## 0. 结论');
L.push('');
L.push(`- 可调用的导出共 ${callable.length} 个：${byObj}。另有 ${new Set(callbacks.map((c) => c.object)).size} 个回调接口由端上实现，见 §5。`);
for (const pl of PLATFORMS) {
  const ui = countState(pl.key, 'ui');
  const bus = countState(pl.key, 'bus');
  const ad = countState(pl.key, 'adapter');
  L.push(`- ${pl.label}：用到 ${ui + bus} 个${bus > 0 ? `（其中 ${bus} 个经事件总线）` : ''}${ad > 0 ? `，另有 ${ad} 个只在适配层里接了、界面和服务层还没用` : ''}，没调 ${countState(pl.key, 'none')} 个。`);
}
L.push(`- 三端都用到的 ${allThree.length} 个。`);
L.push(`- 安卓用到、iOS 或鸿蒙没用上的 ${gaps.length} 个（§2）：两端都没用上 ${gapBoth.length} 个，只缺 iOS ${gapIos.length} 个，只缺鸿蒙 ${gapHm.length} 个。${gapAdapterHm || gapAdapterIos ? `其中已在适配层接好、只等界面的：鸿蒙 ${gapAdapterHm} 个，iOS ${gapAdapterIos} 个。` : ''}`);
L.push(`- 三端都没调：${none.length} 个（§3）。安卓没调、iOS 或鸿蒙调了：${notAndroid.length} 个（§4）。`);
if (warnings.length) L.push(`- 解析警告 ${warnings.length} 条：${warnings.join('；')}`);
L.push('');
L.push('格子的意思：`✓ 文件:行` 是第一处调用（iOS / 鸿蒙写成「适配层调用处 → 上层用到处」）；`经总线` 是适配层调了、把结果发到 App 自己的事件总线，界面读的是总线字段（「适配层调用处 ⇢ 界面读字段处」）；`仅适配层` 是 FFI 在适配层（`LiveEngine` 等）里调了，但包着它的方法没有别的文件用，界面也没读对应的总线字段；`—` 是没调。`等 N 处` 是总处数，全部调用处用 `--sites` 看。');
L.push('');
L.push('## 1. 总表');
L.push('');
L.push('| # | 接口 | 端上名 | 异步 | 定义处 | 安卓 | iOS | 鸿蒙 | 界面编号 |');
L.push('|---|---|---|---|---|---|---|---|---|');
callable.forEach((it, i) => {
  L.push(`| ${i + 1} | ${label(it)} | \`${it.foreign}\` | ${it.async ? '是' : ''} | ${defAt(it)} | ${cell(it, 'android')} | ${cell(it, 'ios')} | ${cell(it, 'harmony')} | ${gcol(it)} |`);
});
L.push('');
L.push(`## 2. 安卓用到、iOS / 鸿蒙没用上（${gaps.length} 个，按界面编号排）`);
L.push('');
L.push('「仅适配层」表示接口已经接进适配层，只差界面；「—」表示适配层也还没接。');
L.push('');
if (gaps.length === 0) L.push('（无）');
else {
  L.push('| 界面编号 | 接口 | 安卓调用处 | iOS | 鸿蒙 | 说明 |');
  L.push('|---|---|---|---|---|---|');
  for (const it of gaps) L.push(`| ${gcol(it) || '—'} | ${label(it)} | ${cell(it, 'android').replace(/^✓ /, '')} | ${brief(it, 'ios')} | ${brief(it, 'harmony')} | ${note(it)} |`);
}
L.push('');
L.push(`## 3. 三端都没调（${none.length} 个）`);
L.push('');
if (none.length === 0) L.push('（无）');
else {
  L.push('| 界面编号 | 接口 | 定义处 | 说明 |');
  L.push('|---|---|---|---|');
  for (const it of none) L.push(`| ${gcol(it) || '—'} | ${label(it)} | ${defAt(it)} | ${note(it)} |`);
}
L.push('');
L.push(`## 4. 安卓没调、iOS 或鸿蒙调了（${notAndroid.length} 个）`);
L.push('');
if (notAndroid.length === 0) L.push('（无）');
else {
  L.push('| 接口 | iOS | 鸿蒙 | 说明 |');
  L.push('|---|---|---|---|');
  for (const it of notAndroid) L.push(`| ${label(it)} | ${cell(it, 'ios')} | ${cell(it, 'harmony')} | ${note(it)} |`);
}
L.push('');
L.push('## 5. 回调接口（由端上实现）');
L.push('');
L.push('| 接口 | 方法 | 安卓 | iOS | 鸿蒙 | 说明 |');
L.push('|---|---|---|---|---|---|');
for (const t of [...new Set(callbacks.map((c) => c.object))]) {
  const ms = callbacks.filter((c) => c.object === t).map((c) => `\`${c.foreign}\``).join('、');
  const ic = (p) => {
    const s = scans[p].impls.get(t);
    return s.length === 0 ? '—' : `✓ ${s.map((x) => short(x)).join('、')}`;
  };
  L.push(`| \`${t}\` | ${ms} | ${ic('android')} | ${ic('ios')} | ${ic('harmony')} | ${((mapping[t] || {}).note || '').replace(/\|/g, '\\|')} |`);
}
L.push('');
L.push('## 6. 口径');
L.push('');
L.push('- 导出：读 `crates/soul-ffi/src` 下所有 `#[uniffi::export]`。导出的 `impl` 块里每个 `fn` 都算（`#[uniffi::constructor]` 记为构造），导出的顶层 `fn` 记为顶层函数，`with_foreign` 的 trait 记为回调接口。端上名按 UniFFI 规则转驼峰；有 `#[uniffi::method(name = "…")]` 的，先换成改后的名字再转驼峰，表里写对外的名字并注明 Rust 函数名。');
L.push('- 扫哪些文件：只在 App 源码里引用了绑定模块的文件里找 FFI 调用；生成的绑定、测试目录、构建目录不扫。');
for (const pl of PLATFORMS) L.push(`  - ${pl.label}：${pl.rule}，共 ${scans[pl.key].files.length} 个文件。`);
L.push('- 怎么算调用：先去掉注释，再找 `.端上名(`（Kotlin 的 `::端上名` 方法引用也算）；构造要写成 `对象.端上名(`（`new` 构造写成 `对象(`）；顶层函数找不带接收者的 `端上名(`。');
L.push('- 排除：点号前没有接收者的不算（Swift / Kotlin 的隐式成员，如 `broadcast(.heartbeat(…))` 是枚举，不是调用）；日志、标准库这类接收者上的同名调用（`hilog.info(` 之类）不算；同一文件里能看出接收者是哪个 FFI 对象（`x: TurnEventQueue`、`x = new TurnEventQueue(`）时，只算到那个对象上。');
for (const pl of PLATFORMS.filter((p) => p.adapter)) L.push(`- 适配层（${pl.label}）：${pl.adapterDirs.map((d) => `\`${d}\``).join('、')}。`);
L.push('- 适配层怎么判：iOS、鸿蒙的界面走 `EngineApi` 协议，FFI 只在适配层里调。对每处 FFI 调用，找到包着它的方法，顺着「谁调了这个方法」往上追（同文件互调、别的文件 `.方法(`、顶层函数的裸调用、构造器追到 `new 类名(`），最多 8 层，直到碰到适配层以外的调用者（界面、EntryAbility、App 入口）就记 ✓，追不到就记「仅适配层」。Fake 引擎和预览文件不算调用者。安卓界面直接调引擎，不分这一层。');
L.push('- 经事件总线：iOS（`Engine/EngineBus.swift`）、鸿蒙（`engine/EngineBus.ets`）的界面不直接调适配层，读的是 App 自己总线上的字段。映射文件的 `_bus` 声明「总线字段 → FFI 方法」（由界面会话提供）；适配层调了这个方法、界面文件又引用了对应字段（iOS 认 `.字段` 和 `字段(`，鸿蒙认整词，含 AppStorage 键的字符串字面量），记「经总线」，算用到。没声明的字段不认。');
L.push('- 局限：按名字认，只在单个文件里猜接收者类型。看不出类型时，两个对象的同名方法会一起算，不同对象上碰巧同名的普通方法也可能被算进来。通用名字（`info`、`status`、`open`、`state` 之类）和「仅适配层」的判断，要用 `--sites` 抽查。');
L.push('- 重跑：在 `mobile/` 下 `node tools/ffi-coverage.mjs --map <映射.json> --out <输出.md>`；查别的检出加 `--root <那份检出的 mobile 目录>`，导出的目录不是仓库时加 `--rev <快照号>`。');
L.push('');

const md = L.join('\n');
if (opt.out) {
  fs.writeFileSync(opt.out, md, 'utf8');
  const sum = PLATFORMS.map((pl) => `${pl.label} ${countState(pl.key, 'ui') + countState(pl.key, 'bus')}${pl.adapter ? `+${countState(pl.key, 'adapter')}` : ''}`).join('、');
  console.error(`已写 ${opt.out}：接口 ${callable.length} 个，用到（+仅适配层）${sum}；三端都没调 ${none.length} 个。`);
} else {
  process.stdout.write(md);
}
