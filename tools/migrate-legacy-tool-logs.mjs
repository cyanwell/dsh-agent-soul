#!/usr/bin/env node
// tools/migrate-legacy-tool-logs.mjs —— 可选离线存量工具日志瘦身与 Domain 5 回填工具
//
// ★ 安全原则（严禁随主服务自启动，仅由运维/用户显式手动调用）：
//   1. 默认 --dry-run 只读扫描，0 写盘；
//   2. --apply 遵循「先写 Domain 5 → 逐条回读逐字节校验 → 校验 seq 1:1 不变 → SHA-256 备份原文件 → 原子替换 → 清 _index.cache」；
//   3. 100% 保留原有 frames.jsonl 的每一帧 seq / t / type / callId / name / ok，确保 echo-v4-sync 与所有 v4log: 门牌 0 漂移；
//   4. --rollback <receipt.json> 校验备份 SHA-256 后逐字节还原。
//
// 用法：
//   node tools/migrate-legacy-tool-logs.mjs --dry-run [--data-dir <dir>] [--session <id>] [--json]
//   node tools/migrate-legacy-tool-logs.mjs --apply   [--data-dir <dir>] [--session <id>] [--active-grace-ms 60000] [--json]
//   node tools/migrate-legacy-tool-logs.mjs --rollback <path/to/receipt.json> [--json]

import fs from 'node:fs';
import path from 'node:path';
import crypto from 'node:crypto';
import { fileURLToPath } from 'node:url';

import { loadConfig } from '../src/config.mjs';
import { FRAME, extractText } from '../src/session/frame.mjs';
import { isToolFrameFailed } from '../src/agent/context-manager.mjs';
import {
  extractToolDigest,
  renderToolPointer,
  shouldFoldToolOutput,
  foldToolCallArgs,
  resolveKnownToolDigest,
  createToolLogClient,
} from '../src/tools/digest-protocol.mjs';
import { createKernelClient, findKernelBinary } from '../src/native/kernel-client.mjs';

const VALID_CALL_ID_RE = /^[A-Za-z0-9._~:-]{1,128}$/;
const DEFAULT_ACTIVE_GRACE_MS = 60_000;

function sha256Buffer(buf) {
  return crypto.createHash('sha256').update(buf).digest('hex');
}

function sha256File(filePath) {
  return sha256Buffer(fs.readFileSync(filePath));
}

function isoFromMs(t) {
  const n = Number(t);
  if (Number.isFinite(n) && n > 0) {
    const d = new Date(n);
    if (!Number.isNaN(d.getTime())) return d.toISOString();
  }
  return new Date().toISOString();
}

function sanitizeLegacyCallId(callId, fallbackSeq) {
  const s = String(callId || '').trim();
  if (s && VALID_CALL_ID_RE.test(s) && !s.includes('..')) return s;
  return `legacy_seq_${fallbackSeq}`;
}

function isAlreadyPlaceholderText(text) {
  const s = String(text || '');
  return (
    s.startsWith('[TOOL_REF ') ||
    s.startsWith('[TOOL_SUPERSEDED ') ||
    s.includes('[... 历史工具输出已折卷') ||
    s.includes('[... 超巨型工具输出已做确定性门牌截断')
  );
}

function buildIndexLine(frame) {
  return JSON.stringify({
    seq: frame.seq,
    t: frame.t,
    type: frame.type,
    text: extractText(frame),
  });
}

function atomicReplaceFile(tmpPath, targetPath) {
  try {
    fs.renameSync(tmpPath, targetPath);
  } catch {
    // Windows 下目标文件存在时 rename 可能抛 EPERM/EEXIST，先删后移（此时已有 SHA-256 备份兜底）
    if (fs.existsSync(targetPath)) fs.unlinkSync(targetPath);
    fs.renameSync(tmpPath, targetPath);
  }
}

