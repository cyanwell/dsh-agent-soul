// 回合驱动 —— AgentSoul v4 原生完全体 Harness 引擎
//
// ★ 核心能力：
//   1. 解除 12 步硬编码上限：默认 120 步，支持三级覆盖与 maxSteps===0 无限续航模式（内置 500 步安全兜底）；
//   2. 智能死循环守卫：追踪 toolName + canonicalArgsHash 与工具进展，连续重复先温和提醒换策略，执迷不悟再安全熔断；
//   3. 近限温柔提醒 + 结构化续跑回执（step_limit / canContinue:true），支持前端一键无缝续跑；
//   4. 真正的 AbortSignal 优雅中断 + 实时 Steer 纠偏注入 + 实时步数进度事件；
//   5. 无副作用只读工具 Promise.all 并发批处理，同时严格按原调用顺序落帧与合并 tool_calls 消息。

import crypto from 'node:crypto';
import fs from 'node:fs';
import path from 'node:path';
import { FRAME } from '../session/frame.mjs';
import { budgetFrames, estimateTokens } from './context-budget.mjs';
import { createProcessGuard } from './process-guard.mjs';
import { HuanqiBreak } from '../llm/client.mjs';
import { DeclWindow } from './decl-window.mjs';

export const DEFAULT_MAX_STEPS = 120;
export const HARD_SAFETY_CAP = 500;
export const DEFAULT_LOOP_REPEAT_LIMIT = 4;

/** 明确无副作用的只读工具白名单（仅白名单内工具允许同批并发执行） */
export const READ_ONLY_PARALLEL_TOOLS = new Set([
  // 内置文件与工作区只读检索
  'read_file',
  'read_file_range',
  'list_dir',
  'glob',
  'glob_files',
  'grep',
  'grep_files',
  'workspace_status',
  // ECHO / 记忆 / 账本 / 体检只读工具
  'soul_echo_search',
  'soul_echo_graph',
  'soul_echo_open',
  'soul_echo_stats',
  'soul_echo_semantic_search',
  'soul_echo_window_search',
  'soul_ledger',
  'soul_ledger_trace',
  'soul_recall',
  'soul_self',
  'soul_persona',
  'soul_sessions',
  'soul_frame',
  'soul_query',
  'soul_grep',
  'soul_file',
  'soul_skill',
  'soul_context',
  'soul_autonomy',
  'soul_mnemon',
  'soul_health',
  'soul_diagnose',
  'soul_federation_peers',
  'soul_federation_inbox',
  'soul_echo_pulse',
  // 原生编排只读观测
  'harness_list_subtasks',
]);

function isParallelReadOnlyCall(call) {
  if (!call || typeof call.name !== 'string') return false;
  const name = call.name;
  if (!READ_ONLY_PARALLEL_TOOLS.has(name)) return false;
  const args = (call.args && typeof call.args === 'object') ? call.args : {};
  // 部分工具在显式带写参数时降级为串行执行，兼顾速度与绝对安全
  if (name === 'soul_echo_graph' && args.track === true) return false;
  if (name === 'soul_ledger' && String(args.action || '').toLowerCase() === 'write') return false;
  if (name === 'soul_federation_inbox' && (args.markRead === true || Boolean(args.ackMessageId))) return false;
  if (name === 'soul_echo_pulse' && String(args.action || 'state').toLowerCase() !== 'state') return false;
  return true;
}

function parseNonNegativeInt(val) {
  if (val === undefined || val === null || val === '') return null;
  const n = Number(val);
  if (!Number.isFinite(n) || n < 0) return null;
  return Math.floor(n);
}

function parsePositiveInt(val, fallback) {
  if (val === undefined || val === null || val === '') return fallback;
  const n = Number(val);
  if (!Number.isFinite(n) || n <= 0) return fallback;
  return Math.floor(n);
}

/**
 * 解析回合步数上限：
 *   优先级：turnOpts.maxSteps > config.harness?.maxSteps > config.agent?.maxSteps > DEFAULT_MAX_STEPS (120)
 *   当解析结果为 0 时进入无限续航模式，仅以 HARD_SAFETY_CAP (500) 作防失控兜底。
 */
