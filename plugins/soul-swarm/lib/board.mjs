// board.jsonl 公共追加日志板：单写者串行落盘、严格递增 #seq、#seq 引用与控制标签解析、channel 分区、@name/@#channel 门铃解析、增量与精确 seqs 读及重启冷恢复。
import fs from 'node:fs';
import { appendFile, mkdir, readFile } from 'node:fs/promises';
import path from 'node:path';

const MENTION_RE = /(?:^|[\s(（[【,，;；:：])@([a-zA-Z0-9][a-zA-Z0-9_-]{0,47})/g;
const CHANNEL_MENTION_RE = /(?:^|[\s(（[【,，;；:：])@#([a-zA-Z0-9][a-zA-Z0-9_.:-]{0,63})/g;
const SEQ_REF_RE = /(?:^|[\s(（[【,，;；:：])#(\d{1,9})(?=$|[\s)）\]】.,，;；:：!?！？])/g;
const CONTROL_TAG_RE = /\[(done|stall|blocked|review|handoff)\]/gi;
const MAX_TEXT_CHARS = 8000;
const MAX_IN_MEMORY_ENTRIES = 5000;

export function extractMentions(text, explicitMentions = []) {
  const found = new Set();
  if (Array.isArray(explicitMentions)) {
    for (const m of explicitMentions) {
      const s = String(m || '').replace(/^@+/, '').trim();
      if (s && !s.startsWith('#')) found.add(s);
    }
  }
  const str = String(text || '');
  let match;
  MENTION_RE.lastIndex = 0;
  while ((match = MENTION_RE.exec(str)) !== null) {
    if (match[1]) found.add(match[1]);
  }
  return [...found];
}

export function extractChannelMentions(text, explicitChannels = []) {
  const found = new Set();
  if (Array.isArray(explicitChannels)) {
    for (const c of explicitChannels) {
      const s = String(c || '').replace(/^@?#?/, '').trim();
      if (s) found.add(s);
    }
  }
  const str = String(text || '');
  let match;
  CHANNEL_MENTION_RE.lastIndex = 0;
  while ((match = CHANNEL_MENTION_RE.exec(str)) !== null) {
    if (match[1]) found.add(match[1]);
  }
  return [...found];
}

export function extractSeqRefs(text, explicitRefs = []) {
  const found = new Set();
  if (Array.isArray(explicitRefs)) {
    for (const r of explicitRefs) {
      const n = Number(String(r).replace(/^#/, ''));
      if (Number.isInteger(n) && n > 0) found.add(n);
    }
  }
  const str = String(text || '');
  let match;
  SEQ_REF_RE.lastIndex = 0;
  while ((match = SEQ_REF_RE.exec(str)) !== null) {
    const n = Number(match[1]);
    if (Number.isInteger(n) && n > 0) found.add(n);
  }
  return [...found].sort((a, b) => a - b);
}

export function extractControlTags(text, explicitTags = []) {
  const found = new Set();
  if (Array.isArray(explicitTags)) {
    for (const t of explicitTags) {
      const s = String(t || '').replace(/^\[|\]$/g, '').trim().toLowerCase();
      if (s) found.add(s);
    }
  }
  const str = String(text || '');
  let match;
  CONTROL_TAG_RE.lastIndex = 0;
  while ((match = CONTROL_TAG_RE.exec(str)) !== null) {
    if (match[1]) found.add(match[1].toLowerCase());
  }
  return [...found];
}

function parseSeqsParam(seqs) {
  if (!seqs) return null;
  const rawList = Array.isArray(seqs)
    ? seqs
    : (typeof seqs === 'string' ? seqs.split(/[,\s]+/) : []);
  const set = new Set();
  for (const item of rawList) {
    const n = Number(String(item || '').replace(/^#/, '').trim());
    if (Number.isInteger(n) && n > 0) set.add(n);
  }
  return set.size > 0 ? set : null;
}

export class SwarmBoard {
  constructor(boardPath, { clock = () => Date.now() } = {}) {
    this.boardPath = path.resolve(boardPath);
    this.clock = typeof clock === 'function' ? clock : () => Date.now();
    this.entries = [];
    this.seq = 0;
    this._writeTail = Promise.resolve();
    this._loaded = false;
  }

  async load() {
    if (this._loaded) return this;
    this._loaded = true;
    try {
      const raw = await readFile(this.boardPath, 'utf8');
      const lines = raw.split(/\r?\n/);
      for (const line of lines) {
        if (!line.trim()) continue;
        try {
          const item = JSON.parse(line);
          if (item && Number.isInteger(item.seq)) {
            if (item.seq > this.seq) this.seq = item.seq;
            this.entries.push(item);
          }
        } catch {
          // 跳过损坏的历史单行，不阻断恢复
        }
      }
      if (this.entries.length > MAX_IN_MEMORY_ENTRIES) {
        this.entries = this.entries.slice(-MAX_IN_MEMORY_ENTRIES);
      }
    } catch {
      // 文件尚未创建，视为空板
    }
    return this;
  }

  loadSync() {
    if (this._loaded) return this;
    this._loaded = true;
    try {
      if (!fs.existsSync(this.boardPath)) return this;
      const raw = fs.readFileSync(this.boardPath, 'utf8');
      for (const line of raw.split(/\r?\n/)) {
        if (!line.trim()) continue;
        try {
          const item = JSON.parse(line);
          if (item && Number.isInteger(item.seq)) {
            if (item.seq > this.seq) this.seq = item.seq;
            this.entries.push(item);
          }
        } catch {}
      }
      if (this.entries.length > MAX_IN_MEMORY_ENTRIES) {
        this.entries = this.entries.slice(-MAX_IN_MEMORY_ENTRIES);
      }
    } catch {}
    return this;
  }

  async post({
    agent,
    text,
    channel = 'general',
    mentions = [],
    channelMentions = [],
    refs = [],
    tags = [],
    kind = 'post',
    explicitAudience = false,
    meta = null,
  }) {
    await this.load();
    const author = String(agent || '').trim();
    if (!author) throw new Error('board.post 需要 agent');
    const body = String(text ?? '').trim().slice(0, MAX_TEXT_CHARS);
    if (!body) throw new Error('board.post 需要非空 text');

    const ch = String(channel || 'general').replace(/^#+/, '').trim().slice(0, 80) || 'general';
    // An explicitly addressed control message can quote @names, @all and
    // [done]. Preserve its text and references, not extra dispatch commands.
    const markup = explicitAudience ? '' : body;
    const parsedMentions = extractMentions(markup, mentions);
    const parsedChannelMentions = extractChannelMentions(markup, channelMentions);
    const parsedRefs = extractSeqRefs(body, refs);
    const parsedTags = extractControlTags(markup, tags);

    const entry = {
      seq: ++this.seq,
      time: new Date(this.clock()).toISOString(),
      channel: ch,
      agent: author,
      mentions: parsedMentions,
      ...(parsedChannelMentions.length ? { channelMentions: parsedChannelMentions } : {}),
      ...(parsedRefs.length ? { refs: parsedRefs } : {}),
      ...(parsedTags.length ? { tags: parsedTags } : {}),
      kind: String(kind || 'post').trim().slice(0, 32) || 'post',
      text: body,
      ...(meta && typeof meta === 'object' ? { meta } : {}),
    };

    this.entries.push(entry);
    if (this.entries.length > MAX_IN_MEMORY_ENTRIES) {
      this.entries.shift();
    }

    const line = JSON.stringify(entry) + '\n';
    const job = this._writeTail.then(async () => {
      await mkdir(path.dirname(this.boardPath), { recursive: true });
      await appendFile(this.boardPath, line, 'utf8');
    });
    this._writeTail = job.catch(() => {});
    await job;
    return entry;
  }

  _readSeqsFromDisk(targetSet, ch = null, ag = null) {
    const out = [];
    try {
      if (!fs.existsSync(this.boardPath)) return out;
      const raw = fs.readFileSync(this.boardPath, 'utf8');
      for (const line of raw.split(/\r?\n/)) {
        if (!line.trim()) continue;
        try {
          const item = JSON.parse(line);
          if (!item || !Number.isInteger(item.seq) || !targetSet.has(item.seq)) continue;
          if (ch && item.channel !== ch) continue;
          if (ag && item.agent !== ag) continue;
          out.push(item);
        } catch {}
      }
    } catch {}
    out.sort((a, b) => a.seq - b.seq);
    return out;
  }

  read({ since = null, sinceSeq = 0, seqs = null, channel = null, agent = null, limit = 50 } = {}) {
    const ch = channel ? String(channel).replace(/^#+/, '').trim() : null;
    const ag = agent ? String(agent).trim() : null;
    const seqSet = parseSeqsParam(seqs);

    if (seqSet) {
      const oldestInMem = this.entries.length ? this.entries[0].seq : Infinity;
      const needsDisk = [...seqSet].some((s) => s < oldestInMem && s <= this.seq);
      let matched;
      if (needsDisk) {
        matched = this._readSeqsFromDisk(seqSet, ch, ag);
      } else {
        matched = this.entries
          .filter((e) => {
            if (!seqSet.has(e.seq)) return false;
            if (ch && e.channel !== ch) return false;
            if (ag && e.agent !== ag) return false;
            return true;
          })
          .sort((a, b) => a.seq - b.seq);
      }
      return {
        latestSeq: this.seq,
        head: this.seq,
        totalMatched: matched.length,
        entries: matched,
      };
    }

    const rawSince = since !== null && since !== undefined ? since : sinceSeq;
    const minSeq = Number.isFinite(Number(rawSince)) ? Number(rawSince) : 0;
    const lim = Math.max(1, Math.min(Number(limit) || 50, 200));

    const filtered = this.entries.filter((e) => {
      if (e.seq <= minSeq) return false;
      if (ch && e.channel !== ch) return false;
      if (ag && e.agent !== ag) return false;
      return true;
    });
    const slice = filtered.length > lim ? filtered.slice(-lim) : filtered;
    return {
      latestSeq: this.seq,
      head: this.seq,
      totalMatched: filtered.length,
      entries: slice,
    };
  }

  getBySeq(seq) {
    const target = Number(seq);
    if (!Number.isInteger(target) || target <= 0) return null;
    const hit = this.entries.find((e) => e.seq === target);
    if (hit) return hit;
    if (target <= this.seq) {
      const fromDisk = this._readSeqsFromDisk(new Set([target]));
      return fromDisk[0] || null;
    }
    return null;
  }

  channels() {
    const map = new Map();
    for (const e of this.entries) {
      const prev = map.get(e.channel) || { channel: e.channel, count: 0, lastSeq: 0, lastTime: null };
      prev.count += 1;
      if (e.seq > prev.lastSeq) {
        prev.lastSeq = e.seq;
        prev.lastTime = e.time;
      }
      map.set(e.channel, prev);
    }
    return [...map.values()].sort((a, b) => b.lastSeq - a.lastSeq);
  }

  recentByAgent(agentName, count = 5) {
    const target = String(agentName || '').trim();
    const out = [];
    for (let i = this.entries.length - 1; i >= 0 && out.length < count; i--) {
      if (this.entries[i].agent === target) out.push(this.entries[i]);
    }
    return out.reverse();
  }
}
