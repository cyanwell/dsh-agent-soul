// 真引擎：把 @agentsoul/soulcore（UniFFI 生成的 ArkTS 绑定，FFI 16）转成界面用的 EngineApi。
// ArkTS 只有一个 JS 线程，Rust 不能在别的线程上同步调 JS，所以照 UI-CONTRACT §1.16：
// - 加密器用 Rust 实现的 memoryKeyCipher(数据密钥)，数据密钥由 KeyVault 用 HUKS 保管；
// - 引擎事件用 EngineEventQueue().events()，不自己实现 EngineEvents；startEvents() 起一个循环
//   nextBatch(64, 1000)，把事件分发进 EngineBus（只读、未读、待续跑、attention、回合开始 / 结束），stopEvents() 停；
// - 回合用 TurnEventQueue：observer() 交给 startTurn / attachObserver，循环 nextBatch(64, 1000) 直到拿到 Finished，
//   再推给界面；接回（attachTurn）、续跑（resolveInterrupted）都新建一个队列再 attachObserver。
// 错误翻成一句人话（同安卓 EngineVm.describe）。u64 在绑定里是 bigint，这里转成 number（行号、帧号、时间戳都远小于 2^53）。
import common from '@ohos.app.ability.common';
import bundleManager from '@ohos.bundle.bundleManager';
import deviceInfo from '@ohos.deviceInfo';
import fs from '@ohos.file.fs';
import i18n from '@ohos.i18n';
import {
  ApiTtsSettings,
  ApprovalDecision,
  AskAnswer,
  AttentionItem,
  AttentionKind,
  BreezeBlueSettings,
  CapabilityLevel,
  CheckStatus,
  CipherError,
  CompactReport,
  ContextLevel,
  ContextVitals,
  DeleteConfirm,
  EngineConfig,
  EngineEvent,
  EngineEventQueue,
  ExportReport,
  FrameView,
  HeartbeatOutcome,
  HeartbeatTrigger,
  ImageInput,
  InboxFilter,
  InboxItem,
  InboxStatus,
  InterruptAction,
  InterruptKind,
  InterruptedTurn,
  KeyState,
  LedgerDraft,
  LedgerEntryView,
  LedgerQuery,
  LlmReadiness,
  LocalTtsSettings,
  ModelProfileView,
  ModelSelection,
  NotifyCue,
  NotifyEventSettings,
  NotifyKind,
  NotifySettings,
  OnboardingAnswers,
  PlatformStatus,
  ProbeInput,
  ProviderInput,
  ProviderView,
  ReadOnlyLevel,
  ReadOnlyState,
  SecretFinding,
  SendPhase,
  SessionFilter,
  SessionSummary,
  SoulEngine,
  SoulError,
  SoulErrorBusyPayload,
  SoulErrorCancelledPayload,
  SoulErrorCipherPayload,
  SoulErrorGatePayload,
  SoulErrorHttpPayload,
  SoulErrorInternalPayload,
  SoulErrorInvalidPayload,
  SoulErrorIoPayload,
  SoulErrorNetworkPayload,
  SoulErrorNotConfiguredPayload,
  SoulErrorNotFoundPayload,
  SoulErrorReadOnlyPayload,
  SoulErrorTlsPayload,
  SoundMode,
  StepResult,
  ToolEvent,
  ToolPhase,
  TtsApiPreset,
  TtsApiProvider,
  TtsAudioFormat,
  TtsEngine,
  TtsSettings,
  TurnBrief,
  TurnEvent,
  TurnEventQueue,
  TurnHandle,
  TurnOrigin,
  TurnOutcome,
  TurnState,
  TurnSummary,
  UsageView,
  UserInput,
  WindowSource,
  memoryKeyCipher,
  uniffiLoad
} from '@agentsoul/soulcore';
import {
  AboutInfo,
  ActiveTurn,
  ApiTtsConfig,
  AppStatus,
  AskReply,
  AskReplyKind,
  AttentionEvent,
  AttentionType,
  AudioFormatKind,
  AutonomyResult,
  BreezeBlueConfig,
  CompactResult,
  ContextLevelKind,
  ContextVitalsInfo,
  EndKind,
  EngineApi,
  EngineError,
  ExportResult,
  FrameBatch,
  FrameItem,
  HeartbeatKind,
  HeartbeatResult,
  HeartbeatSchedule,
  HeartbeatStep,
  ImageBytes,
  InboxEntry,
  InboxState,
  KeyStatus,
  LedgerBatch,
  LedgerDraftInput,
  LedgerRow,
  LocalTtsConfig,
  MODEL_NO_VISION_TEXT,
  ModelProfileInfo,
  NoticeKind,
  NotifyConfig,
  NotifyCueView,
  NotifyEventConfig,
  NotifyKeyState,
  OnboardingDefaults,
  PendingTurn,
  PendingTurnKind,
  PhaseKind,
  PlatformReport,
  ProbeOutcome,
  ProviderCheckResult,
  ProviderDraft,
  ProviderItem,
  ReadOnlyInfo,
  ReadOnlyKind,
  Readiness,
  ResolveAction,
  SecretHit,
  SessionItem,
  SoundModeKind,
  StepLevel,
  ToolRun,
  ToolRunStatus,
  TtsApiKind,
  TtsConfig,
  TtsEngineKind,
  TtsPreset,
  TurnControl,
  TurnEnd,
  TurnEndedEvent,
  TurnOriginKind,
  TurnPhase,
  TurnSink,
  TurnUpdate,
  UpdateKind,
  UsageInfo,
  WindowSourceKind,
  checkImages,
  endOf,
  imageMediaType,
  phaseOf
} from './EngineApi';
import {
  noteTurnStarted,
  publishAttention,
  publishInboxUnread,
  publishPending,
  publishReadOnly,
  reportTurnEnded,
  startedMsOf,
  syncActiveTurns
} from './EngineBus';
import { setVaultNotice } from './EngineHolder';
import { loadOrCreateDataKey } from './KeyVault';

// —— 错误 ——

function describeSoul(e: SoulError): EngineError {
  const pl = e.payload;
  if (pl instanceof SoulErrorNotConfiguredPayload) {
    const x = pl as SoulErrorNotConfiguredPayload;
    return new EngineError(`还没配好模型：${x.detail}`, x.code);
  }
  if (pl instanceof SoulErrorBusyPayload) {
    const x = pl as SoulErrorBusyPayload;
    return new EngineError(`正忙：${x.detail}`, x.code);
  }
  if (pl instanceof SoulErrorReadOnlyPayload) {
    const x = pl as SoulErrorReadOnlyPayload;
    return new EngineError(`只读：${x.detail}`, x.code);
  }
  if (pl instanceof SoulErrorGatePayload) {
    const x = pl as SoulErrorGatePayload;
    return new EngineError(`被闸门拦下（${x.code}）：${x.detail}`, x.code);
  }
  if (pl instanceof SoulErrorInvalidPayload) {
    const x = pl as SoulErrorInvalidPayload;
    if (x.code === 'MODEL_NO_VISION') {
      // 图片门禁由 Rust 判（契约 §1.10）：话术同安卓 ChatViewModel.describe
      return new EngineError(MODEL_NO_VISION_TEXT, x.code, x.field);
    }
    return new EngineError(x.detail, x.code, x.field);
  }
  if (pl instanceof SoulErrorNotFoundPayload) {
    const x = pl as SoulErrorNotFoundPayload;
    return new EngineError(`找不到：${x.what}`, 'NOT_FOUND');
  }
  if (pl instanceof SoulErrorNetworkPayload) {
    const x = pl as SoulErrorNetworkPayload;
    if (x.phase === SendPhase.AfterSend) {
      // 发出后失败 = 结果不明：永不自动重发
      return new EngineError(`网络：请求已发出、结果不明（${x.detail}）`, 'NETWORK_AFTER_SEND');
    }
    return new EngineError(`网络：${x.detail}`, 'NETWORK_BEFORE_SEND');
  }
  if (pl instanceof SoulErrorHttpPayload) {
    const x = pl as SoulErrorHttpPayload;
    return new EngineError(`服务商返回 ${x.status}：${x.detail}`, `HTTP_${x.status}`);
  }
  if (pl instanceof SoulErrorCipherPayload) {
    const x = pl as SoulErrorCipherPayload;
    return new EngineError(`密钥需要重新输入：${x.detail}`, 'CIPHER');
  }
  if (pl instanceof SoulErrorIoPayload) {
    const x = pl as SoulErrorIoPayload;
    return new EngineError(`读写出错：${x.detail}`, 'IO');
  }
  if (pl instanceof SoulErrorTlsPayload) {
    const x = pl as SoulErrorTlsPayload;
    return new EngineError(`证书校验没通过：${x.detail}`, 'TLS');
  }
  if (pl instanceof SoulErrorCancelledPayload) {
    return new EngineError('已取消', 'CANCELLED');
  }
  if (pl instanceof SoulErrorInternalPayload) {
    const x = pl as SoulErrorInternalPayload;
    return new EngineError(`引擎内部出错：${x.detail}`, 'INTERNAL');
  }
  return new EngineError(`出错了：${e.variant} ${e.message}`);
}

