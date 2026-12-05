// src/notify/cache.mjs —— 合成过的语音存在本地，重复使用。「缓存」和「常用语音库」是同一份东西：
//   库里的每一条都是一段缓存好的 WAV；「固定」的那几条永不淘汰，就是常用语音。
//
// ★ 缓存键 = sha256(engine|voice|rate|model|API 主机名|text)，id 取前 16 位十六进制。
//   同一句话、同一个声音只合成一次；同一个键并发来几次，也只合成一次（inflight 合并）。
// ★ 淘汰：只数「未固定、也没被事件配置引用」的条目；超过 maxEntries 条或 maxMB 时，
//   按最近使用时间从旧到新淘汰。固定的、正被「需要操作 / 任务完成」用着的，永不淘汰，也不占名额。
// ★ 布局：<dataDir>/notify/audio/<id>.wav + index.json。索引坏了也不删音频：
//   没登记的 wav 会作为「恢复的语音」重新挂回列表（未固定，按 LRU 慢慢淘汰），不会一刀全删。

import fs from 'node:fs';
import path from 'node:path';
import crypto from 'node:crypto';
import { parseWav } from './wav.mjs';
import { writeJsonAtomic } from './settings.mjs';

export const AUDIO_ID_RE = /^[0-9a-f]{16}$/;
const NAME_MAX = 60;

export function cacheKeyString({ engine = '', voice = '', rate = '', model = '', host = '', text = '' } = {}) {
  return [engine, voice, rate, model, host, text].map((x) => String(x == null ? '' : x)).join('|');
}

export function cacheKey(parts) {
  return crypto.createHash('sha256').update(cacheKeyString(parts), 'utf8').digest('hex');
}

export function cacheIdOf(parts) {
  return cacheKey(parts).slice(0, 16);
}

export function defaultPhraseName(text) {
  const one = String(text || '').replace(/\s+/g, ' ').trim();
  const chars = Array.from(one);
  return chars.length > 24 ? chars.slice(0, 24).join('') + '…' : one;
}

function codeErr(code, message) {
  const e = new Error(message);
  e.code = code;
  return e;
}

const str = (v, max = 2000) => String(v == null ? '' : v).slice(0, max);
const nonNegInt = (v) => (Number.isFinite(Number(v)) && Number(v) >= 0 ? Math.floor(Number(v)) : 0);

let tmpSeq = 0;
async function writeFileAtomic(file, buf) {
  tmpSeq += 1;
  const tmp = file + '.' + process.pid + '.' + tmpSeq + '.tmp';
  fs.writeFileSync(tmp, buf);
  let lastErr = null;
  for (let i = 0; i < 5; i++) {
    try { fs.renameSync(tmp, file); return; }
    catch (e) { lastErr = e; await new Promise((r) => setTimeout(r, 40 * (i + 1))); }
  }
  try { fs.unlinkSync(tmp); } catch { /* ignore */ }
  throw new Error('写盘失败：' + String((lastErr && lastErr.message) || lastErr));
}

/**
 * @param {object} o
 * @param {string} o.dir                      缓存目录
 * @param {() => {maxEntries:number,maxMB:number}} o.getLimits
 * @param {() => Set<string>} o.getProtected  正被事件配置引用的 id（不淘汰）
 */
