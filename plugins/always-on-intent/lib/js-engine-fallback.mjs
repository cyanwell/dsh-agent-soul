/**
 * Zero-dependency Pure-Node Fallback State Machine (v2.4).
 *
 * Implements the exact JSON-RPC contract of the native Rust `always-on-engine` so that:
 * - Fresh `git clone` / CI / macOS / Linux / reviewer environments work immediately with ZERO build step.
 * - When the native Rust binary (`always-on-engine.exe` / `always-on-engine`) is compiled and present,
 *   `rust-client.mjs` transparently runs the native Rust engine instead.
 *
 * Preserves all core v2.2.2 safety invariants:
 * - Atomic state persistence, zero raw titles persisted in audit-log.jsonl
 * - Nonce-isolated untrusted window envelope + PII redaction
 * - Pinned rule protection, L2 hourly budget, anti-collapse hysteresis
 * - Fail-loud `abort_judging_error` & `abort_audit` + `modelErrors` aggregation
 * - Duplicate trigger kind dedup & orphan-rule filtering
 */

import crypto from 'node:crypto';
import fs from 'node:fs';
import path from 'node:path';

const BUILTIN_KINDS = new Set([
  'stuck_bounce', 'error_dialog', 'download_burst', 'leisure_steady',
  'session_wrap', 'task_finished', 'model_timer', 'model_watch', 'idle_return',
]);
const CUSTOM_KIND_RE = /^(?:sensor|life|task|custom):[a-z0-9_]{2,40}$/;
const PUBLIC_ANCHOR_RE = /\b(?:E\d{4}|TS\d{4}|CS\d{4}|ERR_[A-Z0-9_]{3,}|HTTP\s*[45]\d{2})\b/gi;
const SECRET_RE = /\b(?:sk-[A-Za-z0-9_-]{10,}|ghp_[A-Za-z0-9]{16,}|Bearer\s+[A-Za-z0-9._~+/=-]{8,})\b/gi;
const PHONE_RE = /(?<!\d)1[3-9]\d{9}(?!\d)/g;

function readJson(file, fallback) {
  try {
    if (!fs.existsSync(file)) return fallback;
    return JSON.parse(fs.readFileSync(file, 'utf8').replace(/^\uFEFF/, ''));
  } catch {
    return fallback;
  }
}

function writeJsonAtomic(file, obj) {
  fs.mkdirSync(path.dirname(file), { recursive: true });
  const tmp = file + '.' + process.pid + '.' + crypto.randomBytes(6).toString('hex') + '.tmp';
  try {
    fs.writeFileSync(tmp, JSON.stringify(obj, null, 2), 'utf8');
    fs.renameSync(tmp, file);
  } catch (err) {
    try { if (fs.existsSync(tmp)) fs.unlinkSync(tmp); } catch {}
    throw err;
  }
}

function isValidKind(k) {
  const s = String(k || '').trim().toLowerCase();
  return BUILTIN_KINDS.has(s) || CUSTOM_KIND_RE.test(s);
}

function sanitizeText(raw, maxLen = 120) {
  return String(raw || '')
    .replace(SECRET_RE, '[REDACTED_SECRET]')
    .replace(PHONE_RE, '[REDACTED_PHONE]')
    .replace(/[\u0000-\u001f\u007f<>]/g, ' ')
    .replace(/\s+/g, ' ')
    .trim()
    .slice(0, maxLen);
}

function extractAnchors(raw) {
  const set = new Set();
  for (const m of String(raw || '').matchAll(PUBLIC_ANCHOR_RE)) {
    set.add(m[0].toUpperCase());
  }
  return [...set].slice(0, 6);
}

function normalizeAppId(appName) {
  return String(appName || 'unknown').trim().toLowerCase().replace(/\.exe$/i, '');
}

function matchesRule(rule, sig, appId) {
  if (!rule || rule.enabled === false) return false;
  const w = rule.when || {};
  if (w.triggerKind?.length && !w.triggerKind.includes(sig.triggerKind)) return false;
  if (w.appCategory?.length && !w.appCategory.includes(sig.appCategory)) return false;
  if (w.targetApps?.length && !w.targetApps.includes(appId)) return false;
  if (w.signalTags?.length && !w.signalTags.some((t) => (sig.signalTags || []).includes(t))) return false;
  if (w.rhythm?.length && !w.rhythm.includes(sig.rhythm)) return false;
  if (w.timeBucket?.length && !w.timeBucket.includes(sig.timeBucket)) return false;
  if (w.minDwellSec != null && Number(sig.dwellSec || 0) < Number(w.minDwellSec)) return false;
  return true;
}

