// src/powertools/store.mjs —— 模型请求记录的存储与预聚合
//
// ★ 三层：
//   1. 内存环形缓冲：最近 5000 条，供「请求事件」表查询；
//   2. 按月 JSONL：dataDir/powertools/requests-YYYYMM.jsonl（本地时区月份），保留 13 个月；
//   3. 预聚合：5 分钟粒度的时间桶（保留 62 天，够 30d 区间 + 上一个等长区间做环比）
//      与按本地日期的日桶（保留 400 天，够 371 格热力图）。都按模型分开计数，
//      花费在查询时按**当前**价格表现算 —— 改了价格或切了口径，历史花费立刻跟着变。
//
// ★ 只存时间、用量和结果，不存提示词和回复（记录形状见 telemetry.mjs 的 normalizeRecord）。
// ★ 启动时从磁盘回填：先记下各文件当前大小，只读到这个长度 —— 回填期间新写的行
//   已经在内存里了，不会被重复计数。

import fs from 'node:fs';
import path from 'node:path';
import { StringDecoder } from 'node:string_decoder';

export const RING_SIZE = 5000;
const READ_CHUNK = 4 * 1024 * 1024;
export const RETENTION_MONTHS = 13;
export const SLOT_MS = 5 * 60 * 1000;
export const SLOT_RETENTION_MS = 62 * 24 * 3600 * 1000;
export const DAY_RETENTION = 400;

/** 缓存骤降判据：同一会话、同一来源、同一模型，15 分钟内从 ≥75% 掉到 <40%，且这次输入 ≥1024 token。 */
export const CACHE_DROP = Object.freeze({ high: 0.75, low: 0.40, windowMs: 15 * 60 * 1000, minInput: 1024 });

/**
 * 「发出前就失败」的错误文案（client.mjs 的 chat() 在 fetch 之前抛的）：没配 key / baseUrl、不认识的协议。
 * ★ 这类调用根本没到服务商，不能算「模型不健康」—— 记录上标 preflight，聚合时单独计数。
 *   旧版本落盘的行没有 preflight 字段，回填时按同一条文案补判；带了字段（true / false）的行以字段为准。
 *   网络断开、DNS 失败、连接被拒这类错误不在此列：请求已经尝试发出，照常算一次 error。
 */
export const PREFLIGHT_ERROR_RE = /^(?:LLM 未配置|未知协议)/;

const FILE_RE = /^requests-(\d{4})(\d{2})\.jsonl$/;

function pad2(n) { return n < 10 ? '0' + n : String(n); }

export function localDateKey(ts) {
  const d = new Date(ts);
  return d.getFullYear() + '-' + pad2(d.getMonth() + 1) + '-' + pad2(d.getDate());
}

export function monthFileName(ts) {
  const d = new Date(ts);
  return 'requests-' + d.getFullYear() + pad2(d.getMonth() + 1) + '.jsonl';
}

function monthIndex(year, month1) { return year * 12 + (month1 - 1); }

export function emptyCounters() {
  return {
    requests: 0, ok: 0, error: 0, aborted: 0, preflight: 0,
    usage: 0, input: 0, output: 0, cacheRead: 0, cacheWrite: 0,
    hitInput: 0, hitRead: 0,
  };
}

export function addCounters(c, rec) {
  // ★ 发出前就失败的调用不是一次「模型请求」：不进请求数 / 成功率 / 健康轨，只单独计数
  if (rec.preflight) { c.preflight++; return c; }
  c.requests++;
  if (rec.status === 'ok') c.ok++;
  else if (rec.status === 'aborted') c.aborted++;
  else c.error++;
  const hasUsage = rec.inputTokens != null || rec.outputTokens != null;
  if (hasUsage) {
    c.usage++;
    c.input += rec.inputTokens || 0;
    c.output += rec.outputTokens || 0;
    c.cacheRead += rec.cacheReadTokens || 0;
    c.cacheWrite += rec.cacheWriteTokens || 0;
  }
  if (rec.inputTokens > 0 && rec.cacheReadTokens != null) {
    c.hitInput += rec.inputTokens;
    c.hitRead += rec.cacheReadTokens;
  }
  return c;
}

