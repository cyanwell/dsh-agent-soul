// src/organs/huanqi-native-compact.mjs —— 换气双栖自愈引擎（DSH 宿主 + v4 内嵌 Harness）
//
// ★ 职责定位：
//   · DSH 外部宿主会话（带宿主 meta.seq）：保持原样走 bridge context/purge 通道；
//   · v4 内嵌 Harness 会话（/api/turn、子任务、Aurabot native 会话）：
//     当换气跨轮判据触发 intervene、流式过程判据触发 huanqi-break、或人工点击一键整理时，
//     直接调用 compactNativeSession() 原地追加检查点摘要隔离污染段，绝不改写长期记忆（ECHO / SELF.md / persona），
//     绝不破坏原始只追加 frames.jsonl。

import { FRAME } from '../session/frame.mjs';
import { compactNativeSession, compactNativeSessionAsync } from '../agent/context-manager.mjs';
import { readonlyEnabled, rejection } from '../security/write-manifest.mjs';
import { formatHuanqiCompactMessage, invalidateSessionBudgetCache } from '../web/routes/huanqi-routes.mjs';

const MAX_BODY_BYTES = 256 * 1024;

function sendJson(res, code, obj) {
  if (!res || res.writableEnded || res.headersSent) return;
  const body = JSON.stringify(obj);
  res.writeHead(code, {
    'Content-Type': 'application/json; charset=utf-8',
    'Content-Length': Buffer.byteLength(body),
    'Cache-Control': 'no-store',
  });
  res.end(body);
}

function readJsonBody(req) {
  return new Promise((resolve, reject) => {
    const chunks = [];
    let total = 0;
    req.on('data', (c) => {
      const buf = Buffer.isBuffer(c) ? c : Buffer.from(String(c));
      total += buf.length;
      if (total > MAX_BODY_BYTES) {
        try { req.destroy(); } catch {}
        reject(new Error('请求体超过上限'));
        return;
      }
      chunks.push(buf);
    });
    req.on('end', () => {
      if (!total) return resolve({});
      try {
        const parsed = JSON.parse(Buffer.concat(chunks).toString('utf8'));
        if (parsed && typeof parsed === 'object' && !Array.isArray(parsed)) return resolve(parsed);
        reject(new Error('请求体必须是 JSON 对象'));
      } catch {
        reject(new Error('JSON 解析失败'));
      }
    });
    req.on('error', reject);
  });
}

/**
 * 判别会话属于 v4 内嵌 Harness（native）还是 DSH 外部宿主（dsh-host）。
 */
export function classifyHuanqiTargetSession({ store = null, sessionId = '', frames = null, harnessRuntime = null } = {}) {
  const sid = String(sessionId || '').trim();
  if (!sid) return { kind: 'unknown', why: 'empty-session-id' };

  if (harnessRuntime && harnessRuntime.activeTurns && typeof harnessRuntime.activeTurns.has === 'function' && harnessRuntime.activeTurns.has(sid)) {
    return { kind: 'native', why: 'active-harness-turn' };
  }

  let sample = Array.isArray(frames) ? frames : null;
  if (!sample && store) {
    try {
      if (typeof store.recent === 'function') sample = store.recent(sid, 40);
      else if (typeof store.load === 'function') {
        const loaded = store.load(sid);
        sample = loaded ? loaded.frames.slice(-40) : null;
      }
    } catch {
      sample = null;
    }
  }

  if (Array.isArray(sample) && sample.length > 0) {
    const hasHostSeq = sample.some((f) => f && f.meta && Number.isInteger(f.meta.seq));
    if (hasHostSeq) {
      return { kind: 'dsh-host', why: 'frames-have-dsh-host-seq' };
    }
    return { kind: 'native', why: 'local-native-session' };
  }

  if (sid.startsWith('session-')) {
    return { kind: 'dsh-host', why: 'external-session-prefix' };
  }
  return { kind: 'unknown', why: 'session-not-found' };
}

/**
 * 创建换气双栖干预调度器：
 *   - 原生内嵌会话 → 原地检查点自愈压缩（compactNativeSession）；
 *   - DSH 外部宿主会话 → 委派给既有 dshIntervene（bridge context/purge）。
 */
