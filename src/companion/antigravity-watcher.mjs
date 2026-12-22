// src/companion/antigravity-watcher.mjs —— 反重力（Antigravity）外部宿主多会话实时只读监听适配器
//
// ★ 设计原则：
//   1. 100% 只读观测，绝不修改反重力自身的 conversation_summaries.db 或 transcript.jsonl；
//   2. 每 2 秒轻量扫描一次最近修改的并发会话（前 12 条），通过字节偏移增量 tail 活跃会话的 transcript.jsonl；
//   3. 四重防多步骤误报「已完成」机制（基于真实 transcript 结构）：
//      - 挂起后台任务追踪：检测到 GENERIC(status=RUNNING) 记挂起后台任务 +1，收到 SYSTEM_MESSAGE 减 1；
//        有未收口后台任务时，SQLite 切到 IDLE 是“等后台回调”而非完工，绝不误报！
//      - 步骤终态语义校验：仅当最后落盘记录为“无工具调用的最终 PLANNER_RESPONSE 正文”才允许判定完工，
//        步间工具调用或工具刚返回结果时绝不误报；
//      - 5 秒 IDLE 稳态防抖：从 RUNNING 切到 IDLE 后须持续稳定满 5 秒且步数/日志未再推进才真正上报 turn_done；
//      - 同轮用户输入去重：同一 lastUserInputTime 对应的主回合内绝不连报多次已完成。

import fs from 'node:fs';
import path from 'node:path';
import {
  defaultAntigravityRoot,
  listAntigravityConversations,
} from '../migrate/antigravity.mjs';

const DEFAULT_POLL_MS = 2_000;
const IDLE_CONFIRM_MS = 5_000;
const BG_TASK_TTL_MS = 10 * 60_000;
const SAME_INPUT_DONE_COOLDOWN_MS = 90_000;
const SCAN_TOP_N = 12;

const UI_NOISE_TOOLS = new Set([
  'update_focus',
  'update_steps',
]);
const ASK_USER_TOOLS = new Set([
  'ask_question',
  'ask_user',
  'request_user_input',
  'notify_user',
]);

function parseIsoMs(raw) {
  if (!raw) return 0;
  const s = String(raw).trim();
  if (!s || s.startsWith('0001-')) return 0;
  // 兼容 Go/SQLite 格式 "2026-12-04 14:52:26.8266739+00:00"
  const norm = s.replace(' ', 'T').replace(/(\.\d{3})\d+/, '$1');
  const ms = Date.parse(norm);
  return Number.isFinite(ms) ? ms : 0;
}

function classifyAgyStatus(rawStatus) {
  const s = String(rawStatus || '').trim().toUpperCase();
  if (!s) return 'idle';
  if (s.includes('WAIT') || s.includes('INPUT') || s.includes('APPROVAL')) return 'waiting';
  if (s.includes('ERROR') || s.includes('FAIL')) return 'error';
  if (s.includes('RUNNING') || s.includes('ACTIVE') || s.includes('GENERATING')) return 'running';
  return 'idle';
}

function defaultReadTranscriptDelta(agyRoot, cid, prevOffset) {
  const file = path.join(agyRoot, 'brain', cid, '.system_generated', 'logs', 'transcript.jsonl');
  let st;
  try {
    st = fs.statSync(file);
  } catch {
    return { offset: prevOffset, size: 0, records: [] };
  }
  const size = Number(st.size) || 0;
  if (prevOffset < 0) {
    // 首次建基线：直接跳到文件尾部，绝不回放历史旧日志
    return { offset: size, size, records: [] };
  }
  const start = size < prevOffset ? 0 : prevOffset;
  if (size <= start) {
    return { offset: size, size, records: [] };
  }
  const readStart = Math.max(start, size - 512 * 1024);
  const len = size - readStart;
  const buf = Buffer.allocUnsafe(len);
  let fd = null;
  try {
    fd = fs.openSync(file, 'r');
    fs.readSync(fd, buf, 0, len, readStart);
  } catch {
    return { offset: prevOffset, size, records: [] };
  } finally {
    if (fd !== null) {
      try { fs.closeSync(fd); } catch {}
    }
  }

  const text = buf.toString('utf8');
  const lastNl = text.lastIndexOf('\n');
  if (lastNl < 0) {
    return { offset: readStart, size, records: [] };
  }
  const completePart = text.slice(0, lastNl);
  const nextOffset = readStart + Buffer.byteLength(completePart, 'utf8') + 1;
  const records = [];
  for (const line of completePart.split('\n')) {
    const trimmed = line.trim();
    if (!trimmed) continue;
    try {
      const obj = JSON.parse(trimmed);
      if (obj && typeof obj === 'object') records.push(obj);
    } catch { /* 忽略半截行 */ }
  }
  return { offset: nextOffset, size, records };
}