export function mergeCounters(into, from) {
  for (const k of Object.keys(from)) into[k] = (into[k] || 0) + from[k];
  return into;
}

function bump(map, key, model, rec) {
  let byModel = map.get(key);
  if (!byModel) { byModel = new Map(); map.set(key, byModel); }
  const mk = model || '(未知模型)';
  let c = byModel.get(mk);
  if (!c) { c = emptyCounters(); byModel.set(mk, c); }
  addCounters(c, rec);
}

/** 磁盘行 → 记录：只认形状对的行，字段一律重新规整（文件可能被手改）。 */
function fromDisk(o) {
  if (!o || typeof o !== 'object') return null;
  if (typeof o.id !== 'string' || !Number.isFinite(o.ts)) return null;
  const num = (v) => (Number.isFinite(v) && v >= 0 ? v : null);
  const status = o.status === 'ok' || o.status === 'aborted' ? o.status : 'error';
  const httpStatus = Number.isInteger(o.httpStatus) ? o.httpStatus : null;
  const error = typeof o.error === 'string' ? o.error.slice(0, 200) : null;
  return {
    id: o.id.slice(0, 64),
    ts: o.ts,
    sessionId: typeof o.sessionId === 'string' ? o.sessionId.slice(0, 200) : null,
    source: typeof o.source === 'string' ? o.source.slice(0, 20) : 'other',
    provider: typeof o.provider === 'string' ? o.provider.slice(0, 80) : null,
    model: typeof o.model === 'string' ? o.model.slice(0, 120) : null,
    thinking: typeof o.thinking === 'string' ? o.thinking.slice(0, 10) : null,
    status,
    httpStatus,
    error,
    // ★ 新版本每行都写了 preflight（true / false），以它为准；只有旧版本没这个字段的行才按文案补判
    preflight: status === 'error' && httpStatus == null
      && (typeof o.preflight === 'boolean' ? o.preflight : PREFLIGHT_ERROR_RE.test(error || '')),
    inputTokens: num(o.inputTokens),
    outputTokens: num(o.outputTokens),
    cacheReadTokens: num(o.cacheReadTokens),
    cacheWriteTokens: num(o.cacheWriteTokens),
    cacheHitRatio: Number.isFinite(o.cacheHitRatio) && o.cacheHitRatio >= 0 && o.cacheHitRatio <= 1 ? o.cacheHitRatio : null,
    latencyMs: num(o.latencyMs),
    durationMs: num(o.durationMs),
    tokensPerSec: num(o.tokensPerSec),
    stream: typeof o.stream === 'boolean' ? o.stream : null,
    cacheDrop: o.cacheDrop === true,
  };
}

/** 记录 → 磁盘行。costUsd 不落盘：花费永远按当前价格表现算。 */
function toDisk(rec) {
  const { costUsd, ...rest } = rec;
  return rest;
}

export function isCacheDrop(prev, cur) {
  if (!prev || !cur) return false;
  if (prev.ratio == null || cur.cacheHitRatio == null) return false;
  if (!(cur.inputTokens >= CACHE_DROP.minInput)) return false;
  if (cur.ts - prev.ts > CACHE_DROP.windowMs || cur.ts < prev.ts) return false;
  return prev.ratio >= CACHE_DROP.high && cur.cacheHitRatio < CACHE_DROP.low;
}

const dropKey = (rec) => (rec.sessionId ? rec.sessionId + '\u0001' + rec.source + '\u0001' + (rec.model || '') : null);

/**
 * @param {object} [opts]
 * @param {string|null} [opts.dataDir]   不给 = 只在内存里（测试、只读模式）
 * @param {boolean} [opts.persist=true]  false = 只回填不写盘
 * @param {Function} [opts.now]
 * @param {number} [opts.readChunk]      回填每次读多少字节（测试用小块验证跨块的行）
 */