function invalidateSessionIndexCache(dataDir) {
  const removed = [];
  for (const name of ['_index.cache', '_index.cache.stamp', '_index.fp']) {
    const fp = path.join(dataDir, name);
    if (fs.existsSync(fp)) {
      try {
        fs.unlinkSync(fp);
        removed.push(name);
      } catch { /* ignore */ }
    }
  }
  return removed;
}

function formatStamp() {
  return new Date().toISOString().replace(/[:.]/g, '-').slice(0, 19);
}

function planSessionLegacyEntries(sid, rawLines) {
  const parsed = rawLines.map((line, idx) => {
    const trimmed = line.trim();
    if (!trimmed) return { idx, rawLine: line, frame: null, empty: true };
    try {
      return { idx, rawLine: line, frame: JSON.parse(trimmed), empty: false };
    } catch {
      return { idx, rawLine: line, frame: null, empty: false, malformed: true };
    }
  });

  // 按 callId 配对同一会话内的老 TOOL_CALL 与 TOOL_RESULT（兼容仅有单边帧的情况）
  const callByCallId = new Map();
  const resultByCallId = new Map();
  const standaloneResults = [];
  const standaloneCalls = [];

  for (const row of parsed) {
    const f = row.frame;
    if (!f || typeof f !== 'object') continue;
    if (f.type === FRAME.TOOL_CALL) {
      if (f.callId && !callByCallId.has(f.callId)) callByCallId.set(f.callId, row);
      else standaloneCalls.push(row);
    } else if (f.type === FRAME.TOOL_RESULT) {
      if (f.callId && !resultByCallId.has(f.callId)) resultByCallId.set(f.callId, row);
      else standaloneResults.push(row);
    }
  }

  const candidates = [];
  const handledCalls = new Set();

  for (const [cid, resRow] of resultByCallId.entries()) {
    const callRow = callByCallId.get(cid) || null;
    if (callRow) handledCalls.add(callRow.idx);
    candidates.push({ callRow, resRow });
  }
  for (const resRow of standaloneResults) {
    candidates.push({ callRow: null, resRow });
  }
  for (const [, callRow] of callByCallId.entries()) {
    if (!handledCalls.has(callRow.idx)) candidates.push({ callRow, resRow: null });
  }
  for (const callRow of standaloneCalls) {
    candidates.push({ callRow, resRow: null });
  }

  const plans = [];
  for (const { callRow, resRow } of candidates) {
    const cf = callRow ? callRow.frame : null;
    const rf = resRow ? resRow.frame : null;
    // 已迁移或本来就是新协议带 toolPtr 的帧跳过
    if ((rf && rf.toolPtr) || (cf && cf.toolPtr)) continue;

    const toolName = String((rf && rf.name) || (cf && cf.name) || 'tool');
    const spec = resolveKnownToolDigest(toolName);
    if (!spec || spec.foldPolicy === 'never') continue;

    const rawOutput = rf ? String(rf.content ?? '') : '';
    if (rf && isAlreadyPlaceholderText(rawOutput)) continue;

    const rawArgs = (cf && cf.args && typeof cf.args === 'object') ? cf.args : {};
    const ok = rf ? !isToolFrameFailed(rf) : true;
    const refSeq = rf ? rf.seq : cf.seq;
    const safeCallId = sanitizeLegacyCallId((rf && rf.callId) || (cf && cf.callId), refSeq);
    const previewPtr = `tool:202612p1:${sid}#call=${safeCallId}`;
    const def = { name: toolName, digest: spec };

    const digest = extractToolDigest(def, rawArgs, rawOutput, rawOutput, { ok });
    const previewPtrText = rf
      ? renderToolPointer({
          ptr: previewPtr,
          toolName,
          ok,
          origBytes: Buffer.byteLength(rawOutput, 'utf8'),
          origLines: rawOutput ? rawOutput.split('\n').length : 0,
          targetLine: digest.targetLine,
          summary: digest.summary,
          highlights: digest.highlights,
        })
      : '';
    const shouldFoldOut = rf
      ? shouldFoldToolOutput(rawOutput, previewPtrText, { foldPolicy: spec.foldPolicy })
      : false;
    const previewArgFold = cf && cf.args && typeof cf.args === 'object' && !Array.isArray(cf.args)
      ? foldToolCallArgs(cf.args, def, previewPtr)
      : { didFold: false, foldedArgs: rawArgs, savedChars: 0 };

    if (!shouldFoldOut && !previewArgFold.didFold) continue;

    plans.push({
      callRow,
      resRow,
      toolName,
      spec,
      def,
      ok,
      safeCallId,
      refSeq,
      createdAt: isoFromMs((rf && rf.t) || (cf && cf.t)),
      rawArgs,
      rawArgsJson: JSON.stringify(rawArgs),
      rawOutput,
      digest,
      shouldFoldOut,
      previewArgFold,
      previewPtrText,
    });
  }

  return { parsed, plans };
}