/** 是不是引擎的 NotFound（回合已经结束、会话不存在之类）。 */
function isNotFound(e: Error): boolean {
  if (e instanceof SoulError) {
    return (e as SoulError).payload instanceof SoulErrorNotFoundPayload;
  }
  return false;
}

/** 引擎错误 → EngineError（话术同安卓 EngineVm.describe）。 */
export function mapError(e: Error): EngineError {
  if (e instanceof EngineError) {
    return e as EngineError;
  }
  if (e instanceof SoulError) {
    return describeSoul(e as SoulError);
  }
  if (e instanceof CipherError) {
    return new EngineError(`密钥需要重新输入：${e.message}`, 'CIPHER');
  }
  return new EngineError(`出错了：${e.message}`);
}

// —— 转换 ——

function readiness(r: LlmReadiness): Readiness {
  const x: Readiness = {
    ready: r.ready,
    provider: r.provider,
    model: r.model,
    reasoningEffort: r.reasoningEffort,
    reason: r.reason
  };
  return x;
}

function optNum(v: bigint | undefined): number | undefined {
  return v !== undefined ? Number(v) : undefined;
}

function keyStatus(k: KeyState): KeyStatus {
  if (k === KeyState.Stored) {
    return KeyStatus.Stored;
  }
  if (k === KeyState.NeedsReentry) {
    return KeyStatus.NeedsReentry;
  }
  if (k === KeyState.NotNeeded) {
    return KeyStatus.NotNeeded;
  }
  return KeyStatus.Missing;
}

function provider(p: ProviderView): ProviderItem {
  const x: ProviderItem = {
    id: p.id,
    name: p.name,
    proto: p.protocol,
    protocolSupported: p.protocolSupported,
    baseUrl: p.baseUrl,
    defaultModel: p.defaultModel,
    models: p.models.slice(),
    keyStatus: keyStatus(p.keyState),
    active: p.active,
    custom: p.custom
  };
  return x;
}

function session(s: SessionSummary): SessionItem {
  const x: SessionItem = {
    id: s.sessionId,
    title: s.title,
    updatedAt: Number(s.updatedAt),
    frames: Number(s.frames),
    archived: s.archived,
    activeTurn: s.activeTurn
  };
  return x;
}

function frame(f: FrameView): FrameItem {
  const x: FrameItem = {
    seq: Number(f.seq),
    kind: f.kind,
    subKind: f.subKind,
    t: Number(f.t),
    text: f.text,
    toolName: f.toolName,
    steer: f.steer,
    images: f.images
  };
  return x;
}

function ledgerRow(e: LedgerEntryView): LedgerRow {
  const x: LedgerRow = {
    rowId: Number(e.rowId),
    t: e.t,
    entryType: e.entryType,
    text: e.text,
    ledgerRef: e.ledgerRef,
    byUser: e.byUser,
    imported: e.imported,
    origin: e.origin,
    legacyLine: e.legacyLine !== undefined ? Number(e.legacyLine) : undefined
  };
  return x;
}

function levelText(l: CapabilityLevel): string {
  if (l === CapabilityLevel.L1) {
    return 'L1';
  }
  if (l === CapabilityLevel.L2) {
    return 'L2';
  }
  return 'L3';
}

function tool(e: ToolEvent): ToolRun {
  let status = ToolRunStatus.Done;
  if (e.phase === ToolPhase.Started) {
    status = ToolRunStatus.Running;
  } else if (e.phase === ToolPhase.Succeeded) {
    status = ToolRunStatus.Ok;
  } else if (e.phase === ToolPhase.Failed) {
    status = ToolRunStatus.Failed;
  } else if (e.phase === ToolPhase.Denied) {
    status = ToolRunStatus.Denied;
  }
  const x: ToolRun = {
    id: e.callId,
    name: e.name,
    args: e.argsPreview,
    result: e.resultPreview,
    status: status,
    durationMs: e.durationMs !== undefined ? Number(e.durationMs) : undefined,
    level: levelText(e.level)
  };
  return x;
}

function turnPhase(s: TurnState): TurnPhase {
  switch (s.tag) {
    case 'Requesting':
      return phaseOf(PhaseKind.Requesting, s.step, '');
    case 'Streaming':
      return phaseOf(PhaseKind.Streaming, s.step, '');
    case 'RunningTool':
      return phaseOf(PhaseKind.RunningTool, s.step, s.tool);
    case 'WaitingUser':
      return phaseOf(PhaseKind.WaitingUser, 0, '');
    case 'WaitingApproval':
      return phaseOf(PhaseKind.WaitingApproval, 0, '');
    case 'Finishing':
      return phaseOf(PhaseKind.Finishing, 0, '');
    default:
      return phaseOf(PhaseKind.Queued, 0, '');
  }
}

function endKind(o: TurnOutcome): EndKind {
  if (o === TurnOutcome.Completed) {
    return EndKind.Completed;
  }
  if (o === TurnOutcome.Cancelled) {
    return EndKind.Cancelled;
  }
  if (o === TurnOutcome.Interrupted) {
    return EndKind.Interrupted;
  }
  if (o === TurnOutcome.Unconfirmed) {
    return EndKind.Unconfirmed;
  }
  if (o === TurnOutcome.StepLimit) {
    return EndKind.StepLimit;
  }
  if (o === TurnOutcome.LoopFused) {
    return EndKind.LoopFused;
  }
  return EndKind.Failed;
}

function outcomeOf(k: EndKind): TurnOutcome {
  if (k === EndKind.Completed) {
    return TurnOutcome.Completed;
  }
  if (k === EndKind.Cancelled) {
    return TurnOutcome.Cancelled;
  }
  if (k === EndKind.Interrupted) {
    return TurnOutcome.Interrupted;
  }
  if (k === EndKind.Unconfirmed) {
    return TurnOutcome.Unconfirmed;
  }
  if (k === EndKind.StepLimit) {
    return TurnOutcome.StepLimit;
  }
  if (k === EndKind.LoopFused) {
    return TurnOutcome.LoopFused;
  }
  return TurnOutcome.Failed;
}

function usageInfo(u: UsageView): UsageInfo {
  const x: UsageInfo = {
    promptTokens: Number(u.promptTokens),
    completionTokens: Number(u.completionTokens),
    cachedTokens: Number(u.cachedTokens),
    reasoningTokens: Number(u.reasoningTokens),
    calls: u.calls
  };
  return x;
}

function turnEnd(s: TurnSummary): TurnEnd {
  const kind = endKind(s.outcome);
  let why = '';
  if (kind === EndKind.Failed) {
    why = s.error !== undefined ? `${s.error.code}：${s.error.detail}` : '回合失败';
  }
  const e = endOf(kind, why);
  e.steps = s.steps;
  e.usage = usageInfo(s.usage);
  return e;
}