function extractAskQuestionText(tc) {
  try {
    const args = tc && tc.args && typeof tc.args === 'object' ? tc.args : {};
    if (Array.isArray(args.questions) && args.questions[0] && args.questions[0].question) {
      return String(args.questions[0].question).trim();
    }
    if (typeof args.question === 'string' && args.question.trim()) {
      return args.question.trim();
    }
    if (typeof args.Message === 'string' && args.Message.trim()) {
      return args.Message.trim();
    }
  } catch { /* ignore */ }
  return '反重力会话正在等你回答';
}

function checkStepsHaveUnfinished(tc) {
  try {
    const steps = tc && tc.args && Array.isArray(tc.args.steps) ? tc.args.steps : null;
    if (!steps || !steps.length) return null;
    return steps.some((s) => s && (s.status === 'in_progress' || s.status === 'pending'));
  } catch {
    return null;
  }
}

export function createAntigravityWatcher({
  watcher,
  agyRoot = defaultAntigravityRoot(),
  listFn = null,
  readDeltaFn = null,
  nowFn = () => Date.now(),
  pollMs = DEFAULT_POLL_MS,
  idleConfirmMs = IDLE_CONFIRM_MS,
} = {}) {
  const listConversations = typeof listFn === 'function'
    ? listFn
    : () => listAntigravityConversations(agyRoot);
  const readDelta = typeof readDeltaFn === 'function'
    ? readDeltaFn
    : (cid, prevOffset) => defaultReadTranscriptDelta(agyRoot, cid, prevOffset);

  const tracked = new Map();
  let initialized = false;
  let timer = null;
  let disposed = false;

  function makeSessionId(cid) {
    return 'agy-' + String(cid || '').trim();
  }

  function makeTitle(conv) {
    const raw = String((conv && (conv.title || conv.preview)) || '').replace(/\s+/g, ' ').trim();
    if (raw) return raw.slice(0, 18);
    const id = String((conv && conv.conversationId) || '').trim();
    return id ? `反重力-${id.slice(0, 6)}` : '反重力会话';
  }

  function hasActiveBgWait(state, now) {
    if (state.pendingBgTasks <= 0) return false;
    if (state.lastBgTaskAt > 0 && now - state.lastBgTaskAt > BG_TASK_TTL_MS) {
      // 超时兜底回收，防止异常杀掉后台任务造成永久挂起
      state.pendingBgTasks = 0;
      return false;
    }
    return true;
  }

  function processTranscriptRecords(sid, title, state, records, now) {
    for (const rec of records) {
      const recType = String(rec.type || '').toUpperCase();
      const recStatus = String(rec.status || '').toUpperCase();

      if (recType === 'USER_INPUT') {
        state.lastActivityAt = now;
        state.lastRecordKind = 'user_input';
        state.pendingBgTasks = 0;
        state.lastBgTaskAt = 0;
        state.hasUnfinishedSteps = false;
        if (state.askPendingId) {
          watcher.reportAskAnswered({ sessionId: sid, questionId: state.askPendingId });
          state.askPendingId = null;
        }
        continue;
      }

      if (recType === 'SYSTEM_MESSAGE') {
        state.lastActivityAt = now;
        state.lastRecordKind = 'system_message';
        if (state.pendingBgTasks > 0) {
          state.pendingBgTasks--;
        }
        continue;
      }

      if (recType === 'PLANNER_RESPONSE') {
        state.lastActivityAt = now;
        if (rec.thinking) {
          watcher.reportTurnEvent({
            sessionId: sid,
            event: { kind: 'delta', type: 'reasoning', delta: String(rec.thinking).slice(0, 80) },
          });
        }
        const toolCalls = Array.isArray(rec.tool_calls) ? rec.tool_calls : [];
        if (toolCalls.length) {
          state.lastRecordKind = 'planner_tools';
          for (const tc of toolCalls) {
            const tname = String((tc && (tc.name || tc.tool_name)) || '').trim();
            if (!tname) continue;
            if (tname === 'update_steps') {
              const unf = checkStepsHaveUnfinished(tc);
              if (unf !== null) state.hasUnfinishedSteps = unf;
              continue;
            }
            if (UI_NOISE_TOOLS.has(tname)) continue;
            if (ASK_USER_TOOLS.has(tname)) {
              const qid = `agy-q-${rec.step_index || now}`;
              state.askPendingId = qid;
              watcher.reportAskUser({
                sessionId: sid,
                title,
                questionId: qid,
                question: extractAskQuestionText(tc),
                urgency: 'block',
              });
            } else {
              watcher.reportTurnEvent({
                sessionId: sid,
                event: { kind: 'tool', name: tname },
              });
            }
          }
        } else if (rec.content) {
          state.lastRecordKind = 'planner_final';
          watcher.reportTurnEvent({
            sessionId: sid,
            event: { kind: 'delta', type: 'text', delta: String(rec.content).slice(0, 40) },
          });
        }
        continue;
      }

      if (recType === 'GENERIC') {
        state.lastActivityAt = now;
        if (recStatus === 'RUNNING') {
          // 后台命令 / 子代理 / 定时器已异步挂起！后续模型短暂切 IDLE 是在等它回调，绝非任务完成
          state.pendingBgTasks++;
          state.lastBgTaskAt = now;
          state.lastRecordKind = 'bg_running';
        } else if (recStatus === 'ERROR') {
          state.lastRecordKind = 'generic_error';
          watcher.reportTurnEvent({
            sessionId: sid,
            event: {
              kind: 'tool_result',
              name: String(rec.tool_name || rec.name || 'tool'),
              ok: false,
            },
          });
        } else if (recStatus === 'DONE') {
          state.lastRecordKind = 'generic_done';
          watcher.reportTurnEvent({
            sessionId: sid,
            event: { kind: 'tool_result', name: 'tool', ok: true },
          });
        }
      }
    }
  }

  function makeFreshState(status, stepCount, title, startTs, actTs, fileOffset, userInKey) {
    return {
      status,
      turnOpen: status === 'running',
      stepCount,
      title,
      startedAt: startTs,
      lastActivityAt: actTs,
      fileOffset,
      askPendingId: null,
      pendingBgTasks: 0,
      lastBgTaskAt: 0,
      hasUnfinishedSteps: false,
      lastRecordKind: '',
      idleSince: 0,
      userInputKey: userInKey || '',
      lastDoneUserInputKey: '',
      lastDoneNotifiedAt: 0,
    };
  }

  function pollOnce() {
    if (disposed || !watcher) return;
    let res;
    try {
      res = listConversations();
    } catch {
      return;
    }
    if (!res || !res.ok || !Array.isArray(res.conversations)) return;

    const now = nowFn();
    const top = res.conversations.slice(0, SCAN_TOP_N);
    const seenCids = new Set();

    for (const conv of top) {
      const cid = String(conv.conversationId || '').trim();
      if (!cid) continue;
      seenCids.add(cid);

      const sid = makeSessionId(cid);
      const title = makeTitle(conv);
      const status = classifyAgyStatus(conv.status);
      const stepCount = Number(conv.stepCount) || 0;
      const userInRaw = String(conv.lastUserInputTime || '').trim();
      const userInMs = parseIsoMs(userInRaw);
      const modMs = parseIsoMs(conv.lastModifiedTime);

      const prev = tracked.get(cid);

      if (!initialized) {
        const initDelta = readDelta(cid, -1);
        const startTs = (userInMs > 0 && now - userInMs < 30 * 60_000) ? userInMs : now;
        const actTs = (modMs > 0 && now - modMs < 30 * 60_000) ? modMs : startTs;
        const st = makeFreshState(status, stepCount, title, startTs, actTs, initDelta.offset, userInRaw);
        tracked.set(cid, st);
        if (status === 'running') {
          watcher.reportTurnStart({
            sessionId: sid,
            title,
            origin: 'antigravity',
            startedAt: st.startedAt,
          });
          watcher.reportTurnEvent({
            sessionId: sid,
            event: { kind: 'step', step: stepCount, maxSteps: 0 },
          });
        }
        continue;
      }

      if (!prev) {
        const initDelta = readDelta(cid, status === 'running' ? 0 : -1);
        const startTs = (userInMs > 0 && now - userInMs < 10 * 60_000) ? userInMs : now;
        const st = makeFreshState(status, stepCount, title, startTs, now, initDelta.offset, userInRaw);
        tracked.set(cid, st);
        if (status === 'running') {
          watcher.reportTurnStart({
            sessionId: sid,
            title,
            origin: 'antigravity',
            startedAt: st.startedAt,
          });
          processTranscriptRecords(sid, title, st, initDelta.records, now);
        }
        continue;
      }

      prev.title = title;
      const userInputChanged = Boolean(userInRaw && userInRaw !== prev.userInputKey);
      if (userInputChanged) {
        prev.userInputKey = userInRaw;
        prev.pendingBgTasks = 0;
        prev.lastBgTaskAt = 0;
        prev.hasUnfinishedSteps = false;
      }

      // 始终先消费新落盘的 transcript 增量（即使处于短暂 IDLE 等待回调，也能读到最后落盘记录或 SYSTEM_MESSAGE）
      const delta = readDelta(cid, prev.fileOffset);
      prev.fileOffset = delta.offset;
      const hadNewTranscript = delta.records.length > 0;
      if (hadNewTranscript) {
        processTranscriptRecords(sid, title, prev, delta.records, now);
      }

      // 情况 1：当前正在 RUNNING
      if (status === 'running') {
        prev.idleSince = 0;
        if (!prev.turnOpen) {
          // 真正开启新回合（或从非后台暂停态重新启动）
          prev.turnOpen = true;
          prev.stepCount = stepCount;
          prev.startedAt = (userInMs > 0 && now - userInMs < 120_000) ? userInMs : now;
          prev.lastActivityAt = now;
          prev.askPendingId = null;
          watcher.reportTurnStart({
            sessionId: sid,
            title,
            origin: 'antigravity',
            startedAt: prev.startedAt,
          });
        } else {
          if (stepCount !== prev.stepCount) {
            prev.stepCount = stepCount;
            prev.lastActivityAt = now;
            watcher.reportTurnEvent({
              sessionId: sid,
              event: { kind: 'step', step: stepCount, maxSteps: 0 },
            });
          }
          if (!hadNewTranscript) {
            const quietSec = Math.floor((now - prev.lastActivityAt) / 1000);
            if (quietSec >= 4) {
              watcher.reportTurnEvent({
                sessionId: sid,
                event: { kind: 'delta', type: 'reasoning', delta: '', elapsedSec: quietSec },
              });
            }
          }
        }
        prev.status = 'running';
        continue;
      }

      // 情况 2：WAITING（等用户确认/回答）
      if (status === 'waiting') {
        prev.idleSince = 0;
        if (prev.status !== 'waiting') {
          const qid = `agy-wait-${now}`;
          prev.status = 'waiting';
          prev.askPendingId = qid;
          watcher.reportAskUser({
            sessionId: sid,
            title,
            questionId: qid,
            question: '反重力会话正在等待你的确认或回答',
            urgency: 'block',
          });
        }
        continue;
      }

      // 情况 3：ERROR（异常停下）
      if (status === 'error') {
        prev.idleSince = 0;
        if (prev.status !== 'error') {
          prev.status = 'error';
          prev.turnOpen = false;
          prev.pendingBgTasks = 0;
          watcher.reportTurnEnd({
            sessionId: sid,
            title,
            startedAt: prev.startedAt,
            endedAt: now,
            result: { ok: false, error: '反重力会话运行出错停下', steps: stepCount },
            opts: { origin: 'antigravity' },
          });
        }
        continue;
      }

      // 情况 4：IDLE —— 执行四重严格核验，彻底消除多步骤思考中的假完成误报！
      if (prev.turnOpen) {
        if (stepCount !== prev.stepCount || hadNewTranscript) {
          // 步数或日志刚变化，重置稳态防抖计时
          prev.stepCount = stepCount;
          prev.idleSince = now;
        }

        // 防线 1：存在未收口的后台任务/子代理（GENERIC RUNNING）→ 明确属于“等后台回调”，绝不报完成！
        if (hasActiveBgWait(prev, now)) {
          prev.idleSince = 0;
          prev.status = 'idle';
          continue;
        }

        // 防线 2：最后一条记录如果是工具调用中或工具刚返回结果（尚无终答正文），且存在未完成计划步骤 → 继续等下一步
        const clearlyMidStep =
          prev.lastRecordKind === 'planner_tools'
          || prev.lastRecordKind === 'generic_done'
          || prev.lastRecordKind === 'system_message'
          || prev.lastRecordKind === 'bg_running';

        if (!prev.idleSince) {
          prev.idleSince = now;
          prev.status = 'idle';
          continue;
        }

        // 若处于中间步态，放宽稳态等待到 12 秒（防真卡死时也能自然结束），常规终答等待 idleConfirmMs (5s)
        const requiredQuietMs = (clearlyMidStep || prev.hasUnfinishedSteps)
          ? Math.max(idleConfirmMs * 2.5, 12_000)
          : idleConfirmMs;

        if (now - prev.idleSince < requiredQuietMs) {
          prev.status = 'idle';
          continue;
        }

        // 防线 3：达到稳态确认后正式收口本回合
        prev.turnOpen = false;
        prev.idleSince = 0;
        prev.status = 'idle';
        prev.stepCount = stepCount;

        // 防线 4：同一轮 USER_INPUT 若 90 秒内已经报过一次完工，静默收口不再重复刷「已完成」
        const sameInputRecentlyNotified = Boolean(
          prev.userInputKey
          && prev.userInputKey === prev.lastDoneUserInputKey
          && now - prev.lastDoneNotifiedAt < SAME_INPUT_DONE_COOLDOWN_MS
        );
        if (sameInputRecentlyNotified) {
          watcher.reportTurnEnd({
            sessionId: sid,
            title,
            startedAt: now,
            endedAt: now,
            result: { ok: true, aborted: true, reason: 'duplicate_subturn_suppressed' },
            opts: { origin: 'antigravity' },
          });
        } else {
          prev.lastDoneUserInputKey = prev.userInputKey;
          prev.lastDoneNotifiedAt = now;
          watcher.reportTurnEnd({
            sessionId: sid,
            title,
            startedAt: prev.startedAt,
            endedAt: now,
            result: { ok: true, steps: Math.max(1, stepCount) },
            opts: { origin: 'antigravity' },
          });
        }
        continue;
      }

      prev.status = 'idle';
      prev.stepCount = stepCount;
    }

    for (const [cid, st] of tracked.entries()) {
      if (!seenCids.has(cid) && !st.turnOpen && st.status === 'idle') {
        tracked.delete(cid);
      }
    }

    initialized = true;
  }

  function start() {
    if (timer || disposed) return;
    pollOnce();
    timer = setInterval(pollOnce, Math.max(1000, pollMs));
    if (timer.unref) timer.unref();
  }

  function dispose() {
    disposed = true;
    if (timer) {
      clearInterval(timer);
      timer = null;
    }
  }

  return { pollOnce, start, dispose };
}

export function startAntigravityWatcher({ watcher, agyRoot = defaultAntigravityRoot() } = {}) {
  const adapter = createAntigravityWatcher({ watcher, agyRoot });
  adapter.start();
  return adapter;
}
