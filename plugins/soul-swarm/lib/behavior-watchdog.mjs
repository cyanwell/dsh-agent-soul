// behavior-watchdog.mjs —— 工程师会话行为监督引擎（融合 Soul v4 换气算法 + 反重力迭代审查节奏 + 重复测试探测）。
//
// 纯函数设计，零宿主耦合，100% 可单测：
//   1. 思考退化与死循环（沿用 AgentSoul huanqi.mjs 的 4-gram containment >= 0.85 与 trailingCycle 精确周期，绝不用 repeatRatio）；
//   2. 工具调用死循环与同错碰壁（连续相同调用签名 / 连续相似错误输出）；
//   3. 无意义重复测试（未改代码空跑测试 / 测试全绿后仍不断加测不汇报 / 同错反复重测）；
//   4. 迭代节奏超期不汇报（对标反重力 [plan review due]：连续 N 步或超时未调用汇报工具）；
//   5. 静默停工未汇报（silent_idle：回合已变 idle 但既未提交任务报告也未发板报）。

const GRAM_SIZE = 4;

export const DEFAULT_SUPERVISION_CONFIG = Object.freeze({
  enabled: true,
  // 换气算法参数（与 AgentSoul huanqi.mjs 一致）
  containmentMin: 0.85,
  reasoningLoopThreshold: 2,
  reasoningOnlyThreshold: 2,
  cycleMaxPeriod: 512,
  cycleMinSpan: 512,
  // 工具与测试监督参数
  maxIdenticalToolCalls: 3,
  maxRepeatedErrors: 3,
  errorContainmentMin: 0.78,
  maxSameTestWithoutEdit: 2,
  maxAnyTestWithoutEdit: 3,
  maxExtraTestsAfterPass: 2,
  maxRepeatedTestFailures: 3,
  // 反重力风格迭代节奏审查参数（[plan review due]）
  maxStepsWithoutReport: 15,
  activeWriteStepBonus: 5,
  maxSilentMs: 5 * 60 * 1000,
  minStepsForSilentTimeout: 4,
  silentIdleGraceMs: 10 * 1000,
  // 渐进干预与防刷屏冷却
  cooldownMs: 60 * 1000,
  cooldownMinSteps: 3,
  maxNudges: 2,
  autoBreakOnMaxNudges: true,
  tailFrames: 80,
});

// ── Soul v4 换气核心纯算法（与 src/organs/huanqi.mjs 保持同一口径）──

export function grams(text, size = GRAM_SIZE) {
  const s = String(text || '');
  const n = size || GRAM_SIZE;
  const out = new Set();
  for (let i = 0; i + n <= s.length; i++) out.add(s.slice(i, i + n));
  return out;
}

export function containment(a, b) {
  if (!a || !b || a.size === 0 || b.size === 0) return 0;
  const [small, large] = a.size <= b.size ? [a, b] : [b, a];
  let shared = 0;
  for (const g of small) if (large.has(g)) shared++;
  return shared / small.size;
}

export function trailingCycle(text, maxPeriod = 512, minSpan = 512) {
  const s = String(text || '');
  if (!maxPeriod || maxPeriod < 1 || s.length < 2) return 0;
  const maxP = Math.min(maxPeriod, Math.floor(s.length / 2));
  for (let period = 1; period <= maxP; period++) {
    const template = s.slice(s.length - period);
    if (new Set(template).size < 2) continue; // 排除 ---- / ==== 分隔线
    const need = Math.max(minSpan, 2 * period) - period;
    const limit = Math.min(s.length - period, need);
    let matched = 0;
    while (matched < limit && s[s.length - period - 1 - matched] === s[s.length - 1 - matched]) {
      matched++;
    }
    if (matched >= need) return matched + period;
  }
  return 0;
}

// ── 工具语义分类（支持 DSH standard / PTC run_code / Antigravity / Soul Native）──