/**
 * 扫描并（可选）迁移存量会话老工具帧至 Domain 5。
 */
export async function migrateLegacyToolLogs({
  dataDir,
  mode = 'dry-run',
  sessions = null,
  activeGraceMs = DEFAULT_ACTIVE_GRACE_MS,
  toolLogClient = null,
  kernelBin = null,
  backupRoot = null,
} = {}) {
  const effectiveMode = mode === 'apply' ? 'apply' : 'dry-run';
  const rootDataDir = path.resolve(dataDir || loadConfig().dataDir);
  const sessionsDir = path.join(rootDataDir, 'sessions');

  if (!fs.existsSync(sessionsDir) || !fs.statSync(sessionsDir).isDirectory()) {
    return {
      ok: true,
      mode: effectiveMode,
      dataDir: rootDataDir,
      sessionsScanned: 0,
      sessionsEligible: 0,
      sessionsMigrated: 0,
      sessionsSkippedActive: 0,
      legacyToolPairs: 0,
      origBytesTotal: 0,
      newBytesTotal: 0,
      reclaimedBytes: 0,
      receiptPath: null,
      details: [],
    };
  }

  const filterSet = Array.isArray(sessions) && sessions.length
    ? new Set(sessions.map((s) => String(s).trim()).filter(Boolean))
    : null;

  const sessionDirs = fs.readdirSync(sessionsDir, { withFileTypes: true })
    .filter((d) => d.isDirectory() && (!filterSet || filterSet.has(d.name)))
    .map((d) => d.name)
    .sort();

  let ownedKernel = null;
  let activeClient = toolLogClient;

  try {
    if (effectiveMode === 'apply' && !activeClient) {
      const bin = kernelBin || findKernelBinary();
      if (!bin) {
        return {
          ok: false,
          mode: effectiveMode,
          code: 'KERNEL_BINARY_NOT_FOUND',
          error: '未找到已编译的 agent-soul-kernel，请先构建内核或通过 --kernel-bin 指定路径',
        };
      }
      ownedKernel = createKernelClient({ dataDir: rootDataDir, binPath: bin });
      const started = await ownedKernel.start(10_000);
      if (!started) {
        return {
          ok: false,
          mode: effectiveMode,
          code: 'KERNEL_START_FAILED',
          error: '无法启动离线 Domain 5 Rust 内核实例',
        };
      }
      activeClient = createToolLogClient({ getKernel: () => ownedKernel });
    }

    const now = Date.now();
    const stamp = formatStamp();
    const migrationDir = backupRoot
      ? path.resolve(backupRoot)
      : path.join(rootDataDir, 'migrations', `tool-logs-${stamp}`);
    const backupSessionsDir = path.join(migrationDir, 'backup');

    let sessionsScanned = 0;
    let sessionsEligible = 0;
    let sessionsMigrated = 0;
    let sessionsSkippedActive = 0;
    let legacyToolPairs = 0;
    let origBytesTotal = 0;
    let newBytesTotal = 0;
    const details = [];
    const receiptEntries = [];

    for (const sid of sessionDirs) {
      const sDir = path.join(sessionsDir, sid);
      const framesPath = path.join(sDir, 'frames.jsonl');
      const indexPath = path.join(sDir, 'index.jsonl');
      if (!fs.existsSync(framesPath)) continue;

      sessionsScanned += 1;
      const st = fs.statSync(framesPath);
      if (activeGraceMs > 0 && (now - st.mtimeMs) < activeGraceMs) {
        sessionsSkippedActive += 1;
        details.push({ sessionId: sid, status: 'skipped-active', mtimeMs: st.mtimeMs });
        continue;
      }

      const rawBuf = fs.readFileSync(framesPath);
      const origSize = rawBuf.length;
      const hadTrailingNewline = rawBuf.length > 0 && rawBuf[rawBuf.length - 1] === 0x0a;
      const rawText = rawBuf.toString('utf8');
      const rawLines = rawText.split('\n');
      if (hadTrailingNewline && rawLines.length && rawLines[rawLines.length - 1] === '') {
        rawLines.pop();
      }

      const { parsed, plans } = planSessionLegacyEntries(sid, rawLines);
      if (plans.length === 0) {
        origBytesTotal += origSize;
        newBytesTotal += origSize;
        continue;
      }

      sessionsEligible += 1;
      legacyToolPairs += plans.length;

      if (effectiveMode === 'dry-run') {
        const replacements = new Map();
        for (const p of plans) {
          if (p.callRow && p.previewArgFold.didFold) {
            const cf = {
              ...p.callRow.frame,
              args: p.previewArgFold.foldedArgs,
              foldedArgs: p.previewArgFold.foldedArgs,
              argSavedChars: p.previewArgFold.savedChars,
              toolPtr: `tool:202612p1:${sid}#call=${p.safeCallId}`,
            };
            replacements.set(p.callRow.idx, JSON.stringify(cf));
          }
          if (p.resRow && p.shouldFoldOut) {
            const rf = {
              ...p.resRow.frame,
              content: p.previewPtrText,
              toolPtr: `tool:202612p1:${sid}#call=${p.safeCallId}`,
              folded: true,
              foldPolicy: p.spec.foldPolicy,
              pointerText: p.previewPtrText,
              digestSummary: p.digest.summary,
              origBytes: Buffer.byteLength(p.rawOutput, 'utf8'),
              origLines: p.rawOutput ? p.rawOutput.split('\n').length : 0,
              origChars: p.rawOutput.length,
              fullLength: p.rawOutput.length,
            };
            replacements.set(p.resRow.idx, JSON.stringify(rf));
          }
        }
        const simLines = parsed.map((row) => replacements.has(row.idx) ? replacements.get(row.idx) : row.rawLine);
        const simBytes = Buffer.byteLength(simLines.join('\n') + (hadTrailingNewline ? '\n' : ''), 'utf8');
        origBytesTotal += origSize;
        newBytesTotal += simBytes;
        details.push({
          sessionId: sid,
          status: 'eligible',
          legacyToolPairs: plans.length,
          origBytes: origSize,
          projectedBytes: simBytes,
          reclaimBytes: Math.max(0, origSize - simBytes),
        });
        continue;
      }

      // ── --apply：先落 Domain 5 并逐条回读核验，全部核验通过才改写会话文件 ──
      const replacements = new Map();
      const updatedFrames = new Map();
      let sessionFailed = null;
      const writtenPtrs = [];

      for (const p of plans) {
        const putRes = await activeClient.put({
          sessionId: sid,
          turnId: (p.resRow && p.resRow.frame.turnId) || (p.callRow && p.callRow.frame.turnId) || 'legacy',
          callId: p.safeCallId,
          frameSeq: p.refSeq,
          toolName: p.toolName,
          ok: p.ok,
          status: p.ok ? 'ok' : 'error',
          createdAt: p.createdAt,
          targetArgs: p.digest.targetLine,
          digestText: p.digest.summary,
          errorHead: p.digest.errorHead || '',
          rawArgsJson: p.rawArgsJson,
          rawOutput: p.rawOutput,
        });
        if (!putRes || !putRes.ok || !putRes.ptr) {
          sessionFailed = `Domain 5 写入失败 (callId=${p.safeCallId}): ${(putRes && putRes.error) || 'unknown'}`;
          break;
        }

        // 严格逐字节回读校验
        const verify = await activeClient.get({ ptr: putRes.ptr });
        if (
          !verify ||
          !verify.ok ||
          !verify.record ||
          verify.record.rawOutput !== p.rawOutput ||
          verify.record.rawArgsJson !== p.rawArgsJson
        ) {
          sessionFailed = `Domain 5 回读校验不一致 (ptr=${putRes.ptr})`;
          break;
        }
        writtenPtrs.push(putRes.ptr);

        if (p.callRow) {
          const argFold = (p.callRow.frame.args && typeof p.callRow.frame.args === 'object' && !Array.isArray(p.callRow.frame.args))
            ? foldToolCallArgs(p.callRow.frame.args, p.def, putRes.ptr)
            : { didFold: false, foldedArgs: p.callRow.frame.args, savedChars: 0 };
          const nextCall = {
            ...p.callRow.frame,
            toolPtr: putRes.ptr,
            ...(argFold.didFold
              ? { args: argFold.foldedArgs, foldedArgs: argFold.foldedArgs, argSavedChars: argFold.savedChars }
              : {}),
          };
          replacements.set(p.callRow.idx, JSON.stringify(nextCall));
          updatedFrames.set(p.callRow.idx, nextCall);
        }

        if (p.resRow) {
          const ptrText = renderToolPointer({
            ptr: putRes.ptr,
            toolName: p.toolName,
            ok: p.ok,
            origBytes: Buffer.byteLength(p.rawOutput, 'utf8'),
            origLines: p.rawOutput ? p.rawOutput.split('\n').length : 0,
            targetLine: p.digest.targetLine,
            summary: p.digest.summary,
            highlights: p.digest.highlights,
          });
          const folded = shouldFoldToolOutput(p.rawOutput, ptrText, { foldPolicy: p.spec.foldPolicy });
          const nextRes = {
            ...p.resRow.frame,
            content: folded ? ptrText : p.rawOutput,
            toolPtr: putRes.ptr,
            folded,
            foldPolicy: p.spec.foldPolicy,
            pointerText: ptrText,
            ...(folded ? {} : { inlineContent: p.rawOutput }),
            digestSummary: p.digest.summary,
            origBytes: Buffer.byteLength(p.rawOutput, 'utf8'),
            origLines: p.rawOutput ? p.rawOutput.split('\n').length : 0,
            origChars: p.rawOutput.length,
            fullLength: p.rawOutput.length,
          };
          replacements.set(p.resRow.idx, JSON.stringify(nextRes));
          updatedFrames.set(p.resRow.idx, nextRes);
        }
      }

      if (sessionFailed) {
        origBytesTotal += origSize;
        newBytesTotal += origSize;
        details.push({ sessionId: sid, status: 'failed', error: sessionFailed });
        continue;
      }

      // 严格校验行数与每一帧 seq 100% 不变
      const nextLines = parsed.map((row) => replacements.has(row.idx) ? replacements.get(row.idx) : row.rawLine);
      if (nextLines.length !== parsed.length) {
        details.push({ sessionId: sid, status: 'failed', error: '行数对账失败，已中止该会话改写' });
        origBytesTotal += origSize;
        newBytesTotal += origSize;
        continue;
      }
      let seqOk = true;
      for (let i = 0; i < parsed.length; i++) {
        if (!parsed[i].frame) continue;
        const nf = updatedFrames.get(i) || parsed[i].frame;
        if (nf.seq !== parsed[i].frame.seq) {
          seqOk = false;
          break;
        }
      }
      if (!seqOk) {
        details.push({ sessionId: sid, status: 'failed', error: 'seq 对账失败，已中止该会话改写' });
        origBytesTotal += origSize;
        newBytesTotal += origSize;
        continue;
      }

      // 备份原文件并核验备份 SHA-256
      const origFramesSha = sha256Buffer(rawBuf);
      const hasIndex = fs.existsSync(indexPath);
      const origIndexBuf = hasIndex ? fs.readFileSync(indexPath) : null;
      const origIndexSha = origIndexBuf ? sha256Buffer(origIndexBuf) : null;

      const bakDir = path.join(backupSessionsDir, sid);
      fs.mkdirSync(bakDir, { recursive: true });
      const bakFramesPath = path.join(bakDir, 'frames.jsonl');
      fs.writeFileSync(bakFramesPath, rawBuf);
      if (sha256File(bakFramesPath) !== origFramesSha) {
        details.push({ sessionId: sid, status: 'failed', error: '备份 frames.jsonl SHA-256 校验失败' });
        origBytesTotal += origSize;
        newBytesTotal += origSize;
        continue;
      }
      let bakIndexPath = null;
      if (hasIndex && origIndexBuf) {
        bakIndexPath = path.join(bakDir, 'index.jsonl');
        fs.writeFileSync(bakIndexPath, origIndexBuf);
        if (sha256File(bakIndexPath) !== origIndexSha) {
          details.push({ sessionId: sid, status: 'failed', error: '备份 index.jsonl SHA-256 校验失败' });
          origBytesTotal += origSize;
          newBytesTotal += origSize;
          continue;
        }
      }

      // 写入临时文件并原子替换
      const nextPayload = nextLines.join('\n') + (hadTrailingNewline ? '\n' : '');
      const nextFramesTmp = framesPath + '.migrate.tmp';
      fs.writeFileSync(nextFramesTmp, nextPayload, 'utf8');
      atomicReplaceFile(nextFramesTmp, framesPath);

      if (hasIndex) {
        const indexLines = [];
        for (let i = 0; i < parsed.length; i++) {
          const f = updatedFrames.get(i) || parsed[i].frame;
          if (!f || f.type === FRAME.SESSION) continue;
          indexLines.push(buildIndexLine(f));
        }
        const nextIndexTmp = indexPath + '.migrate.tmp';
        fs.writeFileSync(nextIndexTmp, indexLines.length ? indexLines.join('\n') + '\n' : '', 'utf8');
        atomicReplaceFile(nextIndexTmp, indexPath);
      }

      const newSize = fs.statSync(framesPath).size;
      const newFramesSha = sha256File(framesPath);
      sessionsMigrated += 1;
      origBytesTotal += origSize;
      newBytesTotal += newSize;

      receiptEntries.push({
        sessionId: sid,
        framesPath,
        indexPath: hasIndex ? indexPath : null,
        backupFramesPath: bakFramesPath,
        backupIndexPath: bakIndexPath,
        origFramesSha256: origFramesSha,
        origIndexSha256: origIndexSha,
        newFramesSha256: newFramesSha,
        origBytes: origSize,
        newBytes: newSize,
        migratedPairs: plans.length,
        ptrs: writtenPtrs,
      });
      details.push({
        sessionId: sid,
        status: 'migrated',
        legacyToolPairs: plans.length,
        origBytes: origSize,
        newBytes: newSize,
        reclaimBytes: Math.max(0, origSize - newSize),
      });
    }

    let receiptPath = null;
    let cacheCleared = [];
    if (effectiveMode === 'apply' && receiptEntries.length > 0) {
      cacheCleared = invalidateSessionIndexCache(rootDataDir);
      fs.mkdirSync(migrationDir, { recursive: true });
      receiptPath = path.join(migrationDir, 'receipt.json');
      const receipt = {
        version: 1,
        kind: 'legacy-tool-logs-migration',
        createdAt: new Date().toISOString(),
        dataDir: rootDataDir,
        sessionsMigrated,
        legacyToolPairs,
        origBytesTotal,
        newBytesTotal,
        reclaimedBytes: Math.max(0, origBytesTotal - newBytesTotal),
        cacheCleared,
        rolledBackAt: null,
        entries: receiptEntries,
      };
      fs.writeFileSync(receiptPath, JSON.stringify(receipt, null, 2), 'utf8');
    }

    return {
      ok: true,
      mode: effectiveMode,
      dataDir: rootDataDir,
      sessionsScanned,
      sessionsEligible,
      sessionsMigrated,
      sessionsSkippedActive,
      legacyToolPairs,
      origBytesTotal,
      newBytesTotal,
      reclaimedBytes: Math.max(0, origBytesTotal - newBytesTotal),
      cacheCleared,
      receiptPath,
      details,
    };
  } finally {
    if (ownedKernel) {
      try { await ownedKernel.stop(); } catch { /* ignore */ }
    }
  }
}