/** 回合事件 → 界面更新。不认识的变体返回 null（安全跳过，不抛、不打断拉取循环）。 */
function toUpdate(ev: TurnEvent): TurnUpdate | null {
  switch (ev.tag) {
    case 'State': {
      const u: TurnUpdate = { kind: UpdateKind.Phase, phase: turnPhase(ev.state) };
      return u;
    }
    case 'Text': {
      const u: TurnUpdate = { kind: UpdateKind.Text, text: ev.chunk.text };
      return u;
    }
    case 'Reasoning': {
      const u: TurnUpdate = { kind: UpdateKind.Reasoning, text: ev.chunk.text };
      return u;
    }
    case 'Tool': {
      const u: TurnUpdate = { kind: UpdateKind.Tool, tool: tool(ev.event) };
      return u;
    }
    case 'AskUser': {
      const u: TurnUpdate = {
        kind: UpdateKind.Ask,
        ask: {
          id: ev.request.askId,
          question: ev.request.question,
          options: ev.request.options.slice(),
          allowFreeText: ev.request.allowFreeText
        }
      };
      return u;
    }
    case 'Approval': {
      const u: TurnUpdate = {
        kind: UpdateKind.Approval,
        approval: {
          id: ev.request.requestId,
          tool: ev.request.tool,
          level: levelText(ev.request.level),
          argsPreview: ev.request.argsPreview,
          expiresInSec: ev.request.expiresInSec
        }
      };
      return u;
    }
    case 'Usage': {
      const u: TurnUpdate = { kind: UpdateKind.Usage, usage: usageInfo(ev.usage) };
      return u;
    }
    case 'Finished': {
      const u: TurnUpdate = { kind: UpdateKind.Finished, end: turnEnd(ev.summary) };
      return u;
    }
    default:
      // 不认识的变体安全跳过。FFI 17 的 MemoryRecall 在这里接。
      return null;
  }
}

// —— 回合来源、中断、引擎事件 ——

function turnOrigin(o: TurnOrigin): TurnOriginKind {
  if (o === TurnOrigin.Resume) {
    return TurnOriginKind.Resume;
  }
  if (o === TurnOrigin.Autonomy) {
    return TurnOriginKind.Autonomy;
  }
  return TurnOriginKind.User;
}

function originOf(k: TurnOriginKind): TurnOrigin {
  if (k === TurnOriginKind.Resume) {
    return TurnOrigin.Resume;
  }
  if (k === TurnOriginKind.Autonomy) {
    return TurnOrigin.Autonomy;
  }
  return TurnOrigin.User;
}

function activeTurn(b: TurnBrief): ActiveTurn {
  const x: ActiveTurn = { turnId: b.turnId, sessionId: b.sessionId, origin: turnOrigin(b.origin), startedAt: b.startedAt };
  return x;
}

function activeOf(turnId: string, sessionId: string, origin: TurnOriginKind, startedMs: number): ActiveTurn {
  const x: ActiveTurn = { turnId: turnId, sessionId: sessionId, origin: origin, startedAt: new Date(startedMs).toISOString() };
  return x;
}

function pendingTurn(t: InterruptedTurn): PendingTurn {
  const x: PendingTurn = {
    sessionId: t.sessionId,
    turnId: t.turnId,
    kind: t.kind === InterruptKind.Unconfirmed ? PendingTurnKind.Unconfirmed : PendingTurnKind.Interrupted,
    lastSeq: Number(t.lastSeq),
    at: Number(t.at),
    detail: t.detail
  };
  return x;
}

function readOnlyInfo(s: ReadOnlyState): ReadOnlyInfo {
  const x: ReadOnlyInfo = {
    level: s.level === ReadOnlyLevel.Whole ? ReadOnlyKind.Whole : ReadOnlyKind.LedgerOnly,
    code: s.code,
    reason: s.reason
  };
  return x;
}

function attentionType(k: AttentionKind): AttentionType {
  if (k === AttentionKind.Approval) {
    return AttentionType.Approval;
  }
  if (k === AttentionKind.InboxOverdue) {
    return AttentionType.InboxOverdue;
  }
  return AttentionType.Ask;
}

function attentionKind(t: AttentionType): AttentionKind {
  if (t === AttentionType.Approval) {
    return AttentionKind.Approval;
  }
  if (t === AttentionType.InboxOverdue) {
    return AttentionKind.InboxOverdue;
  }
  return AttentionKind.AskUser;
}

function attentionEvent(i: AttentionItem): AttentionEvent {
  const x: AttentionEvent = {
    kind: attentionType(i.kind),
    sessionId: i.sessionId ?? '',
    turnId: i.turnId ?? '',
    title: i.title,
    preview: i.body
  };
  return x;
}

function attentionItem(e: AttentionEvent): AttentionItem {
  const x: AttentionItem = {
    kind: attentionKind(e.kind),
    turnId: e.turnId.length > 0 ? e.turnId : undefined,
    sessionId: e.sessionId.length > 0 ? e.sessionId : undefined,
    title: e.title,
    body: e.preview
  };
  return x;
}

// —— 模型能力、换气 ——

function windowSource(w: WindowSource): WindowSourceKind {
  if (w === WindowSource.User) {
    return WindowSourceKind.User;
  }
  if (w === WindowSource.Upstream) {
    return WindowSourceKind.Upstream;
  }
  if (w === WindowSource.Preset) {
    return WindowSourceKind.Preset;
  }
  return WindowSourceKind.Default;
}

function contextLevel(l: ContextLevel): ContextLevelKind {
  if (l === ContextLevel.Warn) {
    return ContextLevelKind.Warn;
  }
  if (l === ContextLevel.Alert) {
    return ContextLevelKind.Alert;
  }
  if (l === ContextLevel.Emergency) {
    return ContextLevelKind.Emergency;
  }
  return ContextLevelKind.Ok;
}

function modelProfileInfo(p: ModelProfileView): ModelProfileInfo {
  const x: ModelProfileInfo = {
    provider: p.provider,
    model: p.model,
    name: p.name,
    contextWindow: Number(p.contextWindow),
    windowSource: windowSource(p.windowSource),
    maxOutputTokens: p.maxOutputTokens,
    maxOutputLimit: p.maxOutputLimit,
    supportsVision: p.supportsVision,
    supportsReasoning: p.supportsReasoning,
    reasoningEfforts: p.reasoningEfforts.slice(),
    defaultReasoningEffort: p.defaultReasoningEffort,
    disableThinkingCompat: p.disableThinkingCompat,
    budgetTokens: Number(p.budgetTokens),
    hasOverride: p.userOverride !== undefined
  };
  return x;
}

function vitalsInfo(v: ContextVitals): ContextVitalsInfo {
  const x: ContextVitalsInfo = {
    sessionId: v.sessionId,
    provider: v.provider,
    model: v.model,
    estimatedTokens: Number(v.estimatedTokens),
    windowTokens: Number(v.windowTokens),
    windowSource: windowSource(v.windowSource),
    budgetTokens: Number(v.budgetTokens),
    usageRatio: v.usageRatio,
    level: contextLevel(v.level),
    watermarkWarn: v.watermarkWarn,
    watermarkAlert: v.watermarkAlert,
    watermarkEmergency: v.watermarkEmergency,
    frameCount: v.frameCount,
    lastCheckpointSeq: optNum(v.lastCheckpointSeq),
    calibrated: v.calibrated,
    canCompact: v.canCompact
  };
  return x;
}

function compactResult(r: CompactReport): CompactResult {
  const x: CompactResult = {
    compacted: r.compacted,
    reason: r.reason,
    summarySeq: optNum(r.summarySeq),
    coveredFromSeq: optNum(r.coveredFromSeq),
    coveredToSeq: optNum(r.coveredToSeq),
    tailStartSeq: optNum(r.tailStartSeq),
    compactedFrames: r.compactedFrames,
    keptTailFrames: r.keptTailFrames,
    beforeTokens: Number(r.beforeTokens),
    afterTokens: Number(r.afterTokens),
    savedTokens: Number(r.savedTokens),
    usedModel: r.usedModel,
    degradeReason: r.degradeReason
  };
  return x;
}