const REPORT_TOOL_RE = /^(?:dag_task_report|committee_report|execution_report|swarm_post)$/i;
const WRITE_TOOL_RE = /^(?:write|edit|multi_edit|write_file|write_to_file|edit_file|multi_replace_file_content|replace_file_content|apply_patch|patch_file|create_file|delete_file|str_replace|file_write|file_edit|fs_write)$/i;
const SHELL_OR_CODE_TOOL_RE = /^(?:pwsh|run_shell|run_command|bash|shell|exec|terminal|command|run_code|execute_command|powershell)$/i;
const TEST_CMD_RE = /\b(?:node\s+--test|npm\s+(?:run\s+)?test\b|pnpm\s+(?:run\s+)?test\b|yarn\s+test\b|npx\s+(?:vitest|jest|mocha|playwright)|vitest\b|jest\b|mocha\b|pytest\b|python(?:\d)?\s+-m\s+(?:pytest|unittest)|cargo\s+test\b|go\s+test\b|mvn\s+test\b|gradle\s+test\b|dotnet\s+test\b|ctest\b|rspec\b|phpunit\b)/i;
const PTC_WRITE_RE = /\b(?:write_file|edit_file|apply_patch|writeFileSync|writeFile|appendFileSync|fs\.write|replace_file|create_file)\b/;

function extractCommandOrCode(argsText) {
  const raw = String(argsText || '').trim();
  if (!raw) return '';
  try {
    const obj = JSON.parse(raw);
    if (obj && typeof obj === 'object') {
      const cand = obj.command || obj.CommandLine || obj.cmd || obj.code || obj.script;
      if (typeof cand === 'string') return cand;
    }
  } catch {
    // 非 JSON 则直接按原文本处理
  }
  return raw;
}

export function classifyToolCall(name, argsText) {
  const toolName = String(name || '').trim();
  const cmdText = extractCommandOrCode(argsText);
  const isReport = REPORT_TOOL_RE.test(toolName);
  const isShellOrCode = SHELL_OR_CODE_TOOL_RE.test(toolName);
  const isTest = isShellOrCode && TEST_CMD_RE.test(cmdText);
  const isWrite = WRITE_TOOL_RE.test(toolName)
    || (toolName === 'run_code' && PTC_WRITE_RE.test(cmdText));

  const normArgs = (isShellOrCode ? cmdText : String(argsText || ''))
    .replace(/\s+/g, ' ')
    .replace(/\b\d{10,13}\b/g, '<ts>')
    .trim()
    .slice(0, 320);

  return {
    name: toolName,
    isReport,
    isWrite,
    isTest,
    commandPreview: cmdText.replace(/\s+/g, ' ').trim().slice(0, 140),
    signature: toolName.toLowerCase() + '::' + normArgs.toLowerCase(),
  };
}

