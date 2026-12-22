// plan.mjs —— 结构化 plan.json 作战总览（Goal + Tasks + Threads 按交付成果分组，原子持久化与实时投影）。
import crypto from 'node:crypto';
import fs from 'node:fs';
import { mkdir, readFile, rename, writeFile } from 'node:fs/promises';
import path from 'node:path';

const VALID_THREAD_STATUSES = new Set(['pending', 'active', 'in_progress', 'blocked', 'review', 'done', 'cancelled']);
const VALID_TASK_STATUSES = new Set(['pending', 'in_progress', 'review', 'blocked', 'done', 'skipped', 'failed']);

function normalizeThreadTask(item, idx = 0) {
  if (typeof item === 'string') {
    const s = item.trim();
    return s ? { id: `task_${idx + 1}`, title: s, status: 'pending', member: null, summary: s } : null;
  }
  if (!item || typeof item !== 'object') return null;
  const title = String(item.title ?? item.summary ?? item.name ?? '').trim().slice(0, 240);
  const summary = String(item.summary ?? item.title ?? '').trim().slice(0, 500);
  if (!title && !summary) return null;
  const rawStatus = String(item.status || 'pending').trim().toLowerCase();
  return {
    id: String(item.id || `task_${idx + 1}`).trim().slice(0, 64),
    title: title || summary.slice(0, 120),
    summary: summary || title,
    member: item.member ? String(item.member).trim().slice(0, 64) : null,
    status: VALID_TASK_STATUSES.has(rawStatus) ? rawStatus : 'pending',
    ...(Array.isArray(item.fileOwnership) && item.fileOwnership.length
      ? { fileOwnership: item.fileOwnership.map((x) => String(x || '').trim()).filter(Boolean).slice(0, 32) }
      : {}),
  };
}