export function createAmphibiousHuanqiIntervener({
  store,
  harnessRuntime = null,
  dshIntervene = null,
  defaultKeepTailFrames = 12,
  defaultRatio = 0.5,
  log = () => {},
} = {}) {
  return async function amphibiousIntervene({
    sessionId,
    reason = 'huanqi-intervene',
    dryRun = false,
    keepTailFrames = defaultKeepTailFrames,
    ratio = defaultRatio,
    force = false,
    targetKind = null,
  } = {}) {
    const sid = String(sessionId || '').trim();
    if (!sid) {
      return { ok: false, mode: 'unknown', stage: 'bad-request', reason: '缺少 sessionId' };
    }

    const detected = targetKind
      ? { kind: String(targetKind), why: 'explicit' }
      : classifyHuanqiTargetSession({ store, sessionId: sid, harnessRuntime });

    if (detected.kind === 'native') {
      if (!dryRun && readonlyEnabled()) {
        return {
          ...rejection('huanqi-native-compact', {
            key: 'POST /api/harness/compact',
            why: '只读模式下禁止对原生会话追加检查点压缩帧',
          }),
          mode: 'native',
          stage: 'readonly-rejected',
          sessionId: sid,
        };
      }

      const cRes = compactNativeSession({
        store,
        sessionId: sid,
        reason: String(reason || 'huanqi-intervene'),
        keepTailFrames,
        ratio,
        force: Boolean(force),
        rejectNonPositiveSavings: true,
        dryRun: Boolean(dryRun),
      });

      const stage = dryRun
        ? 'native-dry-run'
        : (cRes.compacted ? 'native-compacted' : (cRes.ok ? 'native-skip' : 'native-failed'));

      if (cRes.compacted) {
        log(
          `[换气/双栖] 原生会话 ${sid.slice(0, 20)} 已自愈压缩 ${cRes.compactedFrames} 帧 (${cRes.ptr})，`
          + `节省约 ${cRes.savedTokens} tokens，检查点 seq=${cRes.summarySeq}`
        );
      }

      return {
        ok: Boolean(cRes.ok),
        mode: 'native',
        detectedBy: detected.why,
        stage,
        sessionId: sid,
        compacted: Boolean(cRes.compacted),
        dryRun: Boolean(dryRun),
        summarySeq: cRes.summarySeq ?? null,
        eventSeq: cRes.eventSeq ?? null,
        coveredFromSeq: cRes.coveredFromSeq ?? null,
        coveredToSeq: cRes.coveredToSeq ?? null,
        tailStartSeq: cRes.tailStartSeq ?? null,
        compactedFrames: cRes.compactedFrames ?? 0,
        keptTailFrames: cRes.keptTailFrames ?? 0,
        beforeTokens: cRes.beforeTokens ?? 0,
        afterTokens: cRes.afterTokens ?? 0,
        savedTokens: cRes.savedTokens ?? 0,
        ptr: cRes.ptr || null,
        ranges: cRes.compacted ? [{ from: cRes.coveredFromSeq, to: cRes.coveredToSeq, ptr: cRes.ptr }] : [],
        reason: cRes.compacted
          ? `内嵌 Harness 换气自愈完成：压缩 ${cRes.compactedFrames} 帧 (${cRes.ptr})，节省约 ${cRes.savedTokens} tokens`
          : (cRes.error || cRes.reason || '当前窗口未达到压缩门槛'),
        detail: cRes,
      };
    }

    if (detected.kind === 'dsh-host') {
      if (typeof dshIntervene === 'function') {
        const res = await dshIntervene({ sessionId: sid, dryRun: Boolean(dryRun), reason });
        return { mode: 'dsh-host', detectedBy: detected.why, ...(res || { ok: false }) };
      }
      return {
        ok: false,
        mode: 'dsh-host',
        detectedBy: detected.why,
        stage: 'no-dsh-intervener',
        sessionId: sid,
        reason: 'DSH 外部宿主干预通道未挂载',
      };
    }

    return {
      ok: false,
      mode: 'unknown',
      detectedBy: detected.why,
      stage: 'not-found',
      sessionId: sid,
      reason: '找不到目标会话：' + sid,
    };
  };
}

/**
 * 受控 HTTP 接口：POST /api/harness/compact
 * 供前端或桌面端手动一键「换气整理上下文」（受鉴权与只读守卫保护）。
 */