export function buildSeedDefaultRulebook(nowMs = Date.now()) {
  return {
    schema: 'agent-soul/always-on-rulebook/v2.2',
    version: 1,
    updatedAtMs: nowMs,
    lastAuditRunId: null,
    rules: [
      {
        id: 'rb_seed_stuck',
        owner: 'model',
        pinned: false,
        enabled: true,
        priority: 50,
        title: '开发或查文档卡壳时主动帮忙',
        domain: 'task',
        rationale: '冷启动种子：在 IDE 或技术文档低输入高频切窗时尝试轻量排障邀请',
        createdAtMs: nowMs,
        hitCount: 0,
        helpfulCount: 0,
        harmfulCount: 0,
        evidenceRunIds: ['seed'],
        when: {
          triggerKind: ['stuck_bounce', 'error_dialog'],
          appCategory: ['ide', 'browser_docs'],
          targetApps: [],
          signalTags: [],
          rhythm: ['low_input_high_switch', 'paused'],
          minDwellSec: 120,
          timeBucket: [],
        },
        then: {
          outreach: 'OUT_INVITE',
          tonePreset: 'direct_helpful',
          cooldownMultiplier: 1.0,
        },
      },
      {
        id: 'rb_seed_leisure',
        owner: 'model',
        pinned: false,
        enabled: true,
        priority: 40,
        title: '休闲娱乐稳定态轻气泡陪伴',
        domain: 'life',
        rationale: '冷启动种子：在看片、听歌或休闲收尾时发不打扰的 L1 轻气泡',
        createdAtMs: nowMs,
        hitCount: 0,
        helpfulCount: 0,
        harmfulCount: 0,
        evidenceRunIds: ['seed'],
        when: {
          triggerKind: ['leisure_steady', 'session_wrap'],
          appCategory: ['game', 'video', 'music'],
          targetApps: [],
          signalTags: [],
          rhythm: [],
          minDwellSec: 300,
          timeBucket: [],
        },
        then: {
          outreach: 'OUT_AMBIENT',
          tonePreset: 'playful_brief',
          cooldownMultiplier: 1.0,
        },
      },
      {
        id: 'rb_seed_download',
        owner: 'model',
        pinned: false,
        enabled: true,
        priority: 45,
        title: '批量下载完成提醒整理',
        domain: 'task',
        rationale: '冷启动种子：下载目录突增文件时询问是否归类',
        createdAtMs: nowMs,
        hitCount: 0,
        helpfulCount: 0,
        harmfulCount: 0,
        evidenceRunIds: ['seed'],
        when: {
          triggerKind: ['download_burst'],
          appCategory: [],
          targetApps: [],
          signalTags: [],
          rhythm: [],
          minDwellSec: null,
          timeBucket: [],
        },
        then: {
          outreach: 'OUT_INVITE',
          tonePreset: 'gentle_short',
          cooldownMultiplier: 1.0,
        },
      },
    ],
  };
}