export function createAudioCache({
  dir,
  getLimits = () => ({ maxEntries: 200, maxMB: 50 }),
  getProtected = () => new Set(),
  now = Date.now,
  readonly = false,
  log = () => {},
  saveDelayMs = 1500,
} = {}) {
  const indexFile = path.join(dir, 'index.json');
  let entries = null;            // Map<id, entry>
  const inflight = new Map();    // id → Promise<entry>
  let saveTimer = null;

  const fileOf = (id) => path.join(dir, id + '.wav');
  const fileSize = (id) => { try { const st = fs.statSync(fileOf(id)); return st.isFile() ? st.size : -1; } catch { return -1; } };

  function normalizeEntry(id, e, size, mtimeMs) {
    const createdAt = nonNegInt(e.createdAt) || Math.floor(mtimeMs) || now();
    return {
      id,
      key: typeof e.key === 'string' && /^[0-9a-f]{64}$/.test(e.key) ? e.key : '',
      name: str(e.name, NAME_MAX),
      text: str(e.text),
      engine: str(e.engine, 20),
      voice: str(e.voice, 200),
      rate: str(e.rate, 10),
      model: str(e.model, 100),
      host: str(e.host, 300),
      bytes: size,
      durationMs: nonNegInt(e.durationMs),
      createdAt,
      lastUsedAt: nonNegInt(e.lastUsedAt) || createdAt,
      uses: nonNegInt(e.uses),
      pinned: e.pinned === true,
    };
  }

  function load() {
    if (entries) return entries;
    entries = new Map();
    let raw = null;
    try { raw = JSON.parse(fs.readFileSync(indexFile, 'utf8')); } catch { raw = null; }
    const items = raw && raw.items && typeof raw.items === 'object' && !Array.isArray(raw.items) ? raw.items : {};
    for (const [id, e] of Object.entries(items)) {
      if (!AUDIO_ID_RE.test(id) || !e || typeof e !== 'object') continue;
      let st;
      try { st = fs.statSync(fileOf(id)); } catch { continue; }   // 音频文件不在 = 这条作废
      if (!st.isFile()) continue;
      entries.set(id, normalizeEntry(id, e, st.size, st.mtimeMs));
    }
    let names = [];
    try { names = fs.readdirSync(dir); } catch { names = []; }
    for (const name of names) {
      const m = /^([0-9a-f]{16})\.wav$/.exec(name);
      if (m && !entries.has(m[1])) {
        let st;
        try { st = fs.statSync(path.join(dir, name)); } catch { continue; }
        let durationMs = 0;
        try { durationMs = parseWav(fs.readFileSync(path.join(dir, name))).durationMs; } catch { /* 坏文件也先挂回来，淘汰时一起清 */ }
        entries.set(m[1], normalizeEntry(m[1], { name: '（恢复的语音）', durationMs }, st.size, st.mtimeMs));
      } else if (!readonly && /\.tmp$/.test(name)) {
        try { fs.unlinkSync(path.join(dir, name)); } catch { /* 上次中断留下的半截文件，删不掉就算了 */ }
      }
    }
    return entries;
  }

  async function saveNow() {
    if (saveTimer) { clearTimeout(saveTimer); saveTimer = null; }
    if (readonly || !entries) return;
    const items = {};
    for (const [id, e] of entries) items[id] = e;
    fs.mkdirSync(dir, { recursive: true });
    await writeJsonAtomic(indexFile, { version: 1, items });
  }

  /** 只改了使用计数这类小事：攒一攒再写，不每次播放都写盘。 */
  function scheduleSave() {
    if (readonly || saveTimer) return;
    saveTimer = setTimeout(() => {
      saveTimer = null;
      saveNow().catch((e) => log('缓存索引写盘失败：' + String((e && e.message) || e)));
    }, saveDelayMs);
    if (saveTimer.unref) saveTimer.unref();
  }

  function removeEntry(id) {
    entries.delete(id);
    try { fs.unlinkSync(fileOf(id)); } catch { /* 文件已经不在也算删掉了 */ }
  }

  /**
   * 淘汰：未固定、未被引用的条目超过上限时，按最近使用时间从旧到新删。
   * @param {Set<string>} keep 这一轮不许删的（刚合成、马上要返回给调用方的那一条）
   */
  function evict(keep = new Set()) {
    load();
    const lim = getLimits() || {};
    const maxEntries = Math.max(1, Number(lim.maxEntries) || 200);
    const maxBytes = Math.max(1, Number(lim.maxMB) || 50) * 1048576;
    let prot;
    try { prot = getProtected() || new Set(); } catch { prot = new Set(); }
    const cands = [...entries.values()].filter((e) => !e.pinned && !prot.has(e.id));
    let count = cands.length;
    let bytes = cands.reduce((a, e) => a + e.bytes, 0);
    if (count <= maxEntries && bytes <= maxBytes) return [];
    cands.sort((a, b) => (a.lastUsedAt - b.lastUsedAt) || (a.createdAt - b.createdAt));
    const removed = [];
    for (const e of cands) {
      if (count <= maxEntries && bytes <= maxBytes) break;
      if (keep.has(e.id)) continue;
      removeEntry(e.id);
      count -= 1;
      bytes -= e.bytes;
      removed.push(e.id);
    }
    if (removed.length) log('语音缓存淘汰 ' + removed.length + ' 条（按最近使用时间）');
    return removed;
  }

  function applyOpts(e, { pin, name } = {}) {
    let changed = false;
    if (pin === true && !e.pinned) { e.pinned = true; changed = true; }
    if (typeof name === 'string' && name.trim() && name.trim().slice(0, NAME_MAX) !== e.name) { e.name = name.trim().slice(0, NAME_MAX); changed = true; }
    return changed;
  }

  /**
   * 命中就直接给；没有就调 synth() 合成、落盘、登记。
   * @param {object} parts  { engine, voice, rate, model, host, text }
   * @param {() => Promise<Buffer>} synth  返回**已规整**的 WAV
   * @param {{ pin?: boolean, name?: string }} [opts]
   * @returns {Promise<{ entry: object, cached: boolean }>}
   */
  async function getOrCreate(parts, synth, opts = {}) {
    load();
    const key = cacheKey(parts);
    const id = key.slice(0, 16);
    const hit = entries.get(id);
    if (hit && (!hit.key || hit.key === key) && fileSize(id) > 0) {
      hit.lastUsedAt = now();
      if (applyOpts(hit, opts)) await saveNow(); else scheduleSave();
      return { entry: hit, cached: true };
    }
    if (readonly) throw codeErr('READONLY', '只读模式下不合成新语音（缓存里没有这一句）');
    let p = inflight.get(id);
    if (!p) {
      p = (async () => {
        const wav = await synth();
        const info = parseWav(wav);
        fs.mkdirSync(dir, { recursive: true });
        await writeFileAtomic(fileOf(id), wav);
        const t = now();
        const e = {
          id, key,
          name: defaultPhraseName(parts.text),
          text: str(parts.text),
          engine: str(parts.engine, 20),
          voice: str(parts.voice, 200),
          rate: str(parts.rate, 10),
          model: str(parts.model, 100),
          host: str(parts.host, 300),
          bytes: wav.length,
          durationMs: info.durationMs,
          createdAt: t,
          lastUsedAt: t,
          uses: 0,
          pinned: false,
        };
        entries.set(id, e);
        return e;
      })().finally(() => { inflight.delete(id); });
      inflight.set(id, p);
    }
    const e = await p;
    applyOpts(e, opts);
    evict(new Set([id]));
    await saveNow();
    return { entry: e, cached: false };
  }

  function get(id) {
    load();
    if (!AUDIO_ID_RE.test(String(id || ''))) return null;
    const e = entries.get(id);
    return e && fileSize(id) > 0 ? e : null;
  }

  function has(id) { return Boolean(get(id)); }

  function read(id) {
    if (!get(id)) return null;
    try { return fs.readFileSync(fileOf(id)); } catch { return null; }
  }

  /** 真的被播放了一次：计数 + 最近使用时间（攒着写盘）。 */
  function markUsed(id) {
    const e = get(id);
    if (!e) return;
    e.uses += 1;
    e.lastUsedAt = now();
    scheduleSave();
  }

  /** 改名 / 固定 / 取消固定。★ 取消固定不当场淘汰（不让刚点的那一条在眼前消失），下次新增时再按规则淘汰。 */
  async function update(id, { name, pinned } = {}) {
    const e = get(id);
    if (!e) return null;
    if (typeof name === 'string') e.name = name.trim().slice(0, NAME_MAX) || defaultPhraseName(e.text) || e.name;
    if (typeof pinned === 'boolean') e.pinned = pinned;
    await saveNow();
    return e;
  }

  async function remove(id) {
    if (!get(id)) return false;
    removeEntry(id);
    await saveNow();
    return true;
  }

  /** 固定的在前，其余按最近使用从新到旧。 */
  function list() {
    load();
    return [...entries.values()]
      .filter((e) => fileSize(e.id) > 0)
      .sort((a, b) => (Number(b.pinned) - Number(a.pinned)) || (b.lastUsedAt - a.lastUsedAt));
  }

  function stats() {
    load();
    let bytes = 0;
    let pinned = 0;
    for (const e of entries.values()) { bytes += e.bytes; if (e.pinned) pinned += 1; }
    return { entries: entries.size, bytes, pinned };
  }

  async function flush() {
    if (saveTimer) await saveNow();
  }

  return { getOrCreate, get, has, read, markUsed, update, remove, list, stats, evict, flush, fileOf, dir };
}

/** 常用语音库条目的对外形状（时间用 ISO 字符串）。 */
export function phraseView(e) {
  return {
    id: e.id,
    name: e.name,
    text: e.text,
    engine: e.engine,
    voice: e.voice,
    bytes: e.bytes,
    durationMs: e.durationMs,
    createdAt: new Date(e.createdAt).toISOString(),
    lastUsedAt: e.lastUsedAt ? new Date(e.lastUsedAt).toISOString() : null,
    uses: e.uses,
    pinned: e.pinned,
    url: '/api/notify/audio/' + e.id,
  };
}