const FAIL_OUT_RE = /(?:✖|✗|\bAssertionError\b|\bERR_ASSERTION\b|Traceback \(most recent|\bFAILED\b|Command exited with code [1-9]|exit(?:ed)? with code [1-9]|\bfail(?:ed|ures?)?\s*[:=]?\s*[1-9]\d*|ℹ\s+fail\s+[1-9]\d*|^\[失败\])/im;
const PASS_OUT_RE = /(?:ℹ\s+fail\s+0|\b0\s+failed?\b|\bfail(?:ed|ures?)?\s*[:=]?\s*0\b|\ball\s+\d*\s*tests?\s+passed\b|\btest result:\s*ok\b|✔.*\bpass\b|\b\d+\s+passed\b)/i;

export function classifyToolOutput(text, explicitError = false) {
  const s = String(text || '');
  if (explicitError || FAIL_OUT_RE.test(s)) return 'fail';
  if (PASS_OUT_RE.test(s)) return 'pass';
  return 'unknown';
}

function normalizeErrorText(text) {
  return String(text || '')
    .replace(/\b\d+(?:\.\d+)?\s*(?:ms|s)\b/gi, '<dur>')
    .replace(/:\d+:\d+/g, ':<line>')
    .replace(/\s+/g, ' ')
    .trim()
    .slice(0, 1200);
}

/**
 * 对归一化后的工程师轨迹事件流执行五维行为体检。
 *
 * @param {object} input
 * @param {Array<object>} input.events          normalizeTraceFrames 返回的事件数组
 * @param {string} [input.hostStatus='running'] 宿主探活状态（running / idle / RUN_STATE_IDLE / unknown）
 * @param {number} [input.sinceSeq=0]           上次汇报或干预完成时的 seq 水位（只看之后的新行为）
 * @param {number} [input.lastReportAtMs=0]     上次汇报或派发的时间戳（ms）
 * @param {number} [input.lastActivityAtMs=0]   最近一次活动时间戳（ms）
 * @param {number} [input.nowMs]                当前时间戳（ms）
 * @param {object} [input.config]               覆盖 DEFAULT_SUPERVISION_CONFIG
 */
export function inspectEngineerTrace({
  events = [],
  hostStatus = 'running',
  sinceSeq = 0,
  lastReportAtMs = 0,
  lastActivityAtMs = 0,
  nowMs = Date.now(),
  config = {},
} = {}) {
  const cfg = { ...DEFAULT_SUPERVISION_CONFIG, ...(config || {}) };
  const list = Array.isArray(events) ? events : [];

  // 1. 截出「上次汇报或上次已确认水位」之后的事件窗口，绝不翻旧账
  let startIdx = 0;
  let lastReportSeq = Number(sinceSeq) || 0;
  for (let i = 0; i < list.length; i++) {
    const ev = list[i];
    if (Number.isFinite(ev.seq) && ev.seq <= sinceSeq) {
      startIdx = i + 1;
      continue;
    }
    if (ev.kind === 'tool_call' && REPORT_TOOL_RE.test(String(ev.name || ''))) {
      startIdx = i + 1;
      lastReportSeq = Math.max(lastReportSeq, Number(ev.seq) || 0);
    }
  }
  const win = list.slice(startIdx);
  const latestSeq = list.length ? (Number(list[list.length - 1].seq) || lastReportSeq) : lastReportSeq;

  const signals = [];
  let stepsInWindow = 0;
  let toolCallsInWindow = 0;
  let writeCallsInWindow = 0;
  let testCallsInWindow = 0;

  // ── 维度 A：换气算法（思考重复 / 周期死循环 / 空想无产出）──
  let prevReasonGrams = null;
  let repeatedReasonStreak = 0;
  let reasoningOnlyStreak = 0;
  let maxContainmentSeen = 0;

  // ── 维度 B & C：工具循环 + 无意义重复测试 ──
  const recentToolCalls = [];
  const recentErrors = [];
  const recentTestFailures = [];
  let consecutiveTestsNoEdit = 0;
  let consecutiveSameTestNoEdit = 0;
  let lastTestSigNoEdit = '';
  let lastTestCmdPreview = '';
  let sawPassingTestNoEdit = false;
  let extraTestsAfterPass = 0;
  let pendingToolIsTest = false;

  for (const ev of win) {
    if (ev.kind === 'step') {
      stepsInWindow += 1;
      continue;
    }

    if (ev.kind === 'reasoning') {
      const txt = String(ev.text || '');
      const cycSpan = trailingCycle(txt, cfg.cycleMaxPeriod, cfg.cycleMinSpan);
      if (cycSpan > 0) {
        signals.push({
          kind: 'output_cycle',
          severity: 'high',
          summary: `思考内容出现精确周期死循环（循环跨度 ${cycSpan} 字符）`,
          evidence: { seq: ev.seq, span: cycSpan },
        });
      }
      if (ev.hasOutput === false && txt.length > 0) {
        reasoningOnlyStreak += 1;
      } else {
        reasoningOnlyStreak = 0;
      }
      if (txt.length >= 64) {
        const g = grams(txt, GRAM_SIZE);
        if (prevReasonGrams && g.size > 0) {
          const c = containment(prevReasonGrams, g);
          if (c > maxContainmentSeen) maxContainmentSeen = c;
          if (c >= cfg.containmentMin) {
            repeatedReasonStreak += 1;
          } else {
            repeatedReasonStreak = 0;
            prevReasonGrams = g;
          }
        } else {
          prevReasonGrams = g;
        }
      }
      continue;
    }

    if (ev.kind === 'text') {
      const cycSpan = trailingCycle(String(ev.text || ''), cfg.cycleMaxPeriod, cfg.cycleMinSpan);
      if (cycSpan > 0) {
        signals.push({
          kind: 'output_cycle',
          severity: 'high',
          summary: `文本输出出现精确周期死循环（循环跨度 ${cycSpan} 字符）`,
          evidence: { seq: ev.seq, span: cycSpan },
        });
      }
      continue;
    }

    if (ev.kind === 'tool_call') {
      toolCallsInWindow += 1;
      const cls = classifyToolCall(ev.name, ev.argsText);
      recentToolCalls.push({ seq: ev.seq, ...cls });
      pendingToolIsTest = cls.isTest;

      if (cls.isWrite) {
        writeCallsInWindow += 1;
        // 只要真的改了代码，清空「未改代码重复测试」与「全绿后加测」计数
        consecutiveTestsNoEdit = 0;
        consecutiveSameTestNoEdit = 0;
        lastTestSigNoEdit = '';
        sawPassingTestNoEdit = false;
        extraTestsAfterPass = 0;
      } else if (cls.isTest) {
        testCallsInWindow += 1;
        consecutiveTestsNoEdit += 1;
        lastTestCmdPreview = cls.commandPreview;
        if (cls.signature === lastTestSigNoEdit) {
          consecutiveSameTestNoEdit += 1;
        } else {
          lastTestSigNoEdit = cls.signature;
          consecutiveSameTestNoEdit = 1;
        }
        if (sawPassingTestNoEdit) {
          extraTestsAfterPass += 1;
        }
      }
      continue;
    }

    if (ev.kind === 'tool_result') {
      const outcome = classifyToolOutput(ev.text, ev.isError);
      if (outcome === 'fail') {
        const normErr = normalizeErrorText(ev.text);
        recentErrors.push({ seq: ev.seq, text: normErr, grams: grams(normErr, GRAM_SIZE), isTest: pendingToolIsTest });
        if (pendingToolIsTest) {
          recentTestFailures.push({ seq: ev.seq, text: normErr, grams: grams(normErr, GRAM_SIZE) });
        }
      } else {
        // 正常输出重置连续报错链
        recentErrors.length = 0;
        if (pendingToolIsTest && outcome === 'pass') {
          sawPassingTestNoEdit = true;
          recentTestFailures.length = 0;
        }
      }
      pendingToolIsTest = false;
    }
  }

  // 若宿主没吐显式 step/start（如某些精简日志），用 tool_call 数兜底步数
  const effectiveSteps = Math.max(stepsInWindow, toolCallsInWindow);

  // 汇总维度 A 信号
  if (repeatedReasonStreak >= cfg.reasoningLoopThreshold) {
    signals.push({
      kind: 'reasoning_loop',
      severity: 'high',
      summary: `思考推理连续 ${repeatedReasonStreak + 1} 步高度重复（4-gram 包含度 ${(maxContainmentSeen * 100).toFixed(0)}%）`,
      evidence: { streak: repeatedReasonStreak + 1, containment: Number(maxContainmentSeen.toFixed(3)) },
    });
  }
  if (reasoningOnlyStreak >= cfg.reasoningOnlyThreshold) {
    signals.push({
      kind: 'reasoning_only_stall',
      severity: 'high',
      summary: `连续 ${reasoningOnlyStreak} 步仅空想推理、既未调工具也未输出正文`,
      evidence: { streak: reasoningOnlyStreak },
    });
  }

  // 汇总维度 B：连续完全相同的工具调用
  if (recentToolCalls.length >= cfg.maxIdenticalToolCalls) {
    const lastSig = recentToolCalls[recentToolCalls.length - 1].signature;
    let sameRun = 0;
    for (let i = recentToolCalls.length - 1; i >= 0; i--) {
      if (recentToolCalls[i].signature !== lastSig) break;
      sameRun += 1;
    }
    if (sameRun >= cfg.maxIdenticalToolCalls) {
      const sample = recentToolCalls[recentToolCalls.length - 1];
      signals.push({
        kind: 'tool_call_loop',
        severity: 'high',
        summary: `连续 ${sameRun} 次重复调用相同工具与参数 (${sample.name}: ${sample.commandPreview || '...'})`,
        evidence: { tool: sample.name, count: sameRun, preview: sample.commandPreview },
      });
    }
  }

  // 汇总维度 B2：连续相似工具报错碰壁
  if (recentErrors.length >= cfg.maxRepeatedErrors) {
    const tail = recentErrors.slice(-cfg.maxRepeatedErrors);
    let allSimilar = true;
    let minSim = 1;
    for (let i = 1; i < tail.length; i++) {
      const sim = containment(tail[i - 1].grams, tail[i].grams);
      if (sim < minSim) minSim = sim;
      if (sim < cfg.errorContainmentMin) {
        allSimilar = false;
        break;
      }
    }
    if (allSimilar) {
      signals.push({
        kind: 'error_loop',
        severity: 'high',
        summary: `连续 ${tail.length} 次工具执行触发高度相似报错（相似度 ${(minSim * 100).toFixed(0)}%），疑似陷入死胡同`,
        evidence: { count: tail.length, similarity: Number(minSim.toFixed(3)), sample: tail[tail.length - 1].text.slice(0, 160) },
      });
    }
  }

  // 汇总维度 C：无意义重复测试（3 种子模式）
  if (consecutiveSameTestNoEdit >= cfg.maxSameTestWithoutEdit) {
    signals.push({
      kind: 'redundant_testing',
      subkind: 'test_without_edit',
      severity: 'medium',
      summary: `未修改任何代码的情况下，连续 ${consecutiveSameTestNoEdit} 次重复运行同一测试命令 (${lastTestCmdPreview || 'test'})`,
      evidence: { count: consecutiveSameTestNoEdit, command: lastTestCmdPreview },
    });
  } else if (consecutiveTestsNoEdit >= cfg.maxAnyTestWithoutEdit) {
    signals.push({
      kind: 'redundant_testing',
      subkind: 'test_without_edit',
      severity: 'medium',
      summary: `未修改任何代码的情况下，连续执行了 ${consecutiveTestsNoEdit} 次测试命令`,
      evidence: { count: consecutiveTestsNoEdit, lastCommand: lastTestCmdPreview },
    });
  } else if (sawPassingTestNoEdit && extraTestsAfterPass >= cfg.maxExtraTestsAfterPass) {
    signals.push({
      kind: 'redundant_testing',
      subkind: 'over_testing_after_pass',
      severity: 'medium',
      summary: `测试已全部通过后未再改代码，仍连续额外追加 ${extraTestsAfterPass} 轮测试且未提交汇报`,
      evidence: { extraTestsAfterPass, lastCommand: lastTestCmdPreview },
    });
  }

  if (recentTestFailures.length >= cfg.maxRepeatedTestFailures) {
    const tail = recentTestFailures.slice(-cfg.maxRepeatedTestFailures);
    let simOk = true;
    let minSim = 1;
    for (let i = 1; i < tail.length; i++) {
      const sim = containment(tail[i - 1].grams, tail[i].grams);
      if (sim < minSim) minSim = sim;
      if (sim < cfg.errorContainmentMin) { simOk = false; break; }
    }
    if (simOk) {
      signals.push({
        kind: 'redundant_testing',
        subkind: 'repeated_test_failure',
        severity: 'high',
        summary: `同一类测试连续失败 ${tail.length} 次且报错高度雷同（相似度 ${(minSim * 100).toFixed(0)}%），应立即停工上报阻塞`,
        evidence: { count: tail.length, similarity: Number(minSim.toFixed(3)), sample: tail[tail.length - 1].text.slice(0, 160) },
      });
    }
  }

  // 汇总维度 D：反重力风格迭代节奏超期不汇报（[plan review due]）
  // 若窗口内已有实际写文件动作（writeCallsInWindow > 0），给予少量正常编码宽限步数，避免打断正在落盘/自测的工程师。
  const effectiveMaxSteps = cfg.maxStepsWithoutReport + (writeCallsInWindow > 0 ? (Number(cfg.activeWriteStepBonus) || 0) : 0);
  const elapsedSinceReportMs = lastReportAtMs > 0 ? Math.max(0, nowMs - lastReportAtMs) : 0;
  if (effectiveSteps >= effectiveMaxSteps) {
    signals.push({
      kind: 'cadence_overdue',
      severity: 'medium',
      summary: `自上次汇报以来已连续执行 ${effectiveSteps} 步（节奏阈值 ${effectiveMaxSteps} 步）未主动汇报`,
      evidence: { stepsSinceReport: effectiveSteps, threshold: effectiveMaxSteps, writeCallsInWindow },
    });
  } else if (elapsedSinceReportMs >= cfg.maxSilentMs && effectiveSteps >= cfg.minStepsForSilentTimeout) {
    signals.push({
      kind: 'cadence_overdue',
      severity: 'medium',
      summary: `已持续推进 ${Math.round(elapsedSinceReportMs / 60000)} 分钟（${effectiveSteps} 步）未提交阶段汇报`,
      evidence: { elapsedSinceReportMs, stepsSinceReport: effectiveSteps },
    });
  }

  // 汇总维度 E：静默停工未汇报（回合自然变 idle 但未调汇报工具）
  const isHostIdle = hostStatus === 'idle' || hostStatus === 'RUN_STATE_IDLE';
  const idleSinceMs = lastActivityAtMs > 0 ? Math.max(0, nowMs - lastActivityAtMs) : cfg.silentIdleGraceMs;
  const reportedInTrace = list.some((ev) => Number(ev.seq) > sinceSeq && ev.kind === 'tool_call' && REPORT_TOOL_RE.test(String(ev.name || '')));
  if (isHostIdle && !reportedInTrace && idleSinceMs >= cfg.silentIdleGraceMs) {
    signals.push({
      kind: 'silent_idle',
      severity: 'high',
      summary: `工程师会话已进入空闲状态（${hostStatus}），但仍未调用汇报工具提交节点结果`,
      evidence: { hostStatus, idleSinceMs, stepsInWindow: effectiveSteps },
    });
  }

  // 按严重度排序，取主因
  const rank = { high: 3, medium: 2, low: 1 };
  signals.sort((a, b) => (rank[b.severity] || 0) - (rank[a.severity] || 0));

  return {
    triggered: signals.length > 0,
    primary: signals[0] || null,
    signals,
    metrics: {
      latestSeq,
      lastReportSeq,
      windowEvents: win.length,
      stepsSinceReport: effectiveSteps,
      toolCallsInWindow,
      writeCallsInWindow,
      testCallsInWindow,
      elapsedSinceReportMs,
      maxReasoningContainment: Number(maxContainmentSeen.toFixed(3)),
      hostStatus,
    },
  };
}

/**
 * 构造注入给工程师会话的「停下当前工作并立即汇报」指令（通过 steer 或 followup 注入）。
 */
export function buildSupervisionPrompt({
  memberName,
  nodeId = null,
  ownerMember = null,
  reportTool = 'dag_task_report',
  signals = [],
  nudgeCount = 1,
  maxNudges = 2,
}) {
  const isFinalWarning = nudgeCount >= maxNudges;
  const header = isFinalWarning
    ? `[监督检查点 · 最终停工汇报指令 (${nudgeCount}/${maxNudges})]`
    : `[监督检查点 · 请暂停当前操作并立即汇报 (${nudgeCount}/${maxNudges})]`;

  const reasons = signals.slice(0, 3).map((s) => `- (${s.kind}) ${s.summary}`);
  const lines = [
    header,
    `对象: @${memberName}` + (nodeId ? ` | 任务节点: ${nodeId}` : '') + (ownerMember ? ` | 责任委员: @${ownerMember}` : ''),
    '系统监测到当前执行存在以下异常或已到节奏审查点：',
    ...(reasons.length ? reasons : ['- 已达到阶段审查节点，请同步当前状态']),
    '',
    '请你立即暂停继续试错、重复跑测或探索性改动，按以下要求执行：',
  ];

  if (reportTool === 'dag_task_report') {
    lines.push(
      '1. 立刻调用 dag_task_report 工具向责任委员提交结构化汇报：',
      '   - 若验收标准已满足，填 status="submitted"，列出产物路径（artifacts）与已验证项（verified）；',
      '   - 若陷入循环、同一错误重复出现或遇到阻塞，填 status="blocked"，写明具体卡点与已尝试方案，不要继续空转。',
      '2. 提交报告后直接结束本回合，等待责任委员评审或下一步指令。',
    );
  } else {
    lines.push(
      `1. 立刻调用 ${reportTool} 向协调者汇报当前已完成进展、验证结果与卡点。`,
      '2. 汇报后暂停继续试错，结束本回合等待下一步指令。',
    );
  }

  if (isFinalWarning) {
    lines.push('注意：这是本节点最后一次自动督办提醒；如继续忽略不汇报，系统将中断当前回合并上报责任委员接管。');
  }
  return lines.join('\n');
}
