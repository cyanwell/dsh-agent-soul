import fs from 'node:fs';
import path from 'node:path';
import crypto from 'node:crypto';
import { spawn } from 'node:child_process';
import { fileURLToPath } from 'node:url';
import { createBdussStore } from './lib/secret-store.mjs';
import {
  recordLearningBatch,
  approveStyleProposal,
  rejectStyleProposal,
  revokeStyleEntry,
  getProfileLearningOverview,
} from './lib/learner.mjs';
import { createTiebaScheduler, DEFAULT_SCHEDULE, normalizeSchedule } from './lib/scheduler.mjs';
import { syncApprovedProposalToMemory, revokeProposalFromMemory } from './lib/memory-sync.mjs';

export const meta = {
  id: 'tieba-soul',
  name: '贴吧观察与语料',
  version: '0.1.0',
  capabilities: ['tool', 'mcp', 'service', 'route'],
  optional: ['service:harnessRuntime'],
  isolation: 'inline',
  spc: '1.0',
  ns: 'standard',
};

const DEFAULT = {
  manualEnabled: true,
  scheduleEnabled: false,
  learningEnabled: false,
  memorySyncEnabled: false,
  postingEnabled: false,
  perRound: 5,
  commentsPerThread: 0,
  weightedForums: [],
  randomPool: [],
  randomWeight: 15,
  floorsPerThread: 0,
  threadsPerForum: 25,
  schedule: DEFAULT_SCHEDULE,
  activeProfile: 'normal',
  profiles: {
    normal: {
      name: '普通语料',
      enabled: true,
      styleTarget: 'normal',
      forums: [],
      weightedForums: [],
      randomPool: [],
      commentsPerThread: 0,
    },
    sun: {
      name: '孙吧模式',
      enabled: false,
      styleTarget: 'sun-only',
      forums: ['孙笑川'],
      weightedForums: [{ fname: '孙笑川', weight: 100 }],
      randomPool: [],
      commentsPerThread: 0,
      extractLexicon: true,
      extractTonePairs: true,
    },
  },
};

const STATUS_LABELS = {
  logged_in: '已登录',
  login_expired: '登录失效',
  anonymous_readable: '匿名可读',
  backend_unavailable: '后端不可用',
};

const clamp = (n, a, b) => Math.max(a, Math.min(b, Number(n) || a));

function cleanConfig(c = {}) {
  return {
    ...DEFAULT,
    ...c,
    perRound: clamp(c.perRound ?? 5, 1, 100),
    commentsPerThread: clamp(c.commentsPerThread ?? 0, 0, 6000),
    floorsPerThread: clamp(c.floorsPerThread ?? 0, 0, 6000),
    threadsPerForum: clamp(c.threadsPerForum ?? 25, 1, 100),
    schedule: normalizeSchedule(c.schedule || { enabled: c.scheduleEnabled }),
  };
}

function cleanForums(value = []) {
  return (Array.isArray(value) ? value : [])
    .map((x) =>
      typeof x === 'string'
        ? { fname: x.trim(), weight: 1 }
        : { fname: String(x?.fname || '').trim(), weight: Math.max(1, Number(x?.weight) || 1) },
    )
    .filter((x) => x.fname)
    .slice(0, 200);
}

function cleanForumNames(value = []) {
  const arr = Array.isArray(value)
    ? value
    : typeof value === 'string'
      ? value.split(/[\r\n,，]+/)
      : [];
  const seen = new Set();
  const out = [];
  for (const item of arr) {
    const name = String(typeof item === 'string' ? item : item?.fname || '').trim();
    if (!name || seen.has(name)) continue;
    seen.add(name);
    out.push(name);
    if (out.length >= 200) break;
  }
  return out;
}

function sanitizeUser(user) {
  if (!user || typeof user !== 'object') return null;
  const userId = Number(user.userId || user.user_id || 0) || 0;
  if (userId <= 0) return null;
  return {
    userId,
    userName: String(user.userName || user.user_name || '').slice(0, 120),
    nickName: String(user.nickName || user.nick_name || '').slice(0, 120),
    portrait: String(user.portrait || '').slice(0, 200),
  };
}

const FORBIDDEN_PROFILE_IDS = new Set(['__proto__', 'constructor', 'prototype']);
const SAFE_GLOBAL_CONFIG_KEYS = [
  'manualEnabled',
  'perRound',
  'threadsPerForum',
  'floorsPerThread',
  'commentsPerThread',
  'randomWeight',
  'weightedForums',
  'randomPool',
];

