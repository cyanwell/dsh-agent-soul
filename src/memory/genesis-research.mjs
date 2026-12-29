import fs from 'node:fs';
import path from 'node:path';
import { createHash, randomUUID } from 'node:crypto';
import { openDatabase } from '../db/engine.mjs';
import { readonlyEnabled } from '../security/write-manifest.mjs';
import { buildSymbolIndex } from './genesis-symbols.mjs';

const DAY = 86400000;
const LIMIT = 24;
let fingerprint;
function snapshot() {
  return fingerprint ??= createHash('sha256').update('symbol-append-v1')
    .update(fs.readFileSync(new URL('./genesis-dev.json', import.meta.url)))
    .update(fs.readFileSync(new URL('../db/echo-hybrid-search.mjs', import.meta.url)))
    .digest('hex');
}
const empty = () => ({ enabled: false, paused: false, sessionId: '', mode: 'energy',
  revision: 0, active: [], queue: [], clue: '', summary: '', expires: 0 });
function fail(message) { throw Object.assign(new Error(message), { code: 'GENESIS_INPUT' }); }
const validQuery = q => typeof q === 'string' && q.trim() === q && q.length >= 2 && q.length <= 160 &&
  !/[\x00-\x1f@]|https?:|(?:password|token|secret|密码|密钥|验证码|sk-|bearer|api[_ -]?key)|[a-z0-9_-]{40,}/i.test(q);
const validSymbol = (q, c) => typeof c === 'string' && c.length <= 80 &&
  /^(?:--)?[A-Za-z][A-Za-z0-9_.-]+$/.test(c) && buildSymbolIndex([c]).match(q).symbols[0] === c;

function view(s) {
  const job = s.queue[0];
  const ready = job?.phase === 'ready';
  const progress = !job ? '暂无待研究课题' : ready ? '等待批准' :
    s.used >= LIMIT && s.day === Math.floor(Date.now()/DAY) ? '今日预算已用完' :
    '排队 ' + s.queue.length + ' 项，当前 ' + (job.phase === 'trial' ? '1/2' : '0/2');
  return { enabled:s.enabled, paused:s.paused, sessionId:s.sessionId, mode:s.mode, revision:s.revision,
    active:!!s.active.length, ready, pending:s.queue.length, progress, clue:s.clue,
    candidate:ready ? { query:job.query, correction:job.correction } : null,
    summary:ready ? '待批准「'+job.query+'」 + '+job.correction+'。内置语料中，原查询首条未命中，补充后命中。仅此一例，个人库效果未知。' : s.summary };
}