/**
 * 凭迁移回执逐字节还原原始 frames.jsonl 与 index.jsonl（先全量校验备份 SHA-256，校验不过拒绝回滚）。
 */
export function rollbackLegacyToolLogs({ receiptPath }) {
  const absReceipt = path.resolve(String(receiptPath || ''));
  if (!absReceipt || !fs.existsSync(absReceipt)) {
    return { ok: false, code: 'RECEIPT_NOT_FOUND', error: `找不到迁移回执: ${absReceipt}` };
  }
  const receipt = JSON.parse(fs.readFileSync(absReceipt, 'utf8'));
  const entries = Array.isArray(receipt.entries) ? receipt.entries : [];

  // 第一阶段：全部备份文件存在且 SHA-256 逐字节吻合，任一失败即 fail-closed 中止
  for (const ent of entries) {
    if (!ent.backupFramesPath || !fs.existsSync(ent.backupFramesPath)) {
      return { ok: false, code: 'BACKUP_MISSING', error: `缺少备份文件: ${ent.backupFramesPath}` };
    }
    if (sha256File(ent.backupFramesPath) !== ent.origFramesSha256) {
      return { ok: false, code: 'BACKUP_TAMPERED', error: `备份文件 SHA-256 校验失败: ${ent.backupFramesPath}` };
    }
    if (ent.backupIndexPath) {
      if (!fs.existsSync(ent.backupIndexPath)) {
        return { ok: false, code: 'BACKUP_MISSING', error: `缺少备份索引: ${ent.backupIndexPath}` };
      }
      if (sha256File(ent.backupIndexPath) !== ent.origIndexSha256) {
        return { ok: false, code: 'BACKUP_TAMPERED', error: `备份索引 SHA-256 校验失败: ${ent.backupIndexPath}` };
      }
    }
  }

  // 第二阶段：逐会话原子还原
  let restored = 0;
  for (const ent of entries) {
    const tmpF = ent.framesPath + '.rollback.tmp';
    fs.copyFileSync(ent.backupFramesPath, tmpF);
    atomicReplaceFile(tmpF, ent.framesPath);
    if (ent.backupIndexPath && ent.indexPath) {
      const tmpI = ent.indexPath + '.rollback.tmp';
      fs.copyFileSync(ent.backupIndexPath, tmpI);
      atomicReplaceFile(tmpI, ent.indexPath);
    }
    restored += 1;
  }

  const cacheCleared = receipt.dataDir ? invalidateSessionIndexCache(receipt.dataDir) : [];
  receipt.rolledBackAt = new Date().toISOString();
  fs.writeFileSync(absReceipt, JSON.stringify(receipt, null, 2), 'utf8');

  return {
    ok: true,
    mode: 'rollback',
    receiptPath: absReceipt,
    sessionsRestored: restored,
    cacheCleared,
  };
}

