#!/usr/bin/env node
/**
 * tools/agy-sync.mjs —— Antigravity 会话增量同步到 Agent Soul v4
 *
 * 做法：
 *   1. 从 Antigravity 的 conversation_summaries.db (SQLite) 列出本地会话元信息
 *   2. 读 transcript_full.jsonl（回退 transcript.jsonl）只取 stepIndex > 水位 的新帧
 *   3. 通过 http://127.0.0.1:7310/mcp 的 soul_index 写入（单写者安全，不跟 Core 抢锁）
 *   4. 更新 data/agy-sync-state.json 水位
 *
 * 用法：
 *   node tools/agy-sync.mjs [--conversation <id>] [--transcript <path>] [--dry-run] [--json] [--quiet]
 */

import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { loadConfig } from '../src/config.mjs';
import {
  defaultAntigravityRoot,
  defaultAntigravityRoots,
  listAntigravityConversations,
  resolveTranscriptSource,
  readAntigravityTranscript,
  toAgyFrames,
} from '../src/migrate/antigravity.mjs';

function parseArgs(argv) {
  const out = { conversation: null, transcript: null, allowCompact: false, dryRun: false, json: false, quiet: false, timeoutMs: 4000 };
  for (let i = 0; i < argv.length; i++) {
    const a = String(argv[i]);
    if (a === '--conversation' && argv[i + 1]) out.conversation = String(argv[++i]);
    else if (a === '--transcript' && argv[i + 1]) out.transcript = String(argv[++i]);
    else if (a === '--timeout-ms' && argv[i + 1]) out.timeoutMs = Math.max(500, Number(argv[++i]) || 4000);
    else if (a === '--allow-compact') out.allowCompact = true;
    else if (a === '--dry-run') out.dryRun = true;
    else if (a === '--json') out.json = true;
    else if (a === '--quiet') out.quiet = true;
  }
  return out;
}

function readToken(dataDir) {
  const envTok = String(process.env.AGENT_SOUL_TOKEN || '').trim();
  if (envTok) return envTok;
  try {
    return fs.readFileSync(path.join(dataDir, 'token.txt'), 'utf8').trim();
  } catch {
    return '';
  }
}

function loadSyncState(stateFile) {
  try {
    const j = JSON.parse(fs.readFileSync(stateFile, 'utf8'));
    if (j && typeof j === 'object' && j.conversations) return j;
  } catch {}
  return { conversations: {}, updatedAt: null };
}

function saveSyncState(stateFile, state) {
  fs.mkdirSync(path.dirname(stateFile), { recursive: true });
  const tmp = stateFile + '.tmp-' + process.pid;
  fs.writeFileSync(tmp, JSON.stringify(state, null, 2), 'utf8');
  fs.renameSync(tmp, stateFile);
}

async function callSoulIndex(hubUrl, token, sessionId, frames, timeoutMs) {
  const headers = { 'Content-Type': 'application/json' };
  if (token) headers['x-soul-token'] = token;
  const res = await fetch(hubUrl.replace(/\/$/, '') + '/mcp', {
    method: 'POST',
    headers,
    body: JSON.stringify({
      jsonrpc: '2.0',
      id: Date.now(),
      method: 'tools/call',
      params: { name: 'soul_index', arguments: { session: sessionId, frames } },
    }),
    signal: AbortSignal.timeout(timeoutMs),
  });
  const text = await res.text();
  if (!res.ok) throw new Error(`HTTP ${res.status}: ${text.slice(0, 200)}`);
  const json = JSON.parse(text);
  if (json.error) throw new Error(json.error.message || JSON.stringify(json.error));
  if (json.result?.isError) throw new Error(json.result?.content?.[0]?.text || 'soul_index error');
  return json.result?.content?.[0]?.text || '';
}