// —— 收件箱、导出、心跳 ——

function inboxState(s: InboxStatus): InboxState {
  if (s === InboxStatus.Seen) {
    return InboxState.Seen;
  }
  if (s === InboxStatus.Replied) {
    return InboxState.Replied;
  }
  if (s === InboxStatus.Blocked) {
    return InboxState.Blocked;
  }
  return InboxState.Pending;
}

function inboxEntry(i: InboxItem): InboxEntry {
  const x: InboxEntry = {
    id: i.id,
    at: i.at,
    tier: i.tier,
    title: i.title,
    facts: i.facts,
    why: i.why,
    status: inboxState(i.status),
    auditDeadline: i.auditDeadline,
    overdue: i.overdue,
    charter: i.charter
  };
  return x;
}

function exportResult(r: ExportReport): ExportResult {
  const x: ExportResult = {
    path: r.blocked.length > 0 ? '' : r.path,
    files: r.files,
    bytes: Number(r.bytes),
    excluded: r.excluded.slice(),
    blocked: r.blocked.map((f: SecretFinding) => {
      const h: SecretHit = { location: f.location, kind: f.kind };
      return h;
    })
  };
  return x;
}

function heartbeatTrigger(k: HeartbeatKind): HeartbeatTrigger {
  if (k === HeartbeatKind.ColdStart) {
    return HeartbeatTrigger.ColdStart;
  }
  if (k === HeartbeatKind.Foreground) {
    return HeartbeatTrigger.Foreground;
  }
  if (k === HeartbeatKind.Periodic) {
    return HeartbeatTrigger.Periodic;
  }
  if (k === HeartbeatKind.AutonomyPeriodic) {
    return HeartbeatTrigger.AutonomyPeriodic;
  }
  return HeartbeatTrigger.Manual;
}

function stepLevel(s: CheckStatus): StepLevel {
  if (s === CheckStatus.Warn) {
    return StepLevel.Warn;
  }
  if (s === CheckStatus.Error) {
    return StepLevel.Error;
  }
  if (s === CheckStatus.Pending) {
    return StepLevel.Pending;
  }
  if (s === CheckStatus.Info) {
    return StepLevel.Info;
  }
  return StepLevel.Ok;
}

function heartbeatResult(o: HeartbeatOutcome): HeartbeatResult {
  const x: HeartbeatResult = {
    runId: o.runId,
    ran: o.ran,
    skipped: o.skipped,
    resumed: o.resumed,
    steps: o.steps.map((s: StepResult) => {
      const st: HeartbeatStep = { step: s.step, status: stepLevel(s.status), ms: Number(s.ms), note: s.note };
      return st;
    })
  };
  const au = o.autonomy;
  if (au !== undefined) {
    const a: AutonomyResult = { acted: au.acted, reason: au.reason, phase: au.phase, delivered: au.delivered };
    x.autonomy = a;
  }
  return x;
}

// —— 提示音与语音（V-13）：枚举和设置两个方向都要转 ——

function noticeKind(k: NotifyKind): NoticeKind {
  return k === NotifyKind.Done ? NoticeKind.Done : NoticeKind.Attention;
}

function notifyKind(k: NoticeKind): NotifyKind {
  return k === NoticeKind.Done ? NotifyKind.Done : NotifyKind.Attention;
}

function soundModeKind(m: SoundMode): SoundModeKind {
  return m === SoundMode.Tts ? SoundModeKind.Tts : SoundModeKind.Chime;
}

function soundMode(m: SoundModeKind): SoundMode {
  return m === SoundModeKind.Tts ? SoundMode.Tts : SoundMode.Chime;
}

function ttsEngineKind(e: TtsEngine): TtsEngineKind {
  if (e === TtsEngine.Breezeblue) {
    return TtsEngineKind.Breezeblue;
  }
  if (e === TtsEngine.Api) {
    return TtsEngineKind.Api;
  }
  return TtsEngineKind.Local;
}

function ttsEngine(e: TtsEngineKind): TtsEngine {
  if (e === TtsEngineKind.Breezeblue) {
    return TtsEngine.Breezeblue;
  }
  if (e === TtsEngineKind.Api) {
    return TtsEngine.Api;
  }
  return TtsEngine.Local;
}

function ttsApiKind(p: TtsApiProvider): TtsApiKind {
  if (p === TtsApiProvider.Fish) {
    return TtsApiKind.Fish;
  }
  if (p === TtsApiProvider.Cosyvoice) {
    return TtsApiKind.Cosyvoice;
  }
  if (p === TtsApiProvider.Gptsovits) {
    return TtsApiKind.Gptsovits;
  }
  if (p === TtsApiProvider.Doubao) {
    return TtsApiKind.Doubao;
  }
  return TtsApiKind.Openai;
}

function ttsApiProvider(p: TtsApiKind): TtsApiProvider {
  if (p === TtsApiKind.Fish) {
    return TtsApiProvider.Fish;
  }
  if (p === TtsApiKind.Cosyvoice) {
    return TtsApiProvider.Cosyvoice;
  }
  if (p === TtsApiKind.Gptsovits) {
    return TtsApiProvider.Gptsovits;
  }
  if (p === TtsApiKind.Doubao) {
    return TtsApiProvider.Doubao;
  }
  return TtsApiProvider.Openai;
}

function audioFormatKind(f: TtsAudioFormat): AudioFormatKind {
  if (f === TtsAudioFormat.Mp3) {
    return AudioFormatKind.Mp3;
  }
  if (f === TtsAudioFormat.Auto) {
    return AudioFormatKind.Auto;
  }
  return AudioFormatKind.Wav;
}

function audioFormat(f: AudioFormatKind): TtsAudioFormat {
  if (f === AudioFormatKind.Mp3) {
    return TtsAudioFormat.Mp3;
  }
  if (f === AudioFormatKind.Auto) {
    return TtsAudioFormat.Auto;
  }
  return TtsAudioFormat.Wav;
}

function eventConfig(e: NotifyEventSettings): NotifyEventConfig {
  const x: NotifyEventConfig = { enabled: e.enabled, minTurnSec: e.minTurnSec, mode: soundModeKind(e.mode), text: e.text };
  return x;
}

function eventSettings(e: NotifyEventConfig): NotifyEventSettings {
  const x: NotifyEventSettings = { enabled: e.enabled, minTurnSec: e.minTurnSec, mode: soundMode(e.mode), text: e.text };
  return x;
}

function notifyConfig(s: NotifySettings): NotifyConfig {
  const local: LocalTtsConfig = { voice: s.tts.local.voice, rate: s.tts.local.rate, volume: s.tts.local.volume };
  const bb: BreezeBlueConfig = {
    baseUrl: s.tts.breezeblue.baseUrl,
    voiceId: s.tts.breezeblue.voiceId,
    voiceIdEn: s.tts.breezeblue.voiceIdEn,
    voiceIdJa: s.tts.breezeblue.voiceIdJa,
    stability: s.tts.breezeblue.stability,
    similarityBoost: s.tts.breezeblue.similarityBoost,
    cleanMarkdown: s.tts.breezeblue.cleanMarkdown
  };
  const api: ApiTtsConfig = {
    provider: ttsApiKind(s.tts.api.provider),
    baseUrl: s.tts.api.baseUrl,
    model: s.tts.api.model,
    voice: s.tts.api.voice,
    format: audioFormatKind(s.tts.api.format)
  };
  const tts: TtsConfig = { engine: ttsEngineKind(s.tts.engine), local: local, breezeblue: bb, api: api };
  const x: NotifyConfig = {
    enabled: s.enabled,
    volume: s.volume,
    cooldownSec: s.cooldownSec,
    attention: eventConfig(s.attention),
    done: eventConfig(s.done),
    includeAutonomy: s.includeAutonomy,
    tts: tts
  };
  return x;
}