function parseCliArgs(argv) {
  const out = {
    mode: 'dry-run',
    dataDir: null,
    sessions: [],
    activeGraceMs: DEFAULT_ACTIVE_GRACE_MS,
    kernelBin: null,
    rollbackPath: null,
    json: false,
    help: false,
  };
  for (let i = 0; i < argv.length; i++) {
    const a = String(argv[i]);
    if (a === '--dry-run') out.mode = 'dry-run';
    else if (a === '--apply') out.mode = 'apply';
    else if (a === '--rollback' && argv[i + 1]) { out.mode = 'rollback'; out.rollbackPath = String(argv[++i]); }
    else if (a === '--data-dir' && argv[i + 1]) out.dataDir = String(argv[++i]);
    else if (a === '--session' && argv[i + 1]) {
      out.sessions.push(...String(argv[++i]).split(',').map((s) => s.trim()).filter(Boolean));
    } else if (a === '--active-grace-ms' && argv[i + 1]) {
      out.activeGraceMs = Math.max(0, Number(argv[++i]) || 0);
    } else if (a === '--kernel-bin' && argv[i + 1]) {
      out.kernelBin = String(argv[++i]);
    } else if (a === '--json') out.json = true;
    else if (a === '--help' || a === '-h') out.help = true;
  }
  return out;
}

