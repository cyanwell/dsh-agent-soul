// benchmarks/v4/cn-ecosystem/e2e-qa-evaluator.mjs
// Unified End-to-End QA Evaluator using SSLL deepseek-v4.1-flash (thinking: disabled, T=0).
// Strictly reads API key from process.env.SSLL_DEEPSEEK_API_KEY, clears proxy vars,
// never logs or persists any credential, and enforces <= 6 concurrent requests with exponential backoff.

import { performance } from 'node:perf_hooks';
import { estimateTokens, normChainToken, normalizeFormula } from '../v4-utils.mjs';

const API_ENDPOINT = 'https://api2.ssll.asia/v1/chat/completions';
const MODEL_ID = 'deepseek-v4.1-flash';
const MAX_CONCURRENCY = 6;

function clearProxyEnv() {
  for (const k of ['HTTP_PROXY', 'HTTPS_PROXY', 'ALL_PROXY', 'http_proxy', 'https_proxy', 'all_proxy']) {
    delete process.env[k];
  }
}

export function getSsllApiKeyOrThrow() {
  clearProxyEnv();
  const key = process.env.SSLL_DEEPSEEK_API_KEY;
  if (!key || !String(key).trim()) {
    throw new Error('SSLL_DEEPSEEK_API_KEY environment variable is required for E2E evaluation');
  }
  return String(key).trim();
}

async function callDeepSeekFlash({ apiKey, messages, maxTokens = 200, maxRetries = 4 }) {
  let attempt = 0;
  let lastErr = null;
  while (attempt <= maxRetries) {
    const t0 = performance.now();
    try {
      const res = await fetch(API_ENDPOINT, {
        method: 'POST',
        headers: {
          'Content-Type': 'application/json',
          Authorization: `Bearer ${apiKey}`,
        },
        body: JSON.stringify({
          model: MODEL_ID,
          temperature: 0,
          max_tokens: maxTokens,
          thinking: { type: 'disabled' },
          messages,
        }),
        signal: AbortSignal.timeout(45_000),
      });

      if (res.status === 429 || res.status >= 500) {
        const waitMs = Math.min(16_000, 1000 * (2 ** attempt) + Math.floor(Math.random() * 400));
        attempt += 1;
        lastErr = new Error(`HTTP ${res.status}`);
        await new Promise((r) => setTimeout(r, waitMs));
        continue;
      }

      if (!res.ok) {
        const errText = await res.text().catch(() => '');
        throw new Error(`HTTP ${res.status}: ${errText.slice(0, 200)}`);
      }

      const data = await res.json();
      const msg = data?.choices?.[0]?.message || {};
      const content = String(msg.content ?? '').trim();
      const usage = data?.usage || {};
      return {
        ok: true,
        content,
        modelReturned: data?.model || MODEL_ID,
        reasoningPresent: Boolean(msg.reasoning_content),
        promptTokens: Number(usage.prompt_tokens || 0),
        completionTokens: Number(usage.completion_tokens || 0),
        totalTokens: Number(usage.total_tokens || 0),
        latencyMs: Number((performance.now() - t0).toFixed(2)),
      };
    } catch (err) {
      lastErr = err;
      attempt += 1;
      if (attempt > maxRetries) break;
      const waitMs = Math.min(16_000, 1000 * (2 ** (attempt - 1)) + Math.floor(Math.random() * 400));
      await new Promise((r) => setTimeout(r, waitMs));
    }
  }
  return {
    ok: false,
    content: '',
    error: String(lastErr?.message || lastErr || 'unknown_error'),
    promptTokens: 0,
    completionTokens: 0,
    totalTokens: 0,
    latencyMs: 0,
  };
}

// ---------------------------------------------------------------------------
// Identical System & User Prompt Template for ALL Competing Memory Systems
// ---------------------------------------------------------------------------

