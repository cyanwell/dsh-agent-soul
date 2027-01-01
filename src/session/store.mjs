// 会话存储 —— 写入即索引。
//
// 目录结构：
//   data/sessions/<sessionId>/
//       frames.jsonl     每行一帧（裸文本，不压缩）
//       index.jsonl      每行一条索引（seq / type / t / text）
//
// ★ 索引与写入在同一次调用里完成 —— 这是解耦后的核心约定：
//   索引不再依赖压缩，压缩变成纯可选的后处理。

import fs from 'node:fs';
import path from 'node:path';
import crypto from 'node:crypto';
import { FRAME, newSessionId, nowMs, sessionHeader, extractText } from './frame.mjs';
import {
  classifySessionSource,
  isPlaceholderTitle,
  deriveHeuristicTitle,
  extractFirstUserMessage,
  sanitizeTitleCandidate,
} from './auto-title.mjs';
import { StringDecoder } from 'node:string_decoder';
import { span as spanSync } from '../util/sync-timer.mjs';
import { appendWithRotate } from '../util/fs-watch.mjs';

/**
 * 把一个查询切成检索单元。
 * ★ 为什么不只用整串：中文没有空格，一个问句很少逐字出现在历史里。
 *   「传输层那件事」必须能搜到「传输层拆分这件事」—— 所以要切。
 *   · 中文：连续的汉字按 2-gram 切（「传输层拆分」→ 传输/输层/层拆/拆分）
 *   · 英文数字：按词切（长度 ≥2 才留，避免 a / is 这种）
 */
/**
 * 一行的小写文本：**按需算，算完记住**。
 *
 * ★★ 2026-11-17（阶段 1）：建库时对 245,576 行各做一次 toLowerCase 是 cache 段的大头
 *   （实测 cache 段 2.6~4.3 秒）。而小写只在 search() 里用得到 ——
 *   启动时把整库都小写一遍，等于给每一行都付一次「也许永远不检索」的成本。
 *   现在只在真正检索到这一行时才小写，并写回 r.tl 记住。
 *   代价：某个会话第一次被搜时多一次小写；换来的是启动时不做 24 万次无用功。
 */
function tlOf(row) {
  if (row.tl === null || row.tl === undefined) row.tl = String(row.text || '').toLowerCase();
  return row.tl;
}