function notifySettingsOf(c: NotifyConfig): NotifySettings {
  const local: LocalTtsSettings = { voice: c.tts.local.voice, rate: c.tts.local.rate, volume: c.tts.local.volume };
  const bb: BreezeBlueSettings = {
    baseUrl: c.tts.breezeblue.baseUrl,
    voiceId: c.tts.breezeblue.voiceId,
    voiceIdEn: c.tts.breezeblue.voiceIdEn,
    voiceIdJa: c.tts.breezeblue.voiceIdJa,
    stability: c.tts.breezeblue.stability,
    similarityBoost: c.tts.breezeblue.similarityBoost,
    cleanMarkdown: c.tts.breezeblue.cleanMarkdown
  };
  const api: ApiTtsSettings = {
    provider: ttsApiProvider(c.tts.api.provider),
    baseUrl: c.tts.api.baseUrl,
    model: c.tts.api.model,
    voice: c.tts.api.voice,
    format: audioFormat(c.tts.api.format)
  };
  const tts: TtsSettings = { engine: ttsEngine(c.tts.engine), local: local, breezeblue: bb, api: api };
  const x: NotifySettings = {
    enabled: c.enabled,
    volume: c.volume,
    cooldownSec: c.cooldownSec,
    attention: eventSettings(c.attention),
    done: eventSettings(c.done),
    includeAutonomy: c.includeAutonomy,
    tts: tts
  };
  return x;
}

function cueView(c: NotifyCue): NotifyCueView {
  const x: NotifyCueView = {
    kind: noticeKind(c.kind),
    title: c.title,
    text: c.text,
    speak: c.speak,
    engine: ttsEngineKind(c.engine),
    volume: c.volume,
    test: c.test
  };
  return x;
}

function ttsPreset(p: TtsApiPreset): TtsPreset {
  const x: TtsPreset = {
    provider: ttsApiKind(p.provider),
    name: p.name,
    baseUrl: p.baseUrl,
    model: p.model,
    voice: p.voice,
    format: audioFormatKind(p.format),
    note: p.note
  };
  return x;
}

function imageInput(i: ImageBytes): ImageInput {
  const x: ImageInput = { mediaType: imageMediaType(i), bytes: i.bytes };
  return x;
}

function effortOrUndefined(e: string | null | undefined): string | undefined {
  if (e === undefined || e === null) {
    return undefined;
  }
  const t = e.trim();
  return t.length > 0 ? t : undefined;
}

function sleep(ms: number): Promise<void> {
  return new Promise<void>((resolve) => {
    setTimeout(() => {
      resolve();
    }, ms);
  });
}

/** 推一条更新给界面；界面那边抛错只记日志，不打断拉取循环。 */
function deliver(sink: TurnSink, u: TurnUpdate): void {
  try {
    sink.onUpdate(u);
  } catch (e) {
    console.warn(`AgentSoul 界面处理回合更新出错：${(e as Error).message}`);
  }
}

// —— 回合控制 ——

/** 一个回合拉取循环的开关：detach 或被别处接回时置 stopped，循环在下一次醒来（最多 1 秒）时退出。 */
class PumpState {
  stopped: boolean = false;
}

class LiveTurnControl implements TurnControl {
  turnId: string;
  sessionId: string;
  finished: boolean = false;
  pumpState: PumpState | null = null;
  private handle: TurnHandle;

  constructor(handle: TurnHandle) {
    this.handle = handle;
    this.turnId = handle.turnId();
    this.sessionId = handle.sessionId();
  }

  /** 回合结束或已经 detach：不再碰原生句柄。 */
  private ensureLive(): void {
    if (this.finished) {
      throw new EngineError('这个回合已经结束了（或者已经在别处接回）', 'TURN_GONE');
    }
  }

  cancel(): void {
    if (!this.finished) {
      this.handle.cancel();
    }
  }

  steer(text: string): void {
    this.ensureLive();
    try {
      this.handle.steer(text);
    } catch (e) {
      throw mapError(e as Error);
    }
  }

  answer(askId: string, reply: AskReply): void {
    this.ensureLive();
    let a: AskAnswer = { tag: 'Dismissed' };
    if (reply.kind === AskReplyKind.Choice) {
      a = { tag: 'Choice', index: reply.index };
    } else if (reply.kind === AskReplyKind.Text) {
      a = { tag: 'Text', text: reply.text };
    }
    try {
      this.handle.answer(askId, a);
    } catch (e) {
      throw mapError(e as Error);
    }
  }

  approve(requestId: string, allow: boolean): void {
    this.ensureLive();
    try {
      this.handle.approve(requestId, allow ? ApprovalDecision.Approve : ApprovalDecision.Deny);
    } catch (e) {
      throw mapError(e as Error);
    }
  }

  /** 不再收这个回合的更新，回合照常跑。句柄和队列由拉取循环退出时释放。 */
  detach(): void {
    this.finished = true;
    if (this.pumpState !== null) {
      this.pumpState.stopped = true;
    }
  }

  /** 拉取循环结束：之后的操作都不再碰原生句柄，并释放它（不会取消回合）。 */
  close(): void {
    this.finished = true;
    this.handle.destroy();
  }
}

// —— 引擎 ——

function ensureDir(path: string): void {
  if (!fs.accessSync(path)) {
    fs.mkdirSync(path, true);
  }
}

export class LiveEngine implements EngineApi {
  kind: string = 'live';
  private engine: SoulEngine;
  /** 引擎事件队列（容量 256，满了丢最旧的）：startEvents() 起循环消费，分发进 EngineBus。 */
  private events: EngineEventQueue;
  /** 事件循环开着没有；generation 每次启停加一，旧循环醒来发现对不上就退出。 */
  private eventsRunning: boolean = false;
  private eventsGeneration: number = 0;
  /** 上次看到的「队列满了丢掉的事件数」：涨了就按同步方法重取一次状态。 */
  private lastDropped: number = 0;
  /** 每个回合当前那个拉取循环的开关（接回时停掉旧的）。 */
  private pumps: Map<string, PumpState> = new Map<string, PumpState>();

  constructor(engine: SoulEngine, events: EngineEventQueue) {
    this.engine = engine;
    this.events = events;
  }

  private wrap<T>(f: () => T): T {
    try {
      return f();
    } catch (e) {
      throw mapError(e as Error);
    }
  }

  // —— 状态与首启 ——

  async status(): Promise<AppStatus> {
    return this.wrap<AppStatus>(() => {
      const s = this.engine.status();
      const x: AppStatus = {
        onboardingDone: s.onboardingDone,
        ledgerName: s.ledgerName,
        ledgerRows: Number(s.ledgerRows),
        llm: readiness(s.llm)
      };
      return x;
    });
  }

  async onboardingDefaults(): Promise<OnboardingDefaults> {
    return this.wrap<OnboardingDefaults>(() => {
      const d = this.engine.onboardingDefaults();
      const x: OnboardingDefaults = { assistantName: d.assistantName, userCall: d.userCall };
      return x;
    });
  }

  async completeOnboarding(assistantName: string, userCall: string, ledgerName: string): Promise<void> {
    const answers: OnboardingAnswers = {
      assistantName: assistantName,
      userCall: userCall,
      ledgerName: ledgerName.length > 0 ? ledgerName : undefined
    };
    this.wrap<void>(() => {
      this.engine.completeOnboarding(answers);
    });
  }

  // —— 供应商 ——

  async providers(): Promise<ProviderItem[]> {
    return this.wrap<ProviderItem[]>(() => this.engine.providers().map((p: ProviderView) => provider(p)));
  }