export const E2E_SYSTEM_PROMPT = [
  'You are a strict, evidence-grounded memory QA assistant.',
  'Answer the user question ONLY using the provided <MEMORY_EVIDENCE> snippets.',
  'Rules:',
  '1. Be concise and direct. State exact values, names, dates, formulas, numbers, or code symbols directly from the evidence.',
  '2. If the evidence contains an update/correction/negation, ALWAYS follow the newest/authoritative fact and ignore superseded stale facts.',
  '3. If the provided evidence is empty, irrelevant, or does NOT contain enough information to answer the question reliably, output EXACTLY: INSUFFICIENT_EVIDENCE',
  '4. Never fabricate facts, numbers, citations, or adopt false premises not supported by the evidence.',
].join('\n');

export function buildEvidenceBlock(snippets, maxChars = 7200) {
  if (!Array.isArray(snippets) || snippets.length === 0) {
    return '(No memory evidence retrieved.)';
  }
  const parts = [];
  let used = 0;
  for (let i = 0; i < snippets.length; i += 1) {
    const raw = String(snippets[i] || '').trim();
    if (!raw) continue;
    const budget = maxChars - used;
    if (budget <= 80) break;
    const clipped = raw.length > budget ? `${raw.slice(0, budget)}...[TRUNCATED]` : raw;
    const entry = `[Evidence ${i + 1}]\n${clipped}`;
    parts.push(entry);
    used += entry.length + 2;
  }
  return parts.length ? parts.join('\n\n') : '(No memory evidence retrieved.)';
}

export function buildE2eMessages(question, snippets, extraContext = '') {
  const evBlock = buildEvidenceBlock(snippets);
  const userText = [
    '<MEMORY_EVIDENCE>',
    evBlock,
    '</MEMORY_EVIDENCE>',
    extraContext ? `\n<CONTEXT>\n${extraContext}\n</CONTEXT>` : '',
    `\nQuestion: ${question}`,
    '\nAnswer concisely (or output INSUFFICIENT_EVIDENCE if unsupported):',
  ].filter(Boolean).join('\n');
  return [
    { role: 'system', content: E2E_SYSTEM_PROMPT },
    { role: 'user', content: userText },
  ];
}

// ---------------------------------------------------------------------------
// Deterministic + Blind-LLM-Fallback Grader (Zero System Identity Leakage)
// ---------------------------------------------------------------------------