// One local grant, bounded queue. No write or directory creation before opt-in.
export function createResearch(dir) {
  if (!dir || !path.isAbsolute(dir)) throw new Error('Absolute data directory required');
  const file = path.join(dir, 'genesis', 'research.sqlite');
  function access(write, fn, initialize = false) {
    if (readonlyEnabled()) return fnDisabled(write, fn);
    if (!fs.existsSync(file) && !initialize) return fnDisabled(write, fn);
    if (initialize) fs.mkdirSync(path.dirname(file), { recursive:true });
    const db = openDatabase(file, { readOnly: !write });
    try {
      db.exec('PRAGMA busy_timeout=75');
      if (write) {
        db.exec('PRAGMA secure_delete=ON; BEGIN IMMEDIATE');
        if (initialize) db.exec('CREATE TABLE IF NOT EXISTS research(id INTEGER PRIMARY KEY, body TEXT NOT NULL)');
      }
      const raw = db.prepare('SELECT body FROM research WHERE id=1').get()?.body;
      let s = raw ? JSON.parse(raw) : empty();
      if (s.enabled && Date.now() >= s.expires) {
        s = { ...empty(), revision:s.revision + 1, day:s.day, used:s.used };
      }
      if (s.enabled && s.snapshot !== snapshot()) {
        s.active = [];
        s.queue = [];
        s.snapshot = snapshot();
        s.lease = null;
        s.summary = '实验环境变化，已停止旧试用，请重新确认。';
        s.revision++;
      }
      const result = fn(s);
      if (write) {
        const body = JSON.stringify(s);
        if (raw !== body) db.prepare('INSERT OR REPLACE INTO research VALUES(1,?)').run(body);
        db.exec('COMMIT');
      }
      return result;
    } finally { db.close(); }
  }
  function fnDisabled(write, fn) {
    if (write) fail('研究未授权或处于只读模式');
    return fn(empty());
  }
  const state = () => access(false, view);
  function maintain() {
    if (readonlyEnabled() || !fs.existsSync(file)) return;
    access(true, () => {});
  }
  function action(input) {
    const { action, sessionId, mode, revision } = input;
    return access(true, s => {
      if (typeof sessionId !== 'string' || !/^[\p{L}\p{N}_.:-]{1,128}$/u.test(sessionId) ||
          ['default','inspector'].includes(sessionId)) fail('请指定一个真实的独立会话 ID');
      if (s.enabled && sessionId !== s.sessionId) fail('请先撤销原会话授权');
      if (revision !== s.revision) fail('状态已变化，请刷新后再操作');
      const job = s.queue[0];
      switch (action) {
        case 'enable':
          if (mode === 'off') { if (!s.enabled) fail('请先授权'); s.paused = true; break; }
          if (!['energy','tray','independent'].includes(mode)) fail('模式无效');
          if (!s.enabled) Object.assign(s, { enabled:true, sessionId, expires:Date.now()+30*DAY, snapshot:snapshot() });
          s.paused = false;
          s.mode = mode;
          break;
        case 'revoke':
          Object.assign(s, empty(), { revision:s.revision, busyUntil:0, snapshot:null });
          break;
        default:
          if (!s.enabled) fail('请先授权');
          if (action === 'pause' || action === 'resume') s.paused = action === 'pause';
          else if (action === 'dismiss') s.clue = '';
          else if (action === 'confirm') {
            if (s.paused) fail('请先继续研究');
            const { query, correction } = input;
            if (!validQuery(query) || !validSymbol(query, correction)) fail('请填写无敏感信息的原问题及对应的唯一标准符号');
            if (s.queue.length >= 8 || s.active.length >= 16) fail('队列或试用名额已满');
            if ([...s.queue,...s.active].some(x => x.query === query)) fail('问题已在研究或试用中');
            s.queue.push({ query, correction, phase:'baseline', attempts:0 });
            if (s.clue === query) s.clue = '';
          } else if (action === 'apply') {
            if (s.paused || job?.phase !== 'ready' || s.active.length >= 16) fail('没有可应用的候选');
            s.active.push({ query:job.query, correction:job.correction });
            s.queue.shift();
            s.summary = '已试用「'+job.query+'」的补充符号 '+job.correction+'，可回滚最近一次应用。';
          } else if (action === 'discard') {
            if (!job) fail('没有待处理的课题');
            s.lease = null;
            s.queue.shift();
            s.summary = '已放弃当前课题，不改变现有策略。';
          } else if (action === 'rollback') {
            if (!s.active.length) fail('暂无试用策略');
            s.summary = '已回滚 '+s.active.pop().correction;
          } else fail('操作无效');
      }
      if (['enable','pause','resume','revoke'].includes(action)) s.lease = null;
      s.revision++;
      return view(s);
    }, action === 'enable');
  }

  function observe(sessionId, query, result) {
    if (!result?.ok || !result.abstained || result.timedOut || result.stage === 'NONE' ||
        result.abstainReason === 'ECHO_QUERY_BUSY' || !validQuery(query) || !fs.existsSync(file)) return;
    access(true, s => {
      if (!s.enabled || s.paused || s.sessionId !== sessionId || s.clue ||
          [...s.queue,...s.active].some(x => x.query === query)) return;
      s.clue = query;
      s.revision++;
    });
  }
  function expand(sessionId, query) {
    return access(false, s => {
      if (!s.enabled || s.paused || s.sessionId !== sessionId) return query;
      const rule = s.active.find(x => x.query === query);
      return rule && validSymbol(query, rule.correction) ? query+' '+rule.correction : query;
    });
  }
  function claim(independent, available) {
    if (!fs.existsSync(file) || readonlyEnabled()) return;
    return access(true, s => {
      const now = Date.now();
      const job = s.queue[0];
      if (!s.enabled || s.paused || !job || job.phase === 'ready' || s.lease?.until > now || s.busyUntil > now ||
          independent !== (s.mode === 'independent') || !available(s.mode)) return;
      const day = Math.floor(now/DAY);
      if (s.day !== day) { s.day = day; s.used = 0; }
      if (s.used >= LIMIT) return;
      if (job.attempts >= 3) {
        s.queue.shift();
        s.summary = '实验多次中断，已停止。请核实后重新确认。';
        s.revision++;
        return;
      }
      job.attempts++;
      s.used++;
      s.lease = { id:randomUUID(), until:now+30000 };
      return { ...job, id:s.lease.id, mode:s.mode };
    });
  }
  function finish(id, outcome) {
    return access(true, s => {
      if (!s.enabled || s.paused || s.lease?.id !== id || s.lease.until <= Date.now()) return false;
      const job = s.queue[0];
      s.lease = null;
      if (outcome === 'yield') { job.attempts--; return false; }
      if (!['hit','miss','unsupported'].includes(outcome)) return false;
      const success = job.phase === 'trial' && outcome === 'hit';
      if (job.phase === 'baseline' && outcome === 'miss') {
        job.phase = 'trial';
        job.attempts = 0;
      } else {
        if (success) job.phase = 'ready';
        else s.queue.shift();
        s.summary = '「'+job.query+'」 + '+job.correction+'。'+(success ?
          '内置语料中，原查询首条未命中，补充后命中。仅此一例，个人库效果未知。' :
          outcome === 'hit' ? '原查询已命中，无需改变。' :
          outcome === 'unsupported' ? '内置语料没有唯一目标，证据不足。' : '补充后仍未命中，不予应用。');
      }
      s.revision++;
      return true;
    });
  }
  const current = id => access(false, s => s.enabled && !s.paused && s.lease?.id === id);
  const foreground = () => access(true, s => {
    if (s.enabled && s.mode === 'independent') s.busyUntil = Date.now()+30000;
  });
  const blocked = () => access(false, s => s.busyUntil > Date.now());
  return { action, state, observe, expand, claim, finish, current, foreground, blocked, maintain };
}
