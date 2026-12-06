// roster.json 花名册状态机：成员登记、层级/预算追踪、免费挂起状态转换、原子持久化与冷启动对账。
import fs from 'node:fs';
import { mkdir, readFile, rename, writeFile } from 'node:fs/promises';
import path from 'node:path';

export const MEMBER_STATUSES = Object.freeze(['spawning', 'working', 'waiting', 'stopped', 'killed']);
export const VALID_HOSTS = Object.freeze(['dsh', 'antigravity', 'soul', 'external']);
export const MEMBER_NAME_RE = /^[a-zA-Z0-9][a-zA-Z0-9_-]{0,47}$/;

export function normalizeMemberName(name) {
  const s = String(name || '').trim();
  if (!MEMBER_NAME_RE.test(s)) return null;
  if (s === 'all') return null;
  return s;
}

export class SwarmRoster {
  constructor(rosterPath) {
    this.rosterPath = path.resolve(rosterPath);
    this.members = new Map();
    this._writeTail = Promise.resolve();
    this._loaded = false;
  }

  async load() {
    if (this._loaded) return this;
    this._loaded = true;
    try {
      const raw = await readFile(this.rosterPath, 'utf8');
      const parsed = JSON.parse(raw);
      const list = Array.isArray(parsed && parsed.members) ? parsed.members : [];
      for (const m of list) {
        if (m && m.name) this.members.set(String(m.name), m);
      }
    } catch {
      // 文件不存在视为空花名册
    }
    return this;
  }

  loadSync() {
    if (this._loaded) return this;
    this._loaded = true;
    try {
      if (!fs.existsSync(this.rosterPath)) return this;
      const parsed = JSON.parse(fs.readFileSync(this.rosterPath, 'utf8'));
      const list = Array.isArray(parsed && parsed.members) ? parsed.members : [];
      for (const m of list) {
        if (m && m.name) this.members.set(String(m.name), m);
      }
    } catch {}
    return this;
  }

  async save() {
    const payload = JSON.stringify({
      version: 1,
      updatedAt: new Date().toISOString(),
      members: [...this.members.values()],
    }, null, 2);
    const tmpPath = this.rosterPath + '.tmp-' + process.pid + '-' + Date.now() + '-' + Math.random().toString(36).slice(2, 6);
    const job = this._writeTail.then(async () => {
      await mkdir(path.dirname(this.rosterPath), { recursive: true });
      await writeFile(tmpPath, payload, 'utf8');
      try {
        await rename(tmpPath, this.rosterPath);
      } catch (e) {
        if (e && (e.code === 'EPERM' || e.code === 'EBUSY' || e.code === 'EACCES')) {
          await writeFile(this.rosterPath, payload, 'utf8');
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
    return this.members.get(String(name || '').trim()) || null;
  }

  has(name) {
    return this.members.has(String(name || '').trim());
  }

  findBySessionId(sessionId) {
    const sid = String(sessionId || '').trim();
    if (!sid) return null;
    for (const m of this.members.values()) {
      if (m.sessionId === sid) return m;
    }
    return null;
  }

  list({ includeKilled = true, role = null, parent = null, tier = null } = {}) {
    const out = [];
    for (const m of this.members.values()) {
      if (!includeKilled && m.killed) continue;
      if (role && m.role !== role) continue;
      if (parent !== null && parent !== undefined && m.parent !== parent) continue;
      if (tier !== null && tier !== undefined && m.tier !== tier) continue;
      out.push(m);
    }
    return out;
  }

  workingCount() {
    let n = 0;
    for (const m of this.members.values()) {
      if (!m.killed && (m.status === 'working' || m.status === 'spawning')) n += 1;
    }
    return n;
  }

  depthOf(parentName) {
    if (!parentName) return 1;
    let depth = 1;
    let cur = this.get(parentName);
    const seen = new Set();
    while (cur && !seen.has(cur.name)) {
      seen.add(cur.name);
      depth += 1;
      if (!cur.parent) break;
      cur = this.get(cur.parent);
    }
    return depth;
  }

  childrenOf(name) {
    return this.list({ includeKilled: false, parent: String(name || '').trim() });
  }

  async add(member) {
    const name = normalizeMemberName(member && member.name);
    if (!name) throw new Error('成员名非法（需匹配 /^[a-zA-Z0-9][a-zA-Z0-9_-]{0,47}$/ 且不能为 all）');
    if (this.members.has(name)) {
      const existing = this.members.get(name);
      if (!existing.killed) {
        const err = new Error('成员名已存在: ' + name);
        err.code = 'DUPLICATE_MEMBER';
        throw err;
      }
    }
    const now = new Date().toISOString();
    const record = {
      name,
      role: String(member.role || 'worker').trim().slice(0, 64),
      tier: Number.isInteger(member.tier) && member.tier >= 1 ? member.tier : this.depthOf(member.parent),
      parent: member.parent ? String(member.parent).trim() : null,
      host: VALID_HOSTS.includes(member.host) ? member.host : 'dsh',
      sessionId: member.sessionId ? String(member.sessionId).trim() : null,
      provider: member.provider ? String(member.provider).trim() : null,
      model: member.model ? String(member.model).trim() : null,
      preset: member.preset ? String(member.preset).trim() : null,
      cwd: member.cwd ? String(member.cwd).trim() : null,
      workspaceMode: member.workspaceMode || 'shared',
      wakeMode: member.wakeMode || (member.host === 'dsh' || member.host === 'soul' ? 'followup' : (member.host === 'antigravity' ? 'one-shot' : 'poll')),
      lastReadSeq: Number.isInteger(member.lastReadSeq) ? member.lastReadSeq : 0,
      status: MEMBER_STATUSES.includes(member.status) ? member.status : 'spawning',
      budget: {
        maxTurns: Number.isFinite(Number(member.budget?.maxTurns)) && Number(member.budget.maxTurns) > 0 ? Number(member.budget.maxTurns) : 20,
        usedTurns: Number(member.budget?.usedTurns) || 0,
        maxTokens: Number.isFinite(Number(member.budget?.maxTokens)) && Number(member.budget.maxTokens) > 0 ? Number(member.budget.maxTokens) : 400000,
        usedTokens: Number(member.budget?.usedTokens) || 0,
      },
      createdAt: now,
      lastActivityAt: now,
      lastError: null,
      killed: false,
      killedAt: null,
      meta: (member.meta && typeof member.meta === 'object') ? { ...member.meta } : {},
    };
    this.members.set(name, record);
    await this.save();
    return record;
  }

  async update(name, patch) {
    const rec = this.get(name);
    if (!rec) return null;
    if (patch && typeof patch === 'object') {
      for (const [k, v] of Object.entries(patch)) {
        if (k === 'name') continue;
        if (k === 'budget' && v && typeof v === 'object') {
          rec.budget = { ...rec.budget, ...v };
        } else if (k === 'meta' && v && typeof v === 'object') {
          rec.meta = { ...rec.meta, ...v };
        } else {
          rec[k] = v;
        }
      }
      if (!patch.keepActivityTime) {
        rec.lastActivityAt = new Date().toISOString();
      }
    }
    await this.save();
    return rec;
  }

  async markKilled(name, reason = '') {
    const rec = this.get(name);
    if (!rec) return null;
    rec.status = 'killed';
    rec.killed = true;
    rec.killedAt = new Date().toISOString();
    rec.lastActivityAt = rec.killedAt;
    if (reason) rec.meta = { ...rec.meta, killReason: String(reason).slice(0, 200) };
    await this.save();
    return rec;
  }
}