  async saveProvider(draft: ProviderDraft): Promise<ProviderItem> {
    // 协议照表单给的传（openai / anthropic / gemini）；不认识的由引擎报 Invalid(PROTOCOL_NOT_IMPLEMENTED)
    const proto = (draft.protocol ?? '').trim().toLowerCase();
    const input: ProviderInput = {
      id: draft.id,
      name: draft.name,
      protocol: proto.length > 0 ? proto : 'openai',
      baseUrl: draft.baseUrl,
      model: draft.model.length > 0 ? draft.model : undefined,
      apiKey: draft.apiKey
    };
    return this.wrap<ProviderItem>(() => provider(this.engine.saveProvider(input)));
  }

  async removeProvider(id: string): Promise<void> {
    this.wrap<void>(() => {
      this.engine.removeProvider(id);
    });
  }

  async setApiKey(providerId: string, key: string): Promise<void> {
    this.wrap<void>(() => {
      this.engine.setApiKey(providerId, key);
    });
  }

  async clearApiKey(providerId: string): Promise<void> {
    this.wrap<void>(() => {
      this.engine.clearApiKey(providerId);
    });
  }

  async testProvider(id: string): Promise<ProviderCheckResult> {
    try {
      const c = await this.engine.testProvider(id);
      const x: ProviderCheckResult = { model: c.model, replyPreview: c.replyPreview, latencyMs: Number(c.latencyMs) };
      return x;
    } catch (e) {
      throw mapError(e as Error);
    }
  }

  async probeModels(p: ProviderItem): Promise<ProbeOutcome> {
    const input: ProbeInput = { protocol: p.proto, baseUrl: p.baseUrl, provider: p.id };
    try {
      const r = await this.engine.probeModels(input);
      const x: ProbeOutcome = { ok: r.ok, models: r.models.slice(), error: r.error, hint: r.hint };
      return x;
    } catch (e) {
      throw mapError(e as Error);
    }
  }

  async selectModel(providerId: string, model: string, reasoningEffort?: string | null): Promise<Readiness> {
    const sel: ModelSelection = { provider: providerId, model: model, reasoningEffort: effortOrUndefined(reasoningEffort) };
    return this.wrap<Readiness>(() => readiness(this.engine.selectModel(sel)));
  }

  async modelProfile(providerId: string, model: string): Promise<ModelProfileInfo> {
    return this.wrap<ModelProfileInfo>(() => modelProfileInfo(this.engine.modelProfile(providerId, model)));
  }

  // —— 会话 ——

  async listSessions(): Promise<SessionItem[]> {
    const filter: SessionFilter = { archived: false };
    return this.wrap<SessionItem[]>(() => this.engine.listSessions(filter).map((s: SessionSummary) => session(s)));
  }

  async createSession(): Promise<SessionItem> {
    return this.wrap<SessionItem>(() => session(this.engine.createSession(undefined)));
  }

  async deleteSession(id: string): Promise<void> {
    const confirm: DeleteConfirm = { sessionId: id };
    this.wrap<void>(() => {
      this.engine.deleteSession(id, confirm);
    });
  }

  async frames(sessionId: string, limit: number): Promise<FrameBatch> {
    return this.wrap<FrameBatch>(() => {
      const p = this.engine.frames(sessionId, undefined, limit);
      const x: FrameBatch = { frames: p.frames.map((f: FrameView) => frame(f)), hasMore: p.hasMore };
      return x;
    });
  }

  async framesBefore(sessionId: string, beforeSeq: number, limit: number): Promise<FrameBatch> {
    return this.wrap<FrameBatch>(() => {
      const p = this.engine.frames(sessionId, BigInt(Math.max(0, Math.floor(beforeSeq))), limit);
      const x: FrameBatch = { frames: p.frames.map((f: FrameView) => frame(f)), hasMore: p.hasMore };
      return x;
    });
  }

  async frameImage(sessionId: string, seq: number, index: number): Promise<ImageBytes> {
    return this.wrap<ImageBytes>(() => {
      const img = this.engine.frameImage(sessionId, BigInt(seq), index);
      const x: ImageBytes = { mediaType: img.mediaType, bytes: img.bytes };
      return x;
    });
  }

  // —— 回合 ——

  async startTurn(sessionId: string, text: string, sink: TurnSink, images?: ImageBytes[]): Promise<TurnControl> {
    const imgs: ImageBytes[] = images !== undefined ? images : [];
    // 图片上限先在适配层查（说得清楚是哪一张、超了多少）；收不收图由引擎判（MODEL_NO_VISION）
    const bad = checkImages(imgs);
    if (bad.length > 0) {
      throw new EngineError(bad, 'INVALID_IMAGE', 'images');
    }
    const input: UserInput = { text: text, images: imgs.map((i: ImageBytes) => imageInput(i)) };
    const startedMs = Date.now();
    const queue = new TurnEventQueue();
    let handle: TurnHandle;
    try {
      handle = this.engine.startTurn(sessionId, input, queue.observer());
    } catch (e) {
      queue.destroy();
      throw mapError(e as Error);
    }
    const control = new LiveTurnControl(handle);
    noteTurnStarted(activeOf(control.turnId, sessionId, TurnOriginKind.User, startedMs), startedMs);
    this.startPump(sessionId, TurnOriginKind.User, queue, sink, control);
    return control;
  }

  async activeTurns(): Promise<ActiveTurn[]> {
    return this.wrap<ActiveTurn[]>(() => this.engine.activeTurns().map((b: TurnBrief) => activeTurn(b)));
  }

  async attachTurn(turnId: string, sink: TurnSink): Promise<TurnControl | null> {
    try {
      const h = this.engine.turnHandle(turnId);
      if (h === undefined) {
        return null;
      }
      const brief = this.engine.activeTurns().find((b: TurnBrief) => b.turnId === turnId);
      const origin = brief !== undefined ? turnOrigin(brief.origin) : TurnOriginKind.User;
      const startedAt = brief !== undefined ? brief.startedAt : '';
      return this.follow(h, sink, origin, startedMsOf(startedAt), startedAt);
    } catch (e) {
      throw mapError(e as Error);
    }
  }

  async cancelTurn(turnId: string): Promise<void> {
    this.wrap<void>(() => {
      this.engine.cancelTurn(turnId);
    });
  }

  async pendingResolutions(): Promise<PendingTurn[]> {
    return this.wrap<PendingTurn[]>(() => this.engine.pendingResolutions().map((t: InterruptedTurn) => pendingTurn(t)));
  }

  async resolveInterrupted(sessionId: string, action: ResolveAction, sink: TurnSink): Promise<TurnControl | null> {
    const act = action === ResolveAction.Resume ? InterruptAction.Resume : InterruptAction.Abandon;
    const startedMs = Date.now();
    let h: TurnHandle | undefined = undefined;
    try {
      h = this.engine.resolveInterrupted(sessionId, act);
    } catch (e) {
      this.publishPendingNow();
      throw mapError(e as Error);
    }
    this.publishPendingNow();
    if (h === undefined) {
      return null;
    }
    // 引擎先给续跑回合挂了一个空的 observer：这里马上 attachObserver 换成新队列（同安卓 ChatViewModel.resolve）
    return this.follow(h, sink, TurnOriginKind.Resume, startedMs, '');
  }

  /**
   * 接上一个已经在跑的回合：新建 TurnEventQueue，attachObserver（引擎先补发当前状态和挂起的 ask / 审批），
   * 停掉这个回合原来的拉取循环（它的队列不会再收到事件），再起新的。回合已经结束返回 null，并释放句柄。
   */
  private follow(h: TurnHandle, sink: TurnSink, origin: TurnOriginKind, startedMs: number,
    startedAt: string): TurnControl | null {
    const turnId = h.turnId();
    const queue = new TurnEventQueue();
    try {
      this.engine.attachObserver(turnId, queue.observer());
    } catch (e) {
      queue.destroy();
      h.destroy();
      if (isNotFound(e as Error)) {
        return null;
      }
      throw mapError(e as Error);
    }
    const control = new LiveTurnControl(h);
    const brief = activeOf(turnId, control.sessionId, origin, startedMs);
    if (startedAt.length > 0) {
      brief.startedAt = startedAt;
    }
    noteTurnStarted(brief, startedMs);
    this.startPump(control.sessionId, origin, queue, sink, control);
    return control;
  }

