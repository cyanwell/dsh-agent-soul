/**
 * 子智能体通信辅助 —— 解决「子任务完成/中断/超时无法把成果送回主导会话」的纯函数与读取辅助。
 * 与 session-runtime.mjs 解耦，便于独立单元测试。
 */

/**
 * 从子会话帧数组提取最近的 assistant 文本与工具活动摘要（不依赖回合结束）。
 */
export function extractSubtaskLiveActivity(frames = [], { maxItems = 6 } = {}) {
  const texts = [];
  const tools = [];
  const list = Array.isArray(frames) ? frames : [];
  for (const f of list) {
    if (!f || typeof f !== 'object') continue;
    const type = String(f.type || f.frameType || '').toLowerCase();
    if (type === 'assistant') {
      const t = String(f.text || f.content || f.payload?.text || '').trim();
      // 过滤纯工具调用包装或无正文的空壳
      if (t && !/^Tool calls?:/i.test(t) && t.length >= 4) texts.push(t);
    } else if (type === 'tool_call' || type === 'toolcall' || f.toolName || f.name) {
      const name = String(f.toolName || f.name || f.payload?.toolName || '').trim();
      if (name) tools.push(name);
    }
  }
  return {
    latestTexts: texts.slice(-maxItems),
    lastText: texts.length ? texts[texts.length - 1] : '',
    recentTools: tools.slice(-12),
  };
}

/**
 * 组装发送给主导会话的子任务结果报告（完成、失败、中止、超时通用）。
 */
export function buildSubtaskReportMessage(rec = {}, { summaryText = '', fallbackText = '', maxChars = 6000 } = {}) {
  const statusLabelMap = {
    done: '已完成',
    aborted: '已中止/超时',
    failed: '执行失败',
    running: '进行中',
  };
  const st = rec.status || 'done';
  const label = statusLabelMap[st] || st;
  const durationSec = Number.isFinite(rec.durationMs) ? (rec.durationMs / 1000).toFixed(1) : '?';
  const lines = [
    `【子智能体回报】任务 ${rec.id || rec.subtaskId || ''}（子会话 ${rec.sessionId || rec.childSessionId || ''}）${label}（耗时 ${durationSec}s）。`,
    `原任务：${String(rec.task || '').slice(0, 300)}`,
  ];

  let body = String(summaryText || rec.summary || '').trim();
  if (!body && fallbackText) {
    body = String(fallbackText).trim() + '\n\n（注：回合未正常产出最终总结帧，以上为子会话最近一次文本产出，供你直接取用与判断。）';
  }
  if (body) {
    lines.push('成果/结论：\n' + body.slice(0, maxChars));
  } else {
    lines.push('成果/结论：（子会话未留下纯文本总结，建议用 harness_output_subtask 读取其工具产出详情，或用 harness_followup_subtask 让它继续收尾。）');
  }
  if (rec.error) lines.push(`错误信息：${String(rec.error).slice(0, 500)}`);
  if (rec.abortReason) lines.push(`中止原因：${String(rec.abortReason).slice(0, 300)}`);
  lines.push(`可用 harness_output_subtask(id="${rec.id || ''}") 查看完整过程，用 harness_followup_subtask(id="${rec.id || ''}", text="...") 继续追问或安排收尾。`);
  return lines.join('\n');
}