function normalizeThread(t, idx = 0) {
  if (!t || typeof t !== 'object') return null;
  const id = String(t.id || `thread_${idx + 1}_${crypto.randomBytes(2).toString('hex')}`).trim().slice(0, 64);
  const title = String(t.title || id).trim().slice(0, 160);
  const goal = String(t.goal || '').trim().slice(0, 500);
  const rawStatus = String(t.status || 'active').trim().toLowerCase();
  const tasks = Array.isArray(t.tasks)
    ? t.tasks.map((item, i) => normalizeThreadTask(item, i)).filter(Boolean)
    : [];
  return {
    id,
    title,
    goal,
    status: VALID_THREAD_STATUSES.has(rawStatus) ? rawStatus : 'active',
    ...(t.channel ? { channel: String(t.channel).replace(/^#+/, '').trim().slice(0, 80) } : {}),
    tasks,
  };
}

export class SwarmPlan {
  constructor(planPath, { title = '', line = '' } = {}) {
    this.planPath = path.resolve(planPath);
    this._writeTail = Promise.resolve();
    this._loaded = false;
    this.data = {
      version: 1,
      revision: 0,
      updatedAt: new Date().toISOString(),
      goal: {
        title: String(title || '').trim().slice(0, 160),
        line: String(line || '').trim().slice(0, 400),
      },
      tasks: {},
      threads: [],
    };
  }

  _hydrate(parsed) {
    if (!parsed || typeof parsed !== 'object') return;
    const goalObj = parsed.goal && typeof parsed.goal === 'object' ? parsed.goal : {};
    const tasksObj = {};
    if (parsed.tasks && typeof parsed.tasks === 'object' && !Array.isArray(parsed.tasks)) {
      for (const [k, v] of Object.entries(parsed.tasks)) {
        const key = String(k || '').trim();
        if (!key) continue;
        if (v !== null && v !== undefined) {
          tasksObj[key] = typeof v === 'string' ? v.slice(0, 500) : JSON.stringify(v).slice(0, 500);
        }
      }
    }
    const threadsArr = Array.isArray(parsed.threads)
      ? parsed.threads.map((t, i) => normalizeThread(t, i)).filter(Boolean)
      : [];
    this.data = {
      version: 1,
      revision: Number.isInteger(parsed.revision) ? parsed.revision : 1,
      updatedAt: parsed.updatedAt || new Date().toISOString(),
      goal: {
        title: String(goalObj.title ?? this.data.goal.title ?? '').trim().slice(0, 160),
        line: String(goalObj.line ?? this.data.goal.line ?? '').trim().slice(0, 400),
      },
      tasks: tasksObj,
      threads: threadsArr,
    };
  }

  async load() {
    if (this._loaded) return this;
    this._loaded = true;
    try {
      const raw = await readFile(this.planPath, 'utf8');
      this._hydrate(JSON.parse(raw));
    } catch {
      // 文件不存在则使用默认空作战总览
    }
    return this;
  }

  loadSync() {
    if (this._loaded) return this;
    this._loaded = true;
    try {
      if (fs.existsSync(this.planPath)) {
        this._hydrate(JSON.parse(fs.readFileSync(this.planPath, 'utf8')));
      }
    } catch {}
    return this;
  }

  async save() {
    const payload = JSON.stringify(this.data, null, 2);
    const tmpPath = this.planPath + '.tmp-' + process.pid + '-' + Date.now() + '-' + Math.random().toString(36).slice(2, 6);
    const job = this._writeTail.then(async () => {
      await mkdir(path.dirname(this.planPath), { recursive: true });
      await writeFile(tmpPath, payload, 'utf8');
      try {
        await rename(tmpPath, this.planPath);
      } catch (e) {
        if (e && (e.code === 'EPERM' || e.code === 'EBUSY' || e.code === 'EACCES')) {
          await writeFile(this.planPath, payload, 'utf8');
          try { fs.unlinkSync(tmpPath); } catch {}
        } else {
          throw e;
        }
      }
    });
    this._writeTail = job.catch(() => {});
    return job;
  }

  snapshot() {
    return structuredClone(this.data);
  }

  summary() {
    const threads = this.data.threads || [];
    let totalTasks = 0;
    let doneTasks = 0;
    for (const th of threads) {
      for (const t of (th.tasks || [])) {
        totalTasks += 1;
        if (t.status === 'done') doneTasks += 1;
      }
    }
    return {
      revision: this.data.revision,
      updatedAt: this.data.updatedAt,
      goal: { ...this.data.goal },
      memberTaskCount: Object.keys(this.data.tasks || {}).length,
      threadCount: threads.length,
      totalTasks,
      doneTasks,
    };
  }

  hasUnfinishedWork() {
    const hasMemberTasks = Object.values(this.data.tasks || {}).some((v) => {
      const s = String(v || '').trim().toLowerCase();
      return s && !s.startsWith('[done]') && !s.startsWith('done:') && s !== 'done';
    });
    if (hasMemberTasks) return true;
    for (const th of (this.data.threads || [])) {
      if (th.status === 'done' || th.status === 'cancelled') continue;
      if (!th.tasks || th.tasks.length === 0) return true;
      if (th.tasks.some((t) => t.status !== 'done' && t.status !== 'skipped')) return true;
    }
    return false;
  }

  async setGoal({ title, line } = {}) {
    if (title !== undefined) this.data.goal.title = String(title || '').trim().slice(0, 160);
    if (line !== undefined) this.data.goal.line = String(line || '').trim().slice(0, 400);
    this.data.revision += 1;
    this.data.updatedAt = new Date().toISOString();
    await this.save();
    return this.snapshot();
  }

  async setTask(member, summary) {
    const key = String(member || '').trim();
    if (!key) throw new Error('plan.setTask 需要 member');
    if (summary === null || summary === undefined || String(summary).trim() === '') {
      delete this.data.tasks[key];
    } else {
      this.data.tasks[key] = String(summary).trim().slice(0, 500);
    }
    this.data.revision += 1;
    this.data.updatedAt = new Date().toISOString();
    await this.save();
    return this.snapshot();
  }

  async upsertThread(threadInput) {
    const norm = normalizeThread(threadInput, this.data.threads.length);
    if (!norm) throw new Error('plan.upsertThread 需要合法的 thread 对象');
    const idx = this.data.threads.findIndex((t) => t.id === norm.id);
    if (idx >= 0) this.data.threads[idx] = norm;
    else this.data.threads.push(norm);
    this.data.revision += 1;
    this.data.updatedAt = new Date().toISOString();
    await this.save();
    return this.snapshot();
  }

  async update(patch = {}) {
    if (!patch || typeof patch !== 'object') return this.snapshot();
    if (patch.goal && typeof patch.goal === 'object') {
      if (patch.goal.title !== undefined) this.data.goal.title = String(patch.goal.title || '').trim().slice(0, 160);
      if (patch.goal.line !== undefined) this.data.goal.line = String(patch.goal.line || '').trim().slice(0, 400);
    }
    if (patch.tasks && typeof patch.tasks === 'object' && !Array.isArray(patch.tasks)) {
      if (patch.replaceTasks === true) {
        this.data.tasks = {};
      }
      for (const [k, v] of Object.entries(patch.tasks)) {
        const key = String(k || '').trim();
        if (!key) continue;
        if (v === null || v === '') delete this.data.tasks[key];
        else this.data.tasks[key] = String(v).trim().slice(0, 500);
      }
    }
    if (Array.isArray(patch.removeTasks)) {
      for (const k of patch.removeTasks) {
        delete this.data.tasks[String(k || '').trim()];
      }
    }
    if (Array.isArray(patch.threads)) {
      if (patch.replaceThreads === false) {
        for (const t of patch.threads) {
          const norm = normalizeThread(t, this.data.threads.length);
          if (!norm) continue;
          const idx = this.data.threads.findIndex((x) => x.id === norm.id);
          if (idx >= 0) this.data.threads[idx] = norm;
          else this.data.threads.push(norm);
        }
      } else {
        this.data.threads = patch.threads.map((t, i) => normalizeThread(t, i)).filter(Boolean);
      }
    }
    if (Array.isArray(patch.removeThreads)) {
      const rm = new Set(patch.removeThreads.map((x) => String(x || '').trim()));
      this.data.threads = this.data.threads.filter((t) => !rm.has(t.id));
    }
    this.data.revision += 1;
    this.data.updatedAt = new Date().toISOString();
    await this.save();
    return this.snapshot();
  }
}