  /** 给回合起拉取循环；同一个回合原来那个循环（如果还在）先停掉。 */
  private startPump(sessionId: string, origin: TurnOriginKind, queue: TurnEventQueue, sink: TurnSink,
    control: LiveTurnControl): void {
    const old = this.pumps.get(control.turnId);
    if (old !== undefined) {
      old.stopped = true;
    }
    const st = new PumpState();
    this.pumps.set(control.turnId, st);
    control.pumpState = st;
    this.pump(sessionId, origin, queue, sink, control, st);
  }

  /**
   * 拉取循环：一批批取回合事件推给界面，直到 Finished；取完释放队列和句柄（不会取消回合）。
   * 被停掉（detach / 别处接回）时不再推给 sink，下一次醒来就退出。Finished 照样报给 EngineBus（turnEnded）。
   */
  private async pump(sessionId: string, origin: TurnOriginKind, queue: TurnEventQueue, sink: TurnSink,
    control: LiveTurnControl, st: PumpState): Promise<void> {
    const turnId = control.turnId;
    let done = false;
    while (!done && !st.stopped) {
      let batch: TurnEvent[] = [];
      try {
        batch = await queue.nextBatch(64, BigInt(1000));
      } catch (e) {
        if (!st.stopped) {
          const u: TurnUpdate = { kind: UpdateKind.Finished, end: endOf(EndKind.Failed, mapError(e as Error).message) };
          deliver(sink, u);
        }
        break;
      }
      for (const ev of batch) {
        // 不认识的变体 toUpdate 返回 null：安全跳过，不打断循环（FFI 17 的 MemoryRecall 在 toUpdate 里接）
        const u = toUpdate(ev);
        if (u !== null && !st.stopped) {
          deliver(sink, u);
        }
        if (ev.tag === 'Finished') {
          done = true;
          reportTurnEnded(turnId, turnEnd(ev.summary), ev.summary.steps, sessionId, origin);
        }
      }
      // 回合已经结束且全部取完：nextBatch 会立即返回空列表
      if (!done && batch.length === 0 && queue.isFinished()) {
        done = true;
      }
    }
    if (this.pumps.get(turnId) === st) {
      this.pumps.delete(turnId);
    }
    control.close();
    queue.destroy();
  }

  // —— 换气 ——

  async contextVitals(sessionId: string): Promise<ContextVitalsInfo> {
    return this.wrap<ContextVitalsInfo>(() => vitalsInfo(this.engine.contextVitals(sessionId)));
  }

  async compactSession(sessionId: string, useModel: boolean): Promise<CompactResult> {
    try {
      const r = await this.engine.compactSession(sessionId, useModel);
      return compactResult(r);
    } catch (e) {
      throw mapError(e as Error);
    }
  }

  // —— 账本 ——

  async ledgerPage(afterRow: number, limit: number): Promise<LedgerBatch> {
    const query: LedgerQuery = { afterRow: BigInt(afterRow), limit: limit };
    return this.wrap<LedgerBatch>(() => {
      const p = this.engine.ledgerPage(query);
      const x: LedgerBatch = {
        rows: p.entries.map((e: LedgerEntryView) => ledgerRow(e)),
        total: Number(p.total),
        name: this.engine.ledgerName()
      };
      return x;
    });
  }

  async ledgerAppend(d: LedgerDraftInput): Promise<LedgerRow> {
    // actorUuid 给会话 id：引擎换成这个会话头里的写入者 UUID（同安卓 LedgerVm.append）
    const draft: LedgerDraft = {
      entryType: d.entryType,
      text: d.text,
      ledgerRef: d.ledgerRef,
      feel: d.feel,
      actorUuid: d.sessionId,
      audience: d.audience,
      scene: d.scene
    };
    return this.wrap<LedgerRow>(() => ledgerRow(this.engine.ledgerAppend(draft)));
  }

  // —— 收件箱 ——

  async inbox(includeDone: boolean): Promise<InboxEntry[]> {
    const f: InboxFilter = { includeDone: includeDone };
    return this.wrap<InboxEntry[]>(() => this.engine.inbox(f).map((i: InboxItem) => inboxEntry(i)));
  }

  async inboxAck(id: string): Promise<void> {
    this.wrap<void>(() => {
      this.engine.inboxAck(id);
    });
  }

  async inboxReply(id: string | null, text: string): Promise<void> {
    this.wrap<void>(() => {
      this.engine.inboxReply(id !== null ? id : undefined, text);
    });
  }

  // —— 导出 ——

  async exportBundle(): Promise<ExportResult> {
    try {
      // FFI 17 给 exportBundle 加了可选的导出备注 label（C21）。ArkTS 生成的绑定不带默认实参，要显式传 undefined
      const r = await this.engine.exportBundle(undefined);
      return exportResult(r);
    } catch (e) {
      throw mapError(e as Error);
    }
  }

  // —— 心跳与平台 ——

  async heartbeat(trigger: HeartbeatKind, deadlineMs?: number): Promise<HeartbeatResult> {
    const deadline: bigint | undefined = deadlineMs !== undefined ? BigInt(Math.max(0, Math.round(deadlineMs))) : undefined;
    try {
      const o = await this.engine.heartbeat(heartbeatTrigger(trigger), deadline);
      return heartbeatResult(o);
    } catch (e) {
      throw mapError(e as Error);
    }
  }

  async heartbeatPolicy(): Promise<HeartbeatSchedule> {
    return this.wrap<HeartbeatSchedule>(() => {
      const p = this.engine.heartbeatPolicy();
      const x: HeartbeatSchedule = {
        periodicMinutes: p.periodicMinutes,
        flexMinutes: p.flexMinutes,
        autonomyEnabled: p.autonomyEnabled,
        autonomyPeriodicMinutes: p.autonomyPeriodicMinutes
      };
      return x;
    });
  }

  setAppVisible(visible: boolean): void {
    try {
      this.engine.setAppVisible(visible);
    } catch (e) {
      console.warn(`AgentSoul setAppVisible 出错：${(e as Error).message}`);
    }
  }

  reportPlatform(status: PlatformReport): void {
    const s: PlatformStatus = {
      notificationsGranted: status.notificationsGranted,
      foregroundServiceOk: status.foregroundServiceOk,
      periodicScheduled: status.periodicScheduled
    };
    try {
      this.engine.reportPlatform(s);
    } catch (e) {
      console.warn(`AgentSoul reportPlatform 出错：${(e as Error).message}`);
    }
  }

  // —— 提示音与语音 ——

  async notifySettings(): Promise<NotifyConfig> {
    return this.wrap<NotifyConfig>(() => notifyConfig(this.engine.notifySettings()));
  }

  async setNotifySettings(settings: NotifyConfig): Promise<NotifyConfig> {
    const s = notifySettingsOf(settings);
    return this.wrap<NotifyConfig>(() => notifyConfig(this.engine.setNotifySettings(s)));
  }

  async notifyStatus(): Promise<NotifyKeyState> {
    return this.wrap<NotifyKeyState>(() => {
      const s = this.engine.notifyStatus();
      const x: NotifyKeyState = {
        apiHasKey: s.apiHasKey,
        breezeblueHasKey: s.breezeblueHasKey,
        apiKeyNeedsReentry: s.apiKeyNeedsReentry,
        breezeblueKeyNeedsReentry: s.breezeblueKeyNeedsReentry,
        presets: s.presets.map((p: TtsApiPreset) => ttsPreset(p))
      };
      return x;
    });
  }

  async setTtsKey(which: TtsEngineKind, key: string): Promise<void> {
    this.wrap<void>(() => {
      this.engine.setTtsKey(ttsEngine(which), key);
    });
  }

