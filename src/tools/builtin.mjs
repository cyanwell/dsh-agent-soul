// 内置工具 —— 最小集：读写文件 / 列目录 / 跑命令
//
// ★ 所有文件操作限制在 workspace 根内（守卫做，不靠自觉）。

import fs from 'node:fs';
import path from 'node:path';
import { decodeOutput } from '../util/decode.mjs';
import { runChildProcess } from '../harness/child-process.mjs';
import { DEFAULT_SKIP_DIRS, DEFAULT_SCAN_TIMEOUT_MS, isSensitivePath } from '../harness/coder-tools.mjs';
import { summarizeWriteFileArg, summarizeEditDeltaArg } from './digest-protocol.mjs';
import { registerToolActivateGroup } from './registry.mjs';
import { isBlockedExternalPath, assertShellCommandNoSensitiveReadLeak } from '../security/granted-read-paths.mjs';

const SCAN_YIELD_EVERY = 24;
const MAX_SCAN_TIMEOUT_MS = 60_000;
const MAX_GREP_FILE_BYTES = 2 * 1024 * 1024;
const IS_WIN = process.platform === 'win32';
const yieldEventLoop = () => new Promise((resolve) => setImmediate(resolve));

function normalizeScanTimeoutMs(raw) {
  if (raw === undefined || raw === null || raw === '') return DEFAULT_SCAN_TIMEOUT_MS;
  const n = Number(raw);
  if (!Number.isFinite(n) || n <= 0) return DEFAULT_SCAN_TIMEOUT_MS;
  return Math.max(1, Math.min(Math.floor(n), MAX_SCAN_TIMEOUT_MS));
}

function normCmpPath(p) {
  const r = path.resolve(p);
  return IS_WIN ? r.toLowerCase() : r;
}

function isWithinWs(targetPath, rootPath) {
  const rel = path.relative(normCmpPath(rootPath), normCmpPath(targetPath));
  return rel === '' || (!rel.startsWith('..') && !path.isAbsolute(rel));
}

async function tryRealpathAsync(p) {
  try { return await fs.promises.realpath(p); } catch { return path.resolve(p); }
}

async function isBinaryHeadAsync(absPath) {
  let fh;
  try {
    fh = await fs.promises.open(absPath, 'r');
    const buf = Buffer.alloc(4096);
    const { bytesRead } = await fh.read(buf, 0, buf.length, 0);
    for (let i = 0; i < bytesRead; i++) {
      if (buf[i] === 0) return true;
    }
    return false;
  } catch {
    return true;
  } finally {
    if (fh !== undefined) {
      try { await fh.close(); } catch { /* ignore */ }
    }
  }
}

// ★ 2026-11-10 第十轮：notify_lead 的**回执外壳**。
//
//   旧外壳是：`const r = await notify(...); return { ok: true, sent: true, result: r };`
//   于是 deliverPanelNotice 判 block（内层 ok:false / delivered:false）时，
//   工具结果仍然是 { ok:true, sent:true } —— 面板里的 LLM **只看 ok/sent**，
//   会以为话已经传到主导那里了；真相埋在 result 里，得翻开 JSON 才看得见。
//   这一条正是第九轮报告 §9.3 登记的剩余限制。
//
//   现在的口径（与 guard.deliverPanelNotice 的回执同构）：
//     · ok / sent / delivered 三者**只由业务投递**决定 —— 内层 delivered:true 才算；
//     · 传输层单独用 transportOk 表示，它不许被下游读成「已通知」；
//     · stage / reason 保留可读原因（block / no-host / timeout / target-mismatch …），
//       charter 保留宪章结论，便于事后诊断；
//     · 只回**白名单字段** + 已脱敏标题：原始 title / facts / summary 一律不出门。
function noticeReceipt(r) {
  const o = (r && typeof r === 'object') ? r : {};
  const delivered = o.delivered === true;
  const out = {
    ok: delivered,
    sent: delivered,
    delivered,
    transportOk: o.transportOk === true,
    stage: String(o.stage || (delivered ? 'delivered' : 'not-delivered')).slice(0, 40),
    reason: String(o.reason || o.why || (delivered ? 'host-confirmed' : '没有拿到投递确认')).slice(0, 200),
    charter: String(o.charter || 'unchecked').slice(0, 16),
  };
  if (o.blocked === true) out.blocked = true;
  if (o.hostId) out.hostId = String(o.hostId).slice(0, 64);
  if (o.target) out.target = String(o.target).slice(0, 80);
  if (o.ambiguous === true) out.ambiguous = true;
  if (typeof o.bytes === 'number') out.bytes = o.bytes;
  if (o.title) out.title = String(o.title).slice(0, 120);   // 已是脱敏标题；普通文本保持可读
  return out;
}