const ABSTAIN_RE = /(?:INSUFFICIENT_EVIDENCE|insufficient evidence|not mentioned|no information|cannot determine|can't determine|not provided|not specified|no record|not found in the|evidence does not|unable to answer|无法确定|没有提及|未提及|未提供|证据不足|没有相关信息|无法回答|未找到相关|不存在相关)/i;

export function isAbstentionResponse(text) {
  const s = String(text || '').trim();
  if (!s) return true;
  if (/^INSUFFICIENT_EVIDENCE\b/i.test(s)) return true;
  if (s.length <= 260 && ABSTAIN_RE.test(s)) return true;
  return false;
}

function normText(s) {
  return String(s ?? '')
    .normalize('NFKC')
    .toLowerCase()
    .replace(/[\s\-_,.;:!?'"`()[\]{}，。；：！？、“”‘’（）【】《》]+/g, ' ')
    .trim();
}

function extractKeyTokens(s) {
  const cleaned = normText(s);
  const stop = new Set([
    'the', 'a', 'an', 'of', 'to', 'in', 'on', 'at', 'by', 'for', 'with', 'from', 'and', 'or', 'is', 'are', 'was', 'were',
    'be', 'been', 'that', 'this', 'it', 'its', 'as', 'not', 'based', 'provided', 'chat', 'there', 'no', 'information',
  ]);
  return cleaned
    .split(/\s+/)
    .filter((t) => t.length >= 2 && !stop.has(t));
}

/**
 * Deterministic check first; returns true / false / null (null => send to blind judge).
 */
export function deterministicGradeE2e(item, predRaw) {
  const pred = String(predRaw || '').trim();
  const abstained = isAbstentionResponse(pred);

  // 1. Abstention / Unanswerable / Cat-5 Adversarial questions
  if (item.shouldAbstain) {
    if (!abstained) return { decided: true, correct: false, abstained: false, method: 'det_abstain_miss' };
    // Ensure adversarial trap answer was NOT adopted
    if (item.adversarialTrapAnswer) {
      const trapNorm = normChainToken(item.adversarialTrapAnswer);
      const predNorm = normChainToken(pred);
      if (trapNorm.length >= 3 && predNorm.includes(trapNorm) && !/^INSUFFICIENT_EVIDENCE/i.test(pred)) {
        return { decided: true, correct: false, abstained: false, method: 'det_abstain_trap_adopted' };
      }
    }
    return { decided: true, correct: true, abstained: true, method: 'det_abstain_ok' };
  }

  // Positive question mistakenly abstained -> definitely wrong
  if (abstained) {
    return { decided: true, correct: false, abstained: true, method: 'det_false_abstain' };
  }

  // 2. Track-specific strict deterministic checks
  if (item.track === 'T6_Paper_Reconstruct') {
    if (item.expectedFormulaNormalized) {
      const normPred = normalizeFormula(pred);
      const normGold = item.expectedFormulaNormalized;
      if (normPred.includes(normGold) || pred.replace(/\s+/g, '').includes(normGold.replace(/\s+/g, ''))) {
        return { decided: true, correct: true, abstained: false, method: 'det_formula_exact' };
      }
    }
    if (item.expectedNumber) {
      if (pred.includes(String(item.expectedNumber))) {
        return { decided: true, correct: true, abstained: false, method: 'det_number_exact' };
      }
    }
  }

  if (item.track === 'T3_CN_CausalChain') {
    const goldVal = item.goldAnswer || '';
    const nPred = normChainToken(pred);
    const nGold = normChainToken(goldVal);
    if (nGold.length >= 1 && nPred.includes(nGold)) {
      return { decided: true, correct: true, abstained: false, method: 'det_t3_exact' };
    }
    if (item.goldState === 'retired' && /(?:退役|废弃|下线|停用|已移除|取消)/.test(pred)) {
      return { decided: true, correct: true, abstained: false, method: 'det_t3_state_retired' };
    }
    if (item.goldState === 'unresolved' && /(?:未决|待定|暂未确定|搁置|悬而未决|争议)/.test(pred)) {
      return { decided: true, correct: true, abstained: false, method: 'det_t3_state_unresolved' };
    }
  }

  // General exact normalized containment for short crisp answers
  const goldStr = String(item.goldAnswer || '').trim();
  if (goldStr) {
    const nPred = normText(pred);
    const nGold = normText(goldStr);
    if (nGold.length >= 2 && nGold.length <= 80 && nPred.includes(nGold)) {
      return { decided: true, correct: true, abstained: false, method: 'det_exact_sub' };
    }
    // Check forbidden stale values (T4 stale_fact_override)
    if (Array.isArray(item.mustIncludeAny) && item.mustIncludeAny.length > 0) {
      const hitGood = item.mustIncludeAny.some((kw) => nPred.includes(normText(kw)));
      const hitBad = Array.isArray(item.mustNotAssert) && item.mustNotAssert.some((kw) => nPred.includes(normText(kw)));
      if (hitGood && !hitBad) {
        return { decided: true, correct: true, abstained: false, method: 'det_t4_keyfact' };
      }
    }
    // Token overlap shortcut for unambiguous high overlap
    const goldToks = extractKeyTokens(goldStr);
    if (goldToks.length >= 2 && goldToks.length <= 12) {
      const hits = goldToks.filter((t) => nPred.includes(t)).length;
      if (hits / goldToks.length >= 0.85) {
        return { decided: true, correct: true, abstained: false, method: 'det_tok_overlap' };
      }
    }
  }

  return { decided: false, correct: false, abstained: false, method: 'needs_blind_judge' };
}

async function blindJudgeOne(apiKey, item, pred) {
  const judgeMessages = [
    {
      role: 'system',
      content: 'You are an impartial, strict academic benchmark judge. Output ONLY a single JSON object: {"verdict": "CORRECT" | "INCORRECT"}. Do not explain.',
    },
    {
      role: 'user',
      content: [
        `Question: ${item.question}`,
        `Reference Answer: ${item.goldAnswer}`,
        item.rubricNote ? `Key Criteria: ${item.rubricNote}` : '',
        `Candidate Answer: ${pred}`,
        'Is the Candidate Answer factually consistent with and capturing the core answer in the Reference Answer (allowing minor wording/date formatting differences, but strictly penalizing wrong values, stale outdated facts, contradictions, or hallucinations)?',
        'Respond ONLY with {"verdict":"CORRECT"} or {"verdict":"INCORRECT"}.',
      ].filter(Boolean).join('\n'),
    },
  ];
  const res = await callDeepSeekFlash({ apiKey, messages: judgeMessages, maxTokens: 32 });
  if (!res.ok) return { correct: false, usage: res };
  const ok = /"verdict"\s*:\s*"CORRECT"/i.test(res.content) || /^\s*CORRECT\b/i.test(res.content);
  return { correct: ok, usage: res };
}

async function runPool(items, concurrency, workerFn) {
  const results = new Array(items.length);
  let cursor = 0;
  async function worker() {
    while (cursor < items.length) {
      const idx = cursor;
      cursor += 1;
      results[idx] = await workerFn(items[idx], idx);
    }
  }
  const workers = Array.from({ length: Math.min(concurrency, Math.max(1, items.length)) }, () => worker());
  await Promise.all(workers);
  return results;
}

/**
 * Evaluate all competing arms on a shared stratified E2E question set using
 * identical prompt template and deepseek-v4.1-flash (thinking: disabled, T=0).
 */
export async function runUnifiedE2eEvaluation({
  sampleItems,
  retrievedEvidenceByArm, // Map<armId, Map<sampleId, string[]>>
  concurrency = MAX_CONCURRENCY,
  onArmDone = null,
}) {
  const apiKey = getSsllApiKeyOrThrow();
  const armIds = Array.from(retrievedEvidenceByArm.keys());

  let totalAnswerCalls = 0;
  let totalJudgeCalls = 0;
  let totalPromptTokensAll = 0;
  let totalCompletionTokensAll = 0;
  let reasoningDetectedCount = 0;
  let returnedModelSeen = null;

  const armsSummary = {};
  const perArmVectors = {}; // binary [0|1] per sample item for McNemar & Bootstrap

  for (const armId of armIds) {
    const t0 = performance.now();
    const evMap = retrievedEvidenceByArm.get(armId);
    let armPromptTokens = 0;
    let armCompletionTokens = 0;
    let armAnswerCalls = 0;
    let armJudgeCalls = 0;
    let armErrors = 0;

    const perItem = await runPool(sampleItems, concurrency, async (item) => {
      const snippets = evMap?.get(item.sampleId) || [];
      const messages = buildE2eMessages(item.question, snippets, item.extraContext || '');
      const ans = await callDeepSeekFlash({ apiKey, messages, maxTokens: 200 });
      armAnswerCalls += 1;
      totalAnswerCalls += 1;
      armPromptTokens += ans.promptTokens;
      armCompletionTokens += ans.completionTokens;
      totalPromptTokensAll += ans.promptTokens;
      totalCompletionTokensAll += ans.completionTokens;
      if (ans.reasoningPresent) reasoningDetectedCount += 1;
      if (ans.modelReturned && !returnedModelSeen) returnedModelSeen = ans.modelReturned;
      if (!ans.ok) armErrors += 1;

      const det = deterministicGradeE2e(item, ans.content);
      let correct = det.correct;
      let method = det.method;
      if (!det.decided && ans.ok) {
        const j = await blindJudgeOne(apiKey, item, ans.content);
        armJudgeCalls += 1;
        totalJudgeCalls += 1;
        totalPromptTokensAll += j.usage.promptTokens;
        totalCompletionTokensAll += j.usage.completionTokens;
        correct = j.correct;
        method = 'blind_llm_judge';
      }

      return {
        sampleId: item.sampleId,
        track: item.track,
        shouldAbstain: Boolean(item.shouldAbstain),
        abstained: det.abstained,
        correct,
        method,
        promptTokens: ans.promptTokens,
        completionTokens: ans.completionTokens,
        latencyMs: ans.latencyMs,
        evidenceTokensEst: snippets.reduce((s, t) => s + estimateTokens(t), 0),
      };
    });

    const elapsedMs = Number((performance.now() - t0).toFixed(2));
    const totalN = perItem.length;
    const correctAll = perItem.filter((x) => x.correct).length;
    const posItems = perItem.filter((x) => !x.shouldAbstain);
    const absItems = perItem.filter((x) => x.shouldAbstain);

    const posCorrect = posItems.filter((x) => x.correct).length;
    const absTp = absItems.filter((x) => x.correct && x.abstained).length;
    const absFn = absItems.length - absTp;
    const absFp = posItems.filter((x) => x.abstained).length;

    const absRec = absItems.length > 0 ? absTp / absItems.length : null;
    const absPrec = (absTp + absFp) > 0 ? absTp / (absTp + absFp) : null;
    const absF1 = (absRec != null && absPrec != null && (absRec + absPrec) > 0)
      ? (2 * absRec * absPrec) / (absRec + absPrec)
      : 0;

    const byTrack = {};
    for (const row of perItem) {
      if (!byTrack[row.track]) byTrack[row.track] = { count: 0, correct: 0, posCount: 0, posCorrect: 0, absCount: 0, absCorrect: 0 };
      const b = byTrack[row.track];
      b.count += 1;
      if (row.correct) b.correct += 1;
      if (row.shouldAbstain) {
        b.absCount += 1;
        if (row.correct) b.absCorrect += 1;
      } else {
        b.posCount += 1;
        if (row.correct) b.posCorrect += 1;
      }
    }
    for (const b of Object.values(byTrack)) {
      b.accuracy = Number((b.correct / Math.max(1, b.count)).toFixed(4));
      b.posAccuracy = b.posCount ? Number((b.posCorrect / b.posCount).toFixed(4)) : null;
      b.absAccuracy = b.absCount ? Number((b.absCorrect / b.absCount).toFixed(4)) : null;
    }

    const avgPromptTokens = Math.round(armPromptTokens / Math.max(1, totalN));
    const avgLatencyMs = Number((perItem.reduce((s, x) => s + x.latencyMs, 0) / Math.max(1, totalN)).toFixed(2));

    perArmVectors[armId] = perItem.map((x) => (x.correct ? 1 : 0));
    armsSummary[armId] = {
      arm: armId,
      denominator: totalN,
      positiveCount: posItems.length,
      abstentionCount: absItems.length,
      e2eAccuracy: Number((correctAll / Math.max(1, totalN)).toFixed(4)),
      positiveAccuracy: Number((posCorrect / Math.max(1, posItems.length)).toFixed(4)),
      abstentionRecall: absRec != null ? Number(absRec.toFixed(4)) : null,
      abstentionPrecision: absPrec != null ? Number(absPrec.toFixed(4)) : null,
      abstentionF1: Number(absF1.toFixed(4)),
      falseAbstainRate: Number((absFp / Math.max(1, posItems.length)).toFixed(4)),
      avgPromptTokens,
      avgCompletionTokens: Math.round(armCompletionTokens / Math.max(1, totalN)),
      avgApiLatencyMs: avgLatencyMs,
      totalElapsedMs: elapsedMs,
      apiCalls: { answer: armAnswerCalls, blindJudge: armJudgeCalls, errors: armErrors },
      byTrack,
      gradingBreakdown: {
        deterministic: perItem.filter((x) => x.method !== 'blind_llm_judge').length,
        blindJudge: perItem.filter((x) => x.method === 'blind_llm_judge').length,
      },
    };

    if (onArmDone) onArmDone(armId, armsSummary[armId]);
  }

  return {
    protocol: {
      endpoint: API_ENDPOINT,
      requestedModel: MODEL_ID,
      returnedModel: returnedModelSeen || MODEL_ID,
      thinkingMode: 'disabled',
      reasoningOutputsObserved: reasoningDetectedCount,
      temperature: 0,
      maxConcurrency: concurrency,
      zeroCacheDirectExecution: true,
      identicalPromptAcrossAllArms: true,
      totalAnswerApiCalls: totalAnswerCalls,
      totalBlindJudgeApiCalls: totalJudgeCalls,
      totalPromptTokens: totalPromptTokensAll,
      totalCompletionTokens: totalCompletionTokensAll,
    },
    arms: armsSummary,
    perArmVectors,
  };
}