  async clearTtsKey(which: TtsEngineKind): Promise<void> {
    this.wrap<void>(() => {
      this.engine.clearTtsKey(ttsEngine(which));
    });
  }

  async notifyTest(kind: NoticeKind): Promise<NotifyCueView> {
    return this.wrap<NotifyCueView>(() => cueView(this.engine.notifyTest(notifyKind(kind))));
  }

  async notifyChimeWav(kind: NoticeKind): Promise<Uint8Array> {
    return this.wrap<Uint8Array>(() => this.engine.notifyChimeWav(notifyKind(kind)));
  }

  async notifySynthesize(text: string): Promise<Uint8Array> {
    try {
      return await this.engine.notifySynthesize(text);
    } catch (e) {
      throw mapError(e as Error);
    }
  }

  async notifyTurnEnded(e: TurnEndedEvent): Promise<NotifyCueView | null> {
    return this.wrap<NotifyCueView | null>(() => {
      const c = this.engine.notifyTurnEnded(outcomeOf(e.outcome), originOf(e.origin), e.sessionId,
        BigInt(Math.max(0, Math.round(e.durationMs))), e.steps);
      return c !== undefined ? cueView(c) : null;
    });
  }

  async notifyAttention(e: AttentionEvent): Promise<NotifyCueView | null> {
    return this.wrap<NotifyCueView | null>(() => {
      const c = this.engine.notifyAttention(attentionItem(e));
      return c !== undefined ? cueView(c) : null;
    });
  }

  // —— 引擎事件（G02 / G13） ——

  startEvents(): void {
    // 先按同步方法取一次当前状态（开引擎时可能已经只读、有未读、有待续跑；总线也可能刚被清空），再开始消费队列
    this.refreshEvents();
    if (this.eventsRunning) {
      return;
    }
    this.eventsRunning = true;
    this.eventsGeneration += 1;
    this.eventLoop(this.eventsGeneration);
  }

  stopEvents(): void {
    this.eventsRunning = false;
    this.eventsGeneration += 1;
  }

  async refreshEvents(): Promise<void> {
    try {
      const ro = this.engine.readOnlyState();
      publishReadOnly(ro !== undefined ? readOnlyInfo(ro) : null);
      const s = this.engine.status();
      publishInboxUnread(s.unreadInbox);
      publishPending(s.pendingResolutions);
      syncActiveTurns(this.engine.activeTurns().map((b: TurnBrief) => activeTurn(b)));
    } catch (e) {
      console.warn(`AgentSoul 重取引擎状态出错：${mapError(e as Error).message}`);
    }
  }

  /** 引擎事件循环：nextBatch(64, 1000) 一批批取，分发进 EngineBus；stopEvents() 后最多 1 秒退出。 */
  private async eventLoop(gen: number): Promise<void> {
    while (this.eventsRunning && gen === this.eventsGeneration) {
      let batch: EngineEvent[] = [];
      try {
        batch = await this.events.nextBatch(64, BigInt(1000));
      } catch (e) {
        console.warn(`AgentSoul 取引擎事件出错：${(e as Error).message}`);
        await sleep(1000);
        continue;
      }
      // 已经取到手的照样分发（几个循环同时取时各自拿到的不重复，不会重复分发）
      let pendingDirty = false;
      for (const ev of batch) {
        try {
          if (this.dispatchEvent(ev)) {
            pendingDirty = true;
          }
        } catch (e) {
          console.warn(`AgentSoul 分发引擎事件出错：${(e as Error).message}`);
        }
      }
      if (pendingDirty) {
        this.publishPendingNow();
      }
      this.checkDropped();
    }
  }

  /** 分发一个引擎事件；返回 true 表示待续跑数可能变了（回合开始 / 结束、心跳之后要重取）。 */
  private dispatchEvent(ev: EngineEvent): boolean {
    switch (ev.tag) {
      case 'TurnStarted': {
        noteTurnStarted(activeTurn(ev.brief), Date.now());
        return true;
      }
      case 'TurnFinished': {
        reportTurnEnded(ev.turnId, endOf(endKind(ev.outcome), ''), 0, '', TurnOriginKind.User);
        return true;
      }
      case 'Heartbeat': {
        return true;
      }
      case 'InboxChanged': {
        publishInboxUnread(ev.unread);
        return false;
      }
      case 'ReadOnly': {
        const st = ev.state;
        publishReadOnly(st !== undefined ? readOnlyInfo(st) : null);
        return false;
      }
      case 'Attention': {
        publishAttention(attentionEvent(ev.item));
        return false;
      }
      default:
        // Doctor（体检报告）总线暂不转发；不认识的变体安全跳过，不抛、不打断循环。FFI 17 的 MemoryRecall 在这里接（若引擎事件也加）。
        return false;
    }
  }

  private publishPendingNow(): void {
    try {
      publishPending(this.engine.pendingResolutions().length);
    } catch (e) {
      console.warn(`AgentSoul 取待续跑数出错：${(e as Error).message}`);
    }
  }

  /** 队列满了丢过事件：按同步方法重取一次状态，免得只读、未读、在跑的回合对不上。 */
  private checkDropped(): void {
    try {
      const d = Number(this.events.dropped());
      if (d > this.lastDropped) {
        this.lastDropped = d;
        this.refreshEvents();
      }
    } catch (e) {
      console.warn(`AgentSoul 读丢弃数出错：${(e as Error).message}`);
    }
  }

  // —— 关于 ——

  async about(): Promise<AboutInfo> {
    return this.wrap<AboutInfo>(() => {
      const i = this.engine.info();
      const x: AboutInfo = { coreVersion: i.coreVersion, ffiApiVersion: i.ffiApiVersion, gitRev: i.gitRev, engineKind: this.kind };
      return x;
    });
  }
}

async function appVersion(): Promise<string> {
  try {
    const info = await bundleManager.getBundleInfoForSelf(bundleManager.BundleFlag.GET_BUNDLE_INFO_DEFAULT);
    return info.versionName;
  } catch (e) {
    return '0';
  }
}

/**
 * 打开真引擎：加载原生库 → 取数据密钥（HUKS）→ memoryKeyCipher → SoulEngine.open。
 * 数据根 filesDir/agentsoul，缓存 cacheDir/agentsoul。同一个数据根只能开一次（第二次报 Busy(ENGINE_OPEN)）。
 */
let nativeLoaded: boolean = false;

export async function openLiveEngine(ctx: common.UIAbilityContext): Promise<LiveEngine> {
  // 「重试」会再走一遍这里：原生库只加载一次
  if (!nativeLoaded) {
    uniffiLoad();
    nativeLoaded = true;
  }
  // 可重试的密钥柜错误（HUKS 暂时出错等）直接抛出：旧文件没动，界面给「重试」
  const dataKey = await loadOrCreateDataKey(ctx.filesDir);
  if (dataKey.replaced) {
    setVaultNotice('密钥柜确定解不开了（包装密钥丢失或文件损坏），已经换了一把新的：之前存的 API Key 要重新输入。旧文件已改名留底。');
  }
  const dataRoot = `${ctx.filesDir}/agentsoul`;
  const cacheDir = `${ctx.cacheDir}/agentsoul`;
  ensureDir(dataRoot);
  ensureDir(cacheDir);
  const config: EngineConfig = {
    dataRoot: dataRoot,
    cacheDir: cacheDir,
    appVersion: await appVersion(),
    deviceModel: deviceInfo.productModel,
    androidApi: 0,
    locale: i18n.System.getSystemLocale(),
    debugTools: false
  };
  try {
    const cipher = memoryKeyCipher(dataKey.key);
    // memoryKeyCipher 已经拷走并会在释放时清零；这里的副本也清掉
    dataKey.key.fill(0);
    const events = new EngineEventQueue();
    const engine = SoulEngine.open(config, cipher, events.events());
    return new LiveEngine(engine, events);
  } catch (e) {
    dataKey.key.fill(0);
    throw mapError(e as Error);
  }
}