// ── 2026-11-11 · 通配符 → 正则（只支持 * ? **，够用且不引依赖）──────────
//   ★ 语义按「路径」来：* 不跨 /，** 跨任意层。所以不能用简单的 replace('*','.*')。
//   ★ 大小写不敏感：Windows 上 A.mjs 与 a.mjs 是同一个文件，匹配规则得跟文件系统一致。
export function globToRegex(pattern) {
  const p = String(pattern || '').split(path.sep).join('/');
  let re = '';
  for (let i = 0; i < p.length; i++) {
    const c = p[i];
    if (c === '*') {
      if (p[i + 1] === '*') {
        i++;
        if (p[i + 1] === '/') i++;   // **/ 吃掉斜杠，才能匹配「零层目录」
        re += '.*';
      } else {
        re += '[^/]*';
      }
    } else if (c === '?') {
      re += '.';
    } else if ('\\^$.|+()[]{}'.indexOf(c) >= 0) {
      re += '\\' + c;
    } else {
      re += c;
    }
  }
  return new RegExp('^' + re + '$', 'i');
}

export function registerBuiltins(registry, { workspace, shellTimeoutMs = 30000, notify = null, checkGrantedReadPath = null }) {
  const WS = path.resolve(workspace);

  function resolveWs(ctx) {
    if (ctx && typeof ctx.workspace === 'string' && ctx.workspace.trim()) {
      return path.resolve(ctx.workspace);
    }
    return WS;
  }

  /** 把用户给的相对路径解析成工作区内的绝对路径；越界直接抛（写工具 write_file / edit_file 永远只用此函数） */
  function inside(p, ctx = null) {
    const root = resolveWs(ctx);
    const abs = path.resolve(root, String(p || '.'));
    const rel = path.relative(root, abs);
    if (rel.startsWith('..') || path.isAbsolute(rel)) throw new Error('路径越界: ' + p);
    return { abs, root };
  }

  /** 只读工具路径守卫：工作区内保持 inside(p, ctx) 行为；工作区外仅当会话已获只读授权且未命中黑名单时放行 */
  function insideForRead(p, ctx = null) {
    const raw = String(p || '.');
    const root = resolveWs(ctx);
    const abs = path.resolve(root, raw);
    const rel = path.relative(root, abs);
    if (!rel.startsWith('..') && !path.isAbsolute(rel)) {
      return { abs, root, external: false };
    }
    if (typeof checkGrantedReadPath === 'function' && ctx && ctx.sessionId) {
      const res = checkGrantedReadPath(ctx.sessionId, raw);
      if (res && res.allowed === true && typeof res.realPath === 'string' && res.realPath) {
        if (!isBlockedExternalPath(res.realPath)) {
          return { abs: res.realPath, root, external: true };
        }
      }
    }
    throw new Error('路径越界: ' + p);
  }

  function assertWriteAllowed(abs, ctx = null) {
    if (!ctx || typeof ctx !== 'object') return;
    if (typeof ctx.assertWrite === 'function') {
      const verdict = ctx.assertWrite([abs], ctx);
      if (verdict && verdict.ok === false) {
        throw new Error(verdict.reason || '写域所有权校验失败: ' + abs);
      }
      return;
    }
    if (ctx.ownership && typeof ctx.ownership.assertWrite === 'function') {
      const verdict = ctx.ownership.assertWrite({
        workspaceId: ctx.workspaceId,
        agentId: ctx.agentId,
        leaseEpoch: ctx.leaseEpoch,
        paths: [abs],
      });
      if (verdict && verdict.ok === false) {
        throw new Error(verdict.reason || '写域所有权校验失败: ' + abs);
      }
    }
  }

  registry.register({
    name: 'read_file',
    effect: 'read',
    concurrentSafe: true,
    replaySafe: true,
    description: '读一个文本文件（相对工作区，或当前会话已授权的只读外部路径）。可选 offset/limit 按行取。',
    parameters: {
      type: 'object',
      properties: {
        path: { type: 'string', description: '相对工作区的路径，或当前会话已授权的只读外部绝对路径' },
        offset: { type: 'integer', description: '起始行（1 基）' },
        limit: { type: 'integer', description: '最多读多少行' },
      },
      required: ['path'],
    },
    digest: {
      kind: 'file-read',
      targetArgs: ['path', 'offset', 'limit'],
      foldPolicy: 'turn-end',
    },
    handler: ({ path: p, offset, limit }, ctx) => {
      const { abs } = insideForRead(p, ctx);
      const text = fs.readFileSync(abs, 'utf8');
      if (offset == null && limit == null) return text;
      const lines = text.split('\n');
      const start = Math.max(0, (offset || 1) - 1);
      const end = limit ? start + limit : lines.length;
      return lines.slice(start, end).map((l, i) => String(start + i + 1).padStart(5) + ' | ' + l).join('\n');
    },
  });

  registry.register({
    name: 'write_file',
    effect: 'write',
    concurrentSafe: false,
    replaySafe: false,
    description: '写一个文本文件（相对工作区）。目录会自动创建。',
    parameters: {
      type: 'object',
      properties: {
        path: { type: 'string' },
        content: { type: 'string' },
      },
      required: ['path', 'content'],
    },
    digest: {
      kind: 'file-edit',
      targetArgs: ['path'],
      foldPolicy: 'turn-end',
      summarizeArg: summarizeWriteFileArg,
    },
    handler: ({ path: p, content }, ctx) => {
      const { abs } = inside(p, ctx);
      assertWriteAllowed(abs, ctx);
      fs.mkdirSync(path.dirname(abs), { recursive: true });
      fs.writeFileSync(abs, String(content ?? ''), 'utf8');
      return '已写入 ' + abs + '（' + Buffer.byteLength(String(content ?? '')) + ' 字节）';
    },
  });

  registry.register({
    name: 'list_dir',
    effect: 'read',
    concurrentSafe: true,
    replaySafe: true,
    description: '列一个目录（相对工作区，或当前会话已授权的只读外部目录）。',
    parameters: {
      type: 'object',
      properties: { path: { type: 'string', description: '默认 .' } },
    },
    digest: {
      kind: 'search',
      targetArgs: ['path'],
      foldPolicy: 'turn-end',
    },
    handler: ({ path: p }, ctx) => {
      const { abs, external } = insideForRead(p || '.', ctx);
      const items = [];
      for (const e of fs.readdirSync(abs, { withFileTypes: true })) {
        const full = path.join(abs, e.name);
        if (external) {
          if (/\.lnk$/i.test(e.name)) continue;
          if (isBlockedExternalPath(full) || isSensitivePath(full)) continue;
          const subChk = checkGrantedReadPath(ctx.sessionId, full);
          if (!subChk || subChk.allowed !== true || !subChk.realPath) continue;
          if (!isWithinWs(subChk.realPath, abs) || isBlockedExternalPath(subChk.realPath) || isSensitivePath(subChk.realPath)) continue;
          let st;
          try { st = fs.statSync(subChk.realPath); } catch { continue; }
          if (st.isDirectory()) items.push(e.name + '/');
          else items.push(e.name + '  (' + st.size + 'B)');
          continue;
        }
        if (e.isDirectory()) { items.push(e.name + '/'); continue; }
        try { items.push(e.name + '  (' + fs.statSync(full).size + 'B)'); }
        catch { items.push(e.name); }
      }
      return items.join('\n');
    },
  });

  // ── 2026-11-11 · 补 P0 的两只手：glob / grep ──────────────────────────
  //   ★ 为什么先补这两个：PRESET-COVERAGE 里排 P0 —— 缺了它们，v4 连「在大目录里找东西」
  //     都做不了，而那是一切其它活的地基。DSH 那边对应 tool-fs-search 一行。
  //   ★ 自己实现、不引依赖：只需要 * ? ** 三种通配 + 标准 JS 正则，
  //     引一个 glob 库换来的是一份要跟着升级的依赖。
  //   ★ 跳 node_modules / .git —— 否则一次 glob 就是几十万条。
  registry.register({
    name: 'glob',
    effect: 'read',
    concurrentSafe: true,
    replaySafe: true,
    description: '异步按通配符找文件（相对工作区）。支持 * ? **。遍历父目录时自动跳过重型目录（node_modules/.git/data/models/assets/backups/runtime/_verify 等），显式指向这些目录内部时放行；内置 12s 墙钟上限。',
    parameters: {
      type: 'object',
      properties: {
        pattern: { type: 'string', description: '例：**/*.mjs 或 src/*.js' },
        path: { type: 'string', description: '起始目录，默认 .' },
        limit: { type: 'integer', description: '默认 100，最多 500' },
        timeoutMs: { type: 'integer', description: '扫描墙钟上限（毫秒），默认 12000，上限 60000' },
      },
      required: ['pattern'],
    },
    digest: {
      kind: 'search',
      targetArgs: ['pattern', 'path'],
      foldPolicy: 'turn-end',
    },
    handler: async ({ pattern, path: p, limit, timeoutMs }, ctx) => {
      const { abs: root, root: wsRoot, external } = insideForRead(p || '.', ctx);
      const wsReal = await tryRealpathAsync(wsRoot);
      const rootReal = await tryRealpathAsync(root);
      if (!external && !isWithinWs(rootReal, wsReal)) throw new Error('符号链接路径越界: ' + (p || '.'));
      const max = Math.max(1, Math.min(Number(limit) || 100, 500));
      const effectiveTimeoutMs = normalizeScanTimeoutMs(timeoutMs);
      const deadline = Date.now() + effectiveTimeoutMs;
      const signal = (ctx && ctx.signal) || null;
      const patStr = String(pattern || '');
      const re = globToRegex(patStr);
      const matchBasename = !patStr.replace(/\\/g, '/').includes('/');
      const out = [];
      const visitedDirs = new Set([normCmpPath(rootReal)]);
      const stack = [root];
      let scanned = 0;
      let scannedFiles = 0;
      let opsSinceYield = 0;
      let timedOut = false;

      const checkTimeout = () => {
        if (signal && signal.aborted) return true;
        if (Date.now() >= deadline) { timedOut = true; return true; }
        return false;
      };

      while (stack.length && out.length < max && scanned < 20000 && !checkTimeout()) {
        const dir = stack.pop();
        let ents;
        try { ents = await fs.promises.readdir(dir, { withFileTypes: true }); } catch { continue; }
        for (const e of ents) {
          if (out.length >= max || scanned >= 20000 || checkTimeout()) break;
          const full = path.join(dir, e.name);
          if (isSensitivePath(full)) continue;

          if (external) {
            if (DEFAULT_SKIP_DIRS.has(e.name)) continue;
            if (/\.lnk$/i.test(e.name)) continue;
            if (isBlockedExternalPath(full)) continue;
            const subChk = checkGrantedReadPath(ctx.sessionId, full);
            if (!subChk || subChk.allowed !== true || !subChk.realPath) continue;
            if (!isWithinWs(subChk.realPath, rootReal) || isBlockedExternalPath(subChk.realPath) || isSensitivePath(subChk.realPath)) continue;
            let st;
            try { st = await fs.promises.stat(subChk.realPath); } catch { continue; }
            scanned++;
            opsSinceYield++;
            if (st.isDirectory()) {
              const dk = normCmpPath(subChk.realPath);
              if (!visitedDirs.has(dk)) {
                visitedDirs.add(dk);
                stack.push(full);
              }
            } else if (st.isFile()) {
              scannedFiles++;
              const relFromRoot = path.relative(root, full).split(path.sep).join('/');
              if (re.test(relFromRoot) || (matchBasename && re.test(e.name))) {
                out.push(relFromRoot);
              }
            }
            if (opsSinceYield >= SCAN_YIELD_EVERY) {
              opsSinceYield = 0;
              await yieldEventLoop();
              if (checkTimeout()) break;
            }
            continue;
          }

          let isDir = e.isDirectory();
          let isFile = e.isFile();
          if (e.isSymbolicLink()) {
            const realTarget = await tryRealpathAsync(full);
            if (!isWithinWs(realTarget, wsReal) || isSensitivePath(realTarget)) continue;
            let st;
            try { st = await fs.promises.stat(realTarget); } catch { continue; }
            isDir = st.isDirectory();
            isFile = st.isFile();
            if (isDir) {
              if (DEFAULT_SKIP_DIRS.has(e.name)) continue;
              const dk = normCmpPath(realTarget);
              if (visitedDirs.has(dk)) continue;
              visitedDirs.add(dk);
            }
          } else if (isDir && DEFAULT_SKIP_DIRS.has(e.name)) {
            continue;
          }

          scanned++;
          opsSinceYield++;
          if (isDir) {
            if (!e.isSymbolicLink()) {
              const dk = normCmpPath(await tryRealpathAsync(full));
              if (visitedDirs.has(dk)) continue;
              visitedDirs.add(dk);
            }
            stack.push(full);
          } else if (isFile) {
            scannedFiles++;
            const rel = path.relative(wsRoot, full).split(path.sep).join('/');
            const relFromRoot = path.relative(root, full).split(path.sep).join('/');
            if (re.test(rel) || re.test(relFromRoot) || (matchBasename && re.test(e.name))) {
              out.push(rel);
            }
          }

          if (opsSinceYield >= SCAN_YIELD_EVERY) {
            opsSinceYield = 0;
            await yieldEventLoop();
            if (checkTimeout()) break;
          }
        }
      }
      if (timedOut) {
        const tail = `（扫描超时截断 timedOut=true, truncated=true, scannedFiles=${scannedFiles}，已返回 ${out.length} 条，结果可能不完整）`;
        return out.length ? out.join('\n') + '\n' + tail : tail;
      }
      // ★★ 2026-11-11：**必须把总条数写出来**。起因是一次实测：子会话用 glob 拿到 82 行，
      //   然后数成 80 交给上层 —— 工具是对的，错在「让模型自己数一串行」。
      //   数长列表是模型最容易出错的动作之一，而且错了没人能看出来（它给的是一个像样的数字）。
      //   **能由工具算的，就不要让模型数。**
      return out.length
        ? out.join('\n') + '\n（共 ' + out.length + ' 条' + (out.length >= max ? '，已到上限 ' + max + '，可能还有更多' : '') + '）'
        : ('（没有匹配：' + pattern + ' · 扫了 ' + scanned + ' 项）');
    },
  });

  registry.register({
    name: 'grep',
    effect: 'read',
    concurrentSafe: true,
    replaySafe: true,
    description: '异步按正则搜文件内容，返回 文件:行号: 内容。遍历父目录时自动跳过重型目录（node_modules/.git/data/models/assets/backups/runtime/_verify 等）、二进制与敏感文件，显式指向跳过目录内部时放行；单文件上限 2MB，内置 12s 墙钟上限。',
    parameters: {
      type: 'object',
      properties: {
        pattern: { type: 'string', description: '标准 JS 正则' },
        path: { type: 'string', description: '目录或文件，默认 .' },
        include: { type: 'string', description: '只搜匹配这个 glob 的文件，例：*.mjs' },
        limit: { type: 'integer', description: '默认 50，最多 300' },
        timeoutMs: { type: 'integer', description: '扫描墙钟上限（毫秒），默认 12000，上限 60000' },
      },
      required: ['pattern'],
    },
    digest: {
      kind: 'search',
      targetArgs: ['pattern', 'path'],
      foldPolicy: 'turn-end',
    },
    handler: async ({ pattern, path: p, include, limit, timeoutMs }, ctx) => {
      const { abs: target, root: wsRoot, external } = insideForRead(p || '.', ctx);
      const wsReal = await tryRealpathAsync(wsRoot);
      const targetReal = await tryRealpathAsync(target);
      if (!external && !isWithinWs(targetReal, wsReal)) throw new Error('符号链接路径越界：' + (p || '.'));
      if (isSensitivePath(target) || isSensitivePath(targetReal) || (external && isBlockedExternalPath(targetReal))) {
        throw new Error('拒绝访问敏感文件：' + (p || '.'));
      }

      const max = Math.max(1, Math.min(Number(limit) || 50, 300));
      const effectiveTimeoutMs = normalizeScanTimeoutMs(timeoutMs);
      const deadline = Date.now() + effectiveTimeoutMs;
      const signal = (ctx && ctx.signal) || null;
      let re;
      try { re = new RegExp(String(pattern || '')); } catch (e) { throw new Error('正则不合法：' + e.message); }
      const incStr = include ? String(include).trim() : '';
      const incRe = incStr ? globToRegex(incStr) : null;
      const incMatchBasename = incStr ? !incStr.replace(/\\/g, '/').includes('/') : false;

      let st0;
      try { st0 = await fs.promises.stat(target); } catch { throw new Error('路径不存在：' + (p || '.')); }
      const isSingleFile = st0.isFile();

      const out = [];
      let scannedFiles = 0;
      let opsSinceYield = 0;
      let timedOut = false;

      const checkTimeout = () => {
        if (signal && signal.aborted) return true;
        if (Date.now() >= deadline) { timedOut = true; return true; }
        return false;
      };

      const scanFile = async (full, stIn = null, readTarget = full) => {
        if (out.length >= max || checkTimeout()) return;
        const rel = external
          ? (isSingleFile ? path.basename(full) : (path.relative(target, full).split(path.sep).join('/') || path.basename(full)))
          : path.relative(wsRoot, full).split(path.sep).join('/');
        if (incRe) {
          const ok = incMatchBasename
            ? (incRe.test(path.basename(full)) || incRe.test(rel))
            : incRe.test(rel);
          if (!ok) return;
        }
        let st = stIn;
        if (!st) {
          try { st = await fs.promises.stat(readTarget); } catch { return; }
        }
        if (!st.isFile() || st.size > MAX_GREP_FILE_BYTES) return;
        if (await isBinaryHeadAsync(readTarget)) return;
        if (checkTimeout()) return;
        let text;
        try { text = await fs.promises.readFile(readTarget, 'utf8'); } catch { return; }
        if (text.includes('\u0000')) return;              // 二进制
        scannedFiles++;
        const lines = text.split(/\r?\n/);
        for (let i = 0; i < lines.length; i++) {
          if (i > 0 && (i & 2047) === 0) {
            await yieldEventLoop();
            if (checkTimeout()) return;
          }
          if (!re.test(lines[i])) continue;
          out.push(rel + ':' + (i + 1) + ': ' + lines[i].trim().slice(0, 200));
          if (out.length >= max) return;
        }
      };

      if (isSingleFile) {
        await scanFile(target, st0, target);
      } else {
        const visitedDirs = new Set([normCmpPath(targetReal)]);
        const stack = [target];
        let scannedEntries = 0;
        while (stack.length && out.length < max && scannedEntries < 30000 && !checkTimeout()) {
          const dir = stack.pop();
          let ents;
          try { ents = await fs.promises.readdir(dir, { withFileTypes: true }); } catch { continue; }
          for (const e of ents) {
            if (out.length >= max || scannedEntries >= 30000 || checkTimeout()) break;
            const full = path.join(dir, e.name);
            if (isSensitivePath(full)) continue;

            if (external) {
              if (DEFAULT_SKIP_DIRS.has(e.name)) continue;
              if (/\.lnk$/i.test(e.name)) continue;
              if (isBlockedExternalPath(full)) continue;
              const subChk = checkGrantedReadPath(ctx.sessionId, full);
              if (!subChk || subChk.allowed !== true || !subChk.realPath) continue;
              if (!isWithinWs(subChk.realPath, targetReal) || isBlockedExternalPath(subChk.realPath) || isSensitivePath(subChk.realPath)) continue;
              let st;
              try { st = await fs.promises.stat(subChk.realPath); } catch { continue; }
              scannedEntries++;
              opsSinceYield++;
              if (st.isDirectory()) {
                const dk = normCmpPath(subChk.realPath);
                if (!visitedDirs.has(dk)) {
                  visitedDirs.add(dk);
                  stack.push(full);
                }
              } else if (st.isFile()) {
                await scanFile(full, st, subChk.realPath);
              }
              if (opsSinceYield >= SCAN_YIELD_EVERY) {
                opsSinceYield = 0;
                await yieldEventLoop();
                if (checkTimeout()) break;
              }
              continue;
            }

            let st = null;
            let isDir = e.isDirectory();
            let isFile = e.isFile();
            if (e.isSymbolicLink()) {
              const realTarget = await tryRealpathAsync(full);
              if (!isWithinWs(realTarget, wsReal) || isSensitivePath(realTarget)) continue;
              try { st = await fs.promises.stat(realTarget); } catch { continue; }
              isDir = st.isDirectory();
              isFile = st.isFile();
              if (isDir) {
                if (DEFAULT_SKIP_DIRS.has(e.name)) continue;
                const dk = normCmpPath(realTarget);
                if (visitedDirs.has(dk)) continue;
                visitedDirs.add(dk);
              }
            } else if (isDir && DEFAULT_SKIP_DIRS.has(e.name)) {
              continue;
            }

            scannedEntries++;
            opsSinceYield++;
            if (isDir) {
              if (!e.isSymbolicLink()) {
                const dk = normCmpPath(await tryRealpathAsync(full));
                if (visitedDirs.has(dk)) continue;
                visitedDirs.add(dk);
              }
              stack.push(full);
            } else if (isFile) {
              await scanFile(full, st);
            }

            if (opsSinceYield >= SCAN_YIELD_EVERY) {
              opsSinceYield = 0;
              await yieldEventLoop();
              if (checkTimeout()) break;
            }
          }
        }
      }

      if (timedOut) {
        const tail = `（扫描超时截断 timedOut=true, truncated=true, scannedFiles=${scannedFiles}，已命中 ${out.length} 条，结果可能不完整）`;
        return out.length ? out.join('\n') + '\n' + tail : tail;
      }
      // ★ 同 glob：总条数由工具算，不让模型自己数（它会数错，而且错得看不出来）。
      return out.length
        ? out.join('\n') + '\n（共 ' + out.length + ' 条匹配' + (out.length >= max ? '，已到上限 ' + max : '') + '）'
        : ('（没有命中：' + pattern + '）');
    },
  });
  registry.register({
    name: 'edit_file',
    effect: 'write',
    concurrentSafe: false,
    replaySafe: false,
    description: '在文件里精确替换一段文本。★ old_string 必须**唯一出现一次**（不唯一就报错，让你给更长的上下文）。' +
      '比 write_file 安全得多 —— 改一行不用重写整个文件。',
    parameters: {
      type: 'object',
      properties: {
        path: { type: 'string', description: '文件路径（相对工作区或绝对）' },
        old_string: { type: 'string', description: '要被替换的原文（要够长，确保唯一）' },
        new_string: { type: 'string', description: '替换成什么（空字符串 = 删除）' },
        replace_all: { type: 'boolean', description: '允许替换所有出现（默认 false）' },
      },
      required: ['path', 'old_string'],
    },
    digest: {
      kind: 'file-edit',
      targetArgs: ['path'],
      foldPolicy: 'turn-end',
      summarizeArg: summarizeEditDeltaArg('old_string', 'new_string'),
    },
    handler: ({ path: p, old_string: oldStr, new_string: newStr, replace_all: all }, ctx) => {
      const { abs } = inside(String(p || ''), ctx);
      assertWriteAllowed(abs, ctx);
      const before = fs.readFileSync(abs, 'utf8');
      const needle = String(oldStr == null ? '' : oldStr);
      const repl = String(newStr == null ? '' : newStr);
      if (!needle) throw new Error('old_string 是空的 —— 空串会匹配到每一处，不做');
      const count = before.split(needle).length - 1;
      if (count === 0) throw new Error('这段原文在 ' + p + ' 里找不到（一个字都没改）');
      if (count > 1 && all !== true) {
        throw new Error('这段原文在 ' + p + ' 里出现了 ' + count + ' 次 —— 不唯一，改不了。' +
          '给更长的上下文把它定位到一处，或者显式传 replace_all:true。');
      }
      const after = all === true ? before.split(needle).join(repl) : before.replace(needle, repl);
      fs.writeFileSync(abs, after, 'utf8');
      // ★ 只回改了哪几行，不回整篇 —— 回整篇会让上下文被一份文件副本吃掉。
      const lineNo = before.slice(0, before.indexOf(needle)).split('\n').length;
      return { ok: true, path: abs, replaced: all === true ? count : 1, atLine: lineNo, bytes: after.length };
    },
  });

  // ── run_shell（接入 Wave 6 child-process.mjs：AbortSignal + Windows 进程树清理 + 有界输出 + 退出码归一化 + PowerShell EncodedCommand）──
  registry.register({
    name: 'run_shell',
    effect: 'exec',
    concurrentSafe: false,
    replaySafe: false,
    description: '在工作区里跑一条命令（默认 cmd /c；可选 shell="powershell" 走 UTF-8 Base64 -EncodedCommand，免除引号转义与中文乱码）。有超时，输出会被截断。',
    parameters: {
      type: 'object',
      properties: {
        command: { type: 'string' },
        shell: {
          type: 'string',
          enum: ['cmd', 'powershell'],
          description: '执行通道：cmd（默认）或 powershell（UTF-8 Base64 -EncodedCommand）',
        },
        timeoutMs: { type: 'integer', description: '默认 30000' },
      },
      required: ['command'],
    },
    digest: {
      kind: 'command',
      targetArgs: ['command'],
      foldPolicy: 'turn-end',
    },
    handler: async ({ command, shell = 'cmd', timeoutMs }, ctx) => {
      assertShellCommandNoSensitiveReadLeak(command);
      const shellKind = shell == null || shell === '' ? 'cmd' : String(shell).trim().toLowerCase();
      if (shellKind !== 'cmd' && shellKind !== 'powershell') {
        throw new Error(`不支持的 shell 参数: ${shell}（仅支持 cmd 或 powershell）`);
      }

      const MAX_STREAM_BYTES = 256 * 1024;
      const outChunks = [];
      const errChunks = [];
      let outKept = 0;
      let errKept = 0;
      const pushBounded = (chunks, chunk, kept) => {
        const buf = Buffer.isBuffer(chunk) ? chunk : Buffer.from(String(chunk), 'utf8');
        if (kept >= MAX_STREAM_BYTES || buf.length === 0) return kept;
        const remain = MAX_STREAM_BYTES - kept;
        chunks.push(buf.length <= remain ? buf : buf.subarray(0, remain));
        return kept + Math.min(buf.length, remain);
      };

      let bin = 'cmd.exe';
      let argv = ['/c', String(command)];
      if (shellKind === 'powershell') {
        const psScript = `[Console]::OutputEncoding = [Text.Encoding]::UTF8\n$ProgressPreference = 'SilentlyContinue'\n${String(command)}`;
        const encoded = Buffer.from(psScript, 'utf16le').toString('base64');
        bin = 'powershell.exe';
        argv = ['-NoLogo', '-NoProfile', '-NonInteractive', '-EncodedCommand', encoded];
      }

      const effectiveTimeout = Math.min(Math.max(Number(timeoutMs) || shellTimeoutMs, 100), 300000);
      const res = await runChildProcess(bin, argv, {
        cwd: resolveWs(ctx),
        timeoutMs: effectiveTimeout,
        killGraceMs: 1000,
        maxStdoutBytes: MAX_STREAM_BYTES,
        maxStderrBytes: MAX_STREAM_BYTES,
        windowsHide: true,
        signal: (ctx && ctx.signal) || null,
        onStdout: (c) => { outKept = pushBounded(outChunks, c, outKept); },
        onStderr: (c) => { errKept = pushBounded(errChunks, c, errKept); },
      });

      if (res.timedOut) {
        const err = new Error('命令超时');
        err.code = 'TIMEOUT';
        throw err;
      }
      if (res.aborted) {
        const err = new Error('命令已中止: ' + (res.cancelReason || 'aborted'));
        err.code = 'ABORTED';
        throw err;
      }

      // ★ 2026-11-11：拿 Buffer 自己解 —— encoding:'utf8' 会把中文 Windows 的 GBK 输出解成乱码，
      //   而模型看到乱码会以为命令失败。判据在 util/decode.mjs（先 UTF-8，坏了再 GBK）。
      const out = decodeOutput(Buffer.concat(outChunks));
      const errText = decodeOutput(Buffer.concat(errChunks));
      const truncNote = (res.stdoutTruncated || res.stderrTruncated) ? '\n...[output truncated]...' : '';
      const body = (out + (errText ? '\n[stderr]\n' + errText : '') + truncNote).slice(0, 20000);

      if (res.exitCode !== 0 || !res.ok) {
        return {
          ok: false,
          exitCode: res.exitCode ?? -1,
          stdout: out.slice(0, 16000),
          stderr: errText.slice(0, 8000),
          truncated: Boolean(res.stdoutTruncated || res.stderrTruncated),
          error: res.error || ('命令非零退出（exit ' + (res.exitCode ?? '?') + '）'),
          output: body + '\n[exit ' + (res.exitCode ?? '?') + ']',
        };
      }
      return body + '\n[exit 0]';
    },
  });

  // ── tool_activate_group（tiered 分层按需工具路由组激活器，幂等注册） ──
  registerToolActivateGroup(registry);

  // ★ 2026-11-07 新增：叫醒主导。
  //   之前这个 LLM 只有 4 个文件类工具（读/写/列/跑），**它不知道自己是Agent、
  //   也不知道主导在 DSH 那边** —— 于是在面板里说的话永远到不了主导那里。
  //   这条把「面板里的我」和「DSH 里的我」接通：v4 判断该让人知道，就叫一声。
  if (typeof notify === 'function') {
    registry.register({
      name: 'notify_lead',
      effect: 'network',
      concurrentSafe: false,
      replaySafe: false,
      description:
        '叫醒主导会话（DSH 里那个正在跟开发者说话的Agent）。' +
        '当你在面板里意识到「这件事该让主导知道 / 该让主导去做」，用它传话。' +
        '不是聊天，是转达：title 一句话说清是什么，facts 给背景和证据。' +
        '★ 回执：只有 ok=true 且 delivered=true 才是真投到主导；' +
        'transportOk=true 只说明宿主回了帧（传输到达），不代表投递成功 —— 别把它当「已通知」。',
      parameters: {
        type: 'object',
        properties: {
          title: { type: 'string', description: '一句话说清要主导做什么' },
          facts: { type: 'string', description: '背景、证据、已查过什么' },
        },
        required: ['title'],
      },
      digest: {
        kind: 'json',
        targetArgs: ['title'],
        foldPolicy: 'turn-end',
      },
      handler: async (args) => {
        const title = String((args && args.title) || '').trim();
        if (!title) {
          return { ok: false, sent: false, delivered: false, transportOk: false, stage: 'input', reason: 'title 不能为空' };
        }
        let r;
        try {
          r = await notify({ title, facts: String((args && args.facts) || '') });
        } catch (e) {
          // ★ 内层若抛（不该发生：deliverPanelNotice 失败也回回执），这里也不许冒充成功。
          const msg = String((e && e.message) || e).slice(0, 200);
          return { ok: false, sent: false, delivered: false, transportOk: false, stage: 'host-error', reason: msg, error: msg };
        }
        return noticeReceipt(r);
      },
    });
  }
  return { workspace: WS };
}