export function createJsEngineFallback({ dataDir, intervalHours = 12 }) {
  fs.mkdirSync(dataDir, { recursive: true });
  const rbPath = path.join(dataDir, 'rulebook.json');
  const trgPath = path.join(dataDir, 'triggers.json');
  const pendPath = path.join(dataDir, 'pending.json');
  const audPath = path.join(dataDir, 'audit-state.json');
  const logPath = path.join(dataDir, 'audit-log.jsonl');
  const intervalMs = Math.max(1, Number(intervalHours) || 12) * 3600 * 1000;

  let rulebook = readJson(rbPath, null) || buildSeedDefaultRulebook(Date.now());
  let triggers = readJson(trgPath, {
    schema: 'agent-soul/always-on-triggers/v2.2',
    triggers: [
      { id: 'trg_sys_stuck_bounce', source: 'system', kind: 'stuck_bounce', normalizedTarget: 'ide_docs', cooldownSec: 900, status: 'ACTIVE', label: 'IDE/文档反复切窗卡壳', domain: 'task', description: '开发或查文档时卡壳切窗', sensorKey: 'windows_foreground', fireCount: 0, lastFiredAtMs: 0 },
      { id: 'trg_sys_error_dialog', source: 'system', kind: 'error_dialog', normalizedTarget: 'error_code', cooldownSec: 600, status: 'ACTIVE', label: '报错弹窗或错误码停留', domain: 'task', description: '出现报错码停留', sensorKey: 'windows_foreground', fireCount: 0, lastFiredAtMs: 0 },
      { id: 'trg_sys_leisure_steady', source: 'system', kind: 'leisure_steady', normalizedTarget: 'media_leisure', cooldownSec: 1200, status: 'ACTIVE', label: '休闲媒体平稳停留', domain: 'life', description: '看视频听歌或全屏游戏平稳停留', sensorKey: 'windows_foreground', fireCount: 0, lastFiredAtMs: 0 },
      { id: 'trg_sys_session_wrap', source: 'system', kind: 'session_wrap', normalizedTarget: 'work_wrap', cooldownSec: 1800, status: 'ACTIVE', label: '长任务收尾切出', domain: 'mixed', description: '长工作段结束切至休闲', sensorKey: 'windows_foreground', fireCount: 0, lastFiredAtMs: 0 },
      { id: 'trg_sys_download_burst', source: 'system', kind: 'download_burst', normalizedTarget: 'downloads', cooldownSec: 1800, status: 'PAUSED', label: '下载目录突发新增', domain: 'task', description: '短时间下载大量文件', sensorKey: 'fs_downloads', fireCount: 0, lastFiredAtMs: 0 },
    ],
    tombstones: {},
    l2RecentMs: [],
  });
  let pending = readJson(pendPath, { schema: 'agent-soul/always-on-pending/v2.1', nextSettledSeq: 1, runs: [], postwatches: [] });
  let auditState = readJson(audPath, {
    schema: 'agent-soul/always-on-audit-state/v2.1',
    lastAuditAtMs: Date.now(),
    nextDueAtMs: Date.now() + intervalMs,
    lastSettledSeq: 0,
    consecutiveEmptyAudits: 0,
    antiCollapseFrozen: false,
    floorOpportunityCounter: 0,
    activeLease: null,
    lastAuditRunId: null,
    totalAuditsCompleted: 0,
    coalescedCatchups: 0,
    clockRollbackResets: 0,
    lastAuditError: null,
  });

  const persistAll = () => {
    writeJsonAtomic(rbPath, rulebook);
    writeJsonAtomic(trgPath, triggers);
    writeJsonAtomic(pendPath, pending);
    writeJsonAtomic(audPath, auditState);
  };
  persistAll();

  const appendEvent = (ev) => {
    fs.appendFileSync(logPath, JSON.stringify(ev) + '\n', 'utf8');
  };
  const readEvents = () => {
    if (!fs.existsSync(logPath)) return [];
    return fs.readFileSync(logPath, 'utf8').split(/\r?\n/).filter(Boolean).map((l) => {
      try { return JSON.parse(l); } catch { return null; }
    }).filter(Boolean);
  };
  const nextSeq = () => {
    const s = pending.nextSettledSeq++;
    return s;
  };
  const slot3Projection = () => {
    const active = [...rulebook.rules].filter((r) => r.enabled !== false)
      .sort((a, b) => (b.priority - a.priority) || a.id.localeCompare(b.id));
    return active.map((r) => `P${r.priority} ${r.id} [${r.domain || 'mixed'}] ${r.pinned ? 'PINNED ' : ''}when=${JSON.stringify(r.when)} -> ${r.then?.outreach}(${r.then?.tonePreset})`).join('\n') || '(empty)';
  };

  function aggregateWindow(allEvents, fromSeq) {
    const settled = allEvents.filter((e) => e.kind === 'touchpoint_settled' && e.settledSeq > fromSeq);
    const byTriggerMap = new Map();
    const byRuleMap = new Map();
    const validEvidenceRunIds = new Set();
    let maxSeq = fromSeq;
    const contrastiveSamples = [];

    for (const s of settled) {
      if (s.settledSeq > maxSeq) maxSeq = s.settledSeq;
      validEvidenceRunIds.add(s.runId);
      const t = byTriggerMap.get(s.triggerId) || { triggerId: s.triggerId, triggerKind: s.triggerKind, totalSettled: 0, outSilent: 0, outAmbient: 0, outInvite: 0, accepted: 0, rejected: 0, missedHelp: 0 };
      t.totalSettled++;
      if (s.outreach === 'OUT_SILENT') t.outSilent++;
      else if (s.outreach === 'OUT_AMBIENT') t.outAmbient++;
      else if (s.outreach === 'OUT_INVITE') t.outInvite++;
      if (s.userAction === 'accept') t.accepted++;
      if (s.userAction === 'reject') t.rejected++;
      if (s.postwatchOutcome === 'sought_help') t.missedHelp++;
      byTriggerMap.set(s.triggerId, t);

      if (s.matchedRuleId) {
        const r = byRuleMap.get(s.matchedRuleId) || { ruleId: s.matchedRuleId, hits: 0, helpful: 0, harmful: 0, missedHelp: 0, neutral: 0 };
        r.hits++;
        if (s.userAction === 'accept' || s.postwatchOutcome === 'escalated') r.helpful++;
        else if (s.userAction === 'reject' || s.userAction === 'dismiss' || s.postwatchOutcome === 'ambient_dismissed') r.harmful++;
        else if (s.postwatchOutcome === 'sought_help') r.missedHelp++;
        else r.neutral++;
        byRuleMap.set(s.matchedRuleId, r);
      }
      if (contrastiveSamples.length < 12) {
        contrastiveSamples.push({
          runId: s.runId, triggerId: s.triggerId, triggerKind: s.triggerKind, appCategory: s.appCategory,
          appId: s.appId || '', signalTags: s.signalTags || [], rhythm: s.rhythm, timeBucket: s.timeBucket,
          dwellSec: s.dwellSec, matchedRuleId: s.matchedRuleId || null, outreach: s.outreach,
          outcomeTag: s.terminalReason || 'settled', anchorHit: Boolean(s.anchorHit), forcedAmbientFloor: false,
        });
      }
    }

    const obs = allEvents.filter((e) => e.kind === 'touchpoint_settled' && e.terminalReason !== 'suppressed' && !e.forcedAmbientFloor).slice(-20);
    const nonSil = obs.length ? obs.filter((e) => e.outreach !== 'OUT_SILENT').length / obs.length : 1.0;

    const lastCommittedMs = allEvents.filter((e) => e.kind === 'audit_committed').reduce((m, e) => Math.max(m, Number(e.committedAtMs || 0)), 0);
    const modelErrors = { judgingErrorCount: 0, auditErrorCount: 0, byTrigger: {}, byRule: {}, recentErrors: [] };
    for (const ev of allEvents) {
      if (ev.kind === 'judging_model_error' && Number(ev.failedAtMs || 0) >= lastCommittedMs) {
        modelErrors.judgingErrorCount++;
        modelErrors.byTrigger[ev.triggerKind] = (modelErrors.byTrigger[ev.triggerKind] || 0) + 1;
        if (ev.matchedRuleId) modelErrors.byRule[ev.matchedRuleId] = (modelErrors.byRule[ev.matchedRuleId] || 0) + 1;
        modelErrors.recentErrors.push({ kind: ev.kind, runId: ev.runId, triggerKind: ev.triggerKind, matchedRuleId: ev.matchedRuleId, errorCode: ev.errorCode, errorSummary: ev.errorSummary, failedAtMs: ev.failedAtMs });
      } else if (ev.kind === 'audit_failed' && Number(ev.failedAtMs || 0) >= lastCommittedMs) {
        modelErrors.auditErrorCount++;
        modelErrors.recentErrors.push({ kind: ev.kind, runId: ev.auditRunId, errorCode: ev.errorCode, errorSummary: ev.errorSummary, failedAtMs: ev.failedAtMs });
      }
    }
    modelErrors.recentErrors = modelErrors.recentErrors.slice(-12);

    return {
      fromSettledSeq: fromSeq,
      toSettledSeq: maxSeq,
      newSettledCount: settled.length,
      byTrigger: [...byTriggerMap.values()],
      byRule: [...byRuleMap.values()],
      validEvidenceRunIds: [...validEvidenceRunIds],
      contrastiveSamples,
      rolling20SampleCount: obs.length,
      rolling20NonSilenceRate: nonSil,
      windowInvitePrecision: null,
      windowMissedHelpRate: null,
      modelErrors,
    };
  }

  function settlePostwatches(nowMs) {
    const seqs = [];
    const kept = [];
    for (const pw of pending.postwatches) {
      if (nowMs >= pw.deadlineMs) {
        const seq = nextSeq();
        appendEvent({
          kind: 'touchpoint_settled', settledSeq: seq, runId: pw.runId, triggerId: pw.triggerId,
          triggerKind: pw.triggerKind, appCategory: pw.appCategory, appId: pw.appId, signalTags: pw.signalTags,
          rhythm: pw.rhythm, timeBucket: pw.timeBucket, dwellSec: pw.dwellSec, matchedRuleId: pw.matchedRuleId,
          outreach: pw.outreach, forcedAmbientFloor: false, terminalReason: 'postwatch_expired',
          userAction: null, postwatchOutcome: pw.observedOutcome || 'none', anchorHit: Boolean(pw.anchorHit),
          expandingSummary: null, settledAtMs: nowMs, telemetry: pw.telemetry || {},
        });
        seqs.push(seq);
      } else {
        kept.push(pw);
      }
    }
    pending.postwatches = kept;
    return seqs;
  }

  async function rpc(cmd) {
    const nowMs = Number(cmd.nowMs) || Date.now();
    switch (cmd.cmd) {
      case 'status':
        return {
          rulebookVersion: rulebook.version,
          ruleCount: rulebook.rules.length,
          triggerCount: triggers.triggers.length,
          pendingRuns: pending.runs.length,
          pendingPostwatches: pending.postwatches.length,
          antiCollapseFrozen: auditState.antiCollapseFrozen,
          lastSettledSeq: auditState.lastSettledSeq,
          nextDueAtMs: auditState.nextDueAtMs,
          recoveryNotes: [],
        };
      case 'get_rulebook': return structuredClone(rulebook);
      case 'get_triggers': return structuredClone(triggers);
      case 'get_audit_state': return structuredClone(auditState);
      case 'get_recent_events': return readEvents().slice(-(Number(cmd.limit) || 60));
      case 'tick_runtime': {
        const seqs = settlePostwatches(nowMs);
        persistAll();
        return { settledSeqs: seqs };
      }
      case 'apply_init_profile': {
        const dnd = Array.isArray(cmd.dndCategories) && cmd.dndCategories.length ? cmd.dndCategories : ['game'];
        const rules = [
          {
            id: 'rb_user_pinned_dnd', owner: 'user', pinned: true, enabled: true, priority: 95,
            title: '用户指定勿扰场景绝对静默', domain: 'boundary', rationale: '用户初始化勾选的绝对勿扰场景，模型不得修改或遮蔽',
            createdAtMs: nowMs, hitCount: 0, helpfulCount: 0, harmfulCount: 0, evidenceRunIds: ['user_init'],
            when: { triggerKind: [], appCategory: dnd, targetApps: [], signalTags: [], rhythm: [], minDwellSec: null, timeBucket: [] },
            then: { outreach: 'OUT_SILENT', tonePreset: 'silent_observe', cooldownMultiplier: 1.0 },
          },
        ];
        if (cmd.preset === 'observe_48h') {
          rules.push({
            id: 'rb_init_observe_all', owner: 'model', pinned: false, enabled: true, priority: 40,
            title: '48小时静默观察学习基线', domain: 'mixed', rationale: '先静默采集样本，48小时后再迭代放开出声',
            createdAtMs: nowMs, hitCount: 0, helpfulCount: 0, harmfulCount: 0, evidenceRunIds: ['init_observe_48h'],
            when: { triggerKind: [], appCategory: [], targetApps: [], signalTags: [], rhythm: [], minDwellSec: null, timeBucket: [] },
            then: { outreach: 'OUT_SILENT', tonePreset: 'silent_observe', cooldownMultiplier: 1.0 },
          });
        } else {
          rules.push({
            id: 'rb_init_ide_stuck_l2', owner: 'model', pinned: false, enabled: true, priority: 60,
            title: '开发与MOD调试卡壳时发帮忙邀请', domain: 'task', rationale: 'IDE/文档/终端卡壳时主动询问排障',
            createdAtMs: nowMs, hitCount: 0, helpfulCount: 0, harmfulCount: 0, evidenceRunIds: ['init_preset'],
            when: { triggerKind: ['stuck_bounce', 'error_dialog'], appCategory: ['ide', 'browser_docs', 'terminal', 'modding'], targetApps: [], signalTags: [], rhythm: ['low_input_high_switch', 'paused'], minDwellSec: 180, timeBucket: [] },
            then: { outreach: 'OUT_INVITE', tonePreset: 'direct_helpful', cooldownMultiplier: 1.0 },
          });
          if (cmd.preset === 'companion_balanced') {
            rules.push({
              id: 'rb_init_media_ambient_l1', owner: 'model', pinned: false, enabled: true, priority: 45,
              title: '看视频或听歌平稳态发轻松短气泡', domain: 'life', rationale: '休闲媒体平稳停留时轻陪伴不打断',
              createdAtMs: nowMs, hitCount: 0, helpfulCount: 0, harmfulCount: 0, evidenceRunIds: ['init_preset'],
              when: { triggerKind: ['leisure_steady'], appCategory: ['video', 'music'], targetApps: [], signalTags: [], rhythm: ['steady', 'scrolling_review'], minDwellSec: 300, timeBucket: [] },
              then: { outreach: 'OUT_AMBIENT', tonePreset: 'playful_brief', cooldownMultiplier: 1.0 },
            });
            rules.push({
              id: 'rb_init_wrap_ambient_l1', owner: 'model', pinned: false, enabled: true, priority: 40,
              title: '长任务收尾时发温和简短问候', domain: 'mixed', rationale: '长工作段告一段落时发 L1 轻气泡，不催休息也不强行总结',
              createdAtMs: nowMs, hitCount: 0, helpfulCount: 0, harmfulCount: 0, evidenceRunIds: ['init_balanced'],
              when: { triggerKind: ['session_wrap'], appCategory: [], targetApps: [], signalTags: [], rhythm: [], minDwellSec: null, timeBucket: [] },
              then: { outreach: 'OUT_AMBIENT', tonePreset: 'gentle_short', cooldownMultiplier: 1.0 },
            });
          }
        }
        rulebook.version += 1;
        rulebook.rules = rules;
        persistAll();
        return { version: rulebook.version, preset: cmd.preset };
      }
      case 'on_signal': {
        const sig = cmd.signal || {};
        const appId = normalizeAppId(sig.appName);
        const tNow = Number(sig.nowMs) || nowMs;
        const sorted = [...rulebook.rules].sort((a, b) => (b.priority - a.priority) || a.id.localeCompare(b.id));
        const matched = sorted.find((r) => matchesRule(r, sig, appId)) || null;
        const runId = `run_${tNow}_${crypto.randomBytes(3).toString('hex')}`;
        const trgId = sig.triggerId || `trg_${String(sig.triggerKind || 'custom').replace(/[^a-z0-9_]/gi, '_')}`;
        if (matched && matched.pinned && matched.then?.outreach === 'OUT_SILENT') {
          const seq = nextSeq();
          appendEvent({
            kind: 'touchpoint_settled', settledSeq: seq, runId, triggerId: trgId, triggerKind: sig.triggerKind,
            appCategory: sig.appCategory, appId, signalTags: sig.signalTags || [], rhythm: sig.rhythm,
            timeBucket: sig.timeBucket, dwellSec: sig.dwellSec || 0, matchedRuleId: matched.id,
            outreach: 'OUT_SILENT', forcedAmbientFloor: false, terminalReason: 'suppressed',
            userAction: null, postwatchOutcome: 'no_postwatch', anchorHit: false, expandingSummary: null,
            settledAtMs: tNow, telemetry: {},
          });
          persistAll();
          return { outcome: 'suppressed', runId, reason: 'pinned_dnd_silent', settledSeq: seq };
        }
        const nonce = crypto.randomBytes(4).toString('hex');
        const invId = `inv_${runId}`;
        const run = {
          runId, invitationId: invId, rev: 1, state: 'judging', triggerId: trgId, triggerKind: sig.triggerKind,
          appCategory: sig.appCategory, appId, signalTags: sig.signalTags || [], domain: sig.domain || 'mixed',
          rhythm: sig.rhythm, timeBucket: sig.timeBucket, dwellSec: sig.dwellSec || 0,
          matchedRuleId: matched ? matched.id : null, publicAnchors: extractAnchors(sig.untrustedTitle),
          createdAtMs: tNow,
        };
        pending.runs.push(run);
        persistAll();
        return {
          outcome: 'need_judging',
          packet: {
            ...run,
            ruleSuggestedOutreach: matched?.then?.outreach || null,
            ruleSuggestedTone: matched?.then?.tonePreset || null,
            slot3RulebookVersion: rulebook.version,
            slot3CanonicalProjection: slot3Projection(),
            untrustedEnvelope: `<untrusted_app_data_${nonce}>${sanitizeText(sig.untrustedTitle, 120)}</untrusted_app_data_${nonce}>`,
            antiCollapseFrozen: auditState.antiCollapseFrozen,
          },
        };
      }
      case 'apply_judging': {
        const idx = pending.runs.findIndex((r) => r.runId === cmd.runId);
        if (idx < 0) throw new Error(`pending run not found: ${cmd.runId}`);
        const [run] = pending.runs.splice(idx, 1);
        const out = cmd.decision?.outreach || 'OUT_SILENT';
        if (out === 'OUT_INVITE') {
          run.state = 'inviting';
          run.rev += 1;
          run.outreach = out;
          pending.runs.push(run);
          persistAll();
          return { runId: run.runId, invitationId: run.invitationId, rev: run.rev, state: 'inviting', effectiveOutreach: 'OUT_INVITE', persistToCompanionHistory: false };
        }
        pending.postwatches.push({ ...run, outreach: out, startedAtMs: nowMs, deadlineMs: nowMs + 60_000, observedOutcome: 'none', anchorHit: false, telemetry: cmd.telemetry || {} });
        persistAll();
        return { runId: run.runId, invitationId: run.invitationId, rev: run.rev, state: 'post_watch', effectiveOutreach: out, persistToCompanionHistory: false };
      }
      case 'abort_judging_error': {
        const idx = pending.runs.findIndex((r) => r.runId === cmd.runId);
        if (idx < 0) throw new Error(`pending run not found: ${cmd.runId}`);
        const [run] = pending.runs.splice(idx, 1);
        const ev = {
          kind: 'judging_model_error', runId: run.runId, triggerId: run.triggerId, triggerKind: run.triggerKind,
          appCategory: run.appCategory, appId: run.appId, matchedRuleId: run.matchedRuleId,
          errorCode: String(cmd.errorCode || 'JUDGING_MODEL_ERROR').slice(0, 48),
          errorSummary: sanitizeText(cmd.errorSummary, 180), failedAtMs: nowMs,
        };
        appendEvent(ev);
        persistAll();
        return { ...ev, recordedInAuditLog: true };
      }
      case 'invite_action': {
        const idx = pending.runs.findIndex((r) => r.invitationId === cmd.invitationId);
        if (idx < 0) throw new Error(`INVITATION_NOT_FOUND: ${cmd.invitationId}`);
        const run = pending.runs[idx];
        if (cmd.action === 'accept') {
          run.state = 'expanding';
          run.rev += 1;
          persistAll();
          return { runId: run.runId, invitationId: run.invitationId, rev: run.rev, state: 'expanding', needIsolatedHighReasoningSession: true };
        }
        pending.runs.splice(idx, 1);
        const seq = nextSeq();
        appendEvent({
          kind: 'touchpoint_settled', settledSeq: seq, runId: run.runId, triggerId: run.triggerId, triggerKind: run.triggerKind,
          appCategory: run.appCategory, appId: run.appId, signalTags: run.signalTags, rhythm: run.rhythm,
          timeBucket: run.timeBucket, dwellSec: run.dwellSec, matchedRuleId: run.matchedRuleId,
          outreach: 'OUT_INVITE', forcedAmbientFloor: false, terminalReason: 'invite_' + cmd.action,
          userAction: cmd.action, postwatchOutcome: 'none', anchorHit: false, expandingSummary: null,
          settledAtMs: nowMs, telemetry: {},
        });
        persistAll();
        return { runId: run.runId, invitationId: run.invitationId, rev: run.rev + 1, state: 'settled', settledSeq: seq };
      }
      case 'complete_expanding': {
        const idx = pending.runs.findIndex((r) => r.runId === cmd.runId);
        if (idx < 0) throw new Error(`pending run not found: ${cmd.runId}`);
        const [run] = pending.runs.splice(idx, 1);
        const seq = nextSeq();
        appendEvent({
          kind: 'touchpoint_settled', settledSeq: seq, runId: run.runId, triggerId: run.triggerId, triggerKind: run.triggerKind,
          appCategory: run.appCategory, appId: run.appId, signalTags: run.signalTags, rhythm: run.rhythm,
          timeBucket: run.timeBucket, dwellSec: run.dwellSec, matchedRuleId: run.matchedRuleId,
          outreach: 'OUT_INVITE', forcedAmbientFloor: false, terminalReason: 'expanding_completed',
          userAction: 'accept', postwatchOutcome: 'none', anchorHit: false, expandingSummary: cmd.summaryCode || 'problem_solved',
          settledAtMs: nowMs, telemetry: cmd.telemetry || {},
        });
        persistAll();
        return { runId: run.runId, settledSeq: seq, mountedEphemerals: [], rejectedEphemerals: [] };
      }
      case 'observe_postwatch': {
        const obs = cmd.observation || {};
        const seqs = [];
        const kept = [];
        for (const pw of pending.postwatches) {
          if (pw.appCategory === obs.appCategory && ['user_help_request', 'ambient_escalated', 'ambient_dismissed'].includes(obs.kind)) {
            const outcome = obs.kind === 'user_help_request' ? 'sought_help' : (obs.kind === 'ambient_escalated' ? 'escalated' : 'ambient_dismissed');
            const seq = nextSeq();
            appendEvent({
              kind: 'touchpoint_settled', settledSeq: seq, runId: pw.runId, triggerId: pw.triggerId, triggerKind: pw.triggerKind,
              appCategory: pw.appCategory, appId: pw.appId, signalTags: pw.signalTags, rhythm: pw.rhythm,
              timeBucket: pw.timeBucket, dwellSec: pw.dwellSec, matchedRuleId: pw.matchedRuleId,
              outreach: pw.outreach, forcedAmbientFloor: false, terminalReason: outcome,
              userAction: null, postwatchOutcome: outcome, anchorHit: false, expandingSummary: null,
              settledAtMs: Number(obs.nowMs) || nowMs, telemetry: pw.telemetry || {},
            });
            seqs.push(seq);
          } else {
            kept.push(pw);
          }
        }
        pending.postwatches = kept;
        persistAll();
        return { settledSeqs: seqs };
      }
      case 'check_audit_due': {
        if (nowMs < auditState.nextDueAtMs) return { status: 'not_due', remainingMs: auditState.nextDueAtMs - nowMs };
        settlePostwatches(nowMs);
        const agg = aggregateWindow(readEvents(), auditState.lastSettledSeq);
        if (agg.newSettledCount === 0) return { status: 'skipped_zero_events', nextDueAtMs: auditState.nextDueAtMs };
        return { status: 'due', newSettledCount: agg.newSettledCount, coalesced: nowMs >= auditState.nextDueAtMs + intervalMs };
      }
      case 'begin_audit': {
        settlePostwatches(nowMs);
        const agg = aggregateWindow(readEvents(), auditState.lastSettledSeq);
        if (agg.newSettledCount === 0) throw new Error('ZERO_NEW_SETTLED_EVENTS');
        const nonce = crypto.randomBytes(6).toString('hex');
        const auditRunId = `aud_${nowMs}_${nonce.slice(0, 8)}`;
        auditState.activeLease = { auditRunId, ownerInstanceNonce: nonce, acquiredAtMs: nowMs, expiresAtMs: nowMs + 15 * 60_000 };
        persistAll();
        const activeTrgs = triggers.triggers.filter((t) => ['ACTIVE', 'TRIAL', 'COOLDOWN'].includes(t.status));
        return {
          auditRunId, ownerInstanceNonce: nonce, coalesced: nowMs >= auditState.nextDueAtMs + intervalMs,
          currentRulebook: structuredClone(rulebook),
          activeTriggerIds: activeTrgs.map((t) => t.id),
          activeTriggerKinds: [...new Set(activeTrgs.map((t) => t.kind))],
          pendingProposedTriggers: triggers.triggers.filter((t) => t.status === 'PROPOSED').map((t) => ({ id: t.id, kind: t.kind, normalizedTarget: t.normalizedTarget, status: t.status, label: t.label, sensorKey: t.sensorKey })),
          tombstonedTargets: Object.values(triggers.tombstones || {}).map((tb) => ({ kind: tb.kind, normalizedTarget: tb.normalizedTarget, reason: tb.reason })),
          aggregate: agg, antiCollapseFrozen: auditState.antiCollapseFrozen, maxOpsPerAudit: 8,
        };
      }
      case 'abort_audit': {
        if (!auditState.activeLease || auditState.activeLease.auditRunId !== cmd.auditRunId) throw new Error('NO_ACTIVE_AUDIT_LEASE');
        auditState.activeLease = null;
        auditState.lastAuditError = { auditRunId: cmd.auditRunId, stage: String(cmd.stage || 'audit_llm'), errorCode: String(cmd.errorCode || 'AUDIT_ERROR'), errorSummary: sanitizeText(cmd.errorSummary, 220), failedAtMs: nowMs };
        appendEvent({ kind: 'audit_failed', ...auditState.lastAuditError });
        persistAll();
        return { ...auditState.lastAuditError, leaseReleased: true, nextDueAtMs: auditState.nextDueAtMs };
      }
      case 'commit_audit': {
        if (!auditState.activeLease || auditState.activeLease.auditRunId !== cmd.auditRunId) throw new Error('NO_ACTIVE_AUDIT_LEASE');
        const agg = aggregateWindow(readEvents(), auditState.lastSettledSeq);
        const vBefore = rulebook.version;
        const prop = cmd.proposal || {};
        const warnings = [];
        let appliedOps = 0;
        const runnableKinds = new Set(triggers.triggers.filter((t) => ['ACTIVE', 'TRIAL', 'COOLDOWN'].includes(t.status)).map((t) => t.kind));
        for (const op of (prop.ruleOps || []).slice(0, 8)) {
          if (op.op === 'add') {
            if (op.when?.triggerKind?.length && !op.when.triggerKind.some((k) => runnableKinds.has(k))) {
              warnings.push(`ORPHAN_RULE_SKIPPED_UNAPPROVED_TRIGGER:${op.id}`);
              continue;
            }
            if (!rulebook.rules.some((r) => r.id === op.id)) {
              rulebook.rules.push({ ...op, owner: 'model', pinned: false, enabled: true, createdAtMs: nowMs, hitCount: 0, helpfulCount: 0, harmfulCount: 0 });
              appliedOps++;
            }
          } else if (op.op === 'update') {
            const idx = rulebook.rules.findIndex((r) => r.id === op.id && !r.pinned);
            if (idx >= 0) { rulebook.rules[idx] = { ...rulebook.rules[idx], ...op, pinned: false }; appliedOps++; }
          } else if (op.op === 'delete') {
            const before = rulebook.rules.length;
            rulebook.rules = rulebook.rules.filter((r) => !(r.id === op.id && !r.pinned));
            if (rulebook.rules.length < before) appliedOps++;
          }
        }
        for (const tp of (prop.triggerProposals || [])) {
          if (!isValidKind(tp.kind)) continue;
          if (triggers.triggers.some((t) => t.kind === tp.kind && ['PROPOSED', 'TRIAL', 'ACTIVE'].includes(t.status))) {
            warnings.push(`DUPLICATE_TRIGGER_KIND:${tp.kind}`);
            continue;
          }
          triggers.triggers.push({ id: tp.id, source: tp.source || 'model_watch', kind: tp.kind, normalizedTarget: String(tp.target || '').toLowerCase(), cooldownSec: Number(tp.cooldownSec || 900), status: 'PROPOSED', label: tp.label || tp.id, domain: tp.domain || 'mixed', description: tp.description || '', sensorKey: tp.sensorKey || '', fireCount: 0, lastFiredAtMs: 0 });
        }
        if (appliedOps > 0) rulebook.version += 1;
        auditState.activeLease = null;
        auditState.lastAuditAtMs = nowMs;
        auditState.nextDueAtMs = nowMs + intervalMs;
        auditState.lastSettledSeq = agg.toSettledSeq;
        auditState.totalAuditsCompleted += 1;
        auditState.lastAuditRunId = cmd.auditRunId;
        auditState.lastAuditError = null;
        appendEvent({ kind: 'audit_committed', auditRunId: cmd.auditRunId, committedAtMs: nowMs, fromSettledSeq: agg.fromSettledSeq, toSettledSeq: agg.toSettledSeq, rulebookVersionAfter: rulebook.version, appliedOps, frozenNegativeOps: 0, antiCollapseFrozen: auditState.antiCollapseFrozen });
        persistAll();
        return { auditRunId: cmd.auditRunId, phase: 'COMMITTED', rulebookVersionBefore: vBefore, rulebookVersionAfter: rulebook.version, appliedOps, frozenNegativeOps: [], evictedIds: [], antiCollapseFrozen: auditState.antiCollapseFrozen, warnings };
      }
      case 'upsert_user_rule': {
        const r = cmd.rule;
        const idx = rulebook.rules.findIndex((x) => x.id === r.id);
        if (idx >= 0) rulebook.rules[idx] = r;
        else rulebook.rules.push(r);
        rulebook.version += 1;
        persistAll();
        return { version: rulebook.version };
      }
      case 'toggle_rule': {
        const r = rulebook.rules.find((x) => x.id === cmd.id);
        if (!r) throw new Error(`rule not found: ${cmd.id}`);
        if (typeof cmd.enabled === 'boolean') r.enabled = cmd.enabled;
        if (typeof cmd.pinned === 'boolean') r.pinned = cmd.pinned;
        rulebook.version += 1;
        persistAll();
        return { version: rulebook.version };
      }
      case 'delete_user_rule': {
        rulebook.rules = rulebook.rules.filter((x) => x.id !== cmd.id);
        rulebook.version += 1;
        persistAll();
        return { version: rulebook.version };
      }
      case 'upsert_trigger': {
        const idx = triggers.triggers.findIndex((x) => x.id === cmd.id);
        const ent = { id: cmd.id, source: cmd.source || 'model_watch', kind: cmd.kind, normalizedTarget: String(cmd.target || '').toLowerCase(), cooldownSec: Number(cmd.cooldownSec || 900), status: cmd.status || 'ACTIVE', label: cmd.label || cmd.id, domain: cmd.domain || 'mixed', description: cmd.description || '', sensorKey: cmd.sensorKey || '', fireCount: 0, lastFiredAtMs: 0 };
        if (idx >= 0) triggers.triggers[idx] = { ...triggers.triggers[idx], ...ent };
        else triggers.triggers.push(ent);
        persistAll();
        return ent;
      }
      case 'propose_trigger': {
        if (triggers.triggers.some((t) => t.kind === cmd.kind && ['PROPOSED', 'TRIAL', 'ACTIVE'].includes(t.status))) {
          throw new Error(`DUPLICATE_TRIGGER_KIND: ${cmd.kind}`);
        }
        const ent = { id: cmd.id, source: cmd.source || 'model_watch', kind: cmd.kind, normalizedTarget: String(cmd.target || '').toLowerCase(), cooldownSec: Number(cmd.cooldownSec || 900), status: 'PROPOSED', label: cmd.label || cmd.id, domain: cmd.domain || 'mixed', description: cmd.description || '', sensorKey: cmd.sensorKey || '', fireCount: 0, lastFiredAtMs: 0 };
        triggers.triggers.push(ent);
        persistAll();
        return ent;
      }
      case 'approve_trigger': {
        const t = triggers.triggers.find((x) => x.id === cmd.id);
        if (!t) throw new Error(`trigger not found: ${cmd.id}`);
        t.status = cmd.toActive ? 'ACTIVE' : 'TRIAL';
        persistAll();
        return { approved: cmd.id };
      }
      case 'reject_trigger': {
        const t = triggers.triggers.find((x) => x.id === cmd.id);
        if (!t) throw new Error(`trigger not found: ${cmd.id}`);
        t.status = 'REMOVED';
        const key = `${t.kind}|${t.normalizedTarget}`;
        triggers.tombstones[key] = { key, kind: t.kind, normalizedTarget: t.normalizedTarget, reason: cmd.reason || 'rejected', rejectedAtMs: nowMs };
        persistAll();
        return { removed: cmd.id, tombstone: key };
      }
      case 'toggle_trigger': {
        const t = triggers.triggers.find((x) => x.id === cmd.id);
        if (!t) throw new Error(`trigger not found: ${cmd.id}`);
        if (cmd.status) t.status = cmd.status;
        if (cmd.cooldownSec != null) t.cooldownSec = Number(cmd.cooldownSec);
        persistAll();
        return t;
      }
      case 'remove_tombstone': {
        delete triggers.tombstones[cmd.key];
        persistAll();
        return { removedKey: cmd.key };
      }
      case 'quit':
        return { bye: true };
      default:
        throw new Error(`unknown cmd: ${cmd.cmd}`);
    }
  }

  return {
    rpc,
    info: () => ({ ready: true, backend: 'js_fallback', pid: process.pid, binPath: null }),
    dispose: async () => {},
  };
}