function redactSecret(text, secret = '') {
  let out = String(text || '');
  if (secret && secret.length >= 8) out = out.split(secret).join('***');
  return out.replace(/(BDUSS\s*[=:]\s*)[^;\s,"'&]+/gi, '$1***');
}

function isLoopbackRequest(req) {
  const addr = String(req?.socket?.remoteAddress || req?.connection?.remoteAddress || '').trim();
  const isLoopAddr = addr === '127.0.0.1' || addr === '::1' || addr === '::ffff:127.0.0.1';
  if (!isLoopAddr) return false;
  const origin = String(req?.headers?.origin || '').trim();
  if (origin && origin !== 'null') {
    try {
      const u = new URL(origin);
      const h = u.hostname.toLowerCase();
      if (h !== '127.0.0.1' && h !== 'localhost' && h !== '[::1]' && h !== '::1') {
        return false;
      }
    } catch {
      return false;
    }
  }
  return true;
}

async function readJsonBody(req, maxBytes = 65536) {
  if (req && req.body && typeof req.body === 'object' && !Buffer.isBuffer(req.body)) {
    return req.body;
  }
  if (typeof req?.body === 'string') {
    return req.body.trim() ? JSON.parse(req.body) : {};
  }
  return new Promise((resolve, reject) => {
    let size = 0;
    const chunks = [];
    let settled = false;
    const done = (err, val) => {
      if (settled) return;
      settled = true;
      if (err) reject(err);
      else resolve(val);
    };
    if (!req || typeof req.on !== 'function') {
      return done(null, {});
    }
    req.on('data', (chunk) => {
      const buf = Buffer.isBuffer(chunk) ? chunk : Buffer.from(chunk);
      size += buf.length;
      if (size > maxBytes) {
        try { req.destroy?.(); } catch {}
        done(new Error('请求体过大'));
        return;
      }
      chunks.push(buf);
    });
    req.on('end', () => {
      const text = Buffer.concat(chunks).toString('utf8').trim();
      if (!text) return done(null, {});
      try {
        done(null, JSON.parse(text));
      } catch {
        done(new Error('请求体不是有效的 JSON'));
      }
    });
    req.on('error', (err) => done(err));
  });
}

function sendJson(res, statusCode, payload) {
  const body = JSON.stringify(payload);
  res.writeHead?.(statusCode, {
    'content-type': 'application/json; charset=utf-8',
    'cache-control': 'no-store',
  });
  return res.end?.(body);
}

function resolvePluginDataDir(ctx) {
  return String(
    ctx.config?.pluginDataDir || path.join(ctx.dataDir || process.cwd(), 'plugins', 'tieba-soul'),
  );
}

function loadState(pluginDataDir) {
  fs.mkdirSync(pluginDataDir, { recursive: true });
  const file = path.join(pluginDataDir, 'state.json');
  let s = {
    config: DEFAULT,
    seen: [],
    jobs: {},
    cost: { calls: 0, tokens: 0 },
    login: {
      status: 'anonymous_readable',
      statusLabel: STATUS_LABELS.anonymous_readable,
      connected: false,
      source: 'none',
      user: null,
      checkedAt: null,
      message: '尚未检测连接状态',
    },
  };
  try {
    s = { ...s, ...JSON.parse(fs.readFileSync(file, 'utf8')) };
  } catch {}
  s.config = cleanConfig(s.config);
  s.save = () => {
    const cleanLogin = s.login && typeof s.login === 'object' ? { ...s.login } : {};
    delete cleanLogin.bduss;
    delete cleanLogin.BDUSS;
    fs.writeFileSync(
      file,
      JSON.stringify({ ...s, login: cleanLogin, save: undefined }, null, 2),
    );
  };
  return s;
}

function result(s, op, extra = {}) {
  const id = crypto.randomUUID();
  const r = {
    ok: true,
    id,
    op,
    at: new Date().toISOString(),
    config: s.config,
    readOnly: !s.config.postingEnabled,
    ...extra,
  };
  s.save();
  return r;
}

export async function activate(ctx) {
  const pluginDataDir = resolvePluginDataDir(ctx);
  const soulDataDir = String(ctx.dataDir || path.resolve(pluginDataDir, '..', '..'));
  const s = loadState(pluginDataDir);
  const bdussStore = createBdussStore({ pluginDataDir });
  const timers = new Set();
  const tiebaRoot = String(ctx.config?.tiebaRoot || 'D:/deepseek js/tieba-mcp').trim();
  const bridge = String(
    ctx.config?.tiebaPython || path.join(tiebaRoot, '.venv', 'Scripts', 'python.exe'),
  ).trim();
  const pluginDir = path.dirname(fileURLToPath(import.meta.url));
  const bridgeScript = path.join(pluginDir, 'tieba_bridge.py');
  const htmlPath = path.join(pluginDir, 'ui', 'tieba.html');

  const callTieba = async (tool, args = {}, opts = {}) => {
    let bduss = '';
    if (opts.bdussOverride !== undefined) {
      bduss = String(opts.bdussOverride || '').trim();
    } else {
      try {
        bduss = await bdussStore.get();
      } catch {
        bduss = '';
      }
    }
    const childEnv = { ...process.env, TIEBA_MCP_ROOT: tiebaRoot };
    if (bduss) childEnv.TIEBA_BDUSS = bduss;
    else delete childEnv.TIEBA_BDUSS;

    const timeoutMs = clamp(opts.timeoutMs ?? 25000, 3000, 60000);

    return new Promise((resolve, reject) => {
      let p;
      try {
        p = spawn(bridge, [bridgeScript], {
          cwd: tiebaRoot,
          env: childEnv,
          windowsHide: true,
        });
      } catch (e) {
        reject(e);
        return;
      }
      let out = '';
      let err = '';
      let settled = false;
      const done = (e, v) => {
        if (settled) return;
        settled = true;
        clearTimeout(timer);
        if (e) reject(e);
        else resolve(v);
      };
      const timer = setTimeout(() => {
        try { p.kill(); } catch {}
        done(new Error('贴吧后端响应超时'));
      }, timeoutMs);

      p.stdout.on('data', (x) => {
        if (out.length < 4_000_000) out += x;
      });
      p.stderr.on('data', (x) => { if (err.length < 4000) err += x; });
      p.on('error', (e) => done(e));
      p.on('close', () => {
        try {
          const lastLine = out.trim().split(/\r?\n/).filter(Boolean).at(-1) || '{}';
          done(null, JSON.parse(lastLine));
        } catch {
          done(new Error(redactSecret(err || '贴吧后端返回无效 JSON', bduss).trim().slice(0, 300)));
        }
      });
      try {
        p.stdin.on('error', () => {});
        p.stdin.end(JSON.stringify({ tool, args }) + '\n');
      } catch (e) {
        done(e);
      }
    });
  };

  function getLoginSnapshot() {
    const src = bdussStore.source();
    const prev = s.login && typeof s.login === 'object' ? s.login : {};
    return {
      status: prev.status || (src !== 'none' ? 'login_expired' : 'anonymous_readable'),
      statusLabel:
        STATUS_LABELS[prev.status] ||
        (src !== 'none' ? STATUS_LABELS.login_expired : STATUS_LABELS.anonymous_readable),
      connected: prev.status === 'logged_in' && src !== 'none',
      anonymousReadable: Boolean(prev.anonymousReadable),
      source: src,
      hasStoredSecret: src === 'dpapi',
      hasEnvFallback: bdussStore.hasEnvFallback(),
      backend: bdussStore.backend(),
      user: sanitizeUser(prev.user),
      forumProbe: prev.forumProbe || null,
      checkedAt: prev.checkedAt || null,
      message: prev.message || '',
    };
  }

  async function runLoginTest({ probeForum = 'nba' } = {}) {
    const checkedAt = new Date().toISOString();
    const src = bdussStore.source();
    let probe;
    try {
      probe = await callTieba('verify_bduss', { probe_forum: probeForum });
    } catch (e) {
      s.login = {
        status: 'backend_unavailable',
        statusLabel: STATUS_LABELS.backend_unavailable,
        connected: false,
        anonymousReadable: false,
        source: src,
        hasStoredSecret: src === 'dpapi',
        hasEnvFallback: bdussStore.hasEnvFallback(),
        backend: bdussStore.backend(),
        user: null,
        forumProbe: { ok: false, fid: 0, fname: probeForum, error: String(e?.message || e) },
        checkedAt,
        message: '贴吧后端不可用：' + String(e?.message || e).slice(0, 200),
      };
      s.save();
      return s.login;
    }

    if (!probe || probe.ok === false) {
      const errMsg = String(probe?.error || '后端返回失败');
      s.login = {
        status: 'backend_unavailable',
        statusLabel: STATUS_LABELS.backend_unavailable,
        connected: false,
        anonymousReadable: false,
        source: src,
        hasStoredSecret: src === 'dpapi',
        hasEnvFallback: bdussStore.hasEnvFallback(),
        backend: bdussStore.backend(),
        user: null,
        forumProbe: { ok: false, fid: 0, fname: probeForum, error: errMsg },
        checkedAt,
        message: '贴吧后端不可用：' + errMsg.slice(0, 200),
      };
      s.save();
      return s.login;
    }

    const hasBduss = Boolean(probe.hasBduss);
    const valid = Boolean(probe.valid);
    const forumOk = Boolean(probe.forumProbe?.ok);
    const user = sanitizeUser(probe.user);

    let status = 'backend_unavailable';
    let message = '';
    if (hasBduss && valid) {
      status = 'logged_in';
      const display = user?.nickName || user?.userName || (user?.userId ? `UID ${user.userId}` : '');
      message = display ? `已登录贴吧账号：${display}` : '已登录贴吧账号';
    } else if (hasBduss && !valid) {
      status = 'login_expired';
      message = forumOk
        ? '贴吧登录态已失效，请重新扫码或导入新的 BDUSS（当前仍可匿名只读）'
        : '贴吧登录态已失效，且公开接口暂时不可达';
    } else if (!hasBduss && forumOk) {
      status = 'anonymous_readable';
      message = '未登录贴吧账号，当前可匿名只读浏览公开贴吧';
    } else {
      status = 'backend_unavailable';
      message = '贴吧公开接口不可用：' + String(probe.forumProbe?.error || '无法连接贴吧接口').slice(0, 200);
    }

    s.login = {
      status,
      statusLabel: STATUS_LABELS[status],
      connected: status === 'logged_in',
      anonymousReadable: forumOk,
      source: src,
      hasStoredSecret: src === 'dpapi',
      hasEnvFallback: bdussStore.hasEnvFallback(),
      backend: bdussStore.backend(),
      user: status === 'logged_in' ? user : null,
      forumProbe: probe.forumProbe || { ok: forumOk, fid: 0, fname: probeForum },
      checkedAt,
      message,
    };
    s.save();
    return s.login;
  }

  function manageProfile({ action = 'list', profile, patch, name } = {}) {
    const rawId = String(profile || '').trim();
    const id = rawId
      .toLowerCase()
      .replace(/[^a-z0-9_-]/g, '-')
      .replace(/^-+|-+$/g, '')
      .slice(0, 48);
    if (id && FORBIDDEN_PROFILE_IDS.has(id)) {
      return { ok: false, code: 'FORBIDDEN_PROFILE_ID', error: '档案 ID 不合法' };
    }
    const hasProfile = (k) => Boolean(k) && !FORBIDDEN_PROFILE_IDS.has(k) && Object.hasOwn(s.config.profiles || {}, k);

    if (action === 'create') {
      const targetId = id || ('profile-' + Date.now().toString(36));
      if (!targetId || FORBIDDEN_PROFILE_IDS.has(targetId) || hasProfile(targetId)) {
        return { ok: false, code: 'PROFILE_EXISTS_OR_INVALID', error: '档案 ID 已存在或无效' };
      }
      s.config.profiles[targetId] = {
        name: String(name || targetId).trim().slice(0, 80) || targetId,
        enabled: true,
        styleTarget: targetId,
        forums: [],
        weightedForums: [],
        randomPool: [],
        randomWeight: 15,
        perRound: s.config.perRound,
        threadsPerForum: s.config.threadsPerForum,
        floorsPerThread: s.config.floorsPerThread || 30,
        commentsPerThread: 0,
        includeComments: false,
      };
      return { ok: true, profileId: targetId };
    }
    if (action === 'delete') {
      if (!id || id === 'normal' || !hasProfile(id)) {
        return { ok: false, code: 'PROFILE_DELETE_DENIED', error: '默认档案 normal 不可删除，或目标档案不存在' };
      }
      delete s.config.profiles[id];
      if (s.profileState && Object.hasOwn(s.profileState, id)) delete s.profileState[id];
      if (s.config.activeProfile === id) s.config.activeProfile = 'normal';
      return { ok: true, profileId: id };
    }
    if (action === 'rename') {
      if (!hasProfile(id)) {
        return { ok: false, code: 'PROFILE_NOT_FOUND', error: '目标档案不存在' };
      }
      const nextName = String(name || '').trim().slice(0, 80);
      if (!nextName) return { ok: false, code: 'INVALID_NAME', error: '档案名称不能为空' };
      s.config.profiles[id].name = nextName;
      return { ok: true, profileId: id };
    }
    if (action === 'activate') {
      if (!hasProfile(id)) {
        return { ok: false, code: 'PROFILE_NOT_FOUND', error: '目标档案不存在' };
      }
      if (s.config.profiles[id].enabled === false) {
        return { ok: false, code: 'PROFILE_DISABLED', error: '该档案已停用，无法激活' };
      }
      s.config.activeProfile = id;
      return { ok: true, profileId: id };
    }
    if (action === 'update') {
      if (!hasProfile(id)) {
        return { ok: false, code: 'PROFILE_NOT_FOUND', error: '目标档案不存在' };
      }
      const cur = s.config.profiles[id];
      const safePatch = patch && typeof patch === 'object' ? patch : {};
      const next = { ...cur };
      if (safePatch.name !== undefined) {
        const cleanName = String(safePatch.name || '').trim().slice(0, 80);
        if (cleanName) next.name = cleanName;
      }
      if (safePatch.enabled !== undefined) next.enabled = Boolean(safePatch.enabled);
      if (safePatch.weightedForums !== undefined) {
        next.weightedForums = cleanForums(safePatch.weightedForums);
        next.forums = next.weightedForums.map((x) => x.fname);
      } else if (safePatch.forums !== undefined) {
        next.forums = cleanForumNames(safePatch.forums);
      }
      if (safePatch.randomPool !== undefined) {
        next.randomPool = cleanForumNames(safePatch.randomPool);
      }
      if (safePatch.randomWeight !== undefined) {
        next.randomWeight = clamp(safePatch.randomWeight, 0, 100);
      }
      if (safePatch.includeComments !== undefined) {
        next.includeComments = Boolean(safePatch.includeComments);
      }
      if (safePatch.perRound !== undefined) next.perRound = clamp(safePatch.perRound, 1, 100);
      if (safePatch.threadsPerForum !== undefined) next.threadsPerForum = clamp(safePatch.threadsPerForum, 1, 100);
      if (safePatch.floorsPerThread !== undefined) next.floorsPerThread = clamp(safePatch.floorsPerThread, 0, 6000);
      if (safePatch.commentsPerThread !== undefined) next.commentsPerThread = clamp(safePatch.commentsPerThread, 0, 6000);
      s.config.profiles[id] = next;
      return { ok: true, profileId: id };
    }
    return { ok: true, profileId: id || s.config.activeProfile };
  }

  async function runBrowse({ count, profile, forums, randomPool, randomWeight, includeComments } = {}) {
    if (!s.config.manualEnabled) {
      return { ok: false, code: 'MANUAL_DISABLED', error: '手动浏览功能已关闭' };
    }
    const profileId = String(profile || s.config.activeProfile || 'normal');
    const p = s.config.profiles?.[profileId] || s.config;
    const n = clamp(count ?? p.perRound ?? s.config.perRound, 1, 100);
    const ps = s.profileState || (s.profileState = {});
    const st = ps[profileId] || (ps[profileId] = { seen: [] });
    const weighted = cleanForums(forums || p.weightedForums || p.forums || s.config.weightedForums || []);
    const pool = cleanForumNames(
      randomPool !== undefined ? randomPool : (p.randomPool ?? s.config.randomPool ?? []),
    );
    const randProb = clamp(
      randomWeight !== undefined ? randomWeight : (p.randomWeight ?? s.config.randomWeight ?? 15),
      0,
      100,
    );

    const out = [];
    const failures = [];
    const startedAt = Date.now();

    const pickTarget = () => {
      const hasWeighted = weighted.length > 0;
      const hasPool = pool.length > 0;
      if (!hasWeighted && !hasPool) return null;
      if (hasPool && (!hasWeighted || Math.random() * 100 < randProb)) {
        const fname = pool[Math.floor(Math.random() * pool.length)];
        return { fname, source: 'random' };
      }
      const total = weighted.reduce((a, x) => a + Math.max(1, Number(x.weight) || 1), 0);
      let r = Math.random() * total;
      for (const x of weighted) {
        r -= Math.max(1, Number(x.weight) || 1);
        if (r <= 0) return { fname: x.fname, source: 'weighted' };
      }
      return { fname: weighted.at(-1).fname, source: 'weighted' };
    };

    const wantComments = Boolean(
      includeComments !== undefined
        ? includeComments
        : (p.includeComments ?? ((p.commentsPerThread || s.config.commentsPerThread) > 0)),
    );
    const threadsLimit = Math.max(5, clamp(p.threadsPerForum ?? s.config.threadsPerForum ?? 25, 1, 100));
    const floorsLimit = Math.max(1, clamp(p.floorsPerThread || s.config.floorsPerThread || 30, 1, 200));

    for (let i = 0; i < n; i++) {
      const picked = pickTarget();
      if (!picked) {
        failures.push({ index: i, fname: '', error: 'NO_FORUM_CONFIGURED（请先添加至少一个贴吧或随机池）' });
        continue;
      }
      const { fname, source } = picked;
      try {
        const raw = await callTieba('threads', { fname, page: 1, rn: threadsLimit });
        const rows = raw?.items || raw?.threads || raw?.data?.items || [];
        const fresh = rows.filter((x) => x?.tid && !st.seen.includes(String(x.tid)));
        const t = fresh[0] || rows[0];
        if (!t?.tid) {
          failures.push({ index: i, fname, source, error: raw?.error || 'NO_THREAD（未获取到主题帖）' });
          continue;
        }
        const tid = String(t.tid);
        st.seen = [...st.seen.filter((x) => x !== tid), tid].slice(-800);
        const post = await callTieba('posts', { tid: Number(t.tid), page: 1, rn: floorsLimit });
        const postItems = post?.items || post?.posts || post?.data?.items || [];
        let comments = [];
        if (wantComments) {
          const first = postItems[0];
          if (first?.pid) {
            const cRes = await callTieba('comments', { tid: Number(t.tid), pid: Number(first.pid), page: 1 });
            comments = cRes?.items || cRes?.comments || cRes?.data?.items || (Array.isArray(cRes) ? cRes : []);
          }
        }
        out.push({
          forum: fname,
          source,
          thread: t,
          posts: post,
          postsCount: Array.isArray(postItems) ? postItems.length : 0,
          comments,
          commentsCount: Array.isArray(comments) ? comments.length : 0,
        });
      } catch (e) {
        failures.push({ index: i, fname, source, error: String(e?.message || e) });
      }
    }

    return result(s, 'browse', {
      count: n,
      profile: profileId,
      durationMs: Date.now() - startedAt,
      items: out,
      failures,
      dedupe: 'recent-tid',
      backend: 'tieba-mcp',
      pending: false,
    });
  }

  async function runLearn({ profile, count, forums, randomPool, randomWeight, includeComments } = {}) {
    if (!s.config.learningEnabled) {
      return {
        ok: false,
        code: 'LEARNING_DISABLED',
        error: '语料学习开关已关闭；当前仅允许只读浏览，不会抓取或写入任何语料文件',
      };
    }
    const profileId = String(profile || s.config.activeProfile || 'normal');
    const p = s.config.profiles?.[profileId];
    if (!p) {
      return { ok: false, code: 'PROFILE_NOT_FOUND', error: `未找到学习档案：${profileId}` };
    }
    const browseRes = await runBrowse({
      profile: profileId,
      count,
      forums,
      randomPool,
      randomWeight,
      includeComments,
    });
    if (!browseRes.ok) return browseRes;
    if (!Array.isArray(browseRes.items) || browseRes.items.length === 0) {
      return {
        ok: false,
        code: 'NO_ITEMS_COLLECTED',
        error: '本轮未抓取到有效帖子，未写入语料与审批提案',
        failures: browseRes.failures || [],
      };
    }

    const { proposal, ledgerTotals } = recordLearningBatch({
      pluginDataDir,
      profileId,
      profileName: p.name || profileId,
      items: browseRes.items,
    });

    s.cost = {
      calls: (s.cost?.calls || 0) + browseRes.items.length,
      runs: (s.cost?.runs || 0) + 1,
      tokens: (s.cost?.tokens || 0) + (proposal.cost?.digestTokens || 0),
      fullTokens: (s.cost?.fullTokens || 0) + (proposal.cost?.fullTokens || 0),
      digestTokens: (s.cost?.digestTokens || 0) + (proposal.cost?.digestTokens || 0),
      estimatedCostCny: Number(
        ((s.cost?.estimatedCostCny || 0) + (proposal.cost?.estimatedCostCny || 0)).toFixed(6),
      ),
    };

    return result(s, 'learn_run', {
      profile: profileId,
      proposal,
      browse: {
        count: browseRes.count,
        itemsCount: browseRes.items.length,
        failures: browseRes.failures || [],
        durationMs: browseRes.durationMs,
      },
      cost: s.cost,
      profileTotals: ledgerTotals,
    });
  }

  const toolHandlers = {};
  const register = async (spec) => {
    toolHandlers[spec.name] = spec.handler;
    return typeof ctx.registerTool === 'function'
      ? ctx.registerTool({ ...spec, handler: async (args = {}) => spec.handler(args) })
      : null;
  };

  function applySafeGlobalConfigPatch(raw = {}) {
    const globalPatch = {};
    for (const k of SAFE_GLOBAL_CONFIG_KEYS) {
      if (raw?.[k] !== undefined) {
        if (k === 'weightedForums') globalPatch[k] = cleanForums(raw[k]);
        else if (k === 'randomPool') globalPatch[k] = cleanForumNames(raw[k]);
        else globalPatch[k] = raw[k];
      }
    }
    if (Object.keys(globalPatch).length > 0) {
      s.config = cleanConfig({
        ...s.config,
        ...globalPatch,
        postingEnabled: s.config.postingEnabled,
        learningEnabled: s.config.learningEnabled,
        memorySyncEnabled: s.config.memorySyncEnabled,
      });
    }
  }

  await register({
    name: 'tieba_config',
    description: '读取或更新贴吧插件配置。发帖和评论默认关闭，学习开关需通过 tieba_learning 二次确认切换。',
    parameters: { type: 'object', properties: { patch: { type: 'object' } } },
    handler: async ({ patch } = {}) => {
      if (patch && typeof patch === 'object') applySafeGlobalConfigPatch(patch);
      return result(s, 'config', { config: s.config });
    },
  });

  await register({
    name: 'tieba_profiles',
    description: '管理隔离的贴吧学习档案。每个档案独立保存贴吧权重、抓取数量和评论区设置。',
    parameters: {
      type: 'object',
      properties: {
        action: { type: 'string', enum: ['list', 'create', 'delete', 'rename', 'activate', 'update'] },
        profile: { type: 'string' },
        name: { type: 'string' },
        patch: { type: 'object' },
      },
    },
    handler: async (args = {}) => {
      const r = manageProfile(args);
      if (!r.ok) return r;
      return result(s, 'profiles', { activeProfile: s.config.activeProfile, profiles: s.config.profiles, profileId: r.profileId });
    },
  });

  await register({
    name: 'tieba_browse_config',
    description: '设置当前贴吧学习档案的手动刷贴吧参数。只修改配置，不会立即抓取。',
    parameters: {
      type: 'object',
      properties: {
        profile: { type: 'string' },
        perRound: { type: 'integer' },
        threadsPerForum: { type: 'integer' },
        floorsPerThread: { type: 'integer' },
        weightedForums: { type: 'array' },
        randomPool: { type: 'array' },
        randomWeight: { type: 'integer' },
        includeComments: { type: 'boolean' },
        commentsPerThread: { type: 'integer' },
      },
    },
    handler: async ({ profile, ...patch } = {}) => {
      const id = String(profile || s.config.activeProfile);
      const r = manageProfile({ action: 'update', profile: id, patch });
      if (!r.ok) return { ...r, profile: id };
      return result(s, 'browse_config', { profile: id, config: s.config.profiles[id] });
    },
  });

  const tiebaTools = {
    forum: { description: '读取贴吧信息', properties: { fname: { type: 'string' } } },
    threads: { description: '读取主题帖列表', properties: { fname: { type: 'string' }, page: { type: 'integer' }, rn: { type: 'integer' } } },
    posts: { description: '读取主题帖楼层', properties: { tid: { type: 'integer' }, page: { type: 'integer' }, rn: { type: 'integer' } } },
    comments: { description: '读取楼中楼', properties: { tid: { type: 'integer' }, pid: { type: 'integer' }, page: { type: 'integer' } } },
    search_in_forum: { description: '吧内搜索', properties: { fname: { type: 'string' }, query: { type: 'string' }, page: { type: 'integer' }, rn: { type: 'integer' } } },
    search_global: { description: '全站搜索', properties: { query: { type: 'string' }, page: { type: 'integer' }, rn: { type: 'integer' } } },
    user: { description: '读取贴吧用户信息', properties: { user: { type: 'string' } } },
    reply_me: { description: '读取我的回复', properties: { page: { type: 'integer' } } },
  };
  for (const [tool, def] of Object.entries(tiebaTools)) {
    await register({
      name: 'tieba_' + tool,
      description: def.description + '（只读）',
      parameters: { type: 'object', properties: def.properties },
      handler: async (args = {}) => {
        const x = await callTieba(tool, args);
        return result(s, tool, { backend: 'tieba-mcp', data: x, readOnly: true });
      },
    });
  }

  await register({
    name: 'tieba_status',
    description: '读取贴吧任务、学习、预算和登录状态。',
    parameters: { type: 'object', properties: {} },
    handler: async () =>
      result(s, 'status', {
        jobs: s.jobs,
        cost: s.cost,
        login: getLoginSnapshot(),
        activeProfile: s.config.activeProfile,
        profiles: s.config.profiles,
      }),
  });

  await register({
    name: 'tieba_browse',
    description: '手动刷贴吧。按权重与随机贴吧池采样并读取主题与楼层，支持可选楼中楼。',
    parameters: {
      type: 'object',
      properties: {
        count: { type: 'integer' },
        profile: { type: 'string' },
        forums: { type: 'array' },
        randomPool: { type: 'array' },
        randomWeight: { type: 'integer' },
        includeComments: { type: 'boolean' },
      },
    },
    handler: async (args = {}) => runBrowse(args),
  });

  await register({
    name: 'tieba_learning',
    description: '开启或关闭贴吧语料学习。关闭时不抓取、不摘要、不写入语料。',
    parameters: { type: 'object', properties: { enabled: { type: 'boolean' }, confirm: { type: 'boolean' } } },
    handler: async ({ enabled, confirm } = {}) => {
      if (enabled && !confirm) return { ok: false, code: 'CONFIRM_REQUIRED', error: '开启语料学习需要明确确认（confirm=true）' };
      s.config.learningEnabled = Boolean(enabled);
      return result(s, 'learning', { enabled: s.config.learningEnabled });
    },
  });

  await register({
    name: 'tieba_learn_run',
    description: '手动执行一轮贴吧语料学习：按档案隔离归档 corpus/latest/digest/stats 并生成待审批的 style.md 提案（关闭学习时拒绝写入）。',
    parameters: {
      type: 'object',
      properties: {
        profile: { type: 'string' },
        count: { type: 'integer' },
        includeComments: { type: 'boolean' },
      },
    },
    handler: async (args = {}) => runLearn(args),
  });

  await register({
    name: 'tieba_learn_review',
    description: '查看、审批、拒绝或撤销指定学习档案的 style.md 写入提案与来源追踪记录。',
    parameters: {
      type: 'object',
      properties: {
        action: { type: 'string', enum: ['list', 'approve', 'reject', 'revoke'] },
        profile: { type: 'string' },
        proposalId: { type: 'string' },
      },
    },
    handler: async ({ action = 'list', profile, proposalId } = {}) => {
      const profileId = String(profile || s.config.activeProfile || 'normal');
      if (action === 'approve') {
        const r = approveStyleProposal({
          pluginDataDir,
          profileId,
          proposalId,
          learningEnabled: Boolean(s.config.learningEnabled),
        });
        if (!r.ok) return r;
        let memorySync = { synced: false, reason: 'MEMORY_SYNC_DISABLED' };
        if (s.config.memorySyncEnabled) {
          const styleTarget = s.config.profiles?.[profileId]?.styleTarget || profileId;
          memorySync = syncApprovedProposalToMemory({
            dataDir: soulDataDir,
            proposal: r.proposal,
            styleTarget,
          });
        }
        return result(s, 'learn_approve', { ...r, proposal: undefined, memorySync });
      }
      if (action === 'reject') {
        const r = rejectStyleProposal({ pluginDataDir, profileId, proposalId });
        return r.ok ? result(s, 'learn_reject', r) : r;
      }
      if (action === 'revoke') {
        const r = revokeStyleEntry({ pluginDataDir, profileId, proposalId });
        if (!r.ok) return r;
        const memoryRevoke = revokeProposalFromMemory({ dataDir: soulDataDir, proposalId });
        return result(s, 'learn_revoke', { ...r, memoryRevoke });
      }
      return result(s, 'learn_overview', {
        learningEnabled: s.config.learningEnabled,
        memorySyncEnabled: Boolean(s.config.memorySyncEnabled),
        cost: s.cost,
        overview: getProfileLearningOverview({ pluginDataDir, profileId }),
      });
    },
  });

  const scheduler = createTiebaScheduler({
    getState: () => s,
    saveState: () => s.save(),
    executors: {
      browse: async ({ task, profile }) => {
        const r = await runBrowse({ profile, count: task?.count });
        if (!r.ok) return r;
        return {
          ok: true,
          summary: `档案[${r.profile}] 刷贴完成：成功 ${r.items?.length || 0} 条，失败 ${r.failures?.length || 0} 条`,
          data: r,
        };
      },
      learn: async ({ profile }) => {
        const r = await runLearn({ profile });
        if (!r.ok) return r;
        return {
          ok: true,
          summary: `档案[${r.profile}] 学习归档完成：提案 ${r.proposal?.proposalId || '—'}（速读 ${r.proposal?.cost?.digestTokens || 0} tok）`,
          data: r,
        };
      },
      sign: async () => {
        const login = await runLoginTest();
        if (login.status !== 'logged_in') {
          return {
            ok: false,
            code: 'LOGIN_REQUIRED',
            error: `定时签到需要已登录状态（当前状态：${login.statusLabel}）`,
          };
        }
        return {
          ok: false,
          code: 'SIGN_WRITE_DISABLED',
          error: '当前处于只读安全模式，贴吧自动签到写操作需在主动操作模块确认开启后执行',
        };
      },
      post: async () => ({
        ok: false,
        code: 'POSTING_DISABLED',
        error: '发帖总开关关闭或未配置已确认预览单，已拦截定时发帖',
      }),
    },
  });

  await register({
    name: 'tieba_schedule',
    description: '管理贴吧定时任务（定时刷贴、定时语料学习、定时签到、定时发帖），支持周期/时间配置、暂停、恢复、取消与日志查询。',
    parameters: {
      type: 'object',
      properties: {
        action: { type: 'string', enum: ['status', 'update', 'pause', 'resume', 'run_now', 'cancel', 'tick', 'logs'] },
        patch: { type: 'object' },
        task: { type: 'string', enum: ['browse', 'learn', 'sign', 'post'] },
      },
    },
    handler: async ({ action = 'status', patch, task } = {}) => {
      if (action === 'update') return result(s, 'schedule_update', scheduler.updateConfig(patch || {}));
      if (action === 'pause') return result(s, 'schedule_pause', scheduler.pause());
      if (action === 'resume') return result(s, 'schedule_resume', scheduler.resume());
      if (action === 'cancel') return scheduler.cancelRunning('工具调用取消');
      if (action === 'run_now') return scheduler.runTask(String(task || 'browse'), { trigger: 'manual' });
      if (action === 'tick') return result(s, 'schedule_tick', await scheduler.tick());
      return result(s, 'schedule_status', scheduler.getSnapshot());
    },
  });

  await register({
    name: 'tieba_login_start',
    description: '发起贴吧扫码登录或返回安全导入说明。凭据仅以 Windows DPAPI 密文保存，绝不明文落盘。',
    parameters: {
      type: 'object',
      properties: {
        mode: { type: 'string', enum: ['qr', 'bduss'] },
      },
    },
    handler: async ({ mode = 'qr' } = {}) => {
      if (mode === 'bduss') {
        return result(s, 'login_start', {
          mode: 'bduss',
          backend: bdussStore.backend(),
          uiUrl: '/api/p/tieba-soul/ui',
          message: '请在贴吧面板中通过本地加密接口导入 BDUSS，或配置 TIEBA_BDUSS 环境变量。',
        });
      }
      try {
        const qr = await callTieba('qr_init', {}, { bdussOverride: '' });
        if (!qr?.ok) {
          return { ok: false, code: 'QR_INIT_FAILED', error: qr?.error || '获取登录二维码失败' };
        }
        return result(s, 'login_start', {
          mode: 'qr',
          gid: qr.gid,
          sign: qr.sign,
          qrUrl: qr.qrUrl,
          uiUrl: '/api/p/tieba-soul/ui',
          message: '已生成百度贴吧登录二维码，请在贴吧面板中扫码或轮询完成加密保存。',
        });
      } catch (e) {
        return { ok: false, code: 'BACKEND_UNAVAILABLE', error: String(e?.message || e) };
      }
    },
  });

  await register({
    name: 'tieba_login_test',
    description: '执行四态连接测试（已登录 / 登录失效 / 匿名可读 / 后端不可用），绝不返回凭据。',
    parameters: { type: 'object', properties: {} },
    handler: async () => {
      const login = await runLoginTest();
      return result(s, 'login_test', {
        status: login.status,
        statusLabel: login.statusLabel,
        login,
        forumProbe: login.forumProbe,
      });
    },
  });

  await register({
    name: 'tieba_post_preview',
    description: '生成发帖或评论预览，不发送。',
    parameters: {
      type: 'object',
      properties: {
        title: { type: 'string' },
        content: { type: 'string' },
        replyRule: { type: 'string' },
        comment: { type: 'boolean' },
      },
    },
    handler: async (a = {}) =>
      result(s, 'post_preview', {
        preview: {
          title: String(a.title || '').slice(0, 120),
          content: String(a.content || '').slice(0, 4000),
          comment: Boolean(a.comment),
          replyRule: String(a.replyRule || '').slice(0, 500),
        },
        willSend: false,
      }),
  });

  await register({
    name: 'tieba_post_confirm',
    description: '发送已确认的贴吧操作。默认拒绝，需开启 postingEnabled 且二次确认。',
    parameters: { type: 'object', properties: { previewId: { type: 'string' }, confirm: { type: 'boolean' } } },
    handler: async ({ previewId, confirm } = {}) => {
      if (!s.config.postingEnabled || !confirm) {
        return { ok: false, code: 'POSTING_DISABLED_OR_CONFIRM_REQUIRED', previewId };
      }
      return result(s, 'post_confirm', { previewId, queued: true, receipt: 'pending_backend' });
    },
  });

  if (typeof ctx.registerRoute === 'function') {
    const route = async (req, res) => {
      const u = new URL(req.url || '/', 'http://127.0.0.1');
      const pathname = u.pathname.replace(/\/+$/, '');
      const method = String(req.method || 'GET').toUpperCase();

      if (method === 'GET' && pathname === '/api/p/tieba-soul/ui') {
        try {
          const page = fs.readFileSync(htmlPath, 'utf8');
          res.writeHead?.(200, { 'content-type': 'text/html; charset=utf-8' });
          return res.end?.(page);
        } catch (e) {
          return sendJson(res, 500, { ok: false, code: 'UI_READ_FAILED', error: String(e?.message || e) });
        }
      }

      if (method === 'GET' && pathname === '/api/p/tieba-soul/config') {
        return sendJson(res, 200, {
          ok: true,
          config: s.config,
          activeProfile: s.config.activeProfile,
          profiles: s.config.profiles,
          login: getLoginSnapshot(),
          jobs: s.jobs,
          cost: s.cost,
          readOnly: !s.config.postingEnabled,
        });
      }

      if (method === 'PATCH' && pathname === '/api/p/tieba-soul/config') {
        if (!isLoopbackRequest(req)) {
          return sendJson(res, 403, { ok: false, code: 'LOOPBACK_ONLY', error: '配置修改仅允许本机环回地址访问' });
        }
        let body;
        try {
          body = await readJsonBody(req);
        } catch (e) {
          return sendJson(res, 400, { ok: false, code: 'INVALID_BODY', error: String(e?.message || e) });
        }
        if (body?.profileAction) {
          const r = manageProfile({
            action: body.profileAction,
            profile: body.profile,
            name: body.name,
            patch: body.patch,
          });
          if (!r.ok) return sendJson(res, 400, r);
          s.save();
          return sendJson(res, 200, {
            ok: true,
            op: 'config_profile_' + body.profileAction,
            profileId: r.profileId,
            config: s.config,
            activeProfile: s.config.activeProfile,
            profiles: s.config.profiles,
            readOnly: !s.config.postingEnabled,
          });
        }
        if (body?.profile && body?.patch && typeof body.patch === 'object') {
          const r = manageProfile({ action: 'update', profile: body.profile, patch: body.patch });
          if (!r.ok) return sendJson(res, 400, r);
        }
        if (body?.activeProfile !== undefined) {
          const r = manageProfile({ action: 'activate', profile: body.activeProfile });
          if (!r.ok) return sendJson(res, 400, r);
        }
        applySafeGlobalConfigPatch(body || {});
        s.save();
        return sendJson(res, 200, {
          ok: true,
          op: 'config_patch',
          config: s.config,
          activeProfile: s.config.activeProfile,
          profiles: s.config.profiles,
          readOnly: !s.config.postingEnabled,
        });
      }

      if (method === 'POST' && pathname === '/api/p/tieba-soul/browse') {
        if (!isLoopbackRequest(req)) {
          return sendJson(res, 403, { ok: false, code: 'LOOPBACK_ONLY', error: '手动刷贴仅允许本机环回地址访问' });
        }
        let body;
        try {
          body = await readJsonBody(req);
        } catch (e) {
          return sendJson(res, 400, { ok: false, code: 'INVALID_BODY', error: String(e?.message || e) });
        }
        const r = await runBrowse({
          count: body?.count,
          profile: body?.profile,
          forums: body?.forums,
          randomPool: body?.randomPool,
          randomWeight: body?.randomWeight,
          includeComments: body?.includeComments,
        });
        return sendJson(res, r.ok ? 200 : 400, r);
      }

      if (pathname.startsWith('/api/p/tieba-soul/learning')) {
        if (!isLoopbackRequest(req)) {
          return sendJson(res, 403, { ok: false, code: 'LOOPBACK_ONLY', error: '语料学习接口仅允许本机环回地址访问' });
        }

        if (method === 'GET' && pathname === '/api/p/tieba-soul/learning') {
          const profileId = String(u.searchParams.get('profile') || s.config.activeProfile || 'normal');
          return sendJson(res, 200, {
            ok: true,
            learningEnabled: Boolean(s.config.learningEnabled),
            memorySyncEnabled: Boolean(s.config.memorySyncEnabled),
            cost: s.cost,
            overview: getProfileLearningOverview({ pluginDataDir, profileId }),
          });
        }

        if (method === 'POST' && pathname === '/api/p/tieba-soul/learning/memory-sync') {
          let body;
          try { body = await readJsonBody(req); } catch (e) {
            return sendJson(res, 400, { ok: false, code: 'INVALID_BODY', error: String(e?.message || e) });
          }
          const nextEnabled = Boolean(body?.enabled);
          if (nextEnabled && body?.confirm !== true) {
            return sendJson(res, 400, { ok: false, code: 'CONFIRM_REQUIRED', error: '开启记忆同步需要二次确认' });
          }
          s.config.memorySyncEnabled = nextEnabled;
          s.save();
          return sendJson(res, 200, {
            ok: true,
            memorySyncEnabled: s.config.memorySyncEnabled,
            config: s.config,
          });
        }

        if (method === 'POST' && pathname === '/api/p/tieba-soul/learning/toggle') {
          let body;
          try { body = await readJsonBody(req); } catch (e) {
            return sendJson(res, 400, { ok: false, code: 'INVALID_BODY', error: String(e?.message || e) });
          }
          const nextEnabled = Boolean(body?.enabled);
          if (nextEnabled && body?.confirm !== true) {
            return sendJson(res, 400, { ok: false, code: 'CONFIRM_REQUIRED', error: '开启语料学习需要二次确认' });
          }
          s.config.learningEnabled = nextEnabled;
          s.save();
          return sendJson(res, 200, {
            ok: true,
            learningEnabled: s.config.learningEnabled,
            config: s.config,
          });
        }

        if (method === 'POST' && pathname === '/api/p/tieba-soul/learning/run') {
          let body;
          try { body = await readJsonBody(req); } catch (e) {
            return sendJson(res, 400, { ok: false, code: 'INVALID_BODY', error: String(e?.message || e) });
          }
          const r = await runLearn({
            profile: body?.profile,
            count: body?.count,
            forums: body?.forums,
            randomPool: body?.randomPool,
            randomWeight: body?.randomWeight,
            includeComments: body?.includeComments,
          });
          return sendJson(res, r.ok ? 200 : 400, r);
        }

        if (method === 'POST' && pathname === '/api/p/tieba-soul/learning/approve') {
          let body;
          try { body = await readJsonBody(req); } catch (e) {
            return sendJson(res, 400, { ok: false, code: 'INVALID_BODY', error: String(e?.message || e) });
          }
          const profileId = String(body?.profile || s.config.activeProfile || 'normal');
          const r = approveStyleProposal({
            pluginDataDir,
            profileId,
            proposalId: body?.proposalId,
            learningEnabled: Boolean(s.config.learningEnabled),
          });
          let memorySync = { synced: false, reason: 'MEMORY_SYNC_DISABLED' };
          if (r.ok && s.config.memorySyncEnabled) {
            const styleTarget = s.config.profiles?.[profileId]?.styleTarget || profileId;
            memorySync = syncApprovedProposalToMemory({
              dataDir: soulDataDir,
              proposal: r.proposal,
              styleTarget,
            });
          }
          return sendJson(res, r.ok ? 200 : 400, {
            ...r,
            proposal: undefined,
            memorySync,
            overview: getProfileLearningOverview({ pluginDataDir, profileId }),
          });
        }

        if (method === 'POST' && pathname === '/api/p/tieba-soul/learning/reject') {
          let body;
          try { body = await readJsonBody(req); } catch (e) {
            return sendJson(res, 400, { ok: false, code: 'INVALID_BODY', error: String(e?.message || e) });
          }
          const profileId = String(body?.profile || s.config.activeProfile || 'normal');
          const r = rejectStyleProposal({ pluginDataDir, profileId, proposalId: body?.proposalId });
          return sendJson(res, r.ok ? 200 : 400, {
            ...r,
            overview: getProfileLearningOverview({ pluginDataDir, profileId }),
          });
        }

        if (method === 'POST' && pathname === '/api/p/tieba-soul/learning/revoke') {
          let body;
          try { body = await readJsonBody(req); } catch (e) {
            return sendJson(res, 400, { ok: false, code: 'INVALID_BODY', error: String(e?.message || e) });
          }
          const profileId = String(body?.profile || s.config.activeProfile || 'normal');
          const r = revokeStyleEntry({ pluginDataDir, profileId, proposalId: body?.proposalId });
          const memoryRevoke = r.ok
            ? revokeProposalFromMemory({ dataDir: soulDataDir, proposalId: body?.proposalId })
            : null;
          return sendJson(res, r.ok ? 200 : 400, {
            ...r,
            memoryRevoke,
            overview: getProfileLearningOverview({ pluginDataDir, profileId }),
          });
        }
      }

      if (pathname.startsWith('/api/p/tieba-soul/schedule')) {
        if (!isLoopbackRequest(req)) {
          return sendJson(res, 403, { ok: false, code: 'LOOPBACK_ONLY', error: '定时任务接口仅允许本机环回地址访问' });
        }
        if (method === 'GET' && pathname === '/api/p/tieba-soul/schedule') {
          return sendJson(res, 200, { ok: true, ...scheduler.getSnapshot() });
        }
        if (method === 'PATCH' && pathname === '/api/p/tieba-soul/schedule') {
          let body;
          try { body = await readJsonBody(req); } catch (e) {
            return sendJson(res, 400, { ok: false, code: 'INVALID_BODY', error: String(e?.message || e) });
          }
          return sendJson(res, 200, { ok: true, ...scheduler.updateConfig(body || {}) });
        }
        if (method === 'POST' && pathname === '/api/p/tieba-soul/schedule/pause') {
          return sendJson(res, 200, { ok: true, ...scheduler.pause() });
        }
        if (method === 'POST' && pathname === '/api/p/tieba-soul/schedule/resume') {
          return sendJson(res, 200, { ok: true, ...scheduler.resume() });
        }
        if (method === 'POST' && pathname === '/api/p/tieba-soul/schedule/cancel') {
          const r = scheduler.cancelRunning('面板手动取消');
          return sendJson(res, r.ok ? 200 : 400, { ...r, ...scheduler.getSnapshot() });
        }
        if (method === 'POST' && pathname === '/api/p/tieba-soul/schedule/run') {
          let body;
          try { body = await readJsonBody(req); } catch (e) {
            return sendJson(res, 400, { ok: false, code: 'INVALID_BODY', error: String(e?.message || e) });
          }
          const r = await scheduler.runTask(String(body?.task || 'browse'), { trigger: 'manual' });
          return sendJson(res, r.ok ? 200 : 400, { ...r, ...scheduler.getSnapshot() });
        }
        if (method === 'POST' && pathname === '/api/p/tieba-soul/schedule/tick') {
          const r = await scheduler.tick();
          return sendJson(res, 200, { ok: true, ...r, ...scheduler.getSnapshot() });
        }
      }

      if (pathname.startsWith('/api/p/tieba-soul/login')) {
        if (!isLoopbackRequest(req)) {
          return sendJson(res, 403, {
            ok: false,
            code: 'LOOPBACK_ONLY',
            error: '贴吧登录接口仅允许本机环回地址访问',
          });
        }

        if (method === 'GET' && pathname === '/api/p/tieba-soul/login/status') {
          return sendJson(res, 200, { ok: true, login: getLoginSnapshot() });
        }

        if (method === 'POST' && pathname === '/api/p/tieba-soul/login/qr/start') {
          try {
            const qr = await callTieba('qr_init', {}, { bdussOverride: '' });
            if (!qr?.ok) {
              return sendJson(res, 502, { ok: false, code: 'QR_INIT_FAILED', error: qr?.error || '获取二维码失败' });
            }
            return sendJson(res, 200, {
              ok: true,
              gid: qr.gid,
              sign: qr.sign,
              qrUrl: qr.qrUrl,
              qrDataUrl: qr.qrDataUrl || '',
            });
          } catch (e) {
            return sendJson(res, 503, {
              ok: false,
              code: 'BACKEND_UNAVAILABLE',
              error: String(e?.message || e),
            });
          }
        }

        if (method === 'POST' && pathname === '/api/p/tieba-soul/login/qr/poll') {
          let body;
          try {
            body = await readJsonBody(req);
          } catch (e) {
            return sendJson(res, 400, { ok: false, code: 'INVALID_BODY', error: String(e?.message || e) });
          }
          const sign = String(body?.sign || '').trim();
          const gid = String(body?.gid || '').trim();
          if (!sign) {
            return sendJson(res, 400, { ok: false, code: 'MISSING_SIGN', error: '缺少 sign 参数' });
          }
          try {
            const polled = await callTieba('qr_poll', { sign, gid }, { bdussOverride: '', timeoutMs: 12000 });
            if (polled?.ok && polled.status === 'logged_in' && polled.bduss) {
              await bdussStore.set(polled.bduss);
              const user = sanitizeUser(polled.user);
              const display = user?.nickName || user?.userName || (user?.userId ? `UID ${user.userId}` : '');
              s.login = {
                status: 'logged_in',
                statusLabel: STATUS_LABELS.logged_in,
                connected: true,
                anonymousReadable: true,
                source: 'dpapi',
                hasStoredSecret: true,
                hasEnvFallback: bdussStore.hasEnvFallback(),
                backend: bdussStore.backend(),
                user,
                forumProbe: s.login?.forumProbe || null,
                checkedAt: new Date().toISOString(),
                message: display ? `扫码登录成功：${display}` : '扫码登录成功',
              };
              s.save();
              return sendJson(res, 200, {
                ok: true,
                status: 'logged_in',
                user,
                login: getLoginSnapshot(),
              });
            }
            return sendJson(res, 200, {
              ok: Boolean(polled?.ok),
              status: polled?.status || 'waiting',
              error: polled?.error || undefined,
            });
          } catch (e) {
            return sendJson(res, 503, {
              ok: false,
              status: 'error',
              code: 'BACKEND_UNAVAILABLE',
              error: String(e?.message || e),
            });
          }
        }

        if (method === 'POST' && pathname === '/api/p/tieba-soul/login/bduss') {
          let body;
          try {
            body = await readJsonBody(req);
          } catch (e) {
            return sendJson(res, 400, { ok: false, code: 'INVALID_BODY', error: String(e?.message || e) });
          }
          const rawBduss = String(body?.bduss || '').replace(/[\r\n]/g, '').trim();
          if (!rawBduss) {
            return sendJson(res, 400, { ok: false, code: 'EMPTY_BDUSS', error: '请输入有效的 BDUSS' });
          }
          try {
            const check = await callTieba('verify_bduss', { probe_forum: 'nba' }, { bdussOverride: rawBduss });
            if (!check?.ok) {
              return sendJson(res, 503, {
                ok: false,
                code: 'BACKEND_UNAVAILABLE',
                error: check?.error || '贴吧后端不可用',
              });
            }
            if (!check.valid) {
              return sendJson(res, 400, {
                ok: false,
                code: 'BDUSS_INVALID',
                error: check.authError || 'BDUSS 校验失败或已过期，未保存',
              });
            }
            await bdussStore.set(rawBduss);
            const user = sanitizeUser(check.user);
            const display = user?.nickName || user?.userName || (user?.userId ? `UID ${user.userId}` : '');
            s.login = {
              status: 'logged_in',
              statusLabel: STATUS_LABELS.logged_in,
              connected: true,
              anonymousReadable: Boolean(check.forumProbe?.ok),
              source: 'dpapi',
              hasStoredSecret: true,
              hasEnvFallback: bdussStore.hasEnvFallback(),
              backend: bdussStore.backend(),
              user,
              forumProbe: check.forumProbe || null,
              checkedAt: new Date().toISOString(),
              message: display ? `已加密保存 BDUSS，当前账号：${display}` : '已加密保存 BDUSS 并验证通过',
            };
            s.save();
            return sendJson(res, 200, {
              ok: true,
              status: 'logged_in',
              user,
              login: getLoginSnapshot(),
            });
          } catch (e) {
            return sendJson(res, 500, {
              ok: false,
              code: 'SAVE_FAILED',
              error: String(e?.message || e),
            });
          }
        }

        if (method === 'POST' && pathname === '/api/p/tieba-soul/login/test') {
          const login = await runLoginTest();
          return sendJson(res, 200, { ok: true, login });
        }

        if (method === 'POST' && pathname === '/api/p/tieba-soul/login/logout') {
          try {
            await bdussStore.clear();
            const hasEnv = bdussStore.hasEnvFallback();
            s.login = {
              status: 'anonymous_readable',
              statusLabel: STATUS_LABELS.anonymous_readable,
              connected: false,
              anonymousReadable: Boolean(s.login?.anonymousReadable),
              source: hasEnv ? 'env' : 'none',
              hasStoredSecret: false,
              hasEnvFallback: hasEnv,
              backend: bdussStore.backend(),
              user: null,
              forumProbe: s.login?.forumProbe || null,
              checkedAt: new Date().toISOString(),
              message: hasEnv
                ? '已清除本地加密凭据（注意：当前进程仍存在 TIEBA_BDUSS 环境变量）'
                : '已退出登录并清除本地加密凭据',
            };
            s.save();
            return sendJson(res, 200, {
              ok: true,
              cleared: true,
              hasEnvFallback: hasEnv,
              login: getLoginSnapshot(),
            });
          } catch (e) {
            return sendJson(res, 500, {
              ok: false,
              code: 'LOGOUT_FAILED',
              error: String(e?.message || e),
            });
          }
        }
      }

      return sendJson(res, 404, { ok: false, code: 'NOT_FOUND' });
    };
    ctx.registerRoute('*', '/api/p/tieba-soul/*', route);
  }

  if (typeof ctx.registerService === 'function') {
    await ctx.registerService('tieba', {
      getStatus: () => ({
        config: s.config,
        login: getLoginSnapshot(),
        schedule: scheduler.getSnapshot(),
        cost: s.cost,
        readOnly: !s.config.postingEnabled,
      }),
      getLoginSnapshot,
      getScheduleSnapshot: () => scheduler.getSnapshot(),
      getLearningOverview: (profileId) =>
        getProfileLearningOverview({ pluginDataDir, profileId: profileId || s.config.activeProfile || 'normal' }),
    });
  }

  if (typeof ctx.registerMcpTool === 'function') {
    await ctx.registerMcpTool({
      name: 'tieba_status',
      description: '只读贴吧插件状态',
      readOnly: true,
      inputSchema: { type: 'object', properties: {} },
      handler: async () =>
        result(s, 'status', {
          jobs: s.jobs,
          cost: s.cost,
          login: getLoginSnapshot(),
          activeProfile: s.config.activeProfile,
          profiles: s.config.profiles,
        }),
    });
  }

  scheduler.start();

  const cleanup = async () => {
    scheduler.dispose();
    for (const t of timers) clearInterval(t);
    timers.clear();
    s.save();
  };
  ctx.onDispose?.(cleanup);
  return { ok: true, id: meta.id, version: meta.version };
}

export default { ...meta, activate };
