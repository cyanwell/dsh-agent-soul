/**
 * 既视感 3.0 · Antigravity 原生 PreInvocation 钩子薄壳
 *
 * 合并两项能力（单进程、零新增钩子、零外部依赖）：
 *   1. 新会话一次性记忆初始化（仅在全新会话首步触发，老会话零额外请求）：
 *      通过只读检查 transcriptPath 是否尚无 PLANNER_RESPONSE 判定全新会话，
 *      调用 POST /api/dejavu/continuity/consume；仅在用户在 Soul 面板主动装填时注入一次。
 *   2. 对话中认识卡轻提示：
 *      调用 POST /api/dejavu/recall，命中则通过 injectSteps.systemMessage 轻量提示。
 *
 * 所有异常/超时/断服一律 fail-open 输出 {}，绝不阻塞主循环。
 */

import fs from 'node:fs';

const RECALL_URL = process.env.DEJAVU_URL || 'http://127.0.0.1:7310/api/dejavu/recall';
const CONTINUITY_URL = process.env.DEJAVU_CONTINUITY_URL || deriveContinuityUrl(RECALL_URL);
const TIMEOUT_MS = Number(process.env.DEJAVU_TIMEOUT_MS) || 1200;

function deriveContinuityUrl(recallUrl) {
  try {
    const u = new URL(recallUrl);
    u.pathname = '/api/dejavu/continuity/consume';
    u.search = '';
    return u.toString();
  } catch {
    return 'http://127.0.0.1:7310/api/dejavu/continuity/consume';
  }
}

function outEmpty() {
  process.stdout.write('{}\n');
}

function outInject(text) {
  const out = {
    injectSteps: [
      {
        systemMessage: {
          systemMessage: String(text),
        },
      },
    ],
    terminationBehavior: '',
  };
  process.stdout.write(JSON.stringify(out) + '\n');
}

function countHan(s) {
  return (String(s || '').match(/[\u4e00-\u9fa5]/g) || []).length;
}

async function readStdin() {
  return new Promise((resolve) => {
    let raw = '';
    process.stdin.setEncoding('utf8');
    process.stdin.on('data', (chunk) => {
      raw += chunk;
      if (raw.length > 512 * 1024) raw = raw.slice(0, 512 * 1024);
    });
    process.stdin.on('end', () => resolve(raw));
    process.stdin.on('error', () => resolve(''));
  });
}

function isNewAntigravitySession(payload) {
  const tp = String(payload?.transcriptPath || '').trim();
  if (tp) {
    try {
      if (!fs.existsSync(tp)) {
        return Number(payload?.invocationNum || 1) <= 1;
      }
      const stat = fs.statSync(tp);
      if (stat.size > 256 * 1024) return false;
      const content = fs.readFileSync(tp, 'utf8');
      if (content.includes('"PLANNER_RESPONSE"')) return false;
      return true;
    } catch {
      return false;
    }
  }
  const inv = Number(payload?.invocationNum || 0);
  const initSteps = Number(payload?.initialNumSteps || 0);
  return inv === 1 && initSteps <= 3;
}

async function postJson(url, body) {
  try {
    const res = await fetch(url, {
      method: 'POST',
      headers: { 'Content-Type': 'application/json' },
      body: JSON.stringify(body),
      signal: AbortSignal.timeout(TIMEOUT_MS),
    });
    if (!res || !res.ok) return null;
    return await res.json();
  } catch {
    return null;
  }
}

async function main() {
  const raw = await readStdin();
  if (!raw || !raw.trim()) return outEmpty();

  let payload;
  try {
    payload = JSON.parse(raw);
  } catch {
    return outEmpty();
  }

  const text = String(payload?.lastUserInput || '').trim();
  const sessionId = String(payload?.conversationId || '').trim();
  if (!text) return outEmpty();

  if (isNewAntigravitySession(payload)) {
    const initRes = await postJson(CONTINUITY_URL, {
      host: 'antigravity',
      sessionId,
      isNewSession: true,
      firstUserText: text,
    });
    if (initRes && initRes.injected && initRes.text) {
      return outInject(initRes.text);
    }
  }

  if (text.length > 900 || countHan(text) < 10) {
    return outEmpty();
  }

  const recallRes = await postJson(RECALL_URL, { text, sessionId });
  if (!recallRes || !recallRes.hit || !recallRes.hint) {
    return outEmpty();
  }
  return outInject(recallRes.hint);
}

main()
  .catch(() => outEmpty())
  .finally(() => {
    process.exitCode = 0;
  });