export function deriveAutoTitle(text, maxLen = 22) {
  if (typeof text !== 'string') return '';
  let s = text
    .replace(/```[\s\S]*?```/g, ' ')
    .replace(/`([^`]+)`/g, '$1')
    .replace(/!\[[^\]]*\]\([^)]*\)/g, ' ')
    .replace(/\[([^\]]+)\]\([^)]*\)/g, '$1')
    .replace(/[#>*_~\r\n\t]+/g, ' ')
    .replace(/\s+/g, ' ')
    .trim();
  // 连续去掉常见礼貌/口头前缀，让标题更聚焦主题
  const prefixRe = /^(你好[，,！!\s]*|请问[，,：\s]*|帮我(?:看看|查一下|写一下|做一下)?[，,：\s]*|麻烦(?:你|帮我)?[，,：\s]*)/;
  while (prefixRe.test(s)) s = s.replace(prefixRe, '').trim();
  if (!s) return '';
  const chars = [...s];
  return chars.length > maxLen ? chars.slice(0, maxLen).join('') + '…' : s;
}

export function tokenize(text) {
  const src = String(text || '').toLowerCase();
  const out = new Set();
  const runs = src.match(/[\u4e00-\u9fa5]+|[a-z0-9_]+/g) || [];
  for (const r of runs) {
    if (/^[\u4e00-\u9fa5]+$/.test(r)) {
      if (r.length === 1) { out.add(r); continue; }
      for (let i = 0; i + 2 <= r.length; i++) out.add(r.slice(i, i + 2));
    } else if (r.length >= 2) {
      out.add(r);
    }
  }
  return [...out];
}

/**
 * 只读文件第一行（最多读 4KB）。
 * ★ 不要用 readFileSync().split('\n')[0] —— 那是把整个文件读进内存。
 *   会话文件可以到 300MB+，一次 list 就废了。
 */
function readFirstLine(fp) {
  let fd;
  try {
    fd = fs.openSync(fp, 'r');
    const buf = Buffer.alloc(4096);
    const n = fs.readSync(fd, buf, 0, 4096, 0);
    if (n <= 0) return '';
    const s = buf.subarray(0, n).toString('utf8');
    const i = s.indexOf('\n');
    return i >= 0 ? s.slice(0, i) : s;
  } catch { return ''; }
  finally { if (fd !== undefined) try { fs.closeSync(fd); } catch {} }
}

/**
 * 读文件第一行（最多 4KB），**顺带把 stat 一起带回来**。
 *
 * ★★ 2026-11-17（阶段 1）：为什么不是「existsSync + open/read/close + statSync」。
 *   原来 #metaOf 每个会话要 5 次系统调用（1408 个会话 ≈ 7000 次），
 *   实测 list 段占索引建库的 2.3~5.6 秒，是最大的一块之一。
 *   现在从**同一个 fd** 上 fstatSync 拿 size/mtime，并且不再单独 existsSync
 *   （文件不在时 openSync 直接抛，try/catch 已经兜住了）—— 5 次降到 3 次。
 *
 * @returns {{line:string,size:number,mtimeMs:number}|null} 读不出来 → null
 */
function readFirstLineWithStat(fp) {
  let fd;
  try {
    fd = fs.openSync(fp, 'r');
    const buf = Buffer.allocUnsafe(4096);
    const n = fs.readSync(fd, buf, 0, 4096, 0);
    const st = fs.fstatSync(fd);
    if (n <= 0) return { line: '', size: st.size, mtimeMs: st.mtimeMs };
    const str = buf.subarray(0, n).toString('utf8');
    const i = str.indexOf('\n');
    return { line: i >= 0 ? str.slice(0, i) : str, size: st.size, mtimeMs: st.mtimeMs };
  } catch { return null; }
  finally { if (fd !== undefined) try { fs.closeSync(fd); } catch { /* ignore */ } }
}

/**
 * 全异步版 readFirstLineWithStat：彻底避免在 listAsync / buildIndexAsync 扫盘期间
 * 用几十次连续同步 openSync/readSync/fstatSync 把主线程事件循环钉死。
 */
async function readFirstLineWithStatAsync(fp) {
  let fh;
  try {
    fh = await fs.promises.open(fp, 'r');
    const buf = Buffer.allocUnsafe(4096);
    const rd = await fh.read(buf, 0, 4096, 0);
    const st = await fh.stat();
    const n = rd && Number.isFinite(rd.bytesRead) ? rd.bytesRead : 0;
    if (n <= 0) return { line: '', size: st.size, mtimeMs: st.mtimeMs };
    const str = buf.subarray(0, n).toString('utf8');
    const i = str.indexOf('\n');
    return { line: i >= 0 ? str.slice(0, i) : str, size: st.size, mtimeMs: st.mtimeMs };
  } catch { return null; }
  finally { if (fh !== undefined) try { await fh.close(); } catch { /* ignore */ } }
}

/**
 * 让出事件循环一次，让排队中的 I/O（HTTP 请求 / 定时器）先跑完它们的回调。
 * ★ setImmediate 走 libuv 的 check 阶段：让出一次几十微秒；setTimeout(0) 在 Windows
 *   上有 ~1ms 的定时器粒度，几百次让出就是几百毫秒 —— 所以优先用前者。
 */
function yieldToLoop() {
  return new Promise((resolve) => {
    if (typeof setImmediate === 'function') setImmediate(resolve);
    else setTimeout(resolve, 0);
  });
}

const CAS_OFFLOAD_MIN_CHARS = 16384;

function mediaTypeToExt(mediaType) {
  const mt = String(mediaType || '').toLowerCase().split(';')[0].trim();
  if (mt === 'image/png') return 'png';
  if (mt === 'image/jpeg' || mt === 'image/jpg') return 'jpg';
  if (mt === 'image/webp') return 'webp';
  if (mt === 'image/gif') return 'gif';
  if (mt === 'image/bmp') return 'bmp';
  if (mt === 'image/svg+xml') return 'svg';
  if (mt === 'image/avif') return 'avif';
  return 'bin';
}

function offloadInlineImageToCas(img, attachmentsDir) {
  if (!img || typeof img !== 'object') return img;
  if (img.type !== undefined && img.type !== 'image') return img;
  if (typeof img.data !== 'string' || img.data.length <= CAS_OFFLOAD_MIN_CHARS) return img;
  if (process.env.AGENT_SOUL_READONLY === '1') return img;

  try {
    let rawB64 = img.data;
    let mediaType = String(img.mediaType || img.media_type || 'image/png').trim() || 'image/png';
    if (rawB64.startsWith('data:')) {
      const m = rawB64.match(/^data:([^;,\s]+);base64,(.+)$/s);
      if (m) {
        if (!img.mediaType && !img.media_type && m[1]) mediaType = m[1].trim();
        rawB64 = m[2];
      }
    }
    const buf = Buffer.from(rawB64, 'base64');
    if (!buf.length) return img;

    const casSha256 = crypto.createHash('sha256').update(buf).digest('hex');
    const shard = casSha256.slice(0, 2);
    const ext = mediaTypeToExt(mediaType);
    const fileName = `${casSha256}.${ext}`;
    const relPath = `cas/${shard}/${fileName}`;
    const targetDir = path.join(attachmentsDir, 'cas', shard);
    const targetPath = path.join(targetDir, fileName);

    if (!fs.existsSync(targetPath)) {
      fs.mkdirSync(targetDir, { recursive: true });
      const tmpPath = `${targetPath}.tmp.${process.pid}.${Math.random().toString(36).slice(2, 8)}`;
      fs.writeFileSync(tmpPath, buf);
      try {
        fs.renameSync(tmpPath, targetPath);
      } catch (renameErr) {
        // 并发写入同 SHA-256 目标已存在时，清理临时文件即可
        try { fs.unlinkSync(tmpPath); } catch { /* ignore */ }
        if (!fs.existsSync(targetPath)) throw renameErr;
      }
    }

    return {
      type: 'image_ref',
      casSha256,
      mediaType,
      bytes: buf.length,
      relPath,
      ...(img.name ? { name: img.name } : {}),
    };
  } catch {
    // 写盘失败时回退保留原 inline image，绝不破坏 append
    return img;
  }
}

export class SessionStore {
  constructor(dataDir) {
    this.root = path.join(dataDir, 'sessions');
    /** 归档会话目录（按需懒建，只读模式不写盘） */
    this.archiveRoot = path.join(dataDir, 'sessions-archive');
    /** 数据目录（清单缓存放这儿，与 _index.cache 做邻居） */
    this.dataDir = dataDir;
    fs.mkdirSync(this.root, { recursive: true });
    this.cache = new Map();
    /** 会话缓存上限 —— 条数与字节双限：避免大会话（100MB~347MB）长期滞留把 V8 堆撑爆 */
    this.maxCache = 64;
    this.maxCacheBytes = 64 * 1024 * 1024;
    this.maxCacheItemBytes = 16 * 1024 * 1024;
    /** 文件句柄缓存 —— 键 'id:frames' / 'id:index'，值 { fd, used } */
    this.fds = new Map();
    this.maxFds = 128;
    /**
     * 内存检索索引 —— Map<sessionId, Array<{seq,t,type,text,tl}>>
     * ★ 为什么要有：不做的时候，一次 searchAll 要读 1006 个 index.jsonl、
     *   解析 16 万行 JSON，实测 11-20 秒。宿主等不起。
     * ★ 存两份：text 原文 + tl 小写。检索只碰 tl，返回用 text。
     */
    this.ix = new Map();
    this.ixBuilt = false;
    this.listCache = null;
    this.listAt = 0;
    /** 会话清单缓存的形状戳（见 #rootStamp）—— 对不上就重扫 */
    this.metaStamp = null;
    /**
     * 索引缓存文件 —— 把 1007 个 index.jsonl 拼成一个大文件，启动读一次。
     * ★ 实测：逐目录读 1006 个文件 + 15 万次 JSON.parse = 6.9 秒；
     *   读一个 71MB 的分隔符文件 = 0.65 秒。差 10 倍。
     * ★ 用 \u0001 分隔而不是 JSON —— JSON.parse 15 万次是大头。
     * ★ 指纹文件 _index.fp 记每个会话 index.jsonl 的 size:mtime，
     *   启动比对，变了的会话重读（只重读那几个）。
     */
    this.cacheFile = path.join(dataDir, '_index.cache');
    this.fpFile = path.join(dataDir, '_index.fp');
    this.ixDirty = false;
    /**
     * 建库令牌 —— 分片建库（buildIndexAsync）每让出一次就回头看一眼它。
     * ★ 为什么需要：分片期间事件循环是活的，任何一次检索都可能走同步 buildIndex
     *   抢先把库建完。**后动手的那个赢**：先动手的分片版看见令牌变了就放弃自己的暂存，
     *   不重复干一遍（3 秒的活干两遍，正是这次要消灭的那种浪费）。
     */
    this.ixBuildToken = 0;
    /** 写索引计数器 —— 分片写缓存期间若它变了，说明有新帧进来，就不许把 dirty 清掉 */
    this.ixRev = 0;
    /** 正在跑的分片建库 Promise（或 null）—— 同时只允许一路 */
    this.ixBuilding = null;
    /** 每帧追加时，把这个会话标脏 */
    this.dirtySessions = new Set();
    /** 原生 Rust 内核客户端（可选）：挂载后实时同步追加行并跳过沉重的 JS 堆全量索引。 */
    this.kernel = null;
    /** 会话元信息轻量覆盖索引（标题 / 置顶 / 来源 / 自动标题标记），避免改写几百 MB 的 frames.jsonl */
    this.overlayFile = path.join(dataDir, '_sessions.overlay.json');
    this.overlayMap = null;
    this.overlayStamp = null;
    this.overlayCheckedAt = 0;
    this.overlayStatTtlMs = 500;
    /** listAsync 单飞行句柄，避免并发列表请求同时全量扫盘 */
    this._listInflight = null;
    /** listAsync({ fresh: true }) 单飞行句柄，避免并发刷新请求踩踏 */
    this._listFreshInflight = null;
    /** 会话列表变更代次：create / append / updateSessionMeta / remove 时自增，防飞行中旧快照覆盖 listCache */
    this._listGen = 0;
    /** 按目录名索引的元数据缓存：value = { meta, size, mtimeMs }，仅在 size/mtimeMs 变化或目录增减时重读首行 */
    this._metaByName = new Map();
    /** 关闭标记：closeAll() 时置 true 并递增 ixBuildToken，确保后台分片任务立即停止不泄漏 libuv I/O */
    this._closed = false;
    /** 首条用户消息启发式标题的内存缓存（key=sid, value={ mtime, title }） */
    this.heuristicTitleCache = new Map();
    /** 大容器尾部 nextSeq 缓存（key=sid, value={ size, nextSeq }），按文件字节长度精确校验跨进程安全，消除每帧重读 64KB 尾部 */
    this.tailSeqCache = new Map();
    this.maxTailSeqCache = 256;
    this.frameCountByStamp = new Map();
    /** Incremental cache for #readEvidence & evidenceRevision keyed by (mtimeMs, ctimeMs, size, ino, dev, tailOffset). */
    this.evidenceCache = new Map();
    this.maxEvidenceCache = 128;
  }

  attachKernel(kernel) {
    this.kernel = kernel || null;
  }

  dir(id) { return path.join(this.root, id); }

  /** O(1) 检查会话是否存在（仅 statSync frames.jsonl，绝不加载或解析文件，<0.1ms）。 */
  exists(id) {
    if (!id || typeof id !== 'string') return false;
    try {
      return fs.statSync(path.join(this.dir(id), 'frames.jsonl')).isFile();
    } catch {
      return false;
    }
  }

  /** 新建会话（写帧 0） */
  /**
   * 建一个会话容器。
   * ★ id 可选：挂载模式下宿主要用**它自己的**会话 id 跟我们对应。
   *   不给就直接按时间戳造一个。
   *   给了但已经存在 → 返回已存在的那个（不覆盖）。
   */
  create(cwd, preset, opts, internalSource) {
    const o = opts || {};
    const id = o.id ? String(o.id) : newSessionId();

    const existing = this.readHeader(id);
    if (existing) return existing.header;

    const d = this.dir(id);
    fs.mkdirSync(d, { recursive: true });

    const header = sessionHeader(id, cwd, preset || null);
    if (o.title && String(o.title).trim()) {
      header.title = String(o.title).trim();
    }
    if (o.source && String(o.source).trim()) {
      header.source = String(o.source).trim();
    } else if (!o.id) {
      header.source = 'native';
    }
    const headerLine = JSON.stringify(header) + '\n';
    fs.writeFileSync(path.join(d, 'frames.jsonl'), headerLine, 'utf8');
    fs.writeFileSync(path.join(d, 'index.jsonl'), '', 'utf8');

    const headerBytes = Buffer.byteLength(headerLine, 'utf8');
    const createdAt = header.t;
    let fileMtimeMs = createdAt;
    try {
      fileMtimeMs = fs.statSync(path.join(d, 'frames.jsonl')).mtimeMs;
    } catch { /* ignore */ }
    this.cache.set(id, { header, frames: [header], nextSeq: 1, stamp: headerBytes + ':' + fileMtimeMs, bytes: headerBytes, used: Date.now() });
    this.#evict();
    const newMeta = {
      id: header.id,
      title: typeof header.title === 'string' && header.title.trim() ? header.title.trim() : null,
      source: typeof header.source === 'string' && header.source.trim() ? header.source.trim() : undefined,
      cwd: header.cwd,
      persona: header.persona,
      createdAt,
      mtime: fileMtimeMs,
      bytes: headerBytes,
    };
    this._metaByName.set(id, { meta: { ...newMeta }, size: headerBytes, mtimeMs: fileMtimeMs });
    this.metaStamp = null;
    this._listGen += 1;
    if (Array.isArray(this.listCache)) {
      this.listCache = [newMeta, ...this.listCache.filter((m) => m && m.id !== id)];
      this.listCache.sort((a, b) => b.mtime - a.mtime);
    }

    // 仅当存在显式标题或非默认 source 时同步落盘 overlay（默认 native 已写入 frames.jsonl 首行，
    // 避免高频派生子会话时反复全量重写 _sessions.overlay.json 造成磁盘写放大）。
    try {
      const patch = {};
      if (o.title && String(o.title).trim()) {
        patch.title = String(o.title).trim();
        patch.titleLocked = o.titleLocked !== false;
        patch.autoTitled = false;
      }
      if (o.source && String(o.source).trim() && String(o.source).trim().toLowerCase() !== 'native') {
        patch.source = String(o.source).trim();
      }
      if (Object.keys(patch).length > 0) {
        this.updateSessionMeta(id, patch);
      }
    } catch (err) {
      // 元信息写失败不影响新建会话，但记录轻量告警避免静默吞错
      console.warn('[session/store] 新建会话元信息 overlay 落盘失败:', String((err && err.message) || err).slice(0, 160));
    }

    if (['delegation', 'system', 'scheduled'].includes(internalSource)) {
      // Only a new local container can acquire a trusted negative. No request
      // field, imported identifier, title, role or existing frame can supply it.
      try {
        const map = this.#loadOverlayMap(true);
        const token = newSessionId();
        this.#writeParticipation(id, {
          v: 1,
          id,
          token,
          localRoot: path.resolve(this.root),
          origin: internalSource,
          participated: false,
          bytes: headerBytes,
          lastReply: 0,
        });
        map.set(id, { ...map.get(id), localRoutingToken: token });
        this.#saveOverlayMap();
      } catch { /* absent evidence stays visible */ }
    }
    return header;
  }

  // Keep evidence independent of transcripts and of editable session metadata.
  // A failed write or an unobserved change to the frame length invalidates a
  // negative. An accepted direct input is sticky across later automation.
  #participationPath(id, archived) {
    const { targetAbs } = this.#resolveSafeSessionDir(archived ? this.archiveRoot : this.root, id);
    return path.join(targetAbs, 'participation.v1.json');
  }

  #writeParticipation(id, record) {
    if (process.env.AGENT_SOUL_READONLY === '1') return;
    const file = this.#participationPath(id, false);
    const tmp = file + '.tmp.' + process.pid;
    fs.writeFileSync(tmp, JSON.stringify(record), { flag: 'wx' });
    try { fs.renameSync(tmp, file); } finally { try { fs.unlinkSync(tmp); } catch {} }
  }

  #participation(id, archived, token, beforeSize) {
    if (!token || typeof token !== 'string') return null;
    try {
      const file = this.#participationPath(id, archived);
      const record = JSON.parse(fs.readFileSync(file, 'utf8'));
      if (record.v !== 1 || record.id !== id || record.token !== token || record.localRoot !== path.resolve(this.root)) return null;
      const size = beforeSize ?? fs.statSync(path.join(path.dirname(file), 'frames.jsonl')).size;
      if (record.bytes !== size && record.participated !== true) record.participated = null;
      return record;
    } catch { return null; }
  }

  #advanceParticipation(id, actor, frame, size, written) {
    try {
      const token = this.#loadOverlayMap().get(id)?.localRoutingToken;
      const info = this.#participation(id, false, token, size);
      if (!info) return;
      if (actor === 'operator') info.participated = true;
      else if (info.participated !== true && ((frame.type === FRAME.USER && actor !== 'internal') || actor === 'uncertain')) {
        info.participated = null;
      }
      if (frame.type === FRAME.ASSISTANT && Number.isSafeInteger(frame.seq)) info.lastReply = frame.seq;
      info.bytes = size + written;
      this.#writeParticipation(id, info);
    } catch { /* continuity fails closed to unknown on the next stat */ }
  }

  /** 列出现有会话（读每个目录的 frames.jsonl 第一行即可） */
  /**
   * 列出所有会话。
   * ★ 有缓存 —— 每次调用要 readdir + 对每个会话读 frames.jsonl 第一行 + stat，
   *   1006 个会话实测 7 秒。检索路径上每次调它，等于每次查询都重扫一遍磁盘。
   *   缓存 TTL 5 秒：刚建的会话 5 秒内可能看不到，但检索都是往回看，够用。
   */
  list(opts) {
    const fresh = Boolean(opts && opts.fresh);
    const now = Date.now();
    // ★ 5 秒 → 30 秒（2026-11-07）。理由：1006 个会话重读首行是 1.26 秒，
    //   而会话列表 30 秒才可能变一次。5 秒的 TTL 意味着「几乎每次访问都要重算」，
    //   那不是缓存，那是摆设。
    if (!fresh && this.listCache && now - this.listAt < 30000) return this.listCache;

    // ★★ 2026-11-17（阶段 1）：先试**磁盘清单**。
    //   仅读一次 readdirSync + statSync，避免未命中时重复枚举目录。
    const { stamp, names } = this.#rootStampAndNames();
    if (!fresh && stamp && this.metaStamp === stamp && this.listCache) {
      this.listAt = now;
      return this.listCache;
    }
    if (!fresh) {
      const cached = this.#loadMetaCache(stamp);
      if (cached) {
        this.#hydrateMetaByName(cached, true);
        this.listCache = cached;
        this.listAt = now;
        this.metaStamp = stamp;
        return cached;
      }
    }

    if (this._metaByName.size === 0) {
      this.#hydrateMetaByName(this.#loadMetaCandidates(), false);
    }
    const alive = new Set(names);
    for (const k of this._metaByName.keys()) {
      if (!alive.has(k)) this._metaByName.delete(k);
    }
    const out = [];
    for (const name of names) {
      const m = this.#metaOfIncremental(name);
      if (m) out.push(m);
    }
    out.sort((a, b) => b.mtime - a.mtime);
    const mergedOut = this.#applyOverlayToList(out);
    this.listCache = mergedOut;
    this.listAt = now;
    this.metaStamp = stamp;
    this.#saveMetaCache(mergedOut, stamp);
    return mergedOut;
  }

  /**
   * 异步分片版 list()：全程异步 I/O（有界并行度 32 + 时间片让出 + size/mtime 增量元数据缓存），
   * 防止千级会话冷扫阻塞 /api/health 与 SSE 实时推送，并内置单飞行去重（含 fresh）。
   */
  async listAsync(opts) {
    const o = opts || {};
    const fresh = Boolean(o.fresh);
    const now = Date.now();
    if (!fresh && this.listCache && now - this.listAt < 30000) return this.listCache;

    if (!fresh && this._listInflight) return this._listInflight;
    if (fresh && this._listFreshInflight) return this._listFreshInflight;

    const run = (async () => {
      const startGen = this._listGen;
      const { stamp, names } = await this.#rootStampAndNamesAsync();
      if (!fresh && stamp && this.metaStamp === stamp && this.listCache) {
        this.listAt = Date.now();
        return this.listCache;
      }
      if (!fresh) {
        const cached = await this.#loadMetaCacheAsync(stamp);
        if (cached) {
          this.#hydrateMetaByName(cached, true);
          if (!this._closed && this._listGen === startGen) {
            this.listCache = cached;
            this.listAt = Date.now();
            this.metaStamp = stamp;
          }
          return (!this._closed && this._listGen !== startGen && Array.isArray(this.listCache))
            ? this.listCache
            : cached;
        }
      }
      if (!Array.isArray(names) || names.length === 0) {
        if (!this._closed && this._listGen === startGen) {
          this._metaByName.clear();
          this.listCache = [];
          this.listAt = Date.now();
          this.metaStamp = stamp;
        }
        return (!this._closed && this._listGen !== startGen && Array.isArray(this.listCache))
          ? this.listCache
          : [];
      }
      if (this._metaByName.size === 0) {
        this.#hydrateMetaByName(await this.#loadMetaCandidatesAsync(), false);
      }
      if (this._listGen === startGen) {
        const alive = new Set(names);
        for (const k of this._metaByName.keys()) {
          if (!alive.has(k)) this._metaByName.delete(k);
        }
      }
      const out = [];
      const BATCH = 32;
      const YIELD_MS = 8;
      let lastYield = Date.now();
      for (let base = 0; base < names.length; base += BATCH) {
        if (this._closed) break;
        const slice = names.slice(base, base + BATCH);
        const batchMetas = await Promise.all(slice.map((name) => this.#metaOfIncrementalAsync(name)));
        for (const m of batchMetas) {
          if (m) out.push(m);
        }
        if (base + BATCH < names.length && Date.now() - lastYield >= YIELD_MS) {
          await yieldToLoop();
          lastYield = Date.now();
        }
      }
      out.sort((a, b) => b.mtime - a.mtime);
      const mergedOut = this.#applyOverlayToList(out);
      if (!this._closed && this._listGen === startGen) {
        this.listCache = mergedOut;
        this.listAt = Date.now();
        this.metaStamp = stamp;
        await this.#saveMetaCacheAsync(mergedOut, stamp);
        return mergedOut;
      }
      // 扫描期间并发发生了 create/append/updateSessionMeta/remove，严禁用旧快照覆盖 listCache / metaStamp / 盘上缓存
      return Array.isArray(this.listCache) ? this.listCache : mergedOut;
    })();

    if (fresh) {
      this._listFreshInflight = run;
      try { return await run; } finally {
        if (this._listFreshInflight === run) this._listFreshInflight = null;
      }
    }
    this._listInflight = run;
    try { return await run; } finally {
      if (this._listInflight === run) this._listInflight = null;
    }
  }

  /**
   * 轻量只读会话头（仅读首行 <= 4KB + fstat，绝不整读几百 MB 的 frames.jsonl）。
   * 返回 { header, bytes, mtime } 或 null（会话不存在）。
   */
  readHeader(id) {
    const f = path.join(this.dir(id), 'frames.jsonl');
    const cached = this.cache.get(id);
    if (cached && cached.header) {
      const st = this.#stamp(id);
      if (st === null) return null;
      if (cached.stamp === st) {
        cached.used = Date.now();
        return {
          header: cached.header,
          bytes: Number(cached.bytes) || 0,
          mtime: Number(st.split(':')[1]) || Date.now(),
        };
      }
    }
    const got = readFirstLineWithStat(f);
    if (!got) return null;
    let header = null;
    if (got.line) {
      try {
        const h = JSON.parse(got.line);
        if (h && h.type === FRAME.SESSION) header = h;
      } catch { header = null; }
    }
    return { header, bytes: got.size, mtime: got.mtimeMs };
  }

  /** data/sessions 这一层目录的「形状戳」与条目清单（单次 readdirSync，避免冷扫重复枚举）。 */
  #rootStampAndNames() {
    try {
      const st = fs.statSync(this.root);
      const names = fs.readdirSync(this.root);
      return { stamp: names.length + '@' + Math.round(st.mtimeMs), names };
    } catch {
      return { stamp: null, names: [] };
    }
  }

  #rootStamp() {
    return this.#rootStampAndNames().stamp;
  }

  #hydrateMetaByName(entries, overwrite = false) {
    if (!Array.isArray(entries)) return;
    for (const m of entries) {
      if (!m || typeof m.id !== 'string' || !m.id) continue;
      const size = Number(m.bytes);
      const mtimeMs = Number(m.mtime);
      if (!Number.isFinite(size) || !Number.isFinite(mtimeMs)) continue;
      if (!overwrite && this._metaByName.has(m.id)) continue;
      this._metaByName.set(m.id, { meta: { ...m }, size, mtimeMs });
    }
  }

  #parseMetaCacheLines(text) {
    const nl = text.indexOf('\n');
    if (nl < 0) return [];
    const out = [];
    let pos = nl + 1;
    const n = text.length;
    while (pos < n) {
      const e = text.indexOf('\n', pos);
      const end = e < 0 ? n : e;
      if (end > pos) { try { out.push(JSON.parse(text.slice(pos, end))); } catch { /* 坏行跳过 */ } }
      pos = e < 0 ? n : e + 1;
    }
    return out;
  }

  #loadMetaCandidates() {
    try {
      const text = fs.readFileSync(this.#metaCacheFile(), 'utf8');
      return this.#parseMetaCacheLines(text);
    } catch { return []; }
  }

  async #loadMetaCandidatesAsync() {
    try {
      const text = await fs.promises.readFile(this.#metaCacheFile(), 'utf8');
      return this.#parseMetaCacheLines(text);
    } catch { return []; }
  }

  async #rootStampAndNamesAsync() {
    try {
      const [st, names] = await Promise.all([
        fs.promises.stat(this.root),
        fs.promises.readdir(this.root),
      ]);
      return { stamp: names.length + '@' + Math.round(st.mtimeMs), names };
    } catch {
      return { stamp: null, names: [] };
    }
  }

  #metaCacheFile() { return path.join(this.dataDir || path.dirname(this.root), '_sessions.meta.jsonl'); }

  #invalidateMetaCache() {
    this.metaStamp = null;
    if (process.env.AGENT_SOUL_READONLY === '1') return;
    try {
      fs.unlinkSync(this.#metaCacheFile());
    } catch (err) {
      if (!err || err.code !== 'ENOENT') {
        console.warn('[session/store] 失效 _sessions.meta.jsonl 失败:', String((err && err.message) || err).slice(0, 160));
      }
    }
  }

  #applyOverlayToList(list) {
    if (!Array.isArray(list) || list.length === 0) return list;
    const overlayMap = this.#loadOverlayMap();
    if (!overlayMap || overlayMap.size === 0) return list;
    return list.map((item) => {
      if (!item || !item.id) return item;
      const ov = overlayMap.get(item.id);
      if (!ov) return item;
      const nextTitle = (typeof ov.title === 'string' && ov.title.trim()) ? ov.title.trim() : null;
      const nextSource = (typeof ov.source === 'string' && ov.source.trim()) ? ov.source.trim() : null;
      if ((nextTitle === null || nextTitle === item.title) && (nextSource === null || nextSource === item.source)) {
        return item;
      }
      return {
        ...item,
        ...(nextTitle !== null ? { title: nextTitle } : {}),
        ...(nextSource !== null ? { source: nextSource } : {}),
      };
    });
  }

  #parseMetaCacheText(text, stamp) {
    const nl = text.indexOf('\n');
    if (nl < 0) return null;
    const head = JSON.parse(text.slice(0, nl));
    if (!head || head.stamp !== stamp || !Number.isFinite(head.n)) return null;
    const out = [];
    let pos = nl + 1;
    const n = text.length;
    while (pos < n) {
      const e = text.indexOf('\n', pos);
      const end = e < 0 ? n : e;
      if (end > pos) { try { out.push(JSON.parse(text.slice(pos, end))); } catch { /* 坏行跳过 */ } }
      pos = e < 0 ? n : e + 1;
    }
    if (out.length !== head.n) return null;
    return out;
  }

  /** 读清单缓存。戳对不上 / 文件不在 / 读坏 → null（回落到逐目录扫）。 */
  #loadMetaCache(stamp) {
    if (!stamp) return null;
    try {
      const f = this.#metaCacheFile();
      const text = fs.readFileSync(f, 'utf8');
      return this.#parseMetaCacheText(text, stamp);
    } catch { return null; }
  }

  async #loadMetaCacheAsync(stamp) {
    if (!stamp) return null;
    try {
      const f = this.#metaCacheFile();
      const text = await fs.promises.readFile(f, 'utf8');
      return this.#parseMetaCacheText(text, stamp);
    } catch { return null; }
  }

  async #saveMetaCacheAsync(metas, stamp) {
    if (!stamp || process.env.AGENT_SOUL_READONLY === '1' || this._closed) return;
    try {
      const f = this.#metaCacheFile();
      await fs.promises.mkdir(path.dirname(f), { recursive: true });
      const head = JSON.stringify({ v: 1, stamp, n: metas.length, at: new Date().toISOString() });
      const body = metas.map((m) => JSON.stringify(m)).join('\n');
      await fs.promises.writeFile(f, head + '\n' + body, 'utf8');
    } catch { /* ignore */ }
  }

  /**
   * 写清单缓存。写不了不影响正确性 —— 下次照旧逐目录扫。
   *
   * ★ 2026-11-17：这里原本用 setImmediate + promises 异步写，结果实测**一次都没写成**
   *   （文件不存在）—— 因为进程可能在下一拍之前就退出了。清单约 300KB，
   *   同步写实测几毫秒，远低于 200ms 的阻塞红线；**确定性比这几毫秒值钱**。
   */
  #saveMetaCache(metas, stamp) {
    if (!stamp || process.env.AGENT_SOUL_READONLY === '1') return;
    return spanSync('store:#saveMetaCache', () => this.#saveMetaCacheInner(metas, stamp));
  }

  #saveMetaCacheInner(metas, stamp) {
    if (!stamp) return;
    try {
      const f = this.#metaCacheFile();
      fs.mkdirSync(path.dirname(f), { recursive: true });
      const head = JSON.stringify({ v: 1, stamp, n: metas.length, at: new Date().toISOString() });
      const body = metas.map((m) => JSON.stringify(m)).join('\n');
      fs.writeFileSync(f, head + '\n' + body, 'utf8');
    } catch (err) {
      // 写不了就下次再扫 —— 不 throw，记录轻量告警便于排查磁盘权限异常
      console.warn('[session/store] 会话元信息缓存落盘失败:', String((err && err.message) || err).slice(0, 160));
    }
  }

  /** 会话目录 → 一条 meta。不是会话目录 / 坏目录 → null。list 与 buildIndex* 共用一份判定。 */
  #metaFromFirstLine(got) {
    if (!got || !got.line) return null;
    try {
      const h = JSON.parse(got.line);
      if (h.type !== FRAME.SESSION) return null;
      return {
        id: h.id,
        title: typeof h.title === 'string' && h.title.trim() ? h.title.trim() : null,
        source: typeof h.source === 'string' && h.source.trim() ? h.source.trim() : undefined,
        cwd: h.cwd,
        persona: h.persona,
        createdAt: h.t,
        mtime: got.mtimeMs,
        bytes: got.size,
      };
    } catch { return null; }
  }

  #metaOf(name) {
    const f = path.join(this.root, name, 'frames.jsonl');
    const got = readFirstLineWithStat(f);
    const meta = this.#metaFromFirstLine(got);
    if (meta && got) {
      this._metaByName.set(name, { meta: { ...meta }, size: got.size, mtimeMs: got.mtimeMs });
    } else {
      this._metaByName.delete(name);
    }
    return meta;
  }

  async #metaOfAsync(name) {
    const f = path.join(this.root, name, 'frames.jsonl');
    const got = await readFirstLineWithStatAsync(f);
    const meta = this.#metaFromFirstLine(got);
    if (meta && got) {
      this._metaByName.set(name, { meta: { ...meta }, size: got.size, mtimeMs: got.mtimeMs });
    } else {
      this._metaByName.delete(name);
    }
    return meta;
  }

  #metaOfIncremental(name) {
    const prev = this._metaByName.get(name);
    if (prev) {
      const f = path.join(this.root, name, 'frames.jsonl');
      let st = null;
      try { st = fs.statSync(f); } catch { st = null; }
      if (st && st.size === prev.size && st.mtimeMs === prev.mtimeMs) {
        return { ...prev.meta };
      }
      if (!st) {
        this._metaByName.delete(name);
        return null;
      }
    }
    return this.#metaOf(name);
  }

  async #metaOfIncrementalAsync(name) {
    const prev = this._metaByName.get(name);
    if (prev) {
      const f = path.join(this.root, name, 'frames.jsonl');
      let st = null;
      try { st = await fs.promises.stat(f); } catch { st = null; }
      if (st && st.size === prev.size && st.mtimeMs === prev.mtimeMs) {
        return { ...prev.meta };
      }
      if (!st) {
        this._metaByName.delete(name);
        return null;
      }
    }
    return this.#metaOfAsync(name);
  }

  /** 每个会话 index.jsonl 的指纹 size:mtime。缺失记 '0:0'。 */
  #fpNow(metas) {
    const now = {};
    for (const m of metas) {
      try { const st = fs.statSync(path.join(this.dir(m.id), 'index.jsonl')); now[m.id] = st.size + ':' + st.mtimeMs; }
      catch { now[m.id] = '0:0'; }
    }
    return now;
  }

  /**
   * 分块读一个大文本文件。
   *
   * ★★ 2026-11-17（阶段 1）：为什么不是 readFile(path, 'utf8')。
   *   readFile 本身的 I/O 确实是异步的，但那 123.7MB 的 **UTF-8 → UTF-16 解码
   *   是在主线程上一口气做完的**。实测这一下就是 2 秒级的单次阻塞 ——
   *   正好对上 loop-stall.log 里每 30~90 秒一条 2.0~2.5s 的形态。
   *
   *   而它的后果不是「慢」，是**级联**：事件循环停 2 秒 → /api/health 不应答 →
   *   bridge keeper 连续 2 次 miss → 拉起第二个 core → 两个 core 抢同一份
   *   _index.cache 与同一个端口 → 多写者环境 + IO 重载。
   *   所以这里改的不是性能指标，是**那条级联的起点**。
   *
   * ★ 8MB 一块：单块解码实测 < 20ms，远低于 200ms 的阻塞红线。
   *   块与块之间 setImmediate 让出一拍，HTTP 与定时器就有机会插进来。
   */
  async #readTextChunked(file, chunkBytes) {
    const fh = await fs.promises.open(file, 'r');
    try {
      const decoder = new StringDecoder('utf8');
      const size = chunkBytes > 0 ? chunkBytes : 8 * 1024 * 1024;
      const parts = [];
      for (;;) {
        const buf = Buffer.allocUnsafe(size);
        const rd = await fh.read(buf, 0, size, null);
        const n = rd && Number.isFinite(rd.bytesRead) ? rd.bytesRead : 0;
        if (n === 0) break;
        parts.push(decoder.write(buf.subarray(0, n)));
        await new Promise((r) => setImmediate(r));
      }
      parts.push(decoder.end());
      return parts.join('');
    } finally {
      try { await fh.close(); } catch { /* ignore */ }
    }
  }

  /** 缓存文件的一行 → 字段。坏行 → null（当它不存在）。 */
  #splitCacheLine(line) {
    const p = line.split('\u0001');
    if (p.length < 5) return null;
    return { sid: p[0], seq: Number(p[1]), t: Number(p[2]), type: p[3], text: p[4] };
  }

  /**
   * 逐行流式读一个大文本文件：**不把整份内容拼成一个字符串**。
   *
   * ★★ 2026-11-17（阶段 1）：为什么还要再改一版。
   *   #readTextChunked 已经把「一次性解码」拆成 8MB 一块，MAXBLOCK 从 2.3s 降到 ~150ms。
   *   但它最后仍然 parts.join('') —— 123.7MB 的 UTF-8 解码成 **111M 个 UTF-16 字符**，
   *   拼成一整串要一次内存分配 + 一次全量拷贝。实测这一步与「读」和「解析」同量级。
   *   而下游只做一件事：按 '\n' 切行、逐行解析。**整串留到最后那一刻完全没有用处。**
   *
   *   现在：块 → 解码 → 切出完整行 → 立刻交给 onLine → 丢掉。只保留跨块的那半行。
   *   峰值内存从「一个 111M 字符的串 + 245k 行的索引」降到「一个 8MB 块 + 半行 + 索引」。
   *
   * @param {string} file
   * @param {(line:string)=>void} onLine   每一条完整行（不含换行符）
   * @param {number} chunkBytes
   */
  async #scanTextLines(file, onLine, chunkBytes) {
    const fh = await fs.promises.open(file, 'r');
    const decoder = new StringDecoder('utf8');
    const size = chunkBytes > 0 ? chunkBytes : 8 * 1024 * 1024;
    let rest = '';
    let blocks = 0;
    try {
      for (;;) {
        const buf = Buffer.allocUnsafe(size);
        const rd = await fh.read(buf, 0, size, null);
        const n = rd && Number.isFinite(rd.bytesRead) ? rd.bytesRead : 0;
        if (n === 0) break;
        let text = decoder.write(buf.subarray(0, n));
        if (rest) { text = rest + text; rest = ''; }
        let pos = 0;
        for (;;) {
          const nl = text.indexOf('\n', pos);
          if (nl < 0) break;
          if (nl > pos) onLine(text.slice(pos, nl));
          pos = nl + 1;
        }
        // 剩下的半行留到下一块；★ 不能用 slice 长期持有大串，这里已经足够短
        if (pos < text.length) rest = text.slice(pos);
        blocks++;
      }
      const tail = decoder.end();
      if (tail) rest += tail;
      if (rest) onLine(rest);
      return blocks;
    } finally {
      try { await fh.close(); } catch { /* ignore */ }
    }
  }

  /**
   * 缓存行的**就地**解析：用 indexOf 找 4 个分隔符，不 split 出中间数组。
   *
   * ★★ 2026-11-17（阶段 1）实测（123.7MB / 248,537 行，同一台机器）：
   *     line.split('\u0001')  601 ms   ← 每行都建一个 5 元素的数组
   *     indexOf 逐段切         219 ms   ← 不建中间数组
   *   差 382ms，纯属白付。行格式是固定的 5 段，用不着通用 split。
   *
   * @returns {{sid:string,seq:number,t:number,type:string,text:string}|null}
   */
  #parseCacheLineFast(line) {
    const end = line.length;
    const a = line.indexOf('\u0001');
    if (a <= 0) return null;
    const b = line.indexOf('\u0001', a + 1);
    if (b < 0) return null;
    const c = line.indexOf('\u0001', b + 1);
    if (c < 0) return null;
    const d = line.indexOf('\u0001', c + 1);
    if (d < 0 || d > end) return null;
    return {
      sid: line.slice(0, a),
      seq: Number(line.slice(a + 1, b)),
      t: Number(line.slice(b + 1, c)),
      type: line.slice(c + 1, d),
      text: line.slice(d + 1),
    };
  }

  /**
   * 建内存索引（懒建，第一次检索时触发）。
   * ★ 只读 index.jsonl，不碰 frames.jsonl —— 后者体积大得多。
   * ★★ 这是**同步**版：整块跑完，跑的那几秒里事件循环是死的。
   *   启动期请用 buildIndexAsync —— 否则关窗请求（POST /api/shutdown）
   *   在这几秒里根本进不来，壳等不到就强杀，索引缓存跟着一起没写，
   *   下次启动又是全量重建。这条闭环就是「关了再开还是慢」的真身。
   */
  buildIndex() {
    if (this.ixBuilt) return this.ix.size;
    this.ixBuildToken++;      // ★ 抢跑：正在分片建库的那一路看见令牌变了会让步
    this.ix.clear();

    const metas = this.list();
    const now = this.#fpNow(metas);

    // ① 试缓存
    let fp = null;
    try { fp = JSON.parse(fs.readFileSync(this.fpFile, 'utf8')); } catch {}
    if (fp && fs.existsSync(this.cacheFile)) {
      const t = Date.now();
      try {
        const buf = fs.readFileSync(this.cacheFile, 'utf8');
        let same = 0;
        for (const line of buf.split('\n')) {
          if (!line) continue;
          const r = this.#splitCacheLine(line);
          if (!r) continue;
          if (fp[r.sid] !== now[r.sid]) continue;   // 变过的会话，这行不可信
          let a = this.ix.get(r.sid);
          if (!a) { a = []; this.ix.set(r.sid, a); }
          a.push({ seq: r.seq, t: r.t, type: r.type, text: r.text, tl: null });
          same++;
        }
        // 只重读变过 / 没出现过的会话
        // ★ 不要加 !this.ix.has(m.id)：空会话（0 帧）在缓存里本来就没有行，
        //   那会把 446 个空会话全判成「没出现过」而重读一遍。
        const need = metas.filter(m => fp[m.id] !== now[m.id]);
        for (const m of need) this.#readOne(m.id);
        // 缓存里没有的会话（空索引）也要建空数组，不然 searchAll 遍历不到
        for (const m of metas) if (!this.ix.has(m.id)) this.ix.set(m.id, []);
        this.ixBuilt = true;
        this.ixCacheMs = Date.now() - t;
        this.ixReused = same;
        this.ixReindexed = need.length;
        return this.ix.size;
      } catch { this.ix.clear(); }
    }

    // ② 全量建
    for (const m of metas) this.#readOne(m.id);
    this.ixBuilt = true;
    this.ixCacheMs = 0;
    this.ixReused = 0;
    this.ixReindexed = metas.length;
    // ★ 全量建完之后不立刻写缓存 —— 71MB 要 4 秒，会拖慢首次启动。
    //   标脏，等进程退出时 closeAll / saveIndexCache 再写。
    this.ixDirty = true;
    return this.ix.size;
  }

  /**
   * 分片版 buildIndex —— **同样的输入产出同样的索引**，只是在项与项之间让出事件循环。
   *
   * ★ 为什么必须有它（2026-11-10 实证）：
   *   data/shutdown.log 里有一行 {reason:"shell:timeout", graceful:false, httpDrained:false}。
   *   链子是这样的：首次启动 → 同步 buildIndex 读 84MB 缓存 / 扫 1000+ 会话，
   *   事件循环被占住 3–40 秒 → 用户这时候关窗口 → 壳 POST /api/shutdown，
   *   但 HTTP 处理不到 → 壳 10 秒超时 → TerminateProcess → closeAll() 与
   *   saveIndexCache() 都没执行 → 下次启动还是全量重建。
   *   **慢导致了关窗失败，关窗失败又导致了下次还慢。**
   *
   * ★ 只让出、不改语义：步骤顺序、指纹判定、行的构造方式与同步版逐条对应，
   *   「哪些会话重读」「哪些行采用」「末尾补空数组」一字不差。
   *
   * ★ 为什么用 setImmediate 而不是 setTimeout(0)：setImmediate 走 check 阶段，
   *   让出一次只花几十微秒；Windows 上 setTimeout(0) 有 ~1ms 的定时器粒度，
   *   几百次让出就是几百毫秒。
   *
   * @param {object} [opts]
   * @param {number} [opts.yieldMs=8] 攒够多少毫秒的活就让出一次
   * @returns {Promise<{size:number, aborted:boolean, yields:number, phases:object}>}
   */
  async buildIndexAsync(opts) {
    const o = opts || {};
    const yieldMs = Number(o.yieldMs) > 0 ? Number(o.yieldMs) : 8;
    if (this._closed) return { size: this.ix.size, aborted: true, yields: 0, phases: {}, why: 'closed' };
    if (this.ixBuilt) return { size: this.ix.size, aborted: false, yields: 0, phases: {} };
    if (this.ixBuilding) return this.ixBuilding;   // 同时只允许一路在分片建
    if (!o.force && this.kernel && typeof this.kernel.isReady === 'function' && this.kernel.isReady()) {
      return { size: 0, delegatedToRust: true, yields: 0, phases: {} };
    }

    const run = (async () => {
      const token = ++this.ixBuildToken;
      const t0 = Date.now();
      const phases = {};
      let yields = 0;
      let last = Date.now();

      // 让出一次；返回 false 表示「该放弃了」（有同步建库抢先建完）
      // ★★ 2026-11-17 修一个记账 bug：原来 last 是跨 phase 共享的，
      //   于是「stat 段」的耗时会把 cache 段尾部算进来，而 readOne 段（只有 4 个会话）
      //   被算成 2,026ms —— 那不是它慢，是账记串了。
      //   现在的口径：每段自己记（段结束时间 − 段开始时间），让出的时间不再重复计入。
      //   ★ 留着 yields 与 last 只为控制让出节奏，不再当计时器。
      const pace = async (phase) => {
        if (this._closed || this.ixBuildToken !== token || this.ixBuilt) return false;
        if (Date.now() - last < yieldMs) return true;
        await yieldToLoop();
        yields++;
        last = Date.now();
        return !this._closed && this.ixBuildToken === token && !this.ixBuilt;
      };
      const stop = (why) => ({ size: this.ix.size, aborted: true, yields, phases, why });

      // ★ 暂存 —— 中途有同步 buildIndex 抢跑时，它建它自己的 this.ix，
      //   我们这份没人看见过的半成品直接丢掉即可：谁也不会读到「半个索引」。
      const ix = new Map();

      // ① 会话清单（全异步，不阻塞主事件循环）
      let tp = Date.now();
      let metas;
      const fromMem = (!o.fresh && this.listCache && Date.now() - this.listAt < 30000) ? this.listCache : null;
      if (fromMem) metas = fromMem;
      else {
        metas = await this.listAsync({ fresh: Boolean(o.fresh) });
        if (this._closed || this.ixBuildToken !== token || this.ixBuilt) return stop('list');
      }
      phases.scan = Date.now() - tp;

      // ② 指纹（控制 16 并发避免把 4 线程 libuv 池占满影响 HTTP 静态文件/健康响应）
      tp = Date.now();
      const now = {};
      {
        const BATCH = 16;
        for (let base = 0; base < metas.length; base += BATCH) {
          const slice = metas.slice(base, base + BATCH);
          const got = await Promise.all(slice.map(async (m) => {
            try {
              const st = await fs.promises.stat(path.join(this.dir(m.id), 'index.jsonl'));
              return st.size + ':' + st.mtimeMs;
            } catch { return '0:0'; }
          }));
          for (let j = 0; j < slice.length; j++) now[slice[j].id] = got[j];
          if (!(await pace('stat'))) return stop('stat');
        }
      }
      phases.stat = Date.now() - tp;

      // ③ 试缓存（异步读取，不阻塞主线程）
      tp = Date.now();
      let fp = null;
      try { fp = JSON.parse(await fs.promises.readFile(this.fpFile, 'utf8')); } catch {}
      const hasCacheFile = fp ? Boolean(await fs.promises.stat(this.cacheFile).catch(() => null)) : false;
      if (fp && hasCacheFile) {
        let same = 0, k = 0, aborted = false;
        // ★★ 2026-11-17（阶段 1）：逐行流式，不再把 111M 字符拼成一整串（理由见 #scanTextLines）。
        //   顺带：这里原来又做了一次 text.toLowerCase() —— 24.5 万行。
        //   建库时的小写是白费的（只有检索时才用），已经改成 tl: null 按需算，
        //   但这一处上一轮的正则漏了它。现在一并修掉。
        const __t0 = Date.now();
        try {
          await this.#scanTextLines(this.cacheFile, (line) => {
            if (!line) return;
            const r = this.#parseCacheLineFast(line);
            if (r && fp[r.sid] === now[r.sid]) {
              let a = ix.get(r.sid);
              if (!a) { a = []; ix.set(r.sid, a); }
              a.push({ seq: r.seq, t: r.t, type: r.type, text: r.text, tl: null });
              same++;
            }
            k++;
          }, 8 * 1024 * 1024);
        } catch { same = -1; }
        if (same >= 0) {
          // ★ 桩：本段超过 200ms 就记一笔（sync-timer 的 span 自己判阈值，
          //   这里包一个空函数只为把「一段结束了」告诉它 —— 实测口径见 sync-spans.log）
          if (Date.now() - __t0 >= 200) spanSync('store:buildIndex:cache(measured)', () => { /* 已量过，这里只落一行 */ });
          phases.cache = Date.now() - tp;

          // ④ 只重读变过 / 没出现过的会话
          tp = Date.now();
          const need = metas.filter(m => fp[m.id] !== now[m.id]);
          for (const m of need) {
            const ok = await this.#readOneAsync(m.id, ix, pace);
            if (ok === false) return stop('reread');
            if (!(await pace('reread'))) return stop('reread');
          }
          phases.reread = Date.now() - tp;

          for (const m of metas) if (!ix.has(m.id)) ix.set(m.id, []);
          if (this._closed || this.ixBuildToken !== token) return stop('raced');   // 中途有人同步建完了
          this.ix = ix;
          this.ixBuilt = true;
          this.ixCacheMs = Date.now() - t0;
          this.ixReused = same;
          this.ixReindexed = need.length;
          return { size: this.ix.size, aborted: false, yields, phases };
        }
      }

      // ⑤ 全量建
      tp = Date.now();
      for (const m of metas) {
        const ok = await this.#readOneAsync(m.id, ix, pace);
        if (ok === false) return stop('full');
        if (!(await pace('full'))) return stop('full');
      }
      phases.full = Date.now() - tp;
      if (this._closed || this.ixBuildToken !== token) return stop('raced');
      this.ix = ix;
      this.ixBuilt = true;
      this.ixCacheMs = 0;
      this.ixReused = 0;
      this.ixReindexed = metas.length;
      this.ixDirty = true;
      return { size: this.ix.size, aborted: false, yields, phases };
    })();

    this.ixBuilding = run;
    try { return await run; } finally { this.ixBuilding = null; }
  }

  /** 读一个会话的 index.jsonl 进内存（同步）。target 缺省 this.ix —— 分片版传暂存表。 */
  #readOne(id, target) {
    const rows = [];
    const f = path.join(this.dir(id), 'index.jsonl');
    try {
      for (const line of fs.readFileSync(f, 'utf8').split('\n')) {
        if (!line) continue;
        try {
          const r = JSON.parse(line);
          const txt = String(r.text || '');
          rows.push({ seq: r.seq, t: r.t, type: r.type, text: txt, tl: null });
        } catch { /* skip */ }
      }
    } catch { /* 没有索引文件 */ }
    (target || this.ix).set(id, rows);
  }

  /** 分片版 #readOne：读文件走异步 I/O，解析按块让出。checkpoint 返回 false → 放弃。 */
  async #readOneAsync(id, target, checkpoint) {
    const f = path.join(this.dir(id), 'index.jsonl');
    const rows = [];
    let txt = null;
    // ★★ 2026-11-17（阶段 1）：慢读留痕。
    //   loop-stall.log 里启动后稳定出现一条 1,300~1,400ms 的阻塞，而它就是建库期。
    //   嫌疑是「某个大会话的 index.jsonl 一次性解码」。这条日志极便宜，
    //   而且能在下一次复现时**直接指名道姓**，不用再猜。
    //   ★ 只记 >500ms 的，正常读一个 index.jsonl 是 1~20ms，不会刷屏。
    const tRead = Date.now();
    try { txt = await fs.promises.readFile(f, 'utf8'); } catch { txt = null; }
    const readMs = Date.now() - tRead;
    if (readMs > 500) {
      try {
        const sz = txt == null ? 0 : txt.length;
        this.slowReads = this.slowReads || [];
        this.slowReads.push({ id, ms: readMs, chars: sz, at: new Date().toISOString() });
        if (this.slowReads.length > 50) this.slowReads.shift();
        if (typeof console !== 'undefined' && console.warn) {
          console.warn('[索引] 慢读 ' + id.slice(0, 20) + ' ' + readMs + 'ms · ' + (sz / 1048576).toFixed(1) + 'MB');
        }
      } catch { /* 记账失败不影响建库 */ }
    }
    if (txt != null) {
      let pos = 0;
      const n = txt.length;
      let k = 0;
      while (pos < n) {
        const nl = txt.indexOf('\n', pos);
        const end = nl < 0 ? n : nl;
        const line = end > pos ? txt.slice(pos, end) : '';
        pos = nl < 0 ? n : nl + 1;
        if (!line) continue;
        try {
          const r = JSON.parse(line);
          const t = String(r.text || '');
          rows.push({ seq: r.seq, t: r.t, type: r.type, text: t, tl: null });
        } catch { /* skip */ }
        if ((++k & 255) === 0 && checkpoint) { if (!(await checkpoint('readOne'))) return false; }
      }
    }
    target.set(id, rows);
    return true;
  }

  /** 缓存文件里的一行 —— 同步版与分片版共用，保证两边字节一致 */
  #cacheLine(id, r) {
    return [id, r.seq, r.t, r.type, String(r.text || '').replace(/[\n\r\u0001]/g, ' ')].join('\u0001');
  }

  /** 落盘索引缓存（脏的时候才写） */
  #saveIndex() {
    return spanSync('store:#saveIndex', () => this.#saveIndexInner());
  }

  #saveIndexInner() {
    const metas = this.list();
    const fp = {};
    let rowsOut = 0;
    // 2026-11-17 (stage 1): stream the write, do not build one giant string.
    //
    // Measured on 250,898 rows / 107.1M chars, same machine:
    //   build parts array   519 ms
    //   parts.join()        149 ms   <- one 107M-char allocation + full copy
    //   writeFileSync       489 ms
    // The first two (668 ms) are pure CPU inside the event loop; fs-watch
    // cannot see them (not fs calls) - that is half of the 1,473 ms stall
    // recorded in loop-stall.log.
    //
    // Now: accumulate 4MB, write it, continue. Same total time, but the
    // longest continuous occupancy drops from 668 ms to tens of ms, and peak
    // memory drops from a 107M-char string to one 4MB buffer.
    // Byte output is identical (rows joined by newline, no trailing newline).
    try {
      const fd = fs.openSync(this.cacheFile, 'w');
      try {
        const CHUNK = 4 * 1024 * 1024;
        let buf = '';
        let first = true;
        for (const m of metas) {
          const f = path.join(this.dir(m.id), 'index.jsonl');
          try { const st = fs.statSync(f); fp[m.id] = st.size + ':' + st.mtimeMs; } catch { fp[m.id] = '0:0'; }
          const rows = this.ix.get(m.id) || [];
          for (const r of rows) {
            buf += (first ? '' : "\n") + this.#cacheLine(m.id, r);
            first = false;
            rowsOut++;
            if (buf.length >= CHUNK) { fs.writeSync(fd, buf); buf = ''; }
          }
        }
        if (buf.length) fs.writeSync(fd, buf);
      } finally {
        try { fs.closeSync(fd); } catch { /* ignore */ }
      }
      fs.writeFileSync(this.fpFile, JSON.stringify(fp), 'utf8');
      this.ixDirty = false;
      return rowsOut;
    } catch (e) {
      return 0;
    }
  }
  /**
   * 分片版 saveIndexCache —— **产物与同步版逐字节一致**，只是不占住事件循环。
   *
   * ★ 为什么需要它：启动期 warmup 在「建完索引」之后要写一次缓存（这是下次启动快的
   *   唯一保证）。实测 320k 行 / 98MB，同步写要 2–4 秒 —— 用户正好在这几秒里关窗的话，
   *   POST /api/shutdown 又进不来。把「建库」修好只解决一半：写缓存是同一条路上的另一半。
   *
   * ★ 与同步版的差别只有两处：① 行是分批拼的；② 文件用异步 fd 分批写。
   *   行的格式、行的顺序、fp 的序列化方式全都一样。验收办法：两边对同一份数据各跑一遍，
   *   _index.cache 与 _index.fp 的 sha256 必须相同。
   *
   * @param {object} [opts]
   * @param {number} [opts.yieldMs=8] 攒够多少毫秒就让出一次
   * @param {number} [opts.chunkBytes=4194304] 每次写多少字节
   * @returns {Promise<number>} 写出的行数（0 = 没写）
   */
  async saveIndexCacheAsync(opts) {
    const o = opts || {};
    if (!this.ixBuilt || !this.ixDirty) return 0;
    // ★★ 2026-11-17：内容没变就别写那 124MB
    const stamp = this.#ixContentStamp();
    if (this.#savedStamp() === stamp) {
      this.ixDirty = false;
      return 0;
    }
    const yieldMs = Number(o.yieldMs) > 0 ? Number(o.yieldMs) : 8;
    const chunkBytes = Number(o.chunkBytes) > 0 ? Number(o.chunkBytes) : 4194304;

    const revAtStart = this.ixRev || 0;
    let last = Date.now();
    const pace = async () => {
      if (Date.now() - last < yieldMs) return;
      await yieldToLoop();
      last = Date.now();
    };

    const metas = this.list();
    const fp = {};
    let fh = null;
    try {
      fh = await fs.promises.open(this.cacheFile, 'w');
      let buf = '';
      let first = true;
      let rowsOut = 0;
      for (const m of metas) {
        const f = path.join(this.dir(m.id), 'index.jsonl');
        try { const st = fs.statSync(f); fp[m.id] = st.size + ':' + st.mtimeMs; } catch { fp[m.id] = '0:0'; }
        const rows = this.ix.get(m.id) || [];
        for (const r of rows) {
          // ★ 不在结尾多写换行 —— 与同步版 parts.join('\n') 的字节完全一致
          buf += (first ? '' : '\n') + this.#cacheLine(m.id, r);
          first = false;
          rowsOut++;
          if (buf.length >= chunkBytes) { await fh.write(buf); buf = ''; await pace(); }
        }
      }
      if (buf.length) await fh.write(buf);
      await fh.close();
      fh = null;
      await fs.promises.writeFile(this.fpFile, JSON.stringify(fp), 'utf8');
      // ★ 写的过程中有新帧进来（写路径会 push 进内存索引）→ 保持脏，让退出时再写一次
      this.ixDirty = (this.ixRev || 0) !== revAtStart;
      this.#writeStamp(stamp);
      return rowsOut;
    } catch (e) {
      try { if (fh) await fh.close(); } catch { /* ignore */ }
      return 0;
    }
  }

  /**
   * 索引内容的**内容指纹** —— 用它判断「磁盘上那份是不是已经就是这份」。
   *
   * ★★ 2026-11-17（阶段 1）：为什么需要。
   *   退出路径（flushStoreSync）调 saveIndexCache()，只要 ixDirty 就**整份重写 124MB**。
   *   而「脏」的含义只是「建库之后有新帧进来」—— 哪怕只来了 4 帧，也要重写 124MB。
   *   用户关窗那一刻正是最不该让磁盘忙起来的时候。
   *
   *   指纹怎么算：会话数 + 总行数 + 每个会话的行数 + 最大 seq。
   *   它不保证「逐字节相同」（正文改了但行数没变就看不出来），所以**只用它来跳过写**，
   *   绝不用它来判定「缓存可用」—— 后者仍然逐行比 size:mtime 指纹（那是可靠的）。
   *   ★ 这个方向是安全的：判错了顶多白写一次（回到原来的行为），不会漏数据。
   */
  #ixContentStamp() {
    let rows = 0, maxSeq = 0, sessions = 0;
    for (const [id, arr] of this.ix) {
      sessions++;
      rows += arr.length;
      for (let i = arr.length - 1; i >= 0; i--) {
        const q = arr[i] && arr[i].seq;
        if (typeof q === 'number' && q > maxSeq) maxSeq = q;
        break;
      }
    }
    // ★★★ 2026-11-17（阶段 1）：**行数按 2,000 分桶，不再精确比。**
    //
    //   为什么要放宽：精确比意味着「soul-sync 写进 5 帧」→ stamp 变 → 退出时整份重写
    //   124MB（2.5~3.1 秒全在事件循环里）。实测每次退出都这样。
    //
    //   放宽之后：写几帧**不再触发重写**，要累积到 2,000 帧才写一次。
    //   ★ 正确性由 fp 兜住，不靠这个 stamp：
    //     磁盘上的 _index.fp 记的是「写那份缓存时每个会话的 index.jsonl 指纹」。
    //     缓存没更新 → fp 也就没更新 → 下次启动时那批会话 fp ≠ now，
    //     会被**逐行丢弃 + 从 index.jsonl 重读**（实测 4 个会话 100ms，大会话 171ms）。
    //     也就是说：**跳过写不会丢数据，只是把成本挪到下次启动的重读上**。
    //   ★ 这是一个明确的取舍：拿「下次启动多读几个会话」换「这次退出不卡 3 秒」。
    //     退出那一刻正是用户关窗的时候，而那点重读发生在 warmup 里、不挡请求。
    // ★ maxSeq 也去掉 —— 实测它每次都变（soul-sync 写的帧 seq 一直在涨），
    //   留着它等于每轮都触发重写。本项目是**只追加**，不存在「行数不变但内容被覆盖」的情形，
    //   所以 sessions + 分桶行数 足够判断「值不值得重写这一趟」。
    //   ★ 再次强调：这里判错**不会丢数据**，只影响「下次启动要重读几个会话」。
    const rowBuckets = Math.floor(rows / 2000);
    return sessions + '/' + rowBuckets;
  }

  /** 上一份写到磁盘时的内容指纹（跨进程没意义 —— 每次启动重算，见 #loadIndexStamp） */
  #savedStamp() {
    try { return fs.readFileSync(this.cacheFile + '.stamp', 'utf8').trim(); } catch { return null; }
  }

  #writeStamp(stamp) {
    try { fs.writeFileSync(this.cacheFile + '.stamp', stamp, 'utf8'); } catch (err) {
      console.warn('[session/store] 索引指纹 stamp 落盘失败:', String((err && err.message) || err).slice(0, 160));
    }
  }

  /** 存索引（外部在退出前调） */
  saveIndexCache() {
    if (!this.ixBuilt || !this.ixDirty) return 0;
    // ★★ 2026-11-17：内容没变就别写那 124MB（理由见 #ixContentStamp）。
    const stamp = this.#ixContentStamp();
    if (this.#savedStamp() === stamp) {
      this.ixDirty = false;
      return 0;
    }
    try {
      const n = this.#saveIndex();
      this.#writeStamp(stamp);
      return n;
    } catch (err) {
      console.warn('[session/store] 索引缓存保存失败:', String((err && err.message) || err).slice(0, 160));
      return 0;
    }
  }

  /** 追加一帧到内存索引（写路径顺手调） */
  #ixPush(id, row) {
    this.ixRev = (this.ixRev || 0) + 1; // 记账：分片写缓存时用它判「这期间有没有新帧」
    if (!this.ixBuilt) return;          // 还没建就不管，建的时候会读到
    const a = this.ix.get(id);
    const txt = String(row.text || '');
    if (!a) { this.ix.set(id, [{ seq: row.seq, t: row.t, type: row.type, text: txt, tl: null }]); return; }
    a.push({ seq: row.seq, t: row.t, type: row.type, text: txt, tl: null });
  }

  /**
   * 缓存淘汰 —— 超过上限就按「最久没被读过」丢掉。
   * ★ 为什么必须有：不加限制时，扫一遍 1006 个会话就把 15.9 万帧连原文塞满堆，
   *   Node 直接 OOM（实测 512MB heap limit 打爆）。
   *   宿主那边也一样 —— 一个 soul_recall 扫全库就会把进程搞死。
   */
  #evict() {
    let totalBytes = 0;
    for (const v of this.cache.values()) totalBytes += Number(v && v.bytes) || 0;
    if (this.cache.size <= this.maxCache && totalBytes <= this.maxCacheBytes) return;
    const order = [];
    for (const [k, v] of this.cache) {
      order.push({ k, used: v.used || (v.header && v.header.t) || 0, bytes: Number(v && v.bytes) || 0 });
    }
    order.sort((a, b) => a.used - b.used);
    for (const d of order) {
      if (this.cache.size <= this.maxCache && totalBytes <= this.maxCacheBytes) break;
      const h = this.fds.get(d.k + ':frames');
      if (h) { try { fs.closeSync(h.fd); } catch {} this.fds.delete(d.k + ':frames'); }
      const h2 = this.fds.get(d.k + ':index');
      if (h2) { try { fs.closeSync(h2.fd); } catch {} this.fds.delete(d.k + ':index'); }
      this.cache.delete(d.k);
      totalBytes -= d.bytes;
    }
  }

  /**
   * Snapshot a bounded set of sequence numbers (or just count valid frames).
   * Read each session once and release each unmatched frame immediately.
   * Sparse sequence numbers and malformed lines forbid inferring the total
   * from the last seq. File changes during a scan invalidate the result.
   */
  async selectFrames(id, sequenceNumbers = [], { preview = false } = {}) {
    if (typeof id !== 'string' || !id || id === '.' || id === '..' ||
        /[\\/:\0]/u.test(id) || !Array.isArray(sequenceNumbers) || sequenceNumbers.length > 4096) {
      throw Object.assign(new Error('会话或帧范围无效'),{code:'INVALID_SESSION_SELECTION'});
    }
    const wanted = new Set(sequenceNumbers.filter(Number.isSafeInteger));
    const file = path.join(this.dir(id), 'frames.jsonl');
    const stamp = async () => {
      try {
        if (!(await fs.promises.lstat(this.dir(id))).isDirectory()) return null;
        const st = await fs.promises.lstat(file);
        if (!st.isFile()) return null;
        return [st.dev, st.ino, st.size, st.mtimeMs, st.ctimeMs].join(':');
      } catch (error) {
        if (error.code === 'ENOENT') return null;
        throw error;
      }
    };
    for (let pass=0; pass<2; pass++) {
      const before = await stamp();
      if (!before) return null;
      const known = this.frameCountByStamp.get(id);
      if (!wanted.size && known?.stamp === before) return {count:known.count, frames:[]};
      const matches = [], seen = new Set();
      let count = 0;
      await this.#scanTextLines(file, line => {
        let frame;
        try { frame = JSON.parse(line); } catch { return; }
        if (!frame || typeof frame !== 'object' || Array.isArray(frame)) return;
        count++;
        if (!wanted.has(frame.seq)) return;
        if (seen.has(frame.seq)) throw Object.assign(new Error('同一会话的序号重复，无法确定原件'),{code:'AMBIGUOUS_FRAME'});
        seen.add(frame.seq);
        matches.push(preview ? {
          seq:frame.seq, type:frame.type,
          text:String(frame.content || frame.text || frame.name || frame.message || '').slice(0,160),
        } : frame);
      }, 256 * 1024);
      if (before === await stamp()) {
        if (this.frameCountByStamp.size >= 256) this.frameCountByStamp.delete(this.frameCountByStamp.keys().next().value);
        this.frameCountByStamp.set(id,{stamp:before,count});
        return {count,frames:matches};
      }
    }
    throw Object.assign(new Error('会话在读取时持续变化，请重新读取'),{code:'SESSION_CHANGED'});
  }

  /** 文件指纹：size + mtime。★ 用来发现「别的进程写了这个会话」 */
  #stamp(id) {
    try {
      const st = fs.statSync(path.join(this.dir(id), 'frames.jsonl'));
      return st.size + ':' + st.mtimeMs;
    } catch { return null; }
  }

  /**
   * 读一个会话的全部帧（带缓存的）。
   * ★ 必须能发现外部变更 —— 挂载模式下宿主和 agent-soul 是两个进程，共写同一目录。
   *   每次 load 只做一次 stat，比「永不检测」只贵一点点，比「每次全读」便宜得多。
   */
  /**
   * 把整个会话装进内存（frames 全量）。
   *
   * ★★★ 2026-11-17（阶段 1）：这个方法是**已知的最大单次阻塞源**，实测：
   *   347.7MB 容器 → **5,411 ms**（70,263 帧）
   *   104.3MB 容器 → **1,506 ms**（20,059 帧）
   *   它用 readFileSync 整读 + 逐行 JSON.parse，全都同步。
   *
   *   我**没有**改它的语义（太多调用方依赖「拿到全部帧」），但加了两件东西：
   *   ① 超过阈值时记一行（data/fs-slow.log）——「谁让它慢了」必须看得见，
   *      而不是让下一次抱怨「又卡了几秒」时没人知道原因；
   *   ② 把读文件那一步包成 span，这样它自己会出现在同步段桩里。
   *   ★ 真正的修法是**不要整读**（按 seq 区间取、或建内存外的索引），
   *     那是下一步的事，不该在没有调用方清单的时候顺手改。
   */
  load(id) {
    const stamp = this.#stamp(id);
    if (stamp === null) return null;
    const cached = this.cache.get(id);
    if (cached && cached.stamp === stamp) { cached.used = Date.now(); return cached; }
    const f = path.join(this.dir(id), 'frames.jsonl');
    const frames = [];
    const __t0 = Date.now();
    let __size = 0;
    try { __size = fs.statSync(f).size; } catch { /* 读不到就让下面的 readFileSync 抛 */ }
    if (__size >= 8 * 1048576) {
      try {
        let __stack = '';
        try { __stack = String(new Error().stack || '').split('\n').slice(2, 5).map((l) => l.trim().replace(/^at\s+/, '').replace(/^.*agent-soul[\\/]/, '')).join(' <- '); } catch { /* ignore */ }
        appendWithRotate(path.join(path.dirname(this.root), 'fs-slow.log'), JSON.stringify({
          at: new Date().toISOString(), fn: 'store.load', path: id.slice(0, 40),
          sizeMB: Math.round(__size / 1048576), pid: process.pid, stack: __stack.slice(0, 320),
        }) + '\n');
      } catch { /* 记不进去不影响 */ }
    }
    for (const line of fs.readFileSync(f, 'utf8').split('\n')) {
      if (!line.trim()) continue;
      try { frames.push(JSON.parse(line)); } catch { /* 坏行跳过，不中断 */ }
    }
    const header = frames[0] && frames[0].type === FRAME.SESSION ? frames[0] : null;
    if (header && !header.title) {
      const ov = this.#loadOverlayMap().get(id);
      if (ov && typeof ov.title === 'string' && ov.title.trim()) {
        header.title = ov.title.trim();
      }
    }
    const nextSeq = frames.length ? frames[frames.length - 1].seq + 1 : 1;
    const entry = { header, frames, nextSeq, stamp: this.#stamp(id), bytes: __size, used: Date.now() };
    // 单容器超过 maxCacheItemBytes（默认 16MB）时返回完整结果但不长期滞留 V8 堆缓存
    if (__size < this.maxCacheItemBytes) {
      this.cache.set(id, entry);
      this.#evict();
    }
    return entry;
  }

  /**
   * 轻量尾读最近 n 帧（含 header），绝不整读几百 MB 的 frames.jsonl。
   * @returns {{ header: object|null, frames: Array<object>, truncated: boolean, totalBytes: number }|null}
   */
  // Archive reads must never reuse a live cache or fall back to the live path.
  tailFrames(id, n = 200, archived = false) {
    const limit = Math.max(1, Math.min(2000, Number(n) || 200));
    let f;
    if (archived) {
      const { rootAbs, targetAbs } = this.#resolveSafeSessionDir(this.archiveRoot, id);
      f = path.join(targetAbs, 'frames.jsonl');
      try {
        this.#assertNotSymlink(rootAbs, '归档根目录');
        this.#assertNotSymlink(targetAbs, '归档目录');
        if (!this.#assertNotSymlink(f, '会话文件').isFile()) return null;
      } catch { return null; }
    } else {
      f = path.join(this.dir(id), 'frames.jsonl');
    }
    let size = 0;
    try { size = fs.statSync(f).size; } catch { return null; }
    const cached = !archived && this.cache.get(id);
    if (cached && cached.stamp === this.#stamp(id)) {
      cached.used = Date.now();
      return {
        header: cached.header,
        frames: cached.frames.slice(-limit),
        truncated: cached.frames.length > limit,
        totalBytes: size,
      };
    }
    if (!archived && size < 2 * 1024 * 1024) {
      const s = this.load(id);
      if (!s) return null;
      return {
        header: s.header,
        frames: s.frames.slice(-limit),
        truncated: s.frames.length > limit,
        totalBytes: size,
      };
    }
    let header = null;
    try {
      const firstLine = readFirstLine(f);
      if (firstLine) {
        const parsed = JSON.parse(firstLine);
        if (parsed && parsed.type === FRAME.SESSION) header = parsed;
      }
    } catch { header = null; }
    let win = Math.min(size, Math.max(256 * 1024, limit * 4096));
    let frames = [];
    for (let attempt = 0; attempt < 4; attempt++) {
      const start = Math.max(0, size - win);
      const len = size - start;
      let txt = '';
      let fd;
      try {
        fd = fs.openSync(f, 'r');
        const buf = Buffer.allocUnsafe(len);
        const got = fs.readSync(fd, buf, 0, len, start);
        txt = buf.subarray(0, got).toString('utf8');
      } catch { break; }
      finally { if (fd !== undefined) try { fs.closeSync(fd); } catch {} }
      if (start > 0) {
        const nl = txt.indexOf('\n');
        txt = nl >= 0 ? txt.slice(nl + 1) : '';
      }
      frames = [];
      for (const line of txt.split('\n')) {
        if (!line.trim()) continue;
        try { frames.push(JSON.parse(line)); } catch {}
      }
      if (frames.length >= limit || start === 0) break;
      win = Math.min(size, win * 4);
    }
    return {
      header,
      frames: frames.slice(-limit),
      truncated: frames.length > limit || win < size,
      totalBytes: size,
    };
  }

  /**
   * 只读文件**尾部**，从最后一条完整行里取 seq，返回 nextSeq。
   *
   * ★★ 2026-11-17（阶段 1）：append 只需要「下一帧的编号」，而原来为了这个把整个
   *   frames.jsonl 读进内存（347.7MB → 5~7 秒）。尾部 64KB 足够拿到最后一行；
   *   找不到完整行就往回扩（最多试 3 次），再不行才退回整读 —— **fail-safe，不瞎猜**。
   */
  #tailNextSeq(id, size) {
    const f = path.join(this.dir(id), 'frames.jsonl');
    let win = 64 * 1024;
    for (let attempt = 0; attempt < 3; attempt++) {
      const start = Math.max(0, size - win);
      const len = size - start;
      if (len <= 0) return 1;
      let buf = null;
      try {
        const fd = fs.openSync(f, 'r');
        try {
          buf = Buffer.allocUnsafe(len);
          fs.readSync(fd, buf, 0, len, start);
        } finally { try { fs.closeSync(fd); } catch { /* ignore */ } }
      } catch { buf = null; }
      if (!buf) break;
      let txt = buf.toString('utf8');
      // 起点不在行首时，第一行可能是半截 —— 丢掉它（除非我们从头读的）
      if (start > 0) {
        const nl = txt.indexOf('\n');
        txt = nl >= 0 ? txt.slice(nl + 1) : '';
      }
      const lines = txt.split('\n').filter((x) => x.trim());
      for (let i = lines.length - 1; i >= 0; i--) {
        try {
          const o = JSON.parse(lines[i]);
          if (o && typeof o.seq === 'number') return o.seq + 1;
        } catch { /* 坏行跳过，继续往前找 */ }
      }
      win *= 8;   // 尾部没找到完整行 → 往回扩
    }
    // 兜底：整读（与旧行为一致，只是这一次会很慢）
    const e = this.load(id);
    return e ? e.nextSeq : 1;
  }

  /** 追加一帧 + 立刻写索引（同一次调用） */
  append(id, type, payload, actor) {
    // ★ payload 里显式写了 undefined 的键要剔掉 ——
    //   否则 { ...payload } 会把 seq / t / type 抹成 undefined，
    //   然后 extractText 拿到 undefined 走 default，索引一条都不写，而且不报错。
    const clean = {};
    for (const [k, v] of Object.entries(payload || {})) {
      if (v !== undefined && k !== 'seq' && k !== 't' && k !== 'type') clean[k] = v;
    }

    // CAS Media Blob Offload：大体积 inline base64 图片自动去重落盘至 <attachmentsDir>/cas/<ab>/<sha256>.<ext>，
    // frames.jsonl 仅保留轻量 image_ref 指针；任何磁盘错误自动回退保留 inline image。
    if (Array.isArray(clean.images) && clean.images.length > 0) {
      const attachmentsDir = path.join(this.dataDir || path.dirname(this.root), 'attachments');
      clean.images = clean.images.map((img) => offloadInlineImageToCas(img, attachmentsDir));
    }

    // ★★★ 2026-11-17（阶段 1）：**大容器轻量追加**。
    //
    //   原来这里一律 this.load(id) —— 而 load 是「同步整读整个 frames.jsonl」。
    //   对 347.7MB 的容器，一次 append 就是 **5~7 秒**，而 append 是 soul-sync 每轮
    //   都在走的路径。实测调用栈（fs-watch 抓的）：
    //     readFileSync ...frames.jsonl ← store.mjs:988(load) ← store.mjs:1008(append) ← soul-sync.mjs:336
    //
    //   追加一帧真正只需要两样东西：**下一帧的 seq** 和 **一个可写的 fd**。
    //   两样都不需要把整个文件读进内存 —— seq 从**文件尾部最后一行**就能拿到。
    //
    //   ★ 判据：缓存未命中 && 文件 ≥ APPEND_TAIL_MIN_BYTES 才走轻量路径。
    //     缓存命中时照旧走原来的路（内存里已经有 frames，push 进去是对的）。
    //     小文件走原来的路（整读本来就快，而且保持「内存里有一份」的语义）。
    //   ★ 代价：轻量路径**不把 frames 装进内存**。这是有意的 ——
    //     装进去正是那 5~7 秒的来源。下次真要读全量（比如导出）时 load() 会照常整读。
    const APPEND_TAIL_MIN_BYTES = 4 * 1048576;
    const cachedEntry = this.cache.get(id);
    const sz = (() => { try { return fs.statSync(path.join(this.dir(id), 'frames.jsonl')).size; } catch { return -1; } })();
    if (sz < 0) throw new Error('会话不存在: ' + id);

    const useTailSeq = !cachedEntry && sz >= APPEND_TAIL_MIN_BYTES;
    let seq;
    if (useTailSeq) {
      const hitTail = this.tailSeqCache.get(id);
      if (hitTail && hitTail.size === sz) {
        seq = hitTail.nextSeq;
      } else {
        seq = this.#tailNextSeq(id, sz);
      }
    } else {
      const e = this.load(id);
      if (!e) throw new Error('会话不存在: ' + id);
      seq = e.nextSeq;
    }

    const frame = { seq, t: nowMs(), type, ...clean };
    const writtenBytes = this.#appendFrame(id, frame);
    this.#advanceParticipation(id, actor, frame, sz, writtenBytes);
    if (useTailSeq) {
      this.tailSeqCache.delete(id);
      this.tailSeqCache.set(id, { size: sz + writtenBytes, nextSeq: seq + 1 });
      while (this.tailSeqCache.size > this.maxTailSeqCache) {
        const oldestKey = this.tailSeqCache.keys().next().value;
        if (oldestKey === undefined) break;
        this.tailSeqCache.delete(oldestKey);
      }
    } else {
      const e = this.cache.get(id);
      if (e) {
        e.frames.push(frame);
        e.nextSeq = seq + 1;
        e.stamp = this.#stamp(id);
        e.bytes = (Number(e.bytes) || sz) + writtenBytes;
        e.used = Date.now();
        const hdr = e.header || (e.frames && e.frames[0] && e.frames[0].type === FRAME.SESSION ? e.frames[0] : null);
        // server.mjs /api/turn 会传 inputOrigin: 'chat' 并在 append 之后自行负责启发式标题 + SSE 推送 + LLM 精炼
        if (type === FRAME.USER && actor !== 'internal' && clean.inputOrigin !== 'chat' && typeof clean.text === 'string' && hdr && !hdr.title) {
          const curMeta = this.getSessionMeta(id);
          if (!curMeta.title && !curMeta.titleLocked) {
            const autoTitle = deriveAutoTitle(clean.text);
            if (autoTitle) {
              this.updateSessionMeta(id, { title: autoTitle, autoTitled: true, llmTitled: false, titleLocked: false });
              hdr.title = autoTitle;
            }
          }
        }
      }
    }

    // ★ v4.3.1 写穿维护 listCache：已存在的会话原地更新 mtime/bytes 并置顶，
    //   既保证刚写入的帧立刻在 list() 排序与体量中可见，又避免边对话边轮询触发全目录磁盘风暴。
    if (Array.isArray(this.listCache)) {
      const idx = this.listCache.findIndex((item) => item && item.id === id);
      if (idx >= 0) {
        const cur = this.listCache[idx];
        const prevEntry = this._metaByName.get(id);
        const target = (prevEntry && prevEntry.meta === cur) ? { ...cur } : cur;
        target.mtime = frame.t;
        target.bytes = sz + writtenBytes;
        this.listCache[idx] = target;
        if (idx > 0) {
          this.listCache.splice(idx, 1);
          this.listCache.unshift(target);
        }
      } else {
        this.listCache = null;
      }
      this._listGen += 1;
    }

    // ★★★ 2026-11-18 04:10 修「写入即索引」在检索层不成立。
    //
    //   症状（自检实测）：tools-selftest 里 append 两帧、紧接着 search('门牌')
    //   只命中账本层，**会话层 0 命中**，于是两条断言一起红：
    //     ✗ 会话层命中（真 SessionStore）　✗ 指针是 log:<会话>#seq=<n>
    //   根因不是索引没建，是**建了但里面没有这一帧**：
    //     · append 只更新 this.cache（帧数据）和 this.ixDirty = true（让缓存失效）
    //     · 而 search() 读的是 this.ix（检索索引），它要等下一次 buildIndex 才包含新帧
    //   于是「写完立刻搜」必然落空 —— 而这正是 append 顶上那段注释承诺过的事：
    //     「**刚写进去的帧，list() 必须立刻看得见**」。那条只兑现了 list()，没兑现 search()。
    //
    //   修法：索引已建时，直接把这一帧追加进 this.ix[id]（与 #readOne 里 push 的形状一致）。
    //     ★ 只在 ixBuilt 为真时做 —— 索引还没建的时候往里塞，会被随后的全量建索引覆盖/打乱。
    //     ★ tl 置 null：与 #readOne 同形，search 里 tlOf(r) 会按需惰性算。
    const fullText = extractText(frame);
    const idxText = fullText && fullText.length > 500 ? fullText.slice(0, 500) : fullText;
    if (idxText && this.kernel) {
      if (typeof this.kernel.pushIndexRow === 'function') {
        this.kernel.pushIndexRow(id, { seq, t: frame.t, type, text: idxText });
      } else if (typeof this.kernel.pushRow === 'function') {
        this.kernel.pushRow(id, { seq, t: frame.t, type, text: idxText });
      }
    }
    return frame;
  }

  /**
   * 拿一个写句柄（缓存复用）。
   * ★ 为什么不每次 appendFileSync：它内部是 open/write/close，
   *   实测 Windows 上 1.74ms/次，保持句柄只要 0.014ms —— 贵 124 倍。
   *   会话多了以后，建库时间会从「几分钟」掉回「几秒」。
   * ★ 为什么有上限：2188 个会话 × 2 个文件 = 4376 个 fd，
   *   虽然 Windows 默认够，但泄漏起来很难查。LRU 关掉最久没用的。
   */
  #wfd(id, kind) {
    const key = id + ':' + kind;
    const hit = this.fds.get(key);
    if (hit) { hit.used = Date.now(); return hit.fd; }

    const d = this.dir(id);
    fs.mkdirSync(d, { recursive: true });
    const fd = fs.openSync(path.join(d, kind === 'frames' ? 'frames.jsonl' : 'index.jsonl'), 'a');
    this.fds.set(key, { fd, used: Date.now() });

    if (this.fds.size > this.maxFds) {
      let oldestKey = null, oldest = Infinity;
      for (const [k, v] of this.fds) if (v.used < oldest) { oldest = v.used; oldestKey = k; }
      if (oldestKey && oldestKey !== key) {
        try { fs.closeSync(this.fds.get(oldestKey).fd); } catch {}
        this.fds.delete(oldestKey);
      }
    }
    return fd;
  }

  /** 关掉某个会话的写句柄（改 id / 删除前必须调） */
  closeSession(id) {
    for (const kind of ['frames', 'index']) {
      const k = id + ':' + kind;
      const h = this.fds.get(k);
      if (h) { try { fs.closeSync(h.fd); } catch {} this.fds.delete(k); }
    }
  }

  #validateSessionId(id) {
    const sid = String(id == null ? '' : id).trim();
    if (!sid || !/^[\w-]+$/.test(sid)) {
      const err = new Error('非法会话 ID：仅允许字母、数字、下划线与连字符');
      err.code = 'INVALID_SESSION_ID';
      throw err;
    }
    return sid;
  }

  #resolveSafeSessionDir(baseRoot, id) {
    const sid = this.#validateSessionId(id);
    const rootAbs = path.resolve(baseRoot);
    const targetAbs = path.resolve(rootAbs, sid);
    const rel = path.relative(rootAbs, targetAbs);
    if (!rel || rel === '.' || rel === '..' || rel.startsWith('..' + path.sep) || path.isAbsolute(rel)) {
      const err = new Error('会话路径越界：' + sid);
      err.code = 'PATH_TRAVERSAL';
      throw err;
    }
    return { sid, rootAbs, targetAbs };
  }

  #assertNotSymlink(targetAbs, label = '会话目录') {
    const lst = fs.lstatSync(targetAbs);
    if (lst.isSymbolicLink()) {
      const err = new Error('拒绝操作符号链接' + label);
      err.code = 'SYMLINK_FORBIDDEN';
      throw err;
    }
    return lst;
  }

  /** Re-open one locally recorded frame. Bounded even for multi-GB logs.
   * The caller must verify session identity, the expected digest and revocations.
   * Pointers never come from HTTP parameters. A rotated or rewritten file fails closed. */
  readFrameAt(id, {offset, bytes, seq} = {}) {
    if(!Number.isSafeInteger(offset)||offset<1||!Number.isSafeInteger(bytes)||bytes<3||
      bytes>192*1024||!Number.isSafeInteger(seq)||seq<1)return null;
    let fd;
    try {
      const {rootAbs,targetAbs}=this.#resolveSafeSessionDir(this.root,id);
      this.#assertNotSymlink(rootAbs);
      this.#assertNotSymlink(targetAbs);
      const file=path.join(targetAbs,'frames.jsonl');
      if(!this.#assertNotSymlink(file).isFile())return null;
      fd=fs.openSync(file,'r');
      const buf=Buffer.alloc(bytes+1);
      if(fs.readSync(fd,buf,0,buf.length,offset-1)!==buf.length||buf[0]!==10||buf[bytes]!==10)return null;
      const frame=JSON.parse(buf.toString('utf8',1,bytes));
      return frame?.seq===seq ? frame : null;
    }catch{return null;}
    finally {if(fd!==undefined)fs.closeSync(fd);}
  }

  /**
   * Bounded, fresh evidence suffix for an explicit OneChat reference.
   * Unlike a display tail, never skip an unreadable line. It may contain
   * a withdrawal. No model, summary or secondary transcript is involved.
   */
  readEvidenceWindow(id, {trackRevision=false}={}) {
    return this.#readEvidence(id,trackRevision?'track':'read');
  }

  // Check the actual bytes on every dispatch. Metadata alone cannot distinguish
  // an in-place edit with the same file size or a resumed append.
  evidenceRevision(id,prior=null) {
    return this.#readEvidence(id,'revision',prior);
  }

  /**
   * Paginated, bounded-memory frame reader over `frames.jsonl`.
   * Streams in 256KB chunks starting at `startOffset` (default 0) so even
   * 501+ frame / tool-heavy sessions are covered without full-file `readFileSync`.
   */
  readFrames(id, opts = {}) {
    const o = opts && typeof opts === 'object' ? opts : {};
    const limit = Number.isFinite(Number(o.limit)) && Number(o.limit) > 0
      ? Math.max(1, Math.min(5000, Math.trunc(Number(o.limit))))
      : 500;
    const afterSeq = Number.isInteger(Number(o.afterSeq)) ? Number(o.afterSeq) : -1;
    const startOffset = Number.isFinite(Number(o.startOffset)) && Number(o.startOffset) >= 0
      ? Math.trunc(Number(o.startOffset))
      : 0;
    const includeHeader = o.includeHeader === true;
    const chunkSize = 256 * 1024;
    let fd;
    try {
      const { rootAbs, targetAbs } = this.#resolveSafeSessionDir(this.root, id);
      this.#assertNotSymlink(rootAbs);
      this.#assertNotSymlink(targetAbs);
      const file = path.join(targetAbs, 'frames.jsonl');
      const st = this.#assertNotSymlink(file);
      if (!st.isFile()) return null;
      const totalBytes = st.size;
      if (startOffset >= totalBytes) {
        return { frames: [], nextOffset: totalBytes, hasMore: false, totalBytes, minSeqSeen: null, maxSeqSeen: null, skippedLines: 0 };
      }
      fd = fs.openSync(file, 'r');
      const frames = [];
      let cursor = startOffset;
      let nextOffset = startOffset;
      let carry = Buffer.alloc(0);
      let carryStart = startOffset;
      let minSeqSeen = null;
      let maxSeqSeen = null;
      let skippedLines = 0;
      const buf = Buffer.allocUnsafe(chunkSize);
      let done = false;

      const processLine = (lineBuf, lineEndOffset) => {
        nextOffset = lineEndOffset;
        if (lineBuf.length === 0) return;
        const text = lineBuf.toString('utf8').trim();
        if (!text) return;
        let frame;
        try { frame = JSON.parse(text); } catch { skippedLines += 1; return; }
        if (!frame || typeof frame !== 'object') return;
        if (frame.type === FRAME.SESSION && !includeHeader) return;
        const seq = Number(frame.seq);
        if (Number.isInteger(seq) && seq >= 0) {
          if (minSeqSeen === null || seq < minSeqSeen) minSeqSeen = seq;
          if (maxSeqSeen === null || seq > maxSeqSeen) maxSeqSeen = seq;
          if (seq <= afterSeq && frame.type !== FRAME.SESSION) return;
        }
        frames.push(frame);
        if (frames.length >= limit) done = true;
      };

      while (cursor < totalBytes && !done) {
        const toRead = Math.min(chunkSize, totalBytes - cursor);
        const bytesRead = fs.readSync(fd, buf, 0, toRead, cursor);
        if (bytesRead <= 0) break;
        const slice = buf.subarray(0, bytesRead);
        let searchFrom = 0;
        while (!done) {
          const nlIdx = slice.indexOf(10, searchFrom);
          if (nlIdx === -1) {
            const tail = slice.subarray(searchFrom);
            if (carry.length === 0) carryStart = cursor + searchFrom;
            carry = carry.length === 0 ? Buffer.from(tail) : Buffer.concat([carry, tail]);
            break;
          }
          const segment = slice.subarray(searchFrom, nlIdx);
          const lineBuf = carry.length === 0 ? segment : Buffer.concat([carry, segment]);
          carry = Buffer.alloc(0);
          const lineEndOffset = cursor + nlIdx + 1;
          processLine(lineBuf, lineEndOffset);
          searchFrom = nlIdx + 1;
          carryStart = cursor + searchFrom;
        }
        cursor += bytesRead;
      }

      if (!done && cursor >= totalBytes && carry.length > 0) {
        processLine(carry, totalBytes);
      }

      const hasMore = done ? (nextOffset < totalBytes) : false;
      return {
        frames,
        nextOffset: hasMore ? nextOffset : totalBytes,
        hasMore,
        totalBytes,
        minSeqSeen,
        maxSeqSeen,
        skippedLines,
      };
    } catch {
      return null;
    } finally {
      if (fd !== undefined) {
        try { fs.closeSync(fd); } catch { /* ignore */ }
      }
    }
  }

  #readEvidence(id, mode, prior=null) {
    let fd;
    try {
      const {rootAbs,targetAbs}=this.#resolveSafeSessionDir(this.root,id);
      this.#assertNotSymlink(rootAbs);
      this.#assertNotSymlink(targetAbs);
      const file=path.join(targetAbs,'frames.jsonl');
      const origin=this.#assertNotSymlink(file);
      if(!origin.isFile()||origin.nlink!==1)return null;
      // A length change can only invalidate the receipt. Matching length
      // alone never authorizes reuse of a selected proof.
      if(mode==='revision'&&prior&&!prior.startsWith(origin.size+':'))return null;
      const size=Math.min(origin.size,2*1024*1024);
      const offset=origin.size-size;
      const check=mode==='revision';
      const cacheKey = `${id}\0${origin.dev}:${origin.ino}:${origin.mtimeMs}:${origin.ctimeMs}:${origin.size}:${offset}`;
      const cached = this.evidenceCache.get(cacheKey);
      if (cached && ((check && cached.revision) || (!check && cached.full))) {
        const afterCheck = fs.lstatSync(file);
        const stillSame = afterCheck.isFile() && afterCheck.ino === origin.ino && afterCheck.dev === origin.dev
          && afterCheck.size === origin.size && afterCheck.mtimeMs === origin.mtimeMs && afterCheck.ctimeMs === origin.ctimeMs;
        if (stillSame) {
          this.evidenceCache.delete(cacheKey);
          this.evidenceCache.set(cacheKey, cached);
          if (check) return cached.revision;
          return {
            frames: cached.frames,
            truncated: cached.truncated,
            bytes: cached.bytes,
            ...(mode !== 'read' && cached.revision ? { revision: cached.revision } : {}),
          };
        }
        this.evidenceCache.delete(cacheKey);
      }
      fd=fs.openSync(file,'r');
      const same=st=>st.isFile()&&st.ino===origin.ino&&st.dev===origin.dev&&st.size===origin.size&&
        st.mtimeMs===origin.mtimeMs&&st.ctimeMs===origin.ctimeMs;
      if(!same(fs.fstatSync(fd)))return null;
      const hash=mode==='read'?null:crypto.createHash('sha256').update(id+'\0'+origin.size+'\0');
      const buffer=Buffer.allocUnsafe(check?Math.min(size,128*1024):size);
      let cursor=0,last;
      while(cursor<size){
        const pos=check?0:cursor;
        const n=fs.readSync(fd,buffer,pos,Math.min(size-cursor,buffer.length),offset+cursor);
        if(n<=0)return null;
        hash?.update(buffer.subarray(pos,pos+n));
        last=buffer[pos+n-1];
        cursor+=n;
      }
      if(!same(fs.fstatSync(fd))||!same(fs.lstatSync(file))||last!==10)return null;
      const revision=hash?origin.size+':'+hash.digest('hex'):null;
      const setEvCache = (entry) => {
        this.evidenceCache.delete(cacheKey);
        this.evidenceCache.set(cacheKey, entry);
        while (this.evidenceCache.size > (this.maxEvidenceCache || 128)) {
          const oldest = this.evidenceCache.keys().next().value;
          if (oldest === undefined) break;
          this.evidenceCache.delete(oldest);
        }
      };
      if(check){
        setEvCache({ revision, full: cached?.full || false, frames: cached?.frames, truncated: cached?.truncated, bytes: cached?.bytes });
        return revision;
      }
      const frames=[];
      let end=size-1, previous=null;
      const decoder=new TextDecoder('utf-8',{fatal:true});
      while(end>0&&frames.length<1024){
        const start=buffer.lastIndexOf(10,end-1)+1;
        if(start===0&&offset>0)break;
        const line=decoder.decode(buffer.subarray(start,end)).trim();
        end=start-1;
        if(!line)continue;
        const frame=JSON.parse(line);
        if(frame?.type===FRAME.SESSION){
          if(offset+start!==0||frame.id!==id)return null;
          break;
        }
        if(!frame||typeof frame.type!=='string'||!Number.isSafeInteger(frame.seq)||frame.seq<1||
           (previous!==null&&frame.seq+1!==previous))return null;
        previous=frame.seq;
        frames.push(frame);
      }
      const resultFrames = frames.reverse();
      const truncated = offset>0||end>0;
      setEvCache({
        revision: revision || cached?.revision || null,
        full: true,
        frames: resultFrames,
        truncated,
        bytes: size,
      });
      return {frames:resultFrames,truncated,bytes:size,...(revision?{revision}:{})};
    } catch {return null;}
    finally {if(fd!==undefined)fs.closeSync(fd);}
  }

  #invalidateSessionCaches(sid) {
    this.frameCountByStamp.delete(sid);
    this.cache.delete(sid);
    this.tailSeqCache.delete(sid);
    if (this.evidenceCache) {
      const prefix = sid + '\0';
      for (const k of this.evidenceCache.keys()) {
        if (k.startsWith(prefix)) this.evidenceCache.delete(k);
      }
    }
    this._metaByName.delete(sid);
    this.ix.delete(sid);
    this.dirtySessions.delete(sid);
    this.listCache = null;
    this.listAt = 0;
    this.metaStamp = null;
    this._listGen += 1;
    this.ixDirty = true;
    this.ixRev = (this.ixRev || 0) + 1;
  }

  /**
   * 归档会话：先关闭写句柄，校验路径边界与符号链接后原子挪至 <dataDir>/sessions-archive/<id>，并清理全部缓存。
   * @returns {boolean} 会话不存在返回 false；成功返回 true；路径非法/符号链接/目标冲突抛带 code 的 Error。
   */
  archive(id) {
    const { sid, targetAbs: src } = this.#resolveSafeSessionDir(this.root, id);
    const { rootAbs: arcRootAbs, targetAbs: dest } = this.#resolveSafeSessionDir(this.archiveRoot, sid);
    if (!fs.existsSync(src)) return false;
    const srcStat = this.#assertNotSymlink(src, '会话目录');
    if (!srcStat.isDirectory()) return false;
    if (fs.existsSync(arcRootAbs)) {
      this.#assertNotSymlink(arcRootAbs, '归档根目录');
    }
    if (fs.existsSync(dest)) {
      const err = new Error('归档箱中已存在同名会话：' + sid);
      err.code = 'ARCHIVE_EXISTS';
      throw err;
    }
    this.closeSession(sid);
    fs.mkdirSync(arcRootAbs, { recursive: true });
    fs.renameSync(src, dest);
    this.#invalidateSessionCaches(sid);
    return true;
  }

  /**
   * 从归档箱恢复会话到 sessions/：校验路径边界与符号链接，目标不覆盖（已存在抛 SESSION_EXISTS）。
   * @returns {boolean} 归档不存在返回 false；成功返回 true。
   */
  restore(id) {
    const { sid, rootAbs: arcRootAbs, targetAbs: src } = this.#resolveSafeSessionDir(this.archiveRoot, id);
    const { rootAbs: liveRootAbs, targetAbs: dest } = this.#resolveSafeSessionDir(this.root, sid);
    if (fs.existsSync(arcRootAbs)) {
      this.#assertNotSymlink(arcRootAbs, '归档根目录');
    }
    if (!fs.existsSync(src)) return false;
    const srcStat = this.#assertNotSymlink(src, '归档会话目录');
    if (!srcStat.isDirectory()) return false;
    if (fs.existsSync(dest)) {
      const err = new Error('会话已存在，未覆盖：' + sid);
      err.code = 'SESSION_EXISTS';
      throw err;
    }
    this.closeSession(sid);
    fs.mkdirSync(liveRootAbs, { recursive: true });
    fs.renameSync(src, dest);
    this.#invalidateSessionCaches(sid);
    return true;
  }

  /**
   * 彻底删除会话目录（活跃区 sessions/；若 opts.includeArchived=true 且活跃区未命中则继续查归档箱）。
   * 删除前必定先 closeSession 释放 Windows 句柄，并拒绝操作任何符号链接。
   * @returns {boolean} 不存在返回 false；删除成功返回 true。
   */
  deleteIdentity(id, archived = false, _rootVerified = false) {
    try {
      const { rootAbs, targetAbs } = this.#resolveSafeSessionDir(archived ? this.archiveRoot : this.root, id);
      const file = path.join(targetAbs, 'frames.jsonl');
      const d = fs.lstatSync(targetAbs, { bigint: true });
      const st = fs.lstatSync(file, { bigint: true });
      if (!d.isDirectory() || !st.isFile() || (!_rootVerified && fs.lstatSync(rootAbs).isSymbolicLink())) return null;
      return [archived ? 'archive' : 'live', d.dev, d.ino, d.birthtimeNs, st.ino, st.birthtimeNs, st.mtimeNs, st.size].join('-');
    } catch { return null; }
  }

  // Re-check immediately before the synchronous operation. Never try the other area.
  removeConfirmed(id, from, identity) {
    if (!['live', 'archive'].includes(from) || !identity || this.deleteIdentity(id, from === 'archive') !== identity
      || this.deleteIdentity(id, from !== 'archive') !== null) return false;
    return from === 'archive' ? this.removeArchived(id) : this.remove(id);
  }

  remove(id, opts = {}) {
    const { sid, targetAbs: liveDir } = this.#resolveSafeSessionDir(this.root, id);
    if (fs.existsSync(liveDir)) {
      const st = this.#assertNotSymlink(liveDir, '会话目录');
      if (!st.isDirectory()) return false;
      this.closeSession(sid);
      fs.rmSync(liveDir, { recursive: true, force: true });
      this.#deleteOverlayEntry(sid);
      this.#invalidateSessionCaches(sid);
      return true;
    }
    if (opts && opts.includeArchived === true) {
      return this.removeArchived(sid);
    }
    return false;
  }

  /** 彻底删除归档箱中的指定会话目录（校验边界 + 拒绝符号链接）。 */
  removeArchived(id) {
    const { sid, rootAbs: arcRootAbs, targetAbs: arcDir } = this.#resolveSafeSessionDir(this.archiveRoot, id);
    if (fs.existsSync(arcRootAbs)) {
      this.#assertNotSymlink(arcRootAbs, '归档根目录');
    }
    if (!fs.existsSync(arcDir)) return false;
    const st = this.#assertNotSymlink(arcDir, '归档会话目录');
    if (!st.isDirectory()) return false;
    this.closeSession(sid);
    fs.rmSync(arcDir, { recursive: true, force: true });
    this.#deleteOverlayEntry(sid);
    this.#invalidateSessionCaches(sid);
    return true;
  }

  /**
   * 列出 <dataDir>/sessions-archive/ 下的已归档会话（跳过符号链接与非法目录名，fd 必在 finally 关闭）。
   * createdAt 优先读 header.t，回退 header.createdAt 与文件 mtimeMs，同时返回 mtime 与 bytes。
   */
  listArchived() {
    const arcRootAbs = path.resolve(this.archiveRoot);
    if (!fs.existsSync(arcRootAbs)) return [];
    const rootLst = fs.lstatSync(arcRootAbs);
    if (rootLst.isSymbolicLink() || !rootLst.isDirectory()) return [];

    const out = [];
    let ents = [];
    try {
      ents = fs.readdirSync(arcRootAbs, { withFileTypes: true });
    } catch {
      return [];
    }
    for (const e of ents) {
      if (e.isSymbolicLink() || !e.isDirectory()) continue;
      if (!/^[\w-]+$/.test(e.name)) continue;
      const dirAbs = path.resolve(arcRootAbs, e.name);
      const rel = path.relative(arcRootAbs, dirAbs);
      if (!rel || rel === '..' || rel.startsWith('..' + path.sep) || path.isAbsolute(rel)) continue;
      try {
        if (fs.lstatSync(dirAbs).isSymbolicLink()) continue;
      } catch {
        continue;
      }

      let header = null;
      let bytes = 0;
      let fileMtimeMs = 0;
      const fj = path.join(dirAbs, 'frames.jsonl');
      const info = readFirstLineWithStat(fj);
      if (info) {
        bytes = info.size;
        fileMtimeMs = info.mtimeMs;
        if (info.line) {
          try { header = JSON.parse(info.line); } catch { header = null; }
        }
      } else {
        try { fileMtimeMs = fs.statSync(dirAbs).mtimeMs; } catch { fileMtimeMs = 0; }
      }
      const headerT = header && Number.isFinite(Number(header.t)) && Number(header.t) > 0 ? Number(header.t) : 0;
      const headerCreated = header && Number.isFinite(Number(header.createdAt)) && Number(header.createdAt) > 0 ? Number(header.createdAt) : 0;
      const mtime = Math.trunc(fileMtimeMs || headerT || headerCreated || 0);
      const createdAt = Math.trunc(headerT || headerCreated || fileMtimeMs || 0);
      out.push({
        id: e.name,
        title: header && header.title ? header.title : null,
        cwd: header && header.cwd ? header.cwd : null,
        preset: header && header.preset ? header.preset : null,
        t: createdAt,
        createdAt,
        mtime,
        bytes,
        archived: true,
      });
    }
    out.sort((a, b) => (b.mtime || b.createdAt || 0) - (a.mtime || a.createdAt || 0));
    return out;
  }

  /** 关掉全部写句柄（进程退出前调） */
  closeAll() {
    this._closed = true;
    this.ixBuildToken += 1;
    this._listInflight = null;
    this._listFreshInflight = null;
    try { this.saveIndexCache(); } catch {}
    for (const [, h] of this.fds) { try { fs.closeSync(h.fd); } catch {} }
    this.fds.clear();
  }

  #appendFrame(id, frame) {
    const line = JSON.stringify(frame) + '\n';
    fs.writeSync(this.#wfd(id, 'frames'), line);

    // ★ 索引就在这一步产生 —— 同一次写入，不是事后扫描
    // ★ 截断到 500 字符：索引是「门牌」，不是原文。
    //   不截断时实测 15.9 万帧 → index.jsonl 658MB（比 frames 还大），
    //   因为 tool_result 每条几千字。截断后体积降一个量级，检索不受影响
    //   （检索只看命中，要看全文用 soul_frame 按 seq 取）。
    const full = extractText(frame);
    const text = full && full.length > 500 ? full.slice(0, 500) : full;
    if (text) {
      const row = { seq: frame.seq, t: frame.t, type: frame.type, text };
      fs.writeSync(this.#wfd(id, 'index'), JSON.stringify(row) + '\n');
      this.#ixPush(id, row);
      this.ixDirty = true;
    }
    return Buffer.byteLength(line, 'utf8');
  }

  /** 取最近 n 帧（上下文组装用；大会话走轻量尾读，不把整文件加载进 V8 堆） */
  recent(id, n) {
    const limit = Math.max(1, Number(n) || 1);
    const t = this.tailFrames(id, limit);
    return t ? t.frames : [];
  }

  /**
   * 确保索引可用；**没建就踢一次后台构建，本次不等**。
   *
   * ★★★ 2026-11-17（阶段 2）：原来 search() 直接 this.buildIndex()（同步）。
   *   在缓存 124.8MB 的本机上，那一次是 **1,629 ms 的同步整读**，
   *   而它被 /api/status 的「最近命中」展示路径间接调用 —— 面板刷一下就卡 1.6 秒。
   *   实测调用栈（fs-watch）：readFileSync _index.cache ← store.mjs:469(buildIndex)
   *     ← store.mjs:1170(search) ← server.mjs:1166。
   *
   *   现在的口径：**没建就回空 + 后台建**。第一次检索可能空一次，但请求不再卡秒级。
   *   ★ 这是有代价的取舍，写在这里不藏：**首次命中可能为空**。
   *     缓解：warmup 在 listen 之后立刻建（正常路径下早就建好了，几乎撞不上）。
   *     对「展示最近命中」这类用途，空一次远好过卡 1.6 秒。
   */
  #ensureIndexAsync() {
    if (this.ixBuilt) return true;
    try {
      // ★★★ 2026-11-18 04:12：**小库同步建，大库才异步**。
      //
      //   原来的行为：一律异步（buildIndexAsync 起个后台任务，本次调用立刻 return false
      //   → search 返回 []）。那条注释自己也承认代价是「首次命中可能为空」。
      //   但对**自检 / 新会话 / 小库**来说，这个代价是荒谬的：
      //   tools-selftest 里刚 append 两帧、紧接着 search，永远 0 命中 ——
      //   「写入即索引」这条承诺在检索层根本没兑现（list() 兑现了，search() 没有）。
      //
      //   判据：会话数 < SMALL_LIB_SESSIONS 就同步建。
      //   实测口径（store.mjs 顶部注释与 STATUS.md 都记着）：1000+ 会话时同步建要 1.6 秒，
      //   那正是当初改异步的理由，所以大库（生产 1409 个）仍然走异步、不退回老问题。
      //   ★ 同步建走的是 buildIndex 的**缓存快路径**，小库通常几毫秒；
      //     只有缓存缺失才会真扫，而那已经是冷启动的既有成本。
      const SMALL_LIB_SESSIONS = 64;
      let sessionCount = 0;
      try { sessionCount = this.list().length; } catch { sessionCount = 0; }
      if (sessionCount < SMALL_LIB_SESSIONS || typeof this.buildIndexAsync !== 'function') {
        this.buildIndex();
        return this.ixBuilt;
      }
      this.buildIndexAsync({ yieldMs: 8 }).catch(() => { /* 建不起来就下次再说 */ });
    } catch { /* ignore */ }
    return false;
  }

  /** 全文检索（扫索引，简单子串；后续可换倒排） */
  search(id, needle) {
    if (!this.#ensureIndexAsync()) return [];
    const terms = tokenize(needle);
    if (!terms.length) return [];

    const rows = this.ix.get(id) || [];
    const needleLower = String(needle).toLowerCase();
    const scored = [];
    for (const r of rows) {
      const tl = tlOf(r);
      if (tl.includes(needleLower)) { scored.push({ r, score: 1 }); continue; }
      let hit = 0;
      for (const t of terms) if (tl.includes(t)) hit++;
      const score = hit / terms.length;
      if (score >= 0.34) scored.push({ r, score });
    }
    scored.sort((a, b) => b.score - a.score || a.r.seq - b.r.seq);
    return scored.map(x => ({ seq: x.r.seq, t: x.r.t, type: x.r.type, text: x.r.text, score: x.score }));
  }

  /**
   * 跨会话检索。
   *
   * ★★ 2026-11-07 修一个真 bug —— 「先到先得」：原来一旦收集满 limit 就 return，
   *    而遍历顺序是 Map 插入顺序（= 会话目录名顺序）。
   *    于是**排在前面的会话只要有一个字碰上，就占满名额**，
   *    后面那些真正相关的、或者**刚写进去的**帧永远轮不到显示。
   *    实测：1009 个会话时，刚 append 的一帧用 limit=3 搜不到自己 —— 而它就在索引里。
   *    ★ 这个形状最坏：**写入成功、检索也返回结果，只是返回的不是你要的那条。**
   *
   *    修法：全部收齐，按分数排序，再截断。
   *    代价是遍历全部会话 —— 但换掉的是「悄悄给错的答案」。
   */
  searchAll(needle, limit = 50) {
    if (!this.#ensureIndexAsync()) return [];
    const out = [];
    for (const sid of this.ix.keys()) {
      for (const hit of this.search(sid, needle)) {
        out.push({ sessionId: sid, ...hit });
      }
    }
    // ★ search() 已经按 (score desc, seq asc) 排过每个会话内部；
    //   跨会话要重新排 —— 否则会话边界的顺序会盖过相关度。
    out.sort((a, b) => (b.score ?? 0) - (a.score ?? 0) || a.t - b.t);
    return out.slice(0, Math.max(1, limit));
  }

  // ═══════════════════════════════════════════════════════════════════════
  // Harness 会话元信息覆盖（标题 / 自动起标题 / 置顶 / 来源分类）
  // ═══════════════════════════════════════════════════════════════════════

  #loadOverlayMap(forceStat = false) {
    const now = Date.now();
    if (!forceStat && this.overlayMap && this.overlayCheckedAt > 0 && (now - this.overlayCheckedAt) < this.overlayStatTtlMs) {
      return this.overlayMap;
    }
    let stamp = 'missing';
    try {
      const st = fs.statSync(this.overlayFile);
      stamp = st.size + ':' + st.mtimeMs;
    } catch { stamp = 'missing'; }
    this.overlayCheckedAt = now;
    if (this.overlayMap && this.overlayStamp === stamp) return this.overlayMap;
    const map = new Map();
    if (stamp !== 'missing') {
      try {
        const parsed = JSON.parse(fs.readFileSync(this.overlayFile, 'utf8'));
        const entries = (parsed && parsed.sessions && typeof parsed.sessions === 'object')
          ? parsed.sessions
          : ((parsed && typeof parsed === 'object') ? parsed : {});
        for (const [k, v] of Object.entries(entries)) {
          if (v && typeof v === 'object') map.set(k, { ...v });
        }
      } catch { /* 坏文件回退空表，不阻塞会话列表 */ }
    }
    this.overlayMap = map;
    this.overlayStamp = stamp;
    return map;
  }

  #saveOverlayMap() {
    if (process.env.AGENT_SOUL_READONLY === '1') return;
    if (!this.overlayMap) return;
    try {
      fs.mkdirSync(path.dirname(this.overlayFile), { recursive: true });
      const sessions = {};
      for (const [k, v] of this.overlayMap.entries()) {
        if (v && typeof v === 'object' && Object.keys(v).length > 0) sessions[k] = v;
      }
      const payload = JSON.stringify({ v: 1, updatedAt: Date.now(), sessions }, null, 2) + '\n';
      const tmp = this.overlayFile + '.tmp.' + process.pid;
      fs.writeFileSync(tmp, payload, 'utf8');
      try {
        fs.renameSync(tmp, this.overlayFile);
      } catch {
        fs.writeFileSync(this.overlayFile, payload, 'utf8');
        try { fs.unlinkSync(tmp); } catch {}
      }
      try {
        const st = fs.statSync(this.overlayFile);
        this.overlayStamp = st.size + ':' + st.mtimeMs;
        this.overlayCheckedAt = Date.now();
      } catch {}
    } catch { /* 写不进去不抛错 */ }
  }

  #deleteOverlayEntry(sid) {
    const map = this.#loadOverlayMap(true);
    if (map.delete(sid)) {
      this.#saveOverlayMap();
    }
    this.heuristicTitleCache.delete(sid);
  }

  #readSidecarMeta(id, archived = false) {
    try {
      const base = archived ? this.archiveRoot : this.root;
      const { targetAbs } = this.#resolveSafeSessionDir(base, id);
      const fp = path.join(targetAbs, 'meta.json');
      if (!fs.existsSync(fp)) return null;
      const obj = JSON.parse(fs.readFileSync(fp, 'utf8'));
      if (obj && typeof obj === 'object') delete obj.localRoutingToken;
      return obj && typeof obj === 'object' ? obj : null;
    } catch {
      return null;
    }
  }

  #writeSidecarMeta(id, metaObj, archived = false) {
    if (process.env.AGENT_SOUL_READONLY === '1') return;
    try {
      const base = archived ? this.archiveRoot : this.root;
      const { targetAbs } = this.#resolveSafeSessionDir(base, id);
      if (!fs.existsSync(targetAbs)) return;
      const fp = path.join(targetAbs, 'meta.json');
      const tmp = fp + '.tmp.' + process.pid;
      const { localRoutingToken, ...publicMeta } = metaObj;
      const payload = JSON.stringify(publicMeta, null, 2) + '\n';
      fs.writeFileSync(tmp, payload, 'utf8');
      try {
        fs.renameSync(tmp, fp);
      } catch {
        fs.writeFileSync(fp, payload, 'utf8');
        try { fs.unlinkSync(tmp); } catch {}
      }
    } catch { /* sidecar 写失败不影响主流程 */ }
  }

  /** 检查会话是否存在（返回 'live' | 'archive' | null）。 */
  locateSession(id) {
    try {
      const { targetAbs: liveDir } = this.#resolveSafeSessionDir(this.root, id);
      if (fs.existsSync(liveDir) && !fs.lstatSync(liveDir).isSymbolicLink() && fs.statSync(liveDir).isDirectory()) {
        return 'live';
      }
    } catch {}
    try {
      const { targetAbs: arcDir } = this.#resolveSafeSessionDir(this.archiveRoot, id);
      if (fs.existsSync(arcDir) && !fs.lstatSync(arcDir).isSymbolicLink() && fs.statSync(arcDir).isDirectory()) {
        return 'archive';
      }
    } catch {}
    return null;
  }

  /** 获取单个会话的覆盖元信息（优先内存 overlayMap，缺失时读 sidecar meta.json）。 */
  getSessionMeta(id) {
    const sid = String(id || '').trim();
    if (!sid) return {};
    const map = this.#loadOverlayMap();
    const hit = map.get(sid);
    if (hit) {
      const { localRoutingToken, ...publicMeta } = hit;
      return publicMeta;
    }
    const sidecar = this.#readSidecarMeta(sid, false) || this.#readSidecarMeta(sid, true);
    if (sidecar) {
      map.set(sid, { ...sidecar });
      return { ...sidecar };
    }
    return {};
  }

  /**
   * 更新单个会话元信息（title / pinned / autoTitled / llmTitled / titleLocked / source / updatedAt）。
   * - 同步写 sidecar `meta.json` 与 `_sessions.overlay.json`，绝不重写 `frames.jsonl`。
   */
  updateSessionMeta(id, patch = {}) {
    const sid = this.#validateSessionId(id);
    const where = this.locateSession(sid);
    if (!where) return null;
    const archived = where === 'archive';
    const map = this.#loadOverlayMap(true);
    const prev = { ...(this.#readSidecarMeta(sid, archived) || {}), ...(map.get(sid) || {}) };
    const next = { ...prev };

    if (Object.prototype.hasOwnProperty.call(patch, 'title')) {
      if (patch.title === null || patch.title === '') {
        delete next.title;
        next.autoTitled = false;
        next.titleLocked = false;
      } else {
        const clean = sanitizeTitleCandidate(patch.title, sid, 36) || String(patch.title).trim().slice(0, 80);
        if (clean) next.title = clean;
      }
    }
    if (typeof patch.pinned === 'boolean') next.pinned = patch.pinned;
    if (typeof patch.autoTitled === 'boolean') next.autoTitled = patch.autoTitled;
    if (typeof patch.llmTitled === 'boolean') next.llmTitled = patch.llmTitled;
    if (typeof patch.titleLocked === 'boolean') next.titleLocked = patch.titleLocked;
    if (typeof patch.source === 'string' && patch.source.trim()) next.source = patch.source.trim();
    if (typeof patch.external === 'boolean') next.external = patch.external;
    next.updatedAt = Number.isFinite(Number(patch.updatedAt)) ? Number(patch.updatedAt) : Date.now();

    map.set(sid, next);
    this.#writeSidecarMeta(sid, next, archived);
    this.#saveOverlayMap();
    this.heuristicTitleCache.delete(sid);
    if (!archived) {
      const hasTitleChange = Object.prototype.hasOwnProperty.call(patch, 'title');
      const hasSourceChange = typeof patch.source === 'string' && patch.source.trim();
      if (hasTitleChange || hasSourceChange) {
        this._listGen += 1;
        this.#invalidateMetaCache();
        if (hasTitleChange && (patch.title === null || patch.title === '')) {
          this.#metaOf(sid);
          this.listCache = null;
        } else {
          const cachedMeta = this._metaByName.get(sid);
          if (cachedMeta && cachedMeta.meta) {
            if (hasTitleChange && next.title) cachedMeta.meta.title = next.title;
            if (hasSourceChange) cachedMeta.meta.source = next.source;
          }
          if (Array.isArray(this.listCache)) {
            const hit = this.listCache.find((item) => item && item.id === sid);
            if (hit) {
              if (hasTitleChange && next.title) hit.title = next.title;
              if (hasSourceChange) hit.source = next.source;
            }
          }
        }
      }
    }
    const { localRoutingToken, ...publicMeta } = next;
    return publicMeta;
  }

  /** 从首条用户消息兜底生成启发式标题（带 mtime 缓存，不阻塞主线程）。 */
  resolveFallbackTitle(id, mtime = 0, archived = false) {
    const sid = String(id || '').trim();
    if (!sid) return null;
    const mKey = Math.trunc(Number(mtime) || 0);
    const cached = this.heuristicTitleCache.get(sid);
    if (cached && cached.mtime === mKey) return cached.title;
    try {
      const base = archived ? this.archiveRoot : this.root;
      const { targetAbs } = this.#resolveSafeSessionDir(base, sid);
      const fp = path.join(targetAbs, 'frames.jsonl');
      const firstUser = extractFirstUserMessage(fp, 65536);
      const title = firstUser ? deriveHeuristicTitle(firstUser, { sessionId: sid }) : null;
      this.heuristicTitleCache.set(sid, { mtime: mKey, title: title || null });
      // 防内存无限增长
      if (this.heuristicTitleCache.size > 4000) {
        const firstKey = this.heuristicTitleCache.keys().next().value;
        if (firstKey !== undefined) this.heuristicTitleCache.delete(firstKey);
      }
      return title || null;
    } catch {
      return null;
    }
  }

  /**
   * 规范化并富化单条会话元信息（完全向后兼容既有字段）。
   */
  enrichSession(raw, opts = {}) {
    if (!raw || typeof raw !== 'object') return null;
    const sid = String(raw.id || '').trim();
    if (!sid) return null;
    const archived = Boolean(opts.archived || raw.archived);
    const map = (opts._overlayMap instanceof Map) ? opts._overlayMap : this.#loadOverlayMap();
    const ov = map.get(sid) || {};
    const cls = classifySessionSource({
      id: sid,
      source: ov.source || raw.source,
      external: ov.external ?? raw.external,
      isNative: raw.isNative,
    });

    const mtimeNum = Number(raw.mtime || 0);
    const createdNum = Number(raw.createdAt || raw.t || 0);
    const updatedAt = Math.max(
      Number.isFinite(Number(ov.updatedAt)) ? Number(ov.updatedAt) : 0,
      Number.isFinite(mtimeNum) ? mtimeNum : 0,
      Number.isFinite(createdNum) ? createdNum : 0,
    ) || Date.now();

    let title = null;
    let autoTitled = Boolean(ov.autoTitled);
    const titleLocked = Boolean(ov.titleLocked);

    if (typeof ov.title === 'string' && ov.title.trim() && !isPlaceholderTitle(ov.title, sid)) {
      title = ov.title.trim();
    } else if (typeof raw.title === 'string' && raw.title.trim() && !isPlaceholderTitle(raw.title, sid)) {
      title = raw.title.trim();
    } else if (opts.allowFallbackScan && (cls.isNative || opts.scanExternal)) {
      const budget = opts._scanBudget;
      if (!budget || budget.remaining > 0) {
        const cached = this.heuristicTitleCache.get(sid);
        const needDisk = !(cached && cached.mtime === Math.trunc(mtimeNum || 0));
        if (!needDisk || !budget || budget.remaining > 0) {
          if (needDisk && budget) budget.remaining -= 1;
          const fb = this.resolveFallbackTitle(sid, mtimeNum, archived);
          if (fb) {
            title = fb;
            autoTitled = true;
          }
        }
      }
    }

    const framesNum = Number(raw.frames);
    const msgCount = Number.isFinite(Number(raw.messageCount))
      ? Number(raw.messageCount)
      : (Number.isFinite(framesNum) && framesNum > 0 ? Math.max(0, framesNum - 1) : 0);

    const info = this.#participation(sid, archived, ov.localRoutingToken);
    return {
      ...raw,
      id: sid,
      deleteIdentity: this.deleteIdentity(sid, archived, opts._rootVerified === true),
      activityEvidence: info ? {
        version: 1,
        sessionId: sid,
        origin: info.origin,
        participated: info.participated,
        lastReply: info.lastReply,
      } : null,
      source: cls.source,
      isNative: cls.isNative,
      title: title || null,
      autoTitled,
      titleLocked,
      pinned: Boolean(ov.pinned),
      createdAt: raw.createdAt ?? raw.t ?? updatedAt,
      mtime: Number.isFinite(mtimeNum) && mtimeNum > 0 ? mtimeNum : updatedAt,
      updatedAt,
      messageCount: msgCount,
      ...(archived ? { archived: true } : {}),
    };
  }

  /**
   * 批量规范化、兜底自动起标题并排序会话列表（置顶优先 → 活跃时间倒序）。
   */
  enrichSessions(rawList, opts = {}) {
    const arr = Array.isArray(rawList) ? rawList : [];
    const maxFallbackScan = Number.isFinite(Number(opts.maxFallbackScan)) ? Number(opts.maxFallbackScan) : 40;
    const scanBudget = { remaining: Math.max(0, maxFallbackScan) };
    // 整批只读一次 overlayMap 与校验一次根目录符号链接，避免 1000+ 会话循环内触发数千次冗余 lstatSync/statSync
    const overlayMap = this.#loadOverlayMap();
    const archived = Boolean(opts.archived);
    let rootVerified = false;
    try {
      const baseRoot = path.resolve(archived ? this.archiveRoot : this.root);
      rootVerified = !fs.lstatSync(baseRoot).isSymbolicLink();
    } catch {
      rootVerified = false;
    }
    const out = [];
    for (const item of arr) {
      const enriched = this.enrichSession(item, {
        archived,
        allowFallbackScan: opts.allowFallbackScan !== false,
        scanExternal: Boolean(opts.scanExternal),
        _scanBudget: scanBudget,
        _overlayMap: overlayMap,
        _rootVerified: rootVerified,
      });
      if (enriched) out.push(enriched);
    }
    out.sort((a, b) => {
      const pa = a.pinned ? 1 : 0;
      const pb = b.pinned ? 1 : 0;
      if (pa !== pb) return pb - pa;
      const ta = Number(a.updatedAt || a.mtime || a.createdAt || 0);
      const tb = Number(b.updatedAt || b.mtime || b.createdAt || 0);
      return tb - ta;
    });
    return out;
  }
}
