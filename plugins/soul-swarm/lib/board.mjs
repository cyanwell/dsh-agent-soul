// board.jsonl 公共追加日志板：单写者串行落盘、channel 分区、@name 门铃解析、增量读与重启冷恢复。
import fs from 'node:fs';
import { appendFile, mkdir, readFile } from 'node:fs/promises';
import path from 'node:path';

const MENTION_RE = /(?:^|[\s(（[【,，;；:：])@([a-zA-Z0-9][a-zA-Z0-9_-]{0,47})/g;
const MAX_TEXT_CHARS = 8000;
const MAX_IN_MEMORY_ENTRIES = 5000;

export function extractMentions(text, explicitMentions = []) {
  const found = new Set();
  if (Array.isArray(explicitMentions)) {
    for (const m of explicitMentions) {
      const s = String(m || '').replace(/^@+/, '').trim();
      if (s) found.add(s);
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

export class SwarmBoard {
  constructor(boardPath) {
    this.boardPath = path.resolve(boardPath);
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

  async post({ agent, text, channel = 'general', mentions = [], kind = 'post', meta = null }) {
    await this.load();
    const author = String(agent || '').trim();
    if (!author) throw new Error('board.post 需要 agent');
    const body = String(text ?? '').trim().slice(0, MAX_TEXT_CHARS);
    if (!body) throw new Error('board.post 需要非空 text');

    const ch = String(channel || 'general').trim().slice(0, 80) || 'general';
    const entry = {
      seq: ++this.seq,
      time: new Date().toISOString(),
      channel: ch,
      agent: author,
      mentions: extractMentions(body, mentions),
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

  read({ sinceSeq = 0, channel = null, agent = null, limit = 50 } = {}) {
    const minSeq = Number.isFinite(Number(sinceSeq)) ? Number(sinceSeq) : 0;
    const lim = Math.max(1, Math.min(Number(limit) || 50, 200));
    const ch = channel ? String(channel).trim() : null;
    const ag = agent ? String(agent).trim() : null;

    const filtered = this.entries.filter((e) => {
      if (e.seq <= minSeq) return false;
      if (ch && e.channel !== ch) return false;
      if (ag && e.agent !== ag) return false;
      return true;
    });
    const slice = filtered.length > lim ? filtered.slice(-lim) : filtered;
    return {
      latestSeq: this.seq,
      totalMatched: filtered.length,
      entries: slice,
    };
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