const isMain = process.argv[1] && path.resolve(process.argv[1]) === path.resolve(fileURLToPath(import.meta.url));
if (isMain) {
  const opts = parseCliArgs(process.argv.slice(2));
  if (opts.help) {
    console.log([
      'AgentSoul 存量工具日志可选离线瘦身迁移工具（绝不自启动）',
      '',
      '用法：',
      '  node tools/migrate-legacy-tool-logs.mjs --dry-run [--data-dir <dir>] [--session <id>] [--json]',
      '  node tools/migrate-legacy-tool-logs.mjs --apply   [--data-dir <dir>] [--session <id>] [--active-grace-ms 60000] [--json]',
      '  node tools/migrate-legacy-tool-logs.mjs --rollback <path/to/receipt.json> [--json]',
    ].join('\n'));
    process.exit(0);
  }

  (async () => {
    const res = opts.mode === 'rollback'
      ? rollbackLegacyToolLogs({ receiptPath: opts.rollbackPath })
      : await migrateLegacyToolLogs({
          dataDir: opts.dataDir,
          mode: opts.mode,
          sessions: opts.sessions,
          activeGraceMs: opts.activeGraceMs,
          kernelBin: opts.kernelBin,
        });

    if (opts.json) {
      console.log(JSON.stringify(res, null, 2));
    } else if (!res.ok) {
      console.error(`✗ 操作失败 [${res.code || 'ERROR'}]: ${res.error}`);
    } else if (res.mode === 'rollback') {
      console.log(`✓ 回滚完成：已逐字节恢复 ${res.sessionsRestored} 个会话（回执 ${res.receiptPath}）`);
    } else {
      const origMB = (res.origBytesTotal / 1048576).toFixed(2);
      const newMB = (res.newBytesTotal / 1048576).toFixed(2);
      const saveMB = (res.reclaimedBytes / 1048576).toFixed(2);
      console.log(`[${res.mode}] 扫描 ${res.sessionsScanned} 个会话（符合 ${res.sessionsEligible}，跳过活跃 ${res.sessionsSkippedActive}，老工具对 ${res.legacyToolPairs}）`);
      console.log(`  frames.jsonl 体积：${origMB} MB → ${newMB} MB（${res.mode === 'dry-run' ? '预计' : '实际'}节省 ${saveMB} MB）`);
      if (res.receiptPath) console.log(`  回执与备份：${res.receiptPath}`);
    }
    process.exit(res.ok ? 0 : 1);
  })().catch((err) => {
    console.error(err);
    process.exit(1);
  });
}