export async function syncAntigravity(opts = {}) {
  const cfg = loadConfig();
  const dataDir = opts.dataDir || process.env.AGENT_SOUL_DATA || cfg.dataDir;
  const port = Number(cfg.port) || 7310;
  const hubUrl = opts.hubUrl || process.env.SOUL_HUB_URL || `http://127.0.0.1:${port}`;
  const agyRoots = opts.agyRoot
    ? (Array.isArray(opts.agyRoot) ? opts.agyRoot : [opts.agyRoot])
    : defaultAntigravityRoots();
  const stateFile = path.join(dataDir, 'agy-sync-state.json');
  const token = readToken(dataDir);
  const timeoutMs = Number(opts.timeoutMs) || 4000;

  const listRes = listAntigravityConversations(agyRoots);
  const metaMap = new Map(listRes.conversations.map((c) => [c.conversationId, c]));

  let targets = [];
  if (opts.conversation) {
    targets = [opts.conversation];
  } else if (listRes.conversations.length) {
    targets = listRes.conversations.map((c) => c.conversationId);
  }

  const state = loadSyncState(stateFile);
  const summary = {
    ok: true,
    hubUrl,
    dryRun: !!opts.dryRun,
    dbFound: listRes.ok,
    checked: targets.length,
    syncedConversations: 0,
    framesWritten: 0,
    skippedUpToDate: 0,
    items: [],
  };

  for (const cid of targets) {
    const meta = metaMap.get(cid);
    const preferredRoots = meta?.agyRoot
      ? [meta.agyRoot, ...agyRoots.filter((r) => r !== meta.agyRoot)]
      : agyRoots;
    const src = resolveTranscriptSource(
      cid,
      preferredRoots,
      opts.conversation === cid ? opts.transcript : null,
      { allowCompact: !!opts.allowCompact }
    );
    const tPath = src.path;
    if (!tPath) {
      summary.items.push({
        conversationId: cid,
        status: src.truncatedOnly ? 'skipped_truncated_transcript' : 'no_transcript',
        sourceKind: src.kind,
        conversationsDbPresent: Boolean(src.conversationsDbPath),
        frames: 0,
      });
      continue;
    }

    const prev = state.conversations[cid] || { lastStepIndex: -1 };
    const { records, badLines } = readAntigravityTranscript(tPath);
    const { frames, maxStepIndex } = toAgyFrames(records, {
      sinceStepIndex: prev.lastStepIndex,
      title: meta?.title || undefined,
    });

    if (!frames.length) {
      summary.skippedUpToDate++;
      summary.items.push({
        conversationId: cid,
        session: 'agy-' + cid,
        status: 'up_to_date',
        lastStepIndex: prev.lastStepIndex,
        frames: 0,
      });
      continue;
    }

    const sessionId = 'agy-' + cid;
    if (!opts.dryRun) {
      const BATCH = 50;
      for (let i = 0; i < frames.length; i += BATCH) {
        await callSoulIndex(hubUrl, token, sessionId, frames.slice(i, i + BATCH), timeoutMs);
      }
      state.conversations[cid] = {
        lastStepIndex: maxStepIndex,
        sessionId,
        title: meta?.title || prev.title || '',
        transcriptPath: tPath,
        syncedAt: new Date().toISOString(),
      };
    }

    summary.syncedConversations++;
    summary.framesWritten += frames.length;
    summary.items.push({
      conversationId: cid,
      session: sessionId,
      title: meta?.title || '',
      status: opts.dryRun ? 'dry_run' : 'synced',
      fromStep: prev.lastStepIndex + 1,
      toStep: maxStepIndex,
      frames: frames.length,
      badLines,
    });
  }

  if (!opts.dryRun && summary.syncedConversations > 0) {
    state.updatedAt = new Date().toISOString();
    saveSyncState(stateFile, state);
  }

  return summary;
}

if (process.argv[1] && path.resolve(process.argv[1]) === path.resolve(fileURLToPath(import.meta.url))) {
  const args = parseArgs(process.argv.slice(2));
  try {
    const res = await syncAntigravity(args);
    if (!args.quiet) {
      if (args.json) console.log(JSON.stringify(res, null, 2));
      else console.log(`[agy-sync] checked=${res.checked} synced=${res.syncedConversations} frames=${res.framesWritten} upToDate=${res.skippedUpToDate}`);
    }
  } catch (e) {
    if (!args.quiet) console.error('[agy-sync] error:', e && e.message ? e.message : String(e));
    process.exit(1);
  }
}