export async function handleHarnessCompactApi(req, res, pathname, {
  store = null,
  harnessRuntime = null,
  llm = null,
  config = null,
  loop = null,
  log = () => {},
} = {}) {
  if (String(pathname || '') !== '/api/harness/compact') return false;

  const method = String((req && req.method) || 'GET').toUpperCase();
  if (method !== 'POST') {
    sendJson(res, 405, { ok: false, error: '只支持 POST /api/harness/compact' });
    return true;
  }

  if (readonlyEnabled()) {
    sendJson(
      res,
      403,
      rejection('http', {
        key: 'POST /api/harness/compact',
        why: '只读模式下禁止向原生会话写入检查点压缩帧',
      }, { method: 'POST', path: '/api/harness/compact' })
    );
    return true;
  }

  if (!store) {
    sendJson(res, 503, { ok: false, error: 'SessionStore 未就绪' });
    return true;
  }

  let body;
  try {
    body = await readJsonBody(req);
  } catch (e) {
    sendJson(res, 400, { ok: false, error: String((e && e.message) || e) });
    return true;
  }

  const sessionId = String((body && body.sessionId) || '').trim();
  if (!sessionId) {
    sendJson(res, 400, { ok: false, error: '缺少必填字段 sessionId' });
    return true;
  }

  const loaded = typeof store.tailFrames === 'function'
    ? store.tailFrames(sessionId, 10)
    : (typeof store.load === 'function' ? store.load(sessionId) : null);
  if (!loaded) {
    sendJson(res, 404, { ok: false, code: 'NOT_FOUND', error: '会话不存在：' + sessionId });
    return true;
  }

  const detected = classifyHuanqiTargetSession({ store, sessionId, frames: loaded.frames, harnessRuntime });
  const keepTailFrames = body.keepTailFrames !== undefined ? Number(body.keepTailFrames) : undefined;
  const ratio = body.ratio !== undefined ? Number(body.ratio) : undefined;
  const reason = String(body.reason || 'manual-compact').slice(0, 64);
  const force = Boolean(body.force);
  const dryRun = Boolean(body.dryRun);

  const checkpointCfg = (config && config.context && config.context.checkpoint && typeof config.context.checkpoint === 'object')
    ? config.context.checkpoint
    : {};
  const wantModelFill = body.modelFill !== undefined ? Boolean(body.modelFill) : (checkpointCfg.modelFill !== false);
  const cRes = await compactNativeSessionAsync({
    store,
    sessionId,
    reason,
    ...(Number.isFinite(keepTailFrames) ? { keepTailFrames } : {}),
    ...(Number.isFinite(ratio) ? { ratio } : {}),
    force,
    rejectNonPositiveSavings: body.allowNegativeSavings !== true,
    dryRun,
    llm: wantModelFill ? llm : null,
    checkpointOpts: {
      ...checkpointCfg,
      modelFill: wantModelFill,
      ...(body.keepRelational !== undefined ? { keepRelational: Boolean(body.keepRelational) } : {}),
    },
  });

  if (!cRes.ok) {
    sendJson(res, cRes.code === 'NOT_FOUND' ? 404 : 400, cRes);
    return true;
  }

  const compacted = Boolean(cRes && cRes.compacted === true);
  const wouldCommit = Boolean(cRes && (cRes.wouldCommit !== undefined ? cRes.wouldCommit : compacted));
  const skipped = Boolean(cRes && cRes.ok && !compacted && !dryRun);
  const skippedReason = (cRes && cRes.skippedReason)
    || (skipped && cRes && cRes.reason && cRes.reason !== reason ? String(cRes.reason) : null);
  const fidelityBlockDetails = (cRes && cRes.fidelityBlockDetails) || null;
  const reportedSavedTokens = (compacted || (dryRun && wouldCommit))
    ? Math.max(0, Number((cRes && cRes.savedTokens) || 0))
    : 0;
  const message = formatHuanqiCompactMessage({
    ...cRes,
    compacted,
    wouldCommit,
    dryRun,
    skippedReason,
    fidelityBlockDetails,
    savedTokens: reportedSavedTokens,
  });

  if (compacted) {
    invalidateSessionBudgetCache(loop, sessionId);
    log(`[harness/compact] 手动换气压缩 ${sessionId.slice(0, 20)}：压缩 ${cRes.compactedFrames} 帧，节省约 ${reportedSavedTokens} tokens`);
  }

  sendJson(res, 200, {
    ...cRes,
    ok: Boolean(cRes && cRes.ok),
    mode: detected.kind,
    sessionId,
    compacted,
    wouldCommit,
    skipped,
    skippedReason,
    fidelityBlockDetails,
    savedTokens: reportedSavedTokens,
    message,
  });
  return true;
}

export { compactNativeSession, FRAME };