export function createRequestStore({
  dataDir = null,
  persist = true,
  ringSize = RING_SIZE,
  retentionMonths = RETENTION_MONTHS,
  now = () => Date.now(),
  log = () => {},
  readChunk = READ_CHUNK,
} = {}) {
  let dir = null;
  let writable = false;
  let ring = [];
  const slots = new Map();
  const days = new Map();
  const lastByKey = new Map();
  const providerOf = new Map();
  const listeners = new Set();
  const pending = [];
  let loadPromise = Promise.resolve();
  let loaded = true;
  let lastPruneMonth = null;
  let lastSlotPruneAt = 0;
  let writeError = null;
  let dirReady = false;

  function aggregate(rec) {
    const t = now();
    const slot = Math.floor(rec.ts / SLOT_MS) * SLOT_MS;
    if (t - slot <= SLOT_RETENTION_MS) bump(slots, slot, rec.model, rec);
    bump(days, localDateKey(rec.ts), rec.model, rec);
    if (rec.model && rec.provider) providerOf.set(rec.model, rec.provider);
    if (t - lastSlotPruneAt > 3600 * 1000) {
      lastSlotPruneAt = t;
      for (const k of slots.keys()) if (t - k > SLOT_RETENTION_MS) slots.delete(k);
      if (days.size > DAY_RETENTION + 10) {
        const keep = [...days.keys()].sort().slice(-DAY_RETENTION);
        const keepSet = new Set(keep);
        for (const k of [...days.keys()]) if (!keepSet.has(k)) days.delete(k);
      }
    }
  }

  function rememberForDrop(rec) {
    const key = dropKey(rec);
    if (!key || rec.status !== 'ok' || rec.cacheHitRatio == null) return;
    const prev = lastByKey.get(key);
    if (prev && prev.ts > rec.ts) return;
    lastByKey.set(key, { ratio: rec.cacheHitRatio, ts: rec.ts });
    if (lastByKey.size > 4000) {
      const oldest = [...lastByKey.entries()].sort((a, b) => a[1].ts - b[1].ts).slice(0, 1000);
      for (const [k] of oldest) lastByKey.delete(k);
    }
  }

  function pruneFiles() {
    if (!dir) return;
    const d = new Date(now());
    const cur = monthIndex(d.getFullYear(), d.getMonth() + 1);
    if (lastPruneMonth === cur) return;
    lastPruneMonth = cur;
    if (!writable) return;
    let names = [];
    try { names = fs.readdirSync(dir); } catch { return; }
    for (const name of names) {
      const m = FILE_RE.exec(name);
      if (!m) continue;
      if (monthIndex(Number(m[1]), Number(m[2])) <= cur - retentionMonths) {
        try { fs.unlinkSync(path.join(dir, name)); } catch { /* 删不掉下次再删 */ }
      }
    }
  }

  function writeLine(rec) {
    if (!dir || !writable) return;
    try {
      if (!dirReady) { fs.mkdirSync(dir, { recursive: true }); dirReady = true; }
      fs.appendFileSync(path.join(dir, monthFileName(rec.ts)), JSON.stringify(toDisk(rec)) + '\n', 'utf8');
      writeError = null;
    } catch (e) {
      dirReady = false;
      writeError = String((e && e.message) || e).slice(0, 160);
    }
    pruneFiles();
  }

  /** 新记录入库（telemetry.recordRequest 调这里）。 */
  function add(rec) {
    const key = dropKey(rec);
    rec.cacheDrop = Boolean(key && rec.status === 'ok' && isCacheDrop(lastByKey.get(key), rec));
    rememberForDrop(rec);
    ring.push(rec);
    if (ring.length > ringSize) ring.splice(0, ring.length - ringSize);
    aggregate(rec);
    if (dir) writeLine(rec);
    else if (persist) {
      pending.push(rec);
      if (pending.length > ringSize) pending.splice(0, pending.length - ringSize);
    }
    for (const fn of listeners) { try { fn(rec); } catch { /* 观察者出错不影响记账 */ } }
    return rec;
  }

  async function loadHistory(snapshot) {
    const files = [...snapshot.keys()].sort();
    const hist = [];
    let n = 0;
    const ingest = (line) => {
      if (!line.trim()) return;
      let rec = null;
      try { rec = fromDisk(JSON.parse(line)); } catch { rec = null; }
      if (!rec) return;
      aggregate(rec);
      rememberForDrop(rec);
      hist.push(rec);
      if (hist.length > ringSize * 2) hist.splice(0, hist.length - ringSize);
      n++;
    };
    for (const name of files) {
      const size = snapshot.get(name);
      if (!size) continue;
      // ★ 分块读（默认 4MB 一块）：重度使用时一个月的文件可能上百 MB，不整块读进内存。
      //   StringDecoder 保证多字节字符跨块不被截断；跨块的半行留到下一块拼上。
      let fh = null;
      try {
        fh = await fs.promises.open(path.join(dir, name), 'r');
        const buf = Buffer.alloc(Math.max(1, Math.min(readChunk, size)));
        const decoder = new StringDecoder('utf8');
        let pos = 0;
        let carry = '';
        while (pos < size) {
          const { bytesRead } = await fh.read(buf, 0, Math.min(buf.length, size - pos), pos);
          if (!bytesRead) break;
          pos += bytesRead;
          const lines = (carry + decoder.write(buf.subarray(0, bytesRead))).split('\n');
          carry = lines.pop();
          const before = n;
          for (const line of lines) ingest(line);
          if (Math.floor(n / 4000) !== Math.floor(before / 4000)) await new Promise((r) => setImmediate(r));
        }
        ingest(carry + decoder.end());
      } catch (e) {
        log('请求记录回填跳过 ' + name + '：' + String((e && e.message) || e).slice(0, 120));
      } finally {
        if (fh) await fh.close().catch(() => {});
      }
    }
    const merged = hist.slice(-ringSize).concat(ring);
    merged.sort((a, b) => a.ts - b.ts);
    ring = merged.slice(-ringSize);
    return n;
  }

  /**
   * 绑定数据目录：开始落盘，并在后台回填历史。可重复调用（换目录时重新回填）。
   */
  function attachDir(dataDirIn, opts = {}) {
    if (!dataDirIn) return loadPromise;
    dir = path.join(String(dataDirIn), 'powertools');
    writable = opts.persist !== undefined ? Boolean(opts.persist) : Boolean(persist);
    dirReady = false;
    lastPruneMonth = null;
    pruneFiles();
    // ① 记下回填边界：只读到此刻各文件的长度
    const snapshot = new Map();
    const curIdx = (() => { const d = new Date(now()); return monthIndex(d.getFullYear(), d.getMonth() + 1); })();
    try {
      for (const name of fs.readdirSync(dir)) {
        const m = FILE_RE.exec(name);
        if (!m || monthIndex(Number(m[1]), Number(m[2])) <= curIdx - retentionMonths) continue;
        try { snapshot.set(name, fs.statSync(path.join(dir, name)).size); } catch { /* ignore */ }
      }
    } catch { /* 目录还不存在 = 没有历史 */ }
    // ② 配置前就发生的请求补写进文件（它们在快照之后，回填不会重复读到）
    const early = pending.splice(0);
    for (const rec of early) writeLine(rec);
    // ③ 后台回填
    loaded = false;
    loadPromise = loadHistory(snapshot)
      .catch((e) => { log('请求记录回填失败：' + String((e && e.message) || e).slice(0, 160)); return 0; })
      .finally(() => { loaded = true; });
    return loadPromise;
  }

  return {
    add,
    attachDir,
    ready: () => loadPromise,
    isLoaded: () => loaded,
    /** 时间正序的内存记录（最多 ringSize 条）。调用方不要改它。 */
    records: () => ring,
    slots: () => slots,
    days: () => days,
    providerOf: (model) => providerOf.get(model) || null,
    onRecord(fn) { listeners.add(fn); return () => listeners.delete(fn); },
    info: () => ({ dir, writable, loaded, ringSize, records: ring.length, writeError }),
  };
}