export function resolveStepBudget(turnOpts = {}, config = {}) {
  const candidates = [
    turnOpts && turnOpts.maxSteps,
    config && config.harness && config.harness.maxSteps,
    config && config.agent && config.agent.maxSteps,
  ];
  let requested = null;
  for (const c of candidates) {
    const parsed = parseNonNegativeInt(c);
    if (parsed !== null) {
      requested = parsed;
      break;
    }
  }
  if (requested === null) requested = DEFAULT_MAX_STEPS;

  if (requested === 0) {
    const safetyCap = parsePositiveInt(
      (turnOpts && turnOpts.hardSafetyCap) ?? (config && config.harness && config.harness.hardSafetyCap),
      HARD_SAFETY_CAP
    );
    return { unlimited: true, maxSteps: 0, stepCap: safetyCap };
  }
  return { unlimited: false, maxSteps: requested, stepCap: requested };
}

function canonicalizeValue(val) {
  if (val === null || val === undefined) return String(val);
  if (typeof val !== 'object') return JSON.stringify(val);
  if (Array.isArray(val)) return '[' + val.map(canonicalizeValue).join(',') + ']';
  const keys = Object.keys(val).sort();
  return '{' + keys.map((k) => JSON.stringify(k) + ':' + canonicalizeValue(val[k])).join(',') + '}';
}

function shortSha1(text) {
  return crypto.createHash('sha1').update(String(text || ''), 'utf8').digest('hex').slice(0, 16);
}

function buildBatchCallSignature(toolCalls) {
  return (toolCalls || [])
    .map((c) => String(c.name || '') + ':' + shortSha1(canonicalizeValue(c.args || {})))
    .join('|');
}

function buildBatchResultSignature(results) {
  return shortSha1(
    (results || [])
      .map((r) => (r.ok ? '1:' : '0:') + String(r.content || '').slice(0, 4000))
      .join('\u0000')
  );
}

function normalizeSteerTexts(items) {
  if (!Array.isArray(items) || !items.length) return [];
  const out = [];
  for (const item of items) {
    const t = typeof item === 'string'
      ? item.trim()
      : String((item && item.text) == null ? '' : item.text).trim();
    if (t) out.push(t);
  }
  return out;
}

export class AgentLoop {
  constructor({ store, llm, tools, config }) {
    this.store = store;
    this.llm = llm;
    this.tools = tools;
    this.config = config || {};
    this.personaCache = null;
    /** 器官钩子：每次模型调用前后会被通知。见 organs/ 目录。 */
    this.organs = [];
    // ★ 换气的跨轮窗口：连续 3 轮推理多样性都收敛 → 判退化。
    this.declWindow = new DeclWindow(this.config.huanqi && this.config.huanqi.declWindowOptions);
  }

  /** 人格层：把配置里列的文件读成一段文本（带 mtime 缓存） */
  personaText() {
    // 有 PersonaLayer 就用它（分层 + 可见裁剪）；否则退回旧的文件拼接
    if (this.personaLayer) {
      try { return this.personaLayer.render().text; } catch { /* 退回 */ }
    }
    const files = (this.config.persona && this.config.persona.files) || [];
    if (!files.length) return '';
    const stamp = files.map(f => { try { return fs.statSync(f).mtimeMs; } catch { return 0; } }).join(',');
    if (this.personaCache && this.personaCache.stamp === stamp) return this.personaCache.text;
    const parts = [];
    for (const f of files) {
      try { parts.push('\n\n<!-- ' + path.basename(f) + ' -->\n' + fs.readFileSync(f, 'utf8')); }
      catch { /* 读不到就跳过 */ }
    }
    const text = parts.join('');
    this.personaCache = { stamp, text };
    return text;
  }

