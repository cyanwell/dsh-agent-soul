// channels.mjs —— 轻量多频道隔离（main 全局 + 按工作域建 #channel，subscribe/unsubscribe/archive + 原子持久化）。
import fs from 'node:fs';
import { mkdir, readFile, rename, writeFile } from 'node:fs/promises';
import path from 'node:path';

export const GLOBAL_CHANNELS = Object.freeze(['main', 'general']);
export const CHANNEL_NAME_RE = /^[a-zA-Z0-9][a-zA-Z0-9_.:-]{0,63}$/;

export function normalizeChannelName(name) {
  const s = String(name || '').replace(/^@?#?/, '').trim();
  if (!CHANNEL_NAME_RE.test(s)) return null;
  return s;
}

export class SwarmChannels {
  constructor(channelsPath) {
    this.channelsPath = path.resolve(channelsPath);
    /** @type {Map<string, object>} */
    this.channels = new Map();
    this._writeTail = Promise.resolve();
    this._loaded = false;
    this._ensureDefaultChannels();
  }

  _ensureDefaultChannels() {
    const now = new Date().toISOString();
    if (!this.channels.has('main')) {
      this.channels.set('main', {
        name: 'main',
        description: '全局主频道（决策、汇总、交接）',
        subscribers: [],
        archived: false,
        archivedAt: null,
        archivedBy: null,
        createdBy: 'system',
        createdAt: now,
        updatedAt: now,
      });
    }
  }

  async load() {
    if (this._loaded) return this;
    this._loaded = true;
    try {
      const raw = await readFile(this.channelsPath, 'utf8');
      const parsed = JSON.parse(raw);
      const list = Array.isArray(parsed && parsed.channels) ? parsed.channels : [];
      for (const ch of list) {
        const name = normalizeChannelName(ch && ch.name);
        if (!name) continue;
        this.channels.set(name, {
          name,
          description: String(ch.description || '').slice(0, 240),
          subscribers: Array.isArray(ch.subscribers)
            ? [...new Set(ch.subscribers.map((x) => String(x || '').trim()).filter(Boolean))]
            : [],
          archived: Boolean(ch.archived),
          archivedAt: ch.archivedAt || null,
          archivedBy: ch.archivedBy || null,
          createdBy: ch.createdBy || 'system',
          createdAt: ch.createdAt || new Date().toISOString(),
          updatedAt: ch.updatedAt || ch.createdAt || new Date().toISOString(),
        });
      }
    } catch {
      // 文件不存在视作默认空频道表
    }
    this._ensureDefaultChannels();
    return this;
  }

  loadSync() {
    if (this._loaded) return this;
    this._loaded = true;
    try {
      if (fs.existsSync(this.channelsPath)) {
        const parsed = JSON.parse(fs.readFileSync(this.channelsPath, 'utf8'));
        const list = Array.isArray(parsed && parsed.channels) ? parsed.channels : [];
        for (const ch of list) {
          const name = normalizeChannelName(ch && ch.name);
          if (!name) continue;
          this.channels.set(name, {
            name,
            description: String(ch.description || '').slice(0, 240),
            subscribers: Array.isArray(ch.subscribers)
              ? [...new Set(ch.subscribers.map((x) => String(x || '').trim()).filter(Boolean))]
              : [],
            archived: Boolean(ch.archived),
            archivedAt: ch.archivedAt || null,
            archivedBy: ch.archivedBy || null,
            createdBy: ch.createdBy || 'system',
            createdAt: ch.createdAt || new Date().toISOString(),
            updatedAt: ch.updatedAt || ch.createdAt || new Date().toISOString(),
          });
        }
      }
    } catch {}
    this._ensureDefaultChannels();
    return this;
  }

  async save() {
    const payload = JSON.stringify({
      version: 1,
      updatedAt: new Date().toISOString(),
      channels: [...this.channels.values()],
    }, null, 2);
    const tmpPath = this.channelsPath + '.tmp-' + process.pid + '-' + Date.now() + '-' + Math.random().toString(36).slice(2, 6);
    const job = this._writeTail.then(async () => {
      await mkdir(path.dirname(this.channelsPath), { recursive: true });
      await writeFile(tmpPath, payload, 'utf8');
      try {
        await rename(tmpPath, this.channelsPath);
      } catch (e) {
        if (e && (e.code === 'EPERM' || e.code === 'EBUSY' || e.code === 'EACCES')) {
          await writeFile(this.channelsPath, payload, 'utf8');
          try { fs.unlinkSync(tmpPath); } catch {}
        } else {
          throw e;
        }
      }
    });
    this._writeTail = job.catch(() => {});
    return job;
  }

  get(name) {
    const norm = normalizeChannelName(name);
    if (!norm) return null;
    return this.channels.get(norm) || null;
  }

  isArchived(name) {
    const rec = this.get(name);
    return Boolean(rec && rec.archived);
  }

  async ensure(name, { description = '', createdBy = 'coordinator', subscribers = [] } = {}) {
    const norm = normalizeChannelName(name);
    if (!norm) {
      return { ok: false, code: 'BAD_CHANNEL_NAME', message: '非法频道名: ' + name };
    }
    const now = new Date().toISOString();
    let rec = this.channels.get(norm);
    let created = false;
    if (!rec) {
      rec = {
        name: norm,
        description: String(description || '').trim().slice(0, 240),
        subscribers: [...new Set((Array.isArray(subscribers) ? subscribers : []).map((x) => String(x || '').trim()).filter(Boolean))],
        archived: false,
        archivedAt: null,
        archivedBy: null,
        createdBy: String(createdBy || 'coordinator').trim().slice(0, 64) || 'coordinator',
        createdAt: now,
        updatedAt: now,
      };
      this.channels.set(norm, rec);
      created = true;
    } else {
      if (description) rec.description = String(description).trim().slice(0, 240);
      if (Array.isArray(subscribers) && subscribers.length) {
        rec.subscribers = [...new Set([...rec.subscribers, ...subscribers.map((x) => String(x || '').trim()).filter(Boolean)])];
      }
      rec.updatedAt = now;
    }
    await this.save();
    return { ok: true, created, channel: { ...rec, subscribers: [...rec.subscribers] } };
  }

  async subscribe(name, memberName) {
    const norm = normalizeChannelName(name);
    const member = String(memberName || '').trim();
    if (!norm) return { ok: false, code: 'BAD_CHANNEL_NAME', message: '非法频道名: ' + name };
    if (!member) return { ok: false, code: 'BAD_MEMBER_NAME', message: '订阅成员名不能为空' };
    let rec = this.channels.get(norm);
    if (!rec) {
      await this.ensure(norm, { createdBy: member, subscribers: [member] });
      rec = this.channels.get(norm);
    } else {
      if (rec.archived) {
        return { ok: false, code: 'CHANNEL_ARCHIVED', message: `频道 #${norm} 已归档，无法订阅` };
      }
      if (!rec.subscribers.includes(member)) {
        rec.subscribers.push(member);
        rec.updatedAt = new Date().toISOString();
        await this.save();
      }
    }
    return { ok: true, channel: { ...rec, subscribers: [...rec.subscribers] } };
  }

  async unsubscribe(name, memberName) {
    const norm = normalizeChannelName(name);
    const member = String(memberName || '').trim();
    if (!norm) return { ok: false, code: 'BAD_CHANNEL_NAME', message: '非法频道名: ' + name };
    const rec = this.channels.get(norm);
    if (!rec) return { ok: false, code: 'CHANNEL_NOT_FOUND', message: `频道 #${norm} 不存在` };
    const next = rec.subscribers.filter((m) => m !== member);
    if (next.length !== rec.subscribers.length) {
      rec.subscribers = next;
      rec.updatedAt = new Date().toISOString();
      await this.save();
    }
    return { ok: true, channel: { ...rec, subscribers: [...rec.subscribers] } };
  }

  async archive(name, { archived = true, actor = 'coordinator' } = {}) {
    const norm = normalizeChannelName(name);
    if (!norm) return { ok: false, code: 'BAD_CHANNEL_NAME', message: '非法频道名: ' + name };
    if (archived && GLOBAL_CHANNELS.includes(norm)) {
      return { ok: false, code: 'CANNOT_ARCHIVE_GLOBAL_CHANNEL', message: `全局频道 #${norm} 不可归档` };
    }
    let rec = this.channels.get(norm);
    if (!rec) {
      if (!archived) return { ok: false, code: 'CHANNEL_NOT_FOUND', message: `频道 #${norm} 不存在` };
      await this.ensure(norm, { createdBy: actor });
      rec = this.channels.get(norm);
    }
    const now = new Date().toISOString();
    rec.archived = Boolean(archived);
    rec.archivedAt = rec.archived ? now : null;
    rec.archivedBy = rec.archived ? String(actor || 'coordinator').slice(0, 64) : null;
    rec.updatedAt = now;
    await this.save();
    return { ok: true, channel: { ...rec, subscribers: [...rec.subscribers] } };
  }

  getSubscribers(name) {
    const rec = this.get(name);
    return rec ? [...rec.subscribers] : [];
  }

  channelsForMember(memberName) {
    const m = String(memberName || '').trim();
    const out = [];
    for (const rec of this.channels.values()) {
      if (rec.archived) continue;
      if (rec.subscribers.includes(m)) out.push(rec.name);
    }
    return out;
  }

  list({ includeArchived = false, boardChannels = [] } = {}) {
    const statsByName = new Map();
    for (const bc of (Array.isArray(boardChannels) ? boardChannels : [])) {
      if (bc && bc.channel) statsByName.set(bc.channel, bc);
    }

    const merged = new Map();
    for (const rec of this.channels.values()) {
      if (!includeArchived && rec.archived) continue;
      const st = statsByName.get(rec.name);
      merged.set(rec.name, {
        channel: rec.name,
        name: rec.name,
        description: rec.description || '',
        subscribers: [...rec.subscribers],
        archived: Boolean(rec.archived),
        archivedAt: rec.archivedAt || null,
        archivedBy: rec.archivedBy || null,
        count: st ? st.count : 0,
        lastSeq: st ? st.lastSeq : 0,
        lastTime: st ? st.lastTime : null,
      });
    }

    for (const st of statsByName.values()) {
      if (merged.has(st.channel)) continue;
      const existing = this.channels.get(st.channel);
      if (!includeArchived && existing && existing.archived) continue;
      merged.set(st.channel, {
        channel: st.channel,
        name: st.channel,
        description: '',
        subscribers: [],
        archived: false,
        archivedAt: null,
        archivedBy: null,
        count: st.count,
        lastSeq: st.lastSeq,
        lastTime: st.lastTime,
      });
    }

    return [...merged.values()].sort((a, b) => {
      if (a.channel === 'main' && b.channel !== 'main') return -1;
      if (b.channel === 'main' && a.channel !== 'main') return 1;
      return (b.lastSeq || 0) - (a.lastSeq || 0);
    });
  }
}