  /** 把帧转成 OpenAI 消息（自动合并连续并发 TOOL_CALL 帧以符合 OpenAI/Anthropic 批调用协议） */
  #framesToMessages(frames) {
    const msgs = [];
    for (const f of frames) {
      switch (f.type) {
        case FRAME.USER:
          msgs.push({ role: 'user', content: f.text || '' });
          break;
        case FRAME.ASSISTANT:
          msgs.push({ role: 'assistant', content: f.text || '' });
          break;
        case 'summary':
          msgs.push({ role: 'system', content: String(f.text || '') });
          break;
        case FRAME.TOOL_CALL: {
          const tc = {
            id: f.callId,
            type: 'function',
            function: { name: f.name, arguments: JSON.stringify(f.args || {}) },
          };
          const prev = msgs.length ? msgs[msgs.length - 1] : null;
          if (prev && prev.role === 'assistant' && Array.isArray(prev.tool_calls) && !prev.content) {
            prev.tool_calls.push(tc);
          } else {
            msgs.push({ role: 'assistant', content: '', tool_calls: [tc] });
          }
          break;
        }
        case FRAME.TOOL_RESULT:
          msgs.push({ role: 'tool', tool_call_id: f.callId, content: String(f.content ?? '') });
          break;
        default:
          break;
      }
    }
    return msgs;
  }

  /**
   * 拼系统提示。
   */
  systemPrompt(sessionId, opts = {}) {
    const p = this.personaText();
    const base = '你是一个持续存在的 agent。你拥有长期会话记忆，每一步都会被记录。' +
      '需要调用工具时直接调用；不需要时直接用中文回答。';
    const reg = (opts && opts.tools) || this.tools;
    const toolLine = reg && reg.tools && reg.tools.size
      ? '\n\n可用工具：' + [...reg.tools.keys()].join('、')
      : '\n\n当前没有注册任何工具。';
    let ctx = '';
    try {
      const { renderContext, usedTokens } = this.__ctxMod || {};
      if (renderContext) {
        ctx = '\n\n===== 此刻 =====\n' + renderContext({
          at: new Date(),
          idleMs: this.__idleMs,
          usedTokens: (() => {
            const b = this.__lastBudget;
            if (b && this.__budgetSession === sessionId) {
              return estimateTokens(p) + b.keptTokens + estimateTokens((b.frames && b.frames[0] && b.frames[0].type === 'summary') ? b.frames[0].text : '');
            }
            return usedTokens ? usedTokens(this.store, sessionId, p) : undefined;
          })(),
          windowTokens: (this.config && this.config.context && this.config.context.windowTokens) || 1048576,
          watermark: this.config && this.config.context && this.config.context.watermark,
        });
      }
    } catch { ctx = ''; }
    let qs = '';
    try {
      const st = globalThis.__questionStore;
      if (st && typeof st.digest === 'function') {
        const d = st.digest(sessionId);
        const rows = [];
        for (const q of d.answered || []) rows.push('·（已回答）问：' + q.question + '　→ 答：' + q.answer);
        for (const q of d.open || []) rows.push('·（还没答）问：' + q.question);
        if (rows.length) {
          qs = '\n\n===== 你问过的问题 =====\n' + rows.join('\n')
            + '\n（★ 答案是**人给的**，可以当事实用；还没答的不要自己替他答。）';
        }
      }
    } catch { qs = ''; }
    let selfLayer = '';
    try {
      const sl = this.__selfLayer;
      if (sl && typeof sl.render === 'function') {
        selfLayer = sl.render({
          at: new Date(),
          sessionId,
          gapMinutes: Number.isFinite(this.__idleMs) ? Math.round(this.__idleMs / 60000) : undefined,
          lastNote: this.__lastNote,
        });
      }
    } catch { selfLayer = ''; }
    const selfBlock = selfLayer ? '\n\n===== 自我层（SELF） =====\n' + selfLayer : '';
    return base + toolLine + selfBlock + ctx + qs + (p ? '\n\n===== 人格 / 长期约定 =====' + p : '') + (opts && opts.extraSystemContext ? '\n\n' + String(opts.extraSystemContext).trim() : '');
  }

  /**
   * 跑一个回合。用户消息已经写进会话（调用方负责）。
   * @returns { text, steps, maxSteps?, maxStepsReached?, canContinue?, aborted?, loopGuardTriggered?, error? }
   */
  async turn(sessionId, onEvent, turnOpts = {}) {
    const emit = (e) => { try { onEvent && onEvent(e); } catch { /* 不让 UI 错误毁掉回合 */ } };
    const activeTools = (turnOpts && turnOpts.tools) || this.tools;
    const baseLlmCallOpts = (turnOpts && turnOpts.llmCall) || undefined;
    const signal = (turnOpts && turnOpts.signal) || (baseLlmCallOpts && baseLlmCallOpts.signal) || null;
    const llmCallOpts = signal
      ? { ...(baseLlmCallOpts || {}), signal }
      : baseLlmCallOpts;

    const budget = resolveStepBudget(turnOpts, this.config);
    const { unlimited, maxSteps, stepCap } = budget;

    const rawRepeatLimit = turnOpts && turnOpts.loopRepeatLimit !== undefined
      ? turnOpts.loopRepeatLimit
      : (this.config && this.config.harness && this.config.harness.loopRepeatLimit);
    const repeatLimit = rawRepeatLimit === false || rawRepeatLimit === 0
      ? 0
      : parsePositiveInt(rawRepeatLimit, DEFAULT_LOOP_REPEAT_LIMIT);

    const allowParallel = turnOpts && turnOpts.parallelReadOnlyTools !== undefined
      ? Boolean(turnOpts.parallelReadOnlyTools)
      : (this.config && this.config.harness && this.config.harness.parallelReadOnlyTools !== undefined
        ? Boolean(this.config.harness.parallelReadOnlyTools)
        : true);

    const consumeSteersFn = (turnOpts && typeof turnOpts.consumeSteers === 'function')
      ? turnOpts.consumeSteers
      : null;

    let steps = 0;
    let lastText = '';
    let nearLimitNotified = false;

    // 智能死循环守卫状态
    let lastCallSig = null;
    let lastResSig = null;
    let repeatStreak = 0;
    let repeatWarnedForSig = null;
    let pendingRepeatHint = '';

    const finishAborted = (stage, partialText = '') => {
      const reason = String((signal && signal.reason) || 'aborted');
      try {
        this.store.append(sessionId, FRAME.EVENT, {
          kind: 'turn-aborted',
          step: steps,
          stage,
          reason,
        });
      } catch { /* ignore */ }
      emit({ kind: 'aborted', sessionId, step: steps, maxSteps, stage, reason });
      return {
        text: partialText || lastText,
        steps,
        maxSteps,
        aborted: true,
        reason,
      };
    };

    const callLlmWithAbort = (messages, specs, onDelta) => {
      const llmPromise = Promise.resolve().then(() => this.llm.chatRetry(messages, specs, onDelta, 3, llmCallOpts));
      if (!signal) return llmPromise;
      if (signal.aborted) {
        llmPromise.catch(() => {});
        const err = new Error('turn aborted');
        err.__turnAborted = true;
        return Promise.reject(err);
      }
      // 防止 abort 抢先返回时底层迟到 reject 造成 UnhandledPromiseRejection
      llmPromise.catch(() => {});
      let onAbort;
      const abortPromise = new Promise((_, reject) => {
        onAbort = () => {
          const err = new Error(String(signal.reason || 'aborted'));
          err.__turnAborted = true;
          reject(err);
        };
        signal.addEventListener('abort', onAbort, { once: true });
      });
      return Promise.race([llmPromise, abortPromise]).finally(() => {
        if (onAbort) {
          try { signal.removeEventListener('abort', onAbort); } catch { /* ignore */ }
        }
      });
    };

    const ctxCfg = (this.config && this.config.context) || {};
    const maxFramesCfg = ctxCfg.maxFrames || 60;
    const maxTokensCfg = ctxCfg.maxTokens || 40000;
    const keepTailCfg = ctxCfg.keepTailFrames || 10;

    while (steps < stepCap) {
      if (signal && signal.aborted) {
        return finishAborted('before-step');
      }

      steps++;
      emit({
        kind: 'step',
        step: steps,
        maxSteps,
        unlimited,
        ...(unlimited ? { safetyCap: stepCap } : {}),
      });

      // ★ 实时 Steer 纠偏消费：每步开始前先消费纠偏消息、写会话帧并注入当前步上下文
      let steerBlock = '';
      if (consumeSteersFn) {
        try {
          const rawSteers = await Promise.resolve(consumeSteersFn());
          const texts = normalizeSteerTexts(rawSteers);
          if (texts.length) {
            const joined = texts.join('\n');
            this.store.append(sessionId, FRAME.USER, {
              text: '[实时纠偏] ' + joined,
              steer: true,
            });
            steerBlock = '===== 实时纠偏指令（Steer） =====\n'
              + '用户在任务进行中刚刚发来实时纠偏，请立刻按以下最新要求调整本步与后续操作：\n'
              + texts.map((t, i) => (i + 1) + '. ' + t).join('\n');
            emit({ kind: 'steer_applied', sessionId, step: steps, count: texts.length, texts });
          }
        } catch { /* 纠偏消费异常绝不炸主循环 */ }
      }

      // ★ 按 token 预算取帧
      const raw = this.store.recent(sessionId, maxFramesCfg);
      const bud = budgetFrames(raw, {
        maxTokens: maxTokensCfg,
        keepTail: keepTailCfg,
        sessionId,
      });
      this.__lastBudget = bud;
      this.__budgetSession = sessionId;

      // ★ v1.5.0：图记忆 HMM 会话级临时权重主动联想（每轮仅推送 Top-1 最强相关记忆 + 推理溯源链）
      let proactiveMemoryBlock = '';
      if (steps === 1 && typeof this.__hmmObserver === 'function') {
        try {
          let latestUserText = '';
          for (let i = bud.frames.length - 1; i >= 0; i--) {
            if (bud.frames[i] && bud.frames[i].type === FRAME.USER && bud.frames[i].text) {
              latestUserText = String(bud.frames[i].text);
              break;
            }
          }
          if (latestUserText.trim()) {
            const pulse = await Promise.resolve(this.__hmmObserver({ sessionId, text: latestUserText })).catch(() => null);
            if (pulse && pulse.pushed) {
              const p = pulse.pushed;
              const traceLines = Array.isArray(p.reasoningTrace) && p.reasoningTrace.length
                ? p.reasoningTrace.slice(0, 6).map((s, idx) =>
                    `  ${idx + 1}. [轮#${s.turn ?? '?'}] ${s.nodeId || ''}${s.viaEdge ? ' --(' + s.viaEdge + ')-->' : ''} ${s.ptr || ''}${s.terms && s.terms.length ? ' {' + s.terms.slice(0, 3).join(',') + '}' : ''}`
                  ).join('\n')
                : '  (直达种子高权激活)';
              proactiveMemoryBlock = [
                '===== ECHO 图记忆主动联想（Top-1 专注单推） =====',
                `门牌：${p.ptr || p.nodeId}（会话临时权重 ${Number(p.ephemeralWeight || 0).toFixed(2)}，连续 ${p.turnsAccumulated || 1} 轮抬升）`,
                p.snippet ? `关联原文摘要：${String(p.snippet).slice(0, 280)}` : '',
                '可追溯推理链：\n' + traceLines,
                '（提示：本轮仅推送 1 条最强相关记忆以保持专注；如需回溯完整上下文请按门牌调用 soul_echo_open。）',
              ].filter(Boolean).join('\n');
              emit({ type: 'echo_proactive_push', sessionId, pushed: p, topicShifted: Boolean(pulse.topicShifted) });
            }
          }
        } catch { /* 图脉冲异常绝不影响主对话 */ }
      }

      // ★ 近限温柔提醒（有限步数模式，剩余 3 步时触发一次性轻提示）
      let nearLimitBlock = '';
      if (!unlimited && stepCap > 3 && !nearLimitNotified && (stepCap - steps) === 3) {
        nearLimitNotified = true;
        const warnText = '当前回合还剩 3 步，如任务未完可先整理阶段成果，用户可一键继续执行。';
        nearLimitBlock = '===== 步数近限提醒 =====\n' + warnText;
        emit({ kind: 'step_warning', step: steps, maxSteps, remaining: 3, message: warnText });
      }

      // ★ 死循环守卫一次性温和提醒
      let repeatHintBlock = '';
      if (pendingRepeatHint) {
        repeatHintBlock = '===== 执行策略提醒 =====\n' + pendingRepeatHint;
        pendingRepeatHint = '';
      }

      const rawExtraCtx = typeof turnOpts?.systemContext === 'function'
        ? await Promise.resolve(turnOpts.systemContext()).catch(() => '')
        : (turnOpts?.systemContext || '');

      const extraSystemContext = [
        rawExtraCtx,
        proactiveMemoryBlock,
        steerBlock,
        nearLimitBlock,
        repeatHintBlock,
      ].filter((s) => s && String(s).trim()).join('\n\n');

      // 先取 specs()，确保动态热重载插件工具先完成同步再拼入 systemPrompt
      const specs = activeTools && typeof activeTools.specs === 'function' ? activeTools.specs() : [];
      const sysPrompt = this.systemPrompt(sessionId, { tools: activeTools, extraSystemContext });
      const userImages = Array.isArray(turnOpts?.latestImages) && steps === 1 ? turnOpts.latestImages : null;
      const msgs = this.#framesToMessages(bud.frames);
      if (userImages && userImages.length && msgs.length) {
        for (let mi = msgs.length - 1; mi >= 0; mi--) {
          if (msgs[mi].role === 'user' && typeof msgs[mi].content === 'string') {
            msgs[mi] = { ...msgs[mi], content: [{ type: 'text', text: msgs[mi].content }, ...userImages] };
            break;
          }
        }
      }
      const messages = [{ role: 'system', content: sysPrompt }, ...msgs];

      if (signal && signal.aborted) {
        return finishAborted('before-llm');
      }

      // ★ 器官观察点：调用前
      const obs = { step: steps, sessionId, text: '', reasoning: '', hasOutput: false };
      for (const o of this.organs) { try { o.beforeCall && o.beforeCall(obs); } catch {} }

      // ★ 换气（过程判据）：监视推理过程
      const guard = (this.config.huanqi && this.config.huanqi.processGuard !== false)
        ? createProcessGuard(this.config.huanqi && this.config.huanqi.processGuardOptions)
        : null;

      let result;
      try {
        result = await callLlmWithAbort(messages, specs, (ch) => {
          if (signal && signal.aborted) return;
          if (ch.type === 'text') obs.text += ch.delta;
          if (ch.type === 'reasoning') obs.reasoning += ch.delta;
          emit({ kind: 'delta', ...ch });
          if (guard && ch.type === 'reasoning') {
            const v = guard.push(ch.delta);
            if (v && v.shouldBreak) {
              const err = new HuanqiBreak(v);
              err.partial = { text: obs.text, reasoning: obs.reasoning };
              throw err;
            }
          }
        });
        if (guard) {
          const vf = guard.final();
          if (vf && vf.shouldBreak) throw new HuanqiBreak(vf);
        }
      } catch (e) {
        if ((e && (e.__turnAborted || e.name === 'AbortError')) || (signal && signal.aborted)) {
          if (obs.text || obs.reasoning) {
            try {
              this.store.append(sessionId, FRAME.ASSISTANT, {
                text: obs.text || '',
                ...(obs.reasoning ? { reasoning: obs.reasoning } : {}),
              });
            } catch { /* ignore */ }
          }
          return finishAborted('during-llm', obs.text || '');
        }
        if (e && e.__huanqiBreak) {
          const d = e.detail || {};
          if (obs.text || obs.reasoning) {
            this.store.append(sessionId, FRAME.ASSISTANT, {
              text: obs.text || '',
              ...(obs.reasoning ? { reasoning: obs.reasoning } : {}),
            });
          }
          this.store.append(sessionId, FRAME.EVENT, {
            kind: 'huanqi-break',
            step: steps,
            reason: d.reason || null,
            chars: d.chars || 0,
            tailSpan: d.tailSpan || 0,
            repeatRatio: d.repeatRatio || 0,
          });
          emit({ kind: 'huanqi-break', reason: d.reason || null, chars: d.chars || 0 });
          return { text: obs.text || lastText, steps, maxSteps, huanqiBreak: d };
        }
        const msg = String((e && e.message) || e);
        this.store.append(sessionId, FRAME.ERROR, { message: msg });
        emit({ kind: 'error', message: msg });
        return { text: lastText, steps, maxSteps, error: msg };
      }

      if (signal && signal.aborted) {
        if (result && (result.text || result.reasoning)) {
          this.store.append(sessionId, FRAME.ASSISTANT, {
            text: result.text || '',
            ...(result.reasoning ? { reasoning: result.reasoning } : {}),
          });
        }
        return finishAborted('after-llm', (result && result.text) || '');
      }

      // 落 assistant 帧（有正文或有推理都记）
      if (result.text || result.reasoning) {
        this.store.append(sessionId, FRAME.ASSISTANT, {
          text: result.text,
          ...(result.reasoning ? { reasoning: result.reasoning } : {}),
        });
        if (result.text) { lastText = result.text; emit({ kind: 'text', text: result.text }); }
      }

      // ★ 换气 · 跨轮判据
      const declHit = this.declWindow.push(sessionId, obs.reasoning);
      if (declHit && declHit.shouldReport) {
        this.store.append(sessionId, FRAME.EVENT, {
          kind: 'huanqi-decl-' + declHit.level,
          step: steps,
          median: declHit.median,
          window: declHit.window,
          chars: declHit.chars,
          escalated: declHit.escalated,
          top: declHit.top,
        });
        emit({ kind: 'huanqi-decl-' + declHit.level, median: declHit.median, window: declHit.window });

        if (declHit.level === 'intervene' && this.huanqiIntervene && !this.__intervening) {
          this.__intervening = true;
          const sid = sessionId;
          const why = { median: declHit.median, window: declHit.window, chars: declHit.chars };
          Promise.resolve()
            .then(() => this.huanqiIntervene({ sessionId: sid }))
            .then((res) => {
              try {
                this.store.append(sid, FRAME.EVENT, {
                  kind: 'huanqi-intervene-result',
                  stage: res && res.stage,
                  ok: res && res.ok,
                  ranges: res && res.ranges ? res.ranges.length : 0,
                  reason: res && res.reason,
                  trigger: why,
                });
                emit({ kind: 'huanqi-intervene-result', stage: res && res.stage, ok: res && res.ok });
              } catch {}
            })
            .catch((e) => {
              try { this.store.append(sid, FRAME.ERROR, { message: '换气干预失败：' + String((e && e.message) || e).slice(0, 200) }); } catch {}
            })
            .finally(() => { this.__intervening = false; });
        }
      }

      // ★ 器官观察点：调用后
      const toolCalls = Array.isArray(result.toolCalls) ? result.toolCalls : [];
      obs.hasOutput = Boolean(result.text) || toolCalls.length > 0;
      for (const o of this.organs) {
        try {
          const v = o.afterCall && o.afterCall(obs);
          if (v && v.breakTurn) {
            const msg = '[换气] ' + (v.reason || '判定这一轮是废的') + '，已中断';
            this.store.append(sessionId, FRAME.ERROR, { message: msg });
            emit({ kind: 'error', message: msg });
            return { text: lastText, steps, maxSteps, error: msg };
          }
        } catch {}
      }

      // 有工具调用 → 执行（只读全批支持并发，含写工具严格串行） → 死循环守卫 → 继续循环
      if (toolCalls.length) {
        if (signal && signal.aborted) {
          return finishAborted('before-tools');
        }

        const canParallel = allowParallel && toolCalls.length > 1 && toolCalls.every(isParallelReadOnlyCall);
        const batchOutcomes = [];

        if (canParallel) {
          // 1. 按原调用顺序全部落 TOOL_CALL 帧并推 UI 事件
          for (const call of toolCalls) {
            this.store.append(sessionId, FRAME.TOOL_CALL, { callId: call.id, name: call.name, args: call.args });
            emit({ kind: 'tool', callId: call.id, name: call.name, args: call.args, parallel: true });
          }
          // 2. Promise.all 并发执行
          const rawResults = await Promise.all(
            toolCalls.map((call) =>
              Promise.resolve()
                .then(() => activeTools.execute(call.name, call.args, { sessionId, signal }))
                .catch((err) => ({ ok: false, error: String((err && err.message) || err) }))
            )
          );
          // 3. 严格按原调用顺序落 TOOL_RESULT 帧
          for (let i = 0; i < toolCalls.length; i++) {
            const call = toolCalls[i];
            const r = rawResults[i] || { ok: false, error: '未知工具返回' };
            const content = r.ok ? String(r.content ?? '') : ('[失败] ' + (r.reason || r.error || '未知'));
            this.store.append(sessionId, FRAME.TOOL_RESULT, { callId: call.id, name: call.name, content });
            emit({ kind: 'tool_result', callId: call.id, name: call.name, ok: Boolean(r.ok), content: content.slice(0, 400), parallel: true });
            batchOutcomes.push({ ok: Boolean(r.ok), content });
          }
          if (signal && signal.aborted) {
            return finishAborted('after-tools');
          }
        } else {
          for (const call of toolCalls) {
            if (signal && signal.aborted) {
              return finishAborted('during-tools');
            }
            this.store.append(sessionId, FRAME.TOOL_CALL, { callId: call.id, name: call.name, args: call.args });
            emit({ kind: 'tool', callId: call.id, name: call.name, args: call.args });

            let r;
            try {
              r = await activeTools.execute(call.name, call.args, { sessionId, signal });
            } catch (err) {
              r = { ok: false, error: String((err && err.message) || err) };
            }
            const content = r.ok ? String(r.content ?? '') : ('[失败] ' + (r.reason || r.error || '未知'));
            this.store.append(sessionId, FRAME.TOOL_RESULT, { callId: call.id, name: call.name, content });
            emit({ kind: 'tool_result', callId: call.id, name: call.name, ok: Boolean(r.ok), content: content.slice(0, 400) });
            batchOutcomes.push({ ok: Boolean(r.ok), content });

            if (signal && signal.aborted) {
              return finishAborted('during-tools');
            }
          }
        }

        // ★ 智能死循环守卫：追踪连续相同工具+参数签名且无新进展
        if (repeatLimit > 0) {
          const callSig = buildBatchCallSignature(toolCalls);
          const resSig = buildBatchResultSignature(batchOutcomes);
          const allFailed = batchOutcomes.length > 0 && batchOutcomes.every((x) => !x.ok);

          if (callSig === lastCallSig) {
            if (resSig === lastResSig || allFailed) {
              repeatStreak += 1;
            } else {
              // 虽调用同参数，但成功获得不同新输出（如轮询后台作业进度变化）→ 视为有进展，不误杀
              repeatStreak = 1;
              lastResSig = resSig;
              repeatWarnedForSig = null;
            }
          } else {
            lastCallSig = callSig;
            lastResSig = resSig;
            repeatStreak = 1;
            repeatWarnedForSig = null;
          }

          const toolNames = [...new Set(toolCalls.map((c) => c.name))];
          if (repeatStreak >= repeatLimit + 2) {
            const reason = `智能死循环守卫已安全熔断：连续 ${repeatStreak} 次以完全相同的参数调用工具（${toolNames.join('、')}）且无新进展，已停止以防空转。`;
            this.store.append(sessionId, FRAME.EVENT, {
              kind: 'loop-repeat-break',
              step: steps,
              repeatCount: repeatStreak,
              limit: repeatLimit,
              tools: toolNames,
              reason,
            });
            emit({
              kind: 'loop_guard',
              step: steps,
              maxSteps,
              repeatCount: repeatStreak,
              limit: repeatLimit,
              tools: toolNames,
              message: reason,
            });
            return {
              text: lastText,
              steps,
              maxSteps,
              loopGuardTriggered: true,
              repeatCount: repeatStreak,
              reason,
            };
          }

          if (repeatStreak >= repeatLimit && repeatWarnedForSig !== callSig) {
            repeatWarnedForSig = callSig;
            pendingRepeatHint = `你已连续 ${repeatStreak} 次使用完全相同的工具与参数（${toolNames.join('、')}）且未产生新进展。请立即更换检索词、换用其它工具、或者直接基于已有结果给出总结，不要继续重复同一调用。`;
            this.store.append(sessionId, FRAME.EVENT, {
              kind: 'loop-repeat-warn',
              step: steps,
              repeatCount: repeatStreak,
              limit: repeatLimit,
              tools: toolNames,
            });
            emit({
              kind: 'loop_repeat_warn',
              step: steps,
              maxSteps,
              repeatCount: repeatStreak,
              limit: repeatLimit,
              tools: toolNames,
              message: pendingRepeatHint,
            });
          }
        }

        continue;   // 再调一次模型
      }

      // ★ 器官闸门：没有工具调用不等于「做完了」
      let voided = null;
      for (const o of this.organs) {
        try {
          const v = o.endTurn && o.endTurn(obs);
          if (v && v.voidTurn) { voided = v; break; }
        } catch {}
      }
      if (voided) {
        emit({ kind: 'void', reason: voided.reason || '废轮', step: steps });
        this.store.append(sessionId, FRAME.SYSTEM, { text: '[换气] 这一轮没有产出，重开（' + (voided.reason || '') + '）' });
        continue;
      }

      // 没有工具调用、器官也没否决 → 这一回合真的结束了
      return { text: lastText, steps, maxSteps };
    }

    // 到达步数上限（结构化友好停顿 + 一键无缝续跑回执）
    const limitMessage = unlimited
      ? `无限续航模式已触及单回合防失控安全上限（${steps} / ${stepCap} 步），阶段成果已保存，可一键继续续航。`
      : `当前回合已达到步数上限（${steps} / ${maxSteps} 步），阶段成果已保存，可一键继续执行。`;

    this.store.append(sessionId, FRAME.EVENT, {
      kind: 'step-limit',
      step: steps,
      maxSteps,
      ...(unlimited ? { safetyCap: stepCap } : {}),
      canContinue: true,
      message: limitMessage,
    });
    emit({
      kind: 'step_limit',
      step: steps,
      maxSteps,
      ...(unlimited ? { safetyCap: stepCap } : {}),
      canContinue: true,
      message: limitMessage,
    });
    return {
      text: lastText,
      steps,
      maxSteps,
      ...(unlimited ? { safetyCap: stepCap } : {}),
      maxStepsReached: true,
      canContinue: true,
    };
  }
}
