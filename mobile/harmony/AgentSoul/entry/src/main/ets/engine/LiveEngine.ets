// 真引擎：把 @agentsoul/soulcore（UniFFI 生成的 ArkTS 绑定，FFI 17）转成界面用的 EngineApi。
// ArkTS 只有一个 JS 线程，Rust 不能在别的线程上同步调 JS，所以照 UI-CONTRACT §1.16：
// - 加密器用 Rust 实现的 memoryKeyCipher(数据密钥)，数据密钥由 KeyVault 用 HUKS 保管；
// - 引擎事件用 EngineEventQueue().events()，不自己实现 EngineEvents；startEvents() 起一个循环
//   nextBatch(64, 1000)，把事件分发进 EngineBus（只读、未读、待续跑、attention、回合开始 / 结束、体检报告），stopEvents() 停；
// - 回合用 TurnEventQueue：observer() 交给 startTurn / attachObserver，循环 nextBatch(64, 1000) 直到拿到 Finished，
//   再推给界面；接回（attachTurn）、续跑（resolveInterrupted）、继续执行（continueTurn）都新建一个队列再 attachObserver。
// - 重启（FFI 17 §1.17 H）：reopen() 先 shutdown 旧引擎再用同一套配置、同一个加密器、新的事件队列 open，
//   两步之间不让出 JS 线程；LiveEngine 对象本身不换，界面手里的 getEngine() 结果照样能用。
// - 远程灵魂（FFI 18 §1.18）：remoteConnect 时新建 RemoteEventQueue，observer() 交给引擎，拉取循环把 11 种事件
//   转成 App 类型交给 onRemoteEvent 登记的监听者；remote* 的错误翻成 RemoteError（带类别和原始码）。
// 错误翻成一句人话（同安卓 EngineVm.describe）。u64 在绑定里是 bigint，这里转成 number（行号、帧号、时间戳都远小于 2^53）。
// 绑定不生成默认实参：带默认值的参数（exportBundle 的 label、continueTurn 的 maxSteps、shutdown 的 timeoutMs）
// 和带默认值的非可空记录字段（EchoQuery.surfaces / kinds / limit / fresh、RequestQuery.limit / failedOnly、
// HuanqiSettings 的 FFI 17 新字段）这里一律显式给值。
import common from '@ohos.app.ability.common';
import bundleManager from '@ohos.bundle.bundleManager';
import deviceInfo from '@ohos.deviceInfo';
import fs from '@ohos.file.fs';
import i18n from '@ohos.i18n';
import {
  ApiTtsSettings,
  BlindspotView,
  CompileManifestView,
  FocusConstraint,
  FocusFile,
  FocusNote,
  FocusPinInput,
  FocusPinKind,
  FocusStateView,
  CheckpointDiff,
  CheckpointInfo,
  DiffPreview,
  EchoExplain,
  EchoTemporal,
  RewindMark,
  WatchdogVitals,
  ApprovalDecision,
  ArkRestoreReport,
  ArkVerifyReport,
  AskAnswer,
  AttentionItem,
  AttentionKind,
  AutonomySettings,
  AutonomyStatus,
  BreezeBlueSettings,
  BundleKind,
  CapabilityLevel,
  CheckItem,
  CheckStatus,
  CipherError,
  CompactReport,
  ContextLevel,
  ContextVitals,
  DeleteConfirm,
  DiagFinding,
  DiagKind,
  Diagnosis,
  DoctorMode,
  DoctorReport,
  EchoHit,
  EchoOpenKind,
  EchoOpened,
  EchoQuery,
  EchoResult,
  EchoSegment,
  EchoSurface,
  ElicitationAction,
  EngineConfig,
  EngineEvent,
  EngineEventQueue,
  ExportReport,
  FrameView,
  HeartbeatOutcome,
  HeartbeatTrigger,
  HuanqiSettings,
  ImageInput,
  InboxFilter,
  InboxItem,
  InboxStatus,
  InterruptAction,
  InterruptKind,
  InterruptedTurn,
  KeyState,
  LayerStatus,
  LinkKind,
  LinkTarget,
  LedgerDraft,
  LedgerEntryView,
  LedgerQuery,
  LedgerStats,
  LlmReadiness,
  LocalTtsSettings,
  MemoryRecall,
  ModelPrice,
  ModelProfileView,
  ModelSelection,
  NotifyCue,
  NotifyEventSettings,
  NotifyKind,
  NotifySettings,
  OnboardingAnswers,
  PlatformStatus,
  PriceSource,
  ProbeInput,
  ProviderInput,
  ProviderView,
  QuietHours,
  ReadOnlyLevel,
  ReadOnlyState,
  RemoteAuth,
  RemoteChoice,
  RemoteConfig,
  RemoteConfigOption,
  RemoteElicitation,
  RemoteEvent,
  RemoteEventQueue,
  RemoteInfo,
  RemoteItem,
  RemoteItemKind,
  RemotePermission,
  RemotePlanEntry,
  RemoteProtection,
  RemoteSessionInfo,
  RemoteSessionPage,
  RemoteState,
  RemoteStatus,
  RemoteTurnEnd,
  RemoteUsage,
  RequestEvent,
  RequestQuery,
  SearchMode,
  SecretCipher,
  SecretFinding,
  SendPhase,
  SessionFilter,
  SessionSummary,
  ShutdownReport,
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
  SpendSummary,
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
  TypeCount,
  UsageGroup,
  UsageOverview,
  UsageRange,
  UsageRow,
  UsageTotals,
  UsageView,
  UserInput,
  WindowSource,
  memoryKeyCipher,
  uniffiLoad,
  EmotionPresetInfo,
  EmotionStateView,
  HygieneCounts,
  HygieneEntry,
  HygieneSample
} from '@agentsoul/soulcore';
import {
  AboutInfo,
  ActiveTurn,
  ApiTtsConfig,
  AppStatus,
  ArkRestoreInfo,
  ArkVerifyInfo,
  AskReply,
  AskReplyKind,
  AttentionEvent,
  AttentionType,
  AudioFormatKind,
  AutonomyConfig,
  AutonomyResult,
  AutonomyStatusInfo,
  BreezeBlueConfig,
  BundleType,
  CheckItemInfo,
  CompactResult,
  ContextLevelKind,
  ContextSlotsInfo,
  ContextVitalsInfo,
  DiagFindingInfo,
  DiagType,
  DiagnosisInfo,
  DoctorModeKind,
  DoctorReportInfo,
  ECHO_DEFAULT_LIMIT,
  ElicitReply,
  EchoHitItem,
  EchoOpenedInfo,
  EchoQueryInput,
  EchoResultInfo,
  EchoSegmentItem,
  EchoSurfaceKind,
  EchoTargetKind,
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
  HuanqiConfig,
  ImageBytes,
  InboxEntry,
  InboxState,
  KeyStatus,
  LayerStatusInfo,
  LedgerBatch,
  LedgerDraftInput,
  LedgerFilter,
  LedgerRow,
  LedgerStatsInfo,
  LocalTtsConfig,
  MODEL_NO_VISION_TEXT,
  MemoryRecallInfo,
  ModelChoice,
  ModelPriceInfo,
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
  PriceSourceKind,
  ProbeOutcome,
  ProviderCheckResult,
  ProviderDraft,
  ProviderItem,
  QuietHoursInfo,
  ReadOnlyInfo,
  ReadOnlyKind,
  Readiness,
  RemoteAuthInput,
  RemoteChoiceInfo,
  RemoteConfigInfo,
  RemoteElicitationInfo,
  RemoteError,
  RemoteErrorInfo,
  RemoteExtInfo,
  RemoteFailKind,
  RemoteHello,
  RemoteItemType,
  RemoteLinkState,
  RemoteLinkStatus,
  RemoteListener,
  RemoteLoadInfo,
  RemoteOptionInfo,
  RemotePermissionInfo,
  RemotePlanStep,
  RemoteProtectionKind,
  RemoteSessionBatch,
  RemoteSessionItem,
  RemoteTimelineEntry,
  RemoteTurnEndInfo,
  RemoteUsageInfo,
  ReopenInfo,
  RequestEventInfo,
  RequestQueryInput,
  ResolveAction,
  SearchModeKind,
  SecretHit,
  SessionItem,
  SoundModeKind,
  SpendSummaryInfo,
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
  TypeCountInfo,
  UpdateKind,
  UsageGroupKind,
  UsageInfo,
  UsageOverviewInfo,
  UsageRangeInput,
  UsageRowInfo,
  UsageTotalsInfo,
  WindowSourceKind,
  checkImages,
  checkMaxSteps,
  endOf,
  imageMediaType,
  phaseOf,
  validateAutonomyConfig,
  CheckpointCompareInfo,
  CheckpointItem,
  CheckpointPreviewItem,
  EchoWhyInfo,
  EchoWindowInfo,
  KindCount,
  RewindNoteInfo,
  RewindOutcomeInfo,
  RewindTicketInfo,
  WatchdogInfo,
  BlindspotItem,
  BlindspotSummary,
  CompileStep,
  FocusConstraintItem,
  FocusFileItem,
  FocusGoalItem,
  FocusInfo,
  FocusNoteItem,
  FocusPinRequest,
  FocusPinWhat,
  FocusStepItem,
  EmotionInfo,
  EmotionPresetItem,
  HygieneEntryItem,
  HygieneSampleItem,
  HygieneScanInfo,
  HygieneTally
} from './EngineApi';
import { StageMood } from '../stage/logic/StageMood';
import { EmotionTint } from '../stage/logic/EmotionTint';
import {
  noteTurnStarted,
  publishAttention,
  publishDoctor,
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

/**
 * 远程方法（remote*）的错误 → RemoteError：带上异常类别和原始的 code / detail / status / what，
 * 界面按 §1.18 G 翻成人话（view/remote/RemoteSoulStore 的 remoteErrorText）。
 */
function remoteFail(e: Error): EngineError {
  if (e instanceof EngineError) {
    return e as EngineError;
  }
  if (!(e instanceof SoulError)) {
    return mapError(e);
  }
  const se = e as SoulError;
  const base = describeSoul(se);
  const pl = se.payload;
  if (pl instanceof SoulErrorInvalidPayload) {
    const x = pl as SoulErrorInvalidPayload;
    return new RemoteError(base.message, RemoteFailKind.Invalid, x.code, x.field, x.detail, 0, '');
  }
  if (pl instanceof SoulErrorGatePayload) {
    const x = pl as SoulErrorGatePayload;
    return new RemoteError(base.message, RemoteFailKind.Gate, x.code, '', x.detail, 0, '');
  }
  if (pl instanceof SoulErrorNotConfiguredPayload) {
    const x = pl as SoulErrorNotConfiguredPayload;
    return new RemoteError(base.message, RemoteFailKind.NotConfigured, x.code, '', x.detail, 0, '');
  }
  if (pl instanceof SoulErrorBusyPayload) {
    const x = pl as SoulErrorBusyPayload;
    return new RemoteError(base.message, RemoteFailKind.Busy, x.code, '', x.detail, 0, '');
  }
  if (pl instanceof SoulErrorReadOnlyPayload) {
    const x = pl as SoulErrorReadOnlyPayload;
    return new RemoteError(base.message, RemoteFailKind.ReadOnly, x.code, '', x.detail, 0, '');
  }
  if (pl instanceof SoulErrorNotFoundPayload) {
    const x = pl as SoulErrorNotFoundPayload;
    return new RemoteError(base.message, RemoteFailKind.NotFound, 'NOT_FOUND', '', '', 0, x.what);
  }
  if (pl instanceof SoulErrorNetworkPayload) {
    const x = pl as SoulErrorNetworkPayload;
    const after = x.phase === SendPhase.AfterSend;
    return new RemoteError(base.message, after ? RemoteFailKind.NetworkAfterSend : RemoteFailKind.NetworkBeforeSend,
      base.code, '', x.detail, 0, '');
  }
  if (pl instanceof SoulErrorHttpPayload) {
    const x = pl as SoulErrorHttpPayload;
    return new RemoteError(base.message, RemoteFailKind.Http, base.code, '', x.detail, x.status, '');
  }
  if (pl instanceof SoulErrorTlsPayload) {
    const x = pl as SoulErrorTlsPayload;
    return new RemoteError(base.message, RemoteFailKind.Tls, base.code, '', x.detail, 0, '');
  }
  if (pl instanceof SoulErrorCancelledPayload) {
    return new RemoteError(base.message, RemoteFailKind.Cancelled, base.code, '', '', 0, '');
  }
  return new RemoteError(base.message, RemoteFailKind.Other, base.code, base.field, '', 0, '');
}

// —— 远程灵魂的转换（FFI 18，§1.18）：u64 转 number，可选字段原样带过去 ——

function remoteLinkState(s: RemoteState): RemoteLinkState {
  if (s === RemoteState.Connecting) {
    return RemoteLinkState.Connecting;
  }
  if (s === RemoteState.Connected) {
    return RemoteLinkState.Connected;
  }
  if (s === RemoteState.Reconnecting) {
    return RemoteLinkState.Reconnecting;
  }
  if (s === RemoteState.Paused) {
    return RemoteLinkState.Paused;
  }
  return RemoteLinkState.Disconnected;
}

function remoteProtectionKind(p: RemoteProtection | undefined): RemoteProtectionKind | undefined {
  if (p === undefined) {
    return undefined;
  }
  if (p === RemoteProtection.Plaintext) {
    return RemoteProtectionKind.Plaintext;
  }
  if (p === RemoteProtection.Pinned) {
    return RemoteProtectionKind.Pinned;
  }
  return RemoteProtectionKind.PublicCa;
}

function remoteLinkStatus(s: RemoteStatus): RemoteLinkStatus {
  const x: RemoteLinkStatus = {
    state: remoteLinkState(s.state),
    url: s.url,
    plaintext: s.plaintext,
    protection: remoteProtectionKind(s.protection),
    agentName: s.agentName,
    agentVersion: s.agentVersion,
    lastOkAt: s.lastOkAt,
    errorCode: s.errorCode,
    errorDetail: s.errorDetail,
    retryInMs: optNum(s.retryInMs),
    currentSessionId: s.currentSessionId
  };
  return x;
}

function remoteHello(i: RemoteInfo): RemoteHello {
  const raw = i.ext;
  let ext: RemoteExtInfo | undefined = undefined;
  if (raw !== undefined) {
    const v: RemoteExtInfo = { version: raw.version, methods: raw.methods.slice(), notifications: raw.notifications.slice() };
    ext = v;
  }
  const x: RemoteHello = {
    agentName: i.agentName,
    agentTitle: i.agentTitle,
    agentVersion: i.agentVersion,
    protocolVersion: i.protocolVersion,
    loadSession: i.loadSession,
    listSessions: i.listSessions,
    resume: i.resume,
    images: i.images,
    ext: ext
  };
  return x;
}

function remoteSessionItem(s: RemoteSessionInfo): RemoteSessionItem {
  const x: RemoteSessionItem = { sessionId: s.sessionId, cwd: s.cwd, title: s.title, updatedAt: s.updatedAt };
  return x;
}

function remoteSessionBatch(p: RemoteSessionPage): RemoteSessionBatch {
  const x: RemoteSessionBatch = {
    items: p.items.map((s: RemoteSessionInfo) => remoteSessionItem(s)),
    nextCursor: p.nextCursor
  };
  return x;
}

function remoteItemType(k: RemoteItemKind): RemoteItemType {
  if (k === RemoteItemKind.User) {
    return RemoteItemType.User;
  }
  if (k === RemoteItemKind.Thought) {
    return RemoteItemType.Thought;
  }
  if (k === RemoteItemKind.Tool) {
    return RemoteItemType.Tool;
  }
  return RemoteItemType.Agent;
}

function remoteEntry(i: RemoteItem): RemoteTimelineEntry {
  const x: RemoteTimelineEntry = {
    key: i.key,
    kind: remoteItemType(i.kind),
    text: i.text,
    seq: optNum(i.seq),
    attachments: i.attachments,
    pointers: i.pointers.slice(),
    toolTitle: i.toolTitle,
    toolKind: i.toolKind,
    toolStatus: i.toolStatus
  };
  return x;
}

function remotePlanStep(e: RemotePlanEntry): RemotePlanStep {
  const x: RemotePlanStep = { content: e.content, priority: e.priority, status: e.status };
  return x;
}

function remoteUsageInfo(u: RemoteUsage): RemoteUsageInfo {
  const x: RemoteUsageInfo = {
    used: Number(u.used),
    size: Number(u.size),
    costAmount: u.costAmount,
    costCurrency: u.costCurrency
  };
  return x;
}

function remoteChoiceInfo(c: RemoteChoice): RemoteChoiceInfo {
  const x: RemoteChoiceInfo = { value: c.value, name: c.name, description: c.description, group: c.group };
  return x;
}

function remoteOptionInfo(o: RemoteConfigOption): RemoteOptionInfo {
  const x: RemoteOptionInfo = {
    id: o.id,
    name: o.name,
    description: o.description,
    category: o.category,
    kind: o.kind,
    current: o.current,
    choices: o.choices.map((c: RemoteChoice) => remoteChoiceInfo(c))
  };
  return x;
}

function remoteConfigInfo(c: RemoteConfig): RemoteConfigInfo {
  const x: RemoteConfigInfo = {
    options: c.options.map((o: RemoteConfigOption) => remoteOptionInfo(o)),
    modelOptionId: c.modelOptionId,
    thoughtLevelOptionId: c.thoughtLevelOptionId,
    mode: c.mode
  };
  return x;
}

function remotePermissionInfo(r: RemotePermission): RemotePermissionInfo {
  const x: RemotePermissionInfo = {
    requestKey: r.requestKey,
    title: r.title,
    toolKind: r.toolKind,
    toolKey: r.toolKey,
    level: r.level,
    canAllow: r.canAllow,
    canReject: r.canReject
  };
  return x;
}

function remoteElicitationInfo(r: RemoteElicitation): RemoteElicitationInfo {
  const x: RemoteElicitationInfo = {
    requestKey: r.requestKey,
    message: r.message,
    mode: r.mode,
    schemaJson: r.schemaJson,
    url: r.url,
    toolKey: r.toolKey
  };
  return x;
}

function remoteTurnEndInfo(t: RemoteTurnEnd): RemoteTurnEndInfo {
  const raw = t.error;
  let err: RemoteErrorInfo | undefined = undefined;
  if (raw !== undefined) {
    const v: RemoteErrorInfo = { code: raw.code, detail: raw.detail };
    err = v;
  }
  const x: RemoteTurnEndInfo = {
    sessionId: t.sessionId,
    requestId: t.requestId,
    stopReason: t.stopReason,
    error: err,
    unconfirmed: t.unconfirmed
  };
  return x;
}

function elicitationAction(a: ElicitReply): ElicitationAction {
  if (a === ElicitReply.Accept) {
    return ElicitationAction.Accept;
  }
  if (a === ElicitReply.Decline) {
    return ElicitationAction.Decline;
  }
  return ElicitationAction.Cancel;
}

/** 一条远程事件队列的拉取循环的开关。 */
class RemotePump {
  queue: RemoteEventQueue;
  /** 停了：剩下的事件取完、照常分发后退出，再释放队列。 */
  stopped: boolean = false;
  /** 上次看到的「队列满了丢掉的事件数」。 */
  lastDropped: number = 0;

  constructor(queue: RemoteEventQueue) {
    this.queue = queue;
  }
}

/** 停掉的远程队列最多再取几轮（每轮 256 条）。 */
const REMOTE_DRAIN_ROUNDS: number = 20;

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

function modelChoice(m: ModelSelection): ModelChoice {
  const x: ModelChoice = { provider: m.provider, model: m.model, reasoningEffort: m.reasoningEffort };
  return x;
}

function session(s: SessionSummary): SessionItem {
  const m = s.model;
  const x: SessionItem = {
    id: s.sessionId,
    title: s.title,
    updatedAt: Number(s.updatedAt),
    frames: Number(s.frames),
    archived: s.archived,
    activeTurn: s.activeTurn,
    model: m !== undefined ? modelChoice(m) : undefined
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
    images: f.images,
    reasoning: f.reasoning,
    rewoundAway: f.rewoundAway,
    rewind: f.rewind !== undefined ? rewindNote(f.rewind) : undefined
  };
  return x;
}

// —— FFI 20（§1.20）的转换 ——

function focusInfo(s: FocusStateView): FocusInfo {
  const g = s.goal;
  const st = s.currentStep;
  let goal: FocusGoalItem | undefined = undefined;
  if (g !== undefined) {
    const gi: FocusGoalItem = { pinId: g.pinId, text: g.text, source: g.source, pinned: g.pinned };
    goal = gi;
  }
  let step: FocusStepItem | undefined = undefined;
  if (st !== undefined) {
    const si: FocusStepItem = { title: st.title, status: st.status, completed: st.completed, total: st.total };
    step = si;
  }
  const x: FocusInfo = {
    goal: goal,
    constraints: s.constraints.map((c: FocusConstraint) => {
      const y: FocusConstraintItem = { pinId: c.pinId, text: c.text, source: c.source, reference: c.reference, pinned: c.pinned };
      return y;
    }),
    activeFiles: s.activeFiles.map((f: FocusFile) => {
      const y: FocusFileItem = { pinId: f.pinId, path: f.path, op: f.op, pinned: f.pinned, touchedAt: Number(f.touchedAt) };
      return y;
    }),
    currentStep: step,
    notes: s.notes.map((n: FocusNote) => {
      const y: FocusNoteItem = { pinId: n.pinId, text: n.text };
      return y;
    }),
    updatedAt: s.updatedAt,
    renderTokens: s.renderTokens,
    truncated: s.truncated
  };
  return x;
}

function focusKindOf(k: FocusPinWhat): FocusPinKind {
  if (k === FocusPinWhat.Goal) {
    return FocusPinKind.Goal;
  }
  if (k === FocusPinWhat.Constraint) {
    return FocusPinKind.Constraint;
  }
  if (k === FocusPinWhat.File) {
    return FocusPinKind.File;
  }
  return FocusPinKind.Note;
}

function blindspotItem(b: BlindspotView): BlindspotItem {
  const x: BlindspotItem = {
    topic: b.topic,
    status: b.status,
    abstainCount: b.abstainCount,
    lastReason: b.lastReason,
    firstSeenAt: b.firstSeenAt,
    lastAbstainAt: b.lastAbstainAt,
    resolvedAt: b.resolvedAt,
    resolvedByPtr: b.resolvedByPtr,
    samples: b.samples
  };
  return x;
}

function compileStep(m: CompileManifestView): CompileStep {
  const x: CompileStep = {
    manifestId: m.manifestId,
    step: m.step,
    anchorSeq: m.anchorSeq !== undefined ? Number(m.anchorSeq) : undefined,
    at: m.at,
    model: m.model,
    staticCore: Number(m.staticCore),
    focusState: Number(m.focusState),
    compiledMemory: Number(m.compiledMemory),
    hotDialog: Number(m.hotDialog),
    currentInput: Number(m.currentInput),
    total: Number(m.total),
    budget: Number(m.budget),
    prefixStable: m.prefixStable,
    prefixMatchRatio: m.prefixMatchRatio,
    breakReason: m.breakReason,
    cacheReadTokens: Number(m.cacheReadTokens),
    cacheWriteTokens: Number(m.cacheWriteTokens),
    trimmedRounds: m.trimmedRounds,
    trimmedMaterials: m.trimmedMaterials,
    stepMaskedResults: m.stepMaskedResults,
    stepMaskSavedTokens: Number(m.stepMaskSavedTokens)
  };
  return x;
}
// —— FFI 19（§1.19）的转换 ——

function rewindNote(m: RewindMark): RewindNoteInfo {
  const x: RewindNoteInfo = {
    targetCheckpointId: m.targetCheckpointId,
    label: m.label,
    hiddenFrames: m.hiddenFrames,
    safetyCheckpointId: m.safetyCheckpointId
  };
  return x;
}

function echoWhy(e: EchoExplain): EchoWhyInfo {
  const x: EchoWhyInfo = {
    matchKind: e.matchKind,
    matchedTerms: e.matchedTerms,
    totalTerms: e.totalTerms,
    matchedTermList: e.matchedTermList,
    lexicalScore: e.lexicalScore,
    temporalBoost: e.temporalBoost,
    temporalReason: e.temporalReason,
    rank: e.rank,
    channels: e.channels
  };
  return x;
}

function echoWindow(w: EchoTemporal): EchoWindowInfo {
  const x: EchoWindowInfo = {
    startMs: w.startMs !== undefined ? Number(w.startMs) : undefined,
    endMs: w.endMs !== undefined ? Number(w.endMs) : undefined,
    direction: w.direction,
    phrases: w.phrases
  };
  return x;
}

function watchdogInfo(w: WatchdogVitals): WatchdogInfo {
  const x: WatchdogInfo = {
    enabled: w.enabled,
    nudgeCount: w.nudgeCount,
    maxNudges: w.maxNudges,
    noProgressSteps: w.noProgressSteps,
    lastSignal: w.lastSignal,
    lastSummary: w.lastSummary
  };
  return x;
}

function checkpointItem(c: CheckpointInfo): CheckpointItem {
  const x: CheckpointItem = {
    checkpointId: c.checkpointId,
    seq: Number(c.seq),
    createdAt: c.createdAt,
    kind: c.kind,
    reason: c.reason,
    label: c.label,
    frameCount: c.frameCount,
    estimatedTokens: Number(c.estimatedTokens),
    current: c.current
  };
  return x;
}

function kindCounts(m: Map<string, number>): KindCount[] {
  const out: KindCount[] = [];
  m.forEach((count: number, kind: string) => {
    const k: KindCount = { kind: kind, count: count };
    out.push(k);
  });
  return out;
}

function checkpointCompare(d: CheckpointDiff): CheckpointCompareInfo {
  const x: CheckpointCompareInfo = {
    fromId: d.fromId,
    toId: d.toId,
    fromFrames: d.from.frameCount,
    fromTokens: Number(d.from.estimatedTokens),
    toFrames: d.to.frameCount,
    toTokens: Number(d.to.estimatedTokens),
    deltaFrames: Number(d.deltaFrames),
    deltaTokens: Number(d.deltaTokens),
    addedKinds: kindCounts(d.addedKinds),
    removedKinds: kindCounts(d.removedKinds),
    addedPreviews: d.addedPreviews.map((p: DiffPreview) => {
      const y: CheckpointPreviewItem = { seq: Number(p.seq), kind: p.kind, preview: p.preview };
      return y;
    })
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
    level: levelText(e.level),
    batch: e.batch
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
    calls: u.calls,
    cacheWriteTokens: Number(u.cacheWriteTokens),
    cacheMissTokens: Number(u.cacheMissTokens)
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
          expiresInSec: ev.request.expiresInSec,
          reason: optText(ev.request.reason)
        }
      };
      return u;
    }
    case 'Usage': {
      const u: TurnUpdate = { kind: UpdateKind.Usage, usage: usageInfo(ev.usage) };
      return u;
    }
    case 'MemoryRecall': {
      // FFI 17 主动想起：转成一条回合更新，界面在对话页显示线索（线索不落帧，界面自己留着）
      const u: TurnUpdate = { kind: UpdateKind.MemoryRecall, recall: memoryRecallInfo(ev.recall) };
      return u;
    }
    case 'Finished': {
      const u: TurnUpdate = { kind: UpdateKind.Finished, end: turnEnd(ev.summary) };
      return u;
    }
    default:
      // 不认识的变体（更新的内核加的）安全跳过，不抛、不打断拉取循环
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

function secretHits(list: SecretFinding[]): SecretHit[] {
  return list.map((f: SecretFinding) => {
    const h: SecretHit = { location: f.location, kind: f.kind };
    return h;
  });
}

function exportResult(r: ExportReport): ExportResult {
  const x: ExportResult = {
    path: r.blocked.length > 0 ? '' : r.path,
    files: r.files,
    bytes: Number(r.bytes),
    excluded: r.excluded.slice(),
    blocked: secretHits(r.blocked),
    manifestSha256: r.manifestSha256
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

// —— FFI 17 的转换 ——

/** 去掉首尾空白；空串、不填都当没有（引擎那边 null 和空串同义的字段用）。 */
function optText(s: string | null | undefined): string | undefined {
  if (s === undefined || s === null) {
    return undefined;
  }
  const t = s.trim();
  return t.length > 0 ? t : undefined;
}

/** u32 参数：小数向下取整，负数、NaN 当 0，超了按上限（绑定直接把 number 交给原生层，不替我们夹）。 */
function hygieneTally(c: HygieneCounts): HygieneTally {
  const x: HygieneTally = { injection: c.injection, secondhandTranscript: c.secondhandTranscript, duplicateLedger: c.duplicateLedger, manual: c.manual };
  return x;
}

function emotionInfo(s: EmotionStateView): EmotionInfo {
  const x: EmotionInfo = {
    valence: s.valence,
    arousal: s.arousal,
    intensity: s.intensity,
    dominant: s.dominant,
    dominantLabel: s.dominantLabel,
    preset: s.preset
  };
  return x;
}

function u32(n: number): number {
  if (!Number.isFinite(n) || n <= 0) {
    return 0;
  }
  return Math.min(4294967295, Math.floor(n));
}

/** 整数字段在绑定里是 u32 / u64：负数、小数到了原生层会被悄悄截断，先挡在这里（范围由引擎判）。 */
function checkWhole(field: string, v: number): void {
  if (!Number.isInteger(v) || v < 0) {
    throw new EngineError(`${field} 要是非负整数（收到 ${v}）`, 'INVALID_INPUT', field);
  }
}

function modelSelectionOf(c: ModelChoice): ModelSelection {
  const x: ModelSelection = { provider: c.provider, model: c.model, reasoningEffort: effortOrUndefined(c.reasoningEffort) };
  return x;
}

function echoSurfaceKind(s: EchoSurface): EchoSurfaceKind {
  if (s === EchoSurface.Ledger) {
    return EchoSurfaceKind.Ledger;
  }
  if (s === EchoSurface.Docs) {
    return EchoSurfaceKind.Docs;
  }
  return EchoSurfaceKind.Sessions;
}

function echoSurfaceOf(k: EchoSurfaceKind): EchoSurface {
  if (k === EchoSurfaceKind.Ledger) {
    return EchoSurface.Ledger;
  }
  if (k === EchoSurfaceKind.Docs) {
    return EchoSurface.Docs;
  }
  return EchoSurface.Sessions;
}

/** 界面的检索条件 → EchoQuery。枚举字段和带默认值的字段绑定里都要显式给（契约 §1.17「兼容规则」）。 */
function echoQueryOf(q: EchoQueryInput): EchoQuery {
  const surfaces: EchoSurfaceKind[] = q.surfaces !== undefined ? q.surfaces : [];
  const kinds: string[] = q.kinds !== undefined ? q.kinds : [];
  const x: EchoQuery = {
    query: q.query,
    surfaces: surfaces.map((s: EchoSurfaceKind) => echoSurfaceOf(s)),
    sessionId: optText(q.sessionId),
    mode: q.mode === SearchModeKind.Any ? SearchMode.Any : SearchMode.All,
    since: optText(q.since),
    until: optText(q.until),
    kinds: kinds.map((k: string) => k.trim()).filter((k: string) => k.length > 0),
    limit: q.limit !== undefined ? u32(q.limit) : ECHO_DEFAULT_LIMIT,
    fresh: q.fresh !== undefined ? q.fresh : true,
    // 白盒归因（FFI 19 §1.19 B）：ArkTS 里是必填，Rust 的默认值到不了这边
    explain: q.explain === true,
    // 内容面（FFI 20 §1.20 C）：同上，ArkTS 里必填
    includeInjected: q.includeInjected === true,
    includeTranscripts: q.includeTranscripts === true
  };
  return x;
}

function echoHitItem(h: EchoHit): EchoHitItem {
  const x: EchoHitItem = {
    ptr: h.ptr,
    surface: echoSurfaceKind(h.surface),
    sessionId: h.sessionId,
    sessionTitle: h.sessionTitle,
    seq: optNum(h.seq),
    row: optNum(h.row),
    kind: h.kind,
    t: h.t,
    snippet: h.snippet,
    score: h.score,
    archived: h.archived,
    origin: h.origin,
    explain: h.explain !== undefined ? echoWhy(h.explain) : undefined,
    contentClass: h.contentClass
  };
  return x;
}

function echoResultInfo(r: EchoResult): EchoResultInfo {
  const x: EchoResultInfo = {
    hits: r.hits.map((h: EchoHit) => echoHitItem(h)),
    indexedUnits: Number(r.indexedUnits),
    indexUpdatedAt: r.indexUpdatedAt,
    temporal: r.temporal !== undefined ? echoWindow(r.temporal) : undefined,
    verdict: r.verdict,
    verdictReason: r.verdictReason
  };
  return x;
}

function echoTargetKind(k: EchoOpenKind): EchoTargetKind {
  if (k === EchoOpenKind.Ledger) {
    return EchoTargetKind.Ledger;
  }
  if (k === EchoOpenKind.File) {
    return EchoTargetKind.File;
  }
  return EchoTargetKind.Frames;
}

function echoOpenedInfo(o: EchoOpened): EchoOpenedInfo {
  const x: EchoOpenedInfo = {
    ptr: o.ptr,
    kind: echoTargetKind(o.kind),
    source: o.source,
    archived: o.archived,
    segments: o.segments.map((s: EchoSegment) => {
      const seg: EchoSegmentItem = { ptr: s.ptr, label: s.label, text: s.text, focus: s.focus };
      return seg;
    }),
    truncated: o.truncated
  };
  return x;
}

function memoryRecallInfo(r: MemoryRecall): MemoryRecallInfo {
  const x: MemoryRecallInfo = {
    ptr: r.ptr,
    snippet: r.snippet,
    score: r.score,
    surface: echoSurfaceKind(r.surface),
    origin: r.origin,
    sessionId: r.sessionId,
    sessionTitle: r.sessionTitle,
    t: r.t
  };
  return x;
}

function huanqiConfig(s: HuanqiSettings): HuanqiConfig {
  const x: HuanqiConfig = {
    autoCompact: s.autoCompact,
    watermarkWarn: s.watermarkWarn,
    watermarkAlert: s.watermarkAlert,
    watermarkEmergency: s.watermarkEmergency,
    compactWatermark: s.compactWatermark,
    compactRatio: s.compactRatio,
    keepTailFrames: s.keepTailFrames,
    contextMaxTokens: Number(s.contextMaxTokens),
    turnFold: s.turnFold,
    processGuard: s.processGuard,
    maxSteps: s.maxSteps,
    loopRepeatLimit: s.loopRepeatLimit,
    parallelReadOnly: s.parallelReadOnly,
    budgetRatio: s.budgetRatio,
    checkpointModelFill: s.checkpointModelFill,
    checkpointKeepRelational: s.checkpointKeepRelational,
    stallDetect: s.stallDetect,
    stallThreshold: s.stallThreshold,
    containmentMin: s.containmentMin,
    recallEnabled: s.recallEnabled,
    recallMinScore: s.recallMinScore,
    recallDwellTurns: s.recallDwellTurns,
    recallCooldownTurns: s.recallCooldownTurns,
    watchdogEnabled: s.watchdogEnabled
  };
  return x;
}

/** 界面的换气设置 → HuanqiSettings（FFI 17 新字段在绑定里都是必填，整份给）。整数字段先查是不是非负整数。 */
function huanqiSettingsOf(c: HuanqiConfig): HuanqiSettings {
  checkWhole('keepTailFrames', c.keepTailFrames);
  checkWhole('contextMaxTokens', c.contextMaxTokens);
  checkWhole('maxSteps', c.maxSteps);
  checkWhole('loopRepeatLimit', c.loopRepeatLimit);
  checkWhole('stallThreshold', c.stallThreshold);
  checkWhole('recallDwellTurns', c.recallDwellTurns);
  checkWhole('recallCooldownTurns', c.recallCooldownTurns);
  const x: HuanqiSettings = {
    autoCompact: c.autoCompact,
    watermarkWarn: c.watermarkWarn,
    watermarkAlert: c.watermarkAlert,
    watermarkEmergency: c.watermarkEmergency,
    compactWatermark: c.compactWatermark,
    compactRatio: c.compactRatio,
    keepTailFrames: c.keepTailFrames,
    contextMaxTokens: BigInt(c.contextMaxTokens),
    turnFold: c.turnFold,
    processGuard: c.processGuard,
    maxSteps: c.maxSteps,
    loopRepeatLimit: c.loopRepeatLimit,
    parallelReadOnly: c.parallelReadOnly,
    budgetRatio: c.budgetRatio,
    checkpointModelFill: c.checkpointModelFill,
    checkpointKeepRelational: c.checkpointKeepRelational,
    stallDetect: c.stallDetect,
    stallThreshold: c.stallThreshold,
    containmentMin: c.containmentMin,
    recallEnabled: c.recallEnabled,
    recallMinScore: c.recallMinScore,
    recallDwellTurns: c.recallDwellTurns,
    recallCooldownTurns: c.recallCooldownTurns,
    watchdogEnabled: c.watchdogEnabled
  };
  return x;
}

function usageGroupOf(k: UsageGroupKind): UsageGroup {
  if (k === UsageGroupKind.Model) {
    return UsageGroup.Model;
  }
  if (k === UsageGroupKind.Provider) {
    return UsageGroup.Provider;
  }
  if (k === UsageGroupKind.Session) {
    return UsageGroup.Session;
  }
  if (k === UsageGroupKind.Origin) {
    return UsageGroup.Origin;
  }
  return UsageGroup.Day;
}

function usageTotalsInfo(t: UsageTotals): UsageTotalsInfo {
  const x: UsageTotalsInfo = {
    requests: Number(t.requests),
    failures: Number(t.failures),
    promptTokens: Number(t.promptTokens),
    completionTokens: Number(t.completionTokens),
    cachedTokens: Number(t.cachedTokens),
    cacheWriteTokens: Number(t.cacheWriteTokens),
    reasoningTokens: Number(t.reasoningTokens),
    cost: t.cost
  };
  return x;
}

function usageOverviewInfo(o: UsageOverview): UsageOverviewInfo {
  const x: UsageOverviewInfo = {
    totals: usageTotalsInfo(o.totals),
    rows: o.rows.map((r: UsageRow) => {
      const row: UsageRowInfo = { key: r.key, label: r.label, totals: usageTotalsInfo(r.totals) };
      return row;
    }),
    currency: o.currency,
    unpricedRequests: Number(o.unpricedRequests)
  };
  return x;
}

function requestEventInfo(e: RequestEvent): RequestEventInfo {
  const x: RequestEventInfo = {
    t: e.t,
    sessionId: e.sessionId,
    turnId: e.turnId,
    origin: turnOrigin(e.origin),
    provider: e.provider,
    model: e.model,
    promptTokens: Number(e.promptTokens),
    completionTokens: Number(e.completionTokens),
    cachedTokens: Number(e.cachedTokens),
    cacheWriteTokens: Number(e.cacheWriteTokens),
    reasoningTokens: Number(e.reasoningTokens),
    latencyMs: Number(e.latencyMs),
    ok: e.ok,
    errorCode: e.errorCode,
    cost: e.cost
  };
  return x;
}

function modelPriceInfo(p: ModelPrice): ModelPriceInfo {
  const x: ModelPriceInfo = {
    provider: p.provider,
    model: p.model,
    currency: p.currency,
    inputPerM: p.inputPerM,
    outputPerM: p.outputPerM,
    cachedInputPerM: p.cachedInputPerM,
    cacheWritePerM: p.cacheWritePerM,
    source: p.source === PriceSource.Preset ? PriceSourceKind.Preset : PriceSourceKind.User
  };
  return x;
}

/** setPricing 时 source 被引擎忽略，一律给 User。 */
function modelPriceOf(p: ModelPriceInfo): ModelPrice {
  const x: ModelPrice = {
    provider: p.provider,
    model: p.model,
    currency: p.currency,
    inputPerM: p.inputPerM,
    outputPerM: p.outputPerM,
    cachedInputPerM: p.cachedInputPerM,
    cacheWritePerM: p.cacheWritePerM,
    source: PriceSource.User
  };
  return x;
}

function spendSummaryInfo(s: SpendSummary): SpendSummaryInfo {
  const x: SpendSummaryInfo = { today: usageTotalsInfo(s.today), month: usageTotalsInfo(s.month), currency: s.currency };
  return x;
}

function bundleType(k: BundleKind): BundleType {
  if (k === BundleKind.MobileExport) {
    return BundleType.MobileExport;
  }
  if (k === BundleKind.DesktopLedgerJsonl) {
    return BundleType.DesktopLedgerJsonl;
  }
  return BundleType.Unknown;
}

function arkVerifyInfo(r: ArkVerifyReport): ArkVerifyInfo {
  const x: ArkVerifyInfo = {
    kind: bundleType(r.kind),
    ok: r.ok,
    label: r.label,
    createdAt: r.createdAt,
    files: r.files,
    bytes: Number(r.bytes),
    ledgerRows: Number(r.ledgerRows),
    sessions: r.sessions,
    manifestOk: r.manifestOk,
    problems: r.problems.slice(),
    blocked: secretHits(r.blocked)
  };
  return x;
}

function arkRestoreInfo(r: ArkRestoreReport): ArkRestoreInfo {
  const x: ArkRestoreInfo = {
    kind: bundleType(r.kind),
    dryRun: r.dryRun,
    importedRows: Number(r.importedRows),
    skippedRows: Number(r.skippedRows),
    restoredFiles: r.restoredFiles,
    restartRequired: r.restartRequired,
    backupPath: r.backupPath,
    problems: r.problems.slice()
  };
  return x;
}

function ledgerStatsInfo(s: LedgerStats): LedgerStatsInfo {
  const x: LedgerStatsInfo = {
    total: Number(s.total),
    local: Number(s.local),
    imported: Number(s.imported),
    byType: s.byType.map((t: TypeCount) => {
      const c: TypeCountInfo = { entryType: t.entryType, count: Number(t.count) };
      return c;
    }),
    firstT: s.firstT,
    lastT: s.lastT,
    openPromises: s.openPromises,
    openShelved: s.openShelved,
    staleOpen: s.staleOpen,
    currentLeadRow: optNum(s.currentLeadRow)
  };
  return x;
}

function doctorModeOf(k: DoctorModeKind): DoctorMode {
  return k === DoctorModeKind.Deep ? DoctorMode.Deep : DoctorMode.Fast;
}

function doctorReportInfo(r: DoctorReport): DoctorReportInfo {
  const x: DoctorReportInfo = {
    at: r.at,
    mode: r.mode === DoctorMode.Deep ? DoctorModeKind.Deep : DoctorModeKind.Fast,
    overall: stepLevel(r.overall),
    counts: { ok: r.counts.ok, warn: r.counts.warn, error: r.counts.error, pending: r.counts.pending, info: r.counts.info },
    ms: Number(r.ms),
    checks: r.checks.map((c: CheckItem) => {
      const item: CheckItemInfo = {
        id: c.id,
        label: c.label,
        status: stepLevel(c.status),
        detail: c.detail,
        evidence: c.evidence.slice(),
        deep: c.deep
      };
      return item;
    })
  };
  return x;
}

function diagnosisInfo(d: Diagnosis): DiagnosisInfo {
  const x: DiagnosisInfo = {
    checkId: d.checkId,
    says: d.says,
    means: d.means,
    locations: d.locations.slice(),
    fix: d.fix,
    lookAt: d.lookAt
  };
  return x;
}

function diagKindOf(k: DiagType): DiagKind {
  if (k === DiagType.Empty) {
    return DiagKind.Empty;
  }
  if (k === DiagType.Repeat) {
    return DiagKind.Repeat;
  }
  if (k === DiagType.Dup) {
    return DiagKind.Dup;
  }
  return DiagKind.Spin;
}

function diagType(k: DiagKind): DiagType {
  if (k === DiagKind.Empty) {
    return DiagType.Empty;
  }
  if (k === DiagKind.Repeat) {
    return DiagType.Repeat;
  }
  if (k === DiagKind.Dup) {
    return DiagType.Dup;
  }
  return DiagType.Spin;
}

function diagFindingInfo(f: DiagFinding): DiagFindingInfo {
  const x: DiagFindingInfo = {
    sessionId: f.sessionId,
    kind: diagType(f.kind),
    fromSeq: Number(f.fromSeq),
    toSeq: Number(f.toSeq),
    ptr: f.ptr,
    summary: f.summary,
    score: f.score,
    count: f.count,
    sample: f.sample,
    alive: f.alive
  };
  return x;
}

function layerStatusInfo(l: LayerStatus): LayerStatusInfo {
  const x: LayerStatusInfo = {
    id: l.id,
    name: l.name,
    health: stepLevel(l.health),
    summary: l.summary,
    checks: l.checks.slice(),
    authority: l.authority.slice()
  };
  return x;
}

function autonomyConfig(s: AutonomySettings): AutonomyConfig {
  const x: AutonomyConfig = {
    enabled: s.enabled,
    idleThresholdMinutes: s.idleThresholdMinutes,
    warmupMinutes: s.warmupMinutes,
    maxRunsPerDay: s.maxRunsPerDay,
    targetSession: s.targetSession
  };
  const q = s.quietHours;
  if (q !== undefined) {
    const h: QuietHoursInfo = { start: q.start, end: q.end };
    x.quietHours = h;
  }
  return x;
}

function autonomySettingsOf(c: AutonomyConfig): AutonomySettings {
  const x: AutonomySettings = {
    enabled: c.enabled,
    idleThresholdMinutes: c.idleThresholdMinutes,
    warmupMinutes: c.warmupMinutes,
    maxRunsPerDay: c.maxRunsPerDay,
    targetSession: optText(c.targetSession)
  };
  const q = c.quietHours;
  if (q !== undefined) {
    const h: QuietHours = { start: q.start, end: q.end };
    x.quietHours = h;
  }
  return x;
}

function autonomyStatusInfo(s: AutonomyStatus): AutonomyStatusInfo {
  const x: AutonomyStatusInfo = {
    enabled: s.enabled,
    decision: s.decision,
    reason: s.reason,
    runsToday: s.runsToday,
    dailyBudget: s.dailyBudget,
    lastAttemptAt: s.lastAttemptAt,
    lastSuccessAt: s.lastSuccessAt,
    targetSession: s.targetSession
  };
  return x;
}

/** 打开引擎时的换根说明（BootstrapReport.restoreNote）；读不到当没有。 */
function restoreNoteOf(e: SoulEngine): string | null {
  try {
    const n = e.bootstrapReport().restoreNote;
    return n !== undefined && n.length > 0 ? n : null;
  } catch (err) {
    console.warn(`AgentSoul 读首装报告出错：${(err as Error).message}`);
    return null;
  }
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

/** 重启时旧事件队列最多取几轮（每轮 256 条；队列容量本来就是 256）。 */
const DRAIN_ROUNDS: number = 4;
/** 重启后过多久释放旧事件队列：旧的事件循环手里那次 nextBatch 最多等 1 秒。 */
const RETIRE_QUEUE_MS: number = 3000;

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
  /** 打开引擎用的配置和加密器：reopen() 原样再用一次（加密器是 Rust 对象，交给 open 时绑定会复制句柄，这里的引用一直有效）。 */
  private config: EngineConfig;
  private cipher: SecretCipher;
  /** 最近一次打开时的换根说明。 */
  private restoreNote: string | null;
  /**
   * 远程灵魂的拉取循环（§1.18 F）：每次 remoteConnect 新建一个 RemoteEventQueue，把 observer() 交给引擎。
   * 连上以后旧的循环停掉（剩下的事件取完照常分发）；一般只有一个在跑。
   */
  private remotePumps: RemotePump[] = [];
  /** 远程事件的监听者（RemoteSoulStore）。引擎重启后照样有效：LiveEngine 对象本身不换。 */
  private remoteListeners: RemoteListener[] = [];

  constructor(engine: SoulEngine, events: EngineEventQueue, config: EngineConfig, cipher: SecretCipher) {
    this.engine = engine;
    this.events = events;
    this.config = config;
    this.cipher = cipher;
    this.restoreNote = restoreNoteOf(engine);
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

  async startTurn(sessionId: string, text: string, sink: TurnSink, images?: ImageBytes[],
    maxSteps?: number): Promise<TurnControl> {
    const imgs: ImageBytes[] = images !== undefined ? images : [];
    // 图片上限先在适配层查（说得清楚是哪一张、超了多少）；收不收图由引擎判（MODEL_NO_VISION）
    const bad = checkImages(imgs);
    if (bad.length > 0) {
      throw new EngineError(bad, 'INVALID_IMAGE', 'images');
    }
    // 本轮步数（FFI 17）：u32 到了原生层会被截断，先查是不是 0..500 的整数
    if (maxSteps !== undefined) {
      const badSteps = checkMaxSteps(maxSteps);
      if (badSteps.length > 0) {
        throw new EngineError(badSteps, 'INVALID_INPUT', 'maxSteps');
      }
    }
    const input: UserInput = { text: text, images: imgs.map((i: ImageBytes) => imageInput(i)), maxSteps: maxSteps };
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

  async continueTurn(sessionId: string, sink: TurnSink, maxSteps?: number): Promise<TurnControl | null> {
    if (maxSteps !== undefined) {
      const badSteps = checkMaxSteps(maxSteps);
      if (badSteps.length > 0) {
        throw new EngineError(badSteps, 'INVALID_INPUT', 'maxSteps');
      }
    }
    const startedMs = Date.now();
    let h: TurnHandle;
    try {
      h = this.engine.continueTurn(sessionId, maxSteps);
    } catch (e) {
      throw mapError(e as Error);
    }
    // 继续执行会先把末尾待处理的中断记成「续跑」：待续跑数可能变了
    this.publishPendingNow();
    // 同续跑：引擎先挂了空 observer，这里马上 attachObserver 换成新队列（同安卓 ChatViewModel.continueNow → adopt）
    return this.follow(h, sink, TurnOriginKind.User, startedMs, '');
  }

  // —— 会话级模型（FFI 17） ——

  async setSessionModel(sessionId: string, choice: ModelChoice | null): Promise<void> {
    const sel: ModelSelection | undefined = choice !== null ? modelSelectionOf(choice) : undefined;
    this.wrap<void>(() => {
      this.engine.setSessionModel(sessionId, sel);
    });
  }

  async sessionModel(sessionId: string): Promise<ModelChoice | null> {
    return this.wrap<ModelChoice | null>(() => {
      const m = this.engine.sessionModel(sessionId);
      return m !== undefined ? modelChoice(m) : null;
    });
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
          // 回合结束时内核顺带给的情绪（FFI 21 §1.21 B），更新灵境底色
          const emo = ev.summary.emotion;
          if (emo !== undefined) {
            const tint: EmotionTint = { valence: emo.valence, arousal: emo.arousal, dominant: emo.dominant };
            StageMood.setEmotion(tint);
          }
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

  async contextStats(sessionId: string): Promise<ContextSlotsInfo | null> {
    try {
      const s = this.engine.contextStats(sessionId);
      const r: ContextSlotsInfo = {
        persona: optNum(s.personaTokens),
        manual: optNum(s.manualTokens),
        index: optNum(s.indexTokens),
        tools: optNum(s.toolsTokens),
        body: optNum(s.bodyTokens),
        tail: optNum(s.tailTokens),
        cacheHitRatio: s.cacheHitRatio,
        cacheReadTokens: optNum(s.cacheReadTokens),
        cacheWriteTokens: optNum(s.cacheWriteTokens),
        breakReason: s.breakReason,
        prefixCacheBoundary: s.prefixCacheBoundary,
        stepMaskedResults: s.stepMaskedResults,
        stepMaskSavedTokens: Number(s.stepMaskSavedTokens),
        watchdog: s.watchdog !== undefined ? watchdogInfo(s.watchdog) : undefined
      };
      return r;
    } catch (e) {
      // 绑定里 contextStats 不抛；只有引擎关着（重启中）会出错，那就当没有
      return null;
    }
  }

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

  async huanqiSettings(): Promise<HuanqiConfig> {
    return this.wrap<HuanqiConfig>(() => huanqiConfig(this.engine.huanqiSettings()));
  }

  async setHuanqiSettings(settings: HuanqiConfig): Promise<HuanqiConfig> {
    // 范围由引擎判（Invalid 的 field 是字段名）；这里只挡负数、小数，免得到了原生层被截断
    const s = huanqiSettingsOf(settings);
    return this.wrap<HuanqiConfig>(() => huanqiConfig(this.engine.setHuanqiSettings(s)));
  }

  // —— FFI 20（§1.20） ——

  async focusState(sessionId: string): Promise<FocusInfo> {
    return this.wrap<FocusInfo>(() => focusInfo(this.engine.focusState(sessionId)));
  }

  async focusPin(sessionId: string, request: FocusPinRequest): Promise<FocusInfo> {
    const input: FocusPinInput = { kind: focusKindOf(request.kind), id: request.id, text: request.text, path: request.path };
    return this.wrap<FocusInfo>(() => focusInfo(this.engine.focusPin(sessionId, input)));
  }

  async focusUnpin(sessionId: string, pinId: string): Promise<FocusInfo> {
    return this.wrap<FocusInfo>(() => focusInfo(this.engine.focusUnpin(sessionId, pinId)));
  }

  async blindspots(limit: number): Promise<BlindspotSummary | null> {
    try {
      const o = this.engine.blindspots(u32(limit));
      const x: BlindspotSummary = {
        openCount: o.openCount,
        resolvedCount: o.resolvedCount,
        totalCount: o.totalCount,
        items: o.items.map((b: BlindspotView) => blindspotItem(b))
      };
      return x;
    } catch (e) {
      return null;
    }
  }

  async resolveBlindspot(topic: string, sourcePtr?: string): Promise<BlindspotItem | null> {
    return this.wrap<BlindspotItem | null>(() => {
      const r = this.engine.resolveBlindspot(topic, optText(sourcePtr));
      return r !== undefined ? blindspotItem(r) : null;
    });
  }

  async compileManifests(sessionId: string, limit: number): Promise<CompileStep[]> {
    return this.wrap<CompileStep[]>(() => this.engine.compileManifests(sessionId, u32(limit)).map((m: CompileManifestView) => compileStep(m)));
  }

  async remoteSyncInterval(): Promise<number> {
    try {
      return this.engine.remoteSyncInterval();
    } catch (e) {
      return 60;
    }
  }

  async setRemoteSyncInterval(secs: number): Promise<void> {
    return this.wrap<void>(() => this.engine.setRemoteSyncInterval(u32(secs)));
  }

  // —— FFI 21（§1.21）：扫描、净化是异步的，其余同步、会抛 ——

  async hygieneScan(limit: number): Promise<HygieneScanInfo | null> {
    try {
      const s = await this.engine.hygieneScan(u32(limit), undefined);
      const x: HygieneScanInfo = {
        scannedUnits: s.scannedUnits,
        findings: hygieneTally(s.findings),
        quarantined: hygieneTally(s.quarantined),
        samples: s.samples.map((p: HygieneSample) => {
          const y: HygieneSampleItem = { pointer: p.pointer, kind: p.kind, reason: p.reason, preview: p.preview };
          return y;
        }),
        nextCursor: s.nextCursor
      };
      return x;
    } catch (e) {
      return null;
    }
  }

  async hygienePurify(limit: number): Promise<number> {
    try {
      const r = await this.engine.hygienePurify(false, u32(limit));
      return r.added;
    } catch (e) {
      throw mapError(e as Error);
    }
  }

  async hygieneQuarantined(limit: number): Promise<HygieneEntryItem[]> {
    try {
      return this.engine.hygieneQuarantined(u32(limit)).map((h: HygieneEntry) => {
        const y: HygieneEntryItem = { pointer: h.pointer, kind: h.kind, reason: h.reason, quarantinedAt: h.quarantinedAt };
        return y;
      });
    } catch (e) {
      return [];
    }
  }

  async hygieneQuarantine(pointers: string[]): Promise<number> {
    return this.wrap<number>(() => this.engine.hygieneQuarantine(pointers, undefined).added);
  }

  async hygieneRestore(pointers: string[], all: boolean): Promise<number> {
    return this.wrap<number>(() => this.engine.hygieneRestore(pointers, all).restored);
  }

  async emotionState(): Promise<EmotionInfo | null> {
    try {
      return emotionInfo(this.engine.emotionState());
    } catch (e) {
      return null;
    }
  }

  async emotionPresets(): Promise<EmotionPresetItem[]> {
    try {
      return this.engine.emotionPresets().map((p: EmotionPresetInfo) => {
        const y: EmotionPresetItem = { code: p.code, label: p.label, description: p.description, current: p.current };
        return y;
      });
    } catch (e) {
      return [];
    }
  }

  async setEmotionPreset(code: string): Promise<void> {
    return this.wrap<void>(() => this.engine.setEmotionPreset(code));
  }

  // —— 检查点时间旅行（FFI 19，§1.19 A）：绑定里都是同步、会抛 ——

  async checkpoints(sessionId: string): Promise<CheckpointItem[]> {
    return this.wrap<CheckpointItem[]>(() => this.engine.checkpoints(sessionId).map((c: CheckpointInfo) => checkpointItem(c)));
  }

  async createCheckpoint(sessionId: string, label?: string): Promise<CheckpointItem> {
    return this.wrap<CheckpointItem>(() => checkpointItem(this.engine.createCheckpoint(sessionId, optText(label))));
  }

  async checkpointDiff(sessionId: string, fromId: string, toId: string): Promise<CheckpointCompareInfo> {
    return this.wrap<CheckpointCompareInfo>(() => checkpointCompare(this.engine.checkpointDiff(sessionId, fromId, toId)));
  }

  async rewindPreview(sessionId: string, checkpointId: string): Promise<RewindTicketInfo> {
    return this.wrap<RewindTicketInfo>(() => {
      const p = this.engine.rewindPreview(sessionId, checkpointId);
      const x: RewindTicketInfo = {
        checkpointId: p.checkpointId,
        targetSeq: Number(p.targetSeq),
        hiddenFrames: p.hiddenFrames,
        hiddenTokens: Number(p.hiddenTokens),
        confirmToken: p.confirmToken,
        expiresInSec: p.expiresInSec
      };
      return x;
    });
  }

  async rewindToCheckpoint(sessionId: string, checkpointId: string, confirmToken: string): Promise<RewindOutcomeInfo> {
    return this.wrap<RewindOutcomeInfo>(() => {
      const r = this.engine.rewindToCheckpoint(sessionId, checkpointId, confirmToken);
      const x: RewindOutcomeInfo = { safetyCheckpointId: r.safetyCheckpointId, activeFrameCount: r.activeFrameCount };
      return x;
    });
  }
  // —— 检索与门牌（FFI 17） ——

  async echoSearch(query: EchoQueryInput): Promise<EchoResultInfo> {
    const q = echoQueryOf(query);
    try {
      return echoResultInfo(await this.engine.echoSearch(q));
    } catch (e) {
      throw mapError(e as Error);
    }
  }

  async searchSessions(query: string, limit: number): Promise<EchoResultInfo> {
    try {
      return echoResultInfo(await this.engine.searchSessions(query, u32(limit)));
    } catch (e) {
      throw mapError(e as Error);
    }
  }

  async echoOpen(pointer: string, context: number): Promise<EchoOpenedInfo> {
    return this.wrap<EchoOpenedInfo>(() => echoOpenedInfo(this.engine.echoOpen(pointer, u32(context))));
  }

  // —— 账本 ——

  async ledgerPage(afterRow: number, limit: number, filter?: LedgerFilter): Promise<LedgerBatch> {
    const query: LedgerQuery = {
      afterRow: BigInt(Math.max(0, Math.floor(afterRow))),
      limit: u32(limit),
      entryType: filter !== undefined ? optText(filter.entryType) : undefined,
      keyword: filter !== undefined ? optText(filter.keyword) : undefined
    };
    return this.wrap<LedgerBatch>(() => {
      const p = this.engine.ledgerPage(query);
      const x: LedgerBatch = {
        rows: p.entries.map((e: LedgerEntryView) => ledgerRow(e)),
        total: Number(p.total),
        name: this.engine.ledgerName(),
        hasMore: p.hasMore
      };
      return x;
    });
  }

  async ledgerStats(): Promise<LedgerStatsInfo> {
    return this.wrap<LedgerStatsInfo>(() => ledgerStatsInfo(this.engine.ledgerStats()));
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

  // —— 导出与还原 ——

  async exportBundle(label?: string): Promise<ExportResult> {
    try {
      // FFI 17 起带可选标签；绑定不生成默认实参，不带标签也要显式传 undefined
      const r = await this.engine.exportBundle(optText(label));
      return exportResult(r);
    } catch (e) {
      throw mapError(e as Error);
    }
  }

  async arkVerify(path: string): Promise<ArkVerifyInfo> {
    try {
      return arkVerifyInfo(await this.engine.arkVerify(path));
    } catch (e) {
      throw mapError(e as Error);
    }
  }

  async arkRestore(path: string, dryRun: boolean): Promise<ArkRestoreInfo> {
    try {
      return arkRestoreInfo(await this.engine.arkRestore(path, dryRun));
    } catch (e) {
      throw mapError(e as Error);
    }
  }

  // —— 用量与价格（FFI 17） ——

  async usageOverview(range: UsageRangeInput): Promise<UsageOverviewInfo> {
    const r: UsageRange = { since: optText(range.since), until: optText(range.until), groupBy: usageGroupOf(range.groupBy) };
    try {
      return usageOverviewInfo(await this.engine.usageOverview(r));
    } catch (e) {
      throw mapError(e as Error);
    }
  }

  async requestEvents(query: RequestQueryInput): Promise<RequestEventInfo[]> {
    // limit、failedOnly 在绑定里是必填（Rust 侧的默认值 100 / false 不会自动带上）
    const q: RequestQuery = {
      limit: query.limit !== undefined ? u32(query.limit) : 100,
      sessionId: optText(query.sessionId),
      failedOnly: query.failedOnly !== undefined ? query.failedOnly : false,
      before: optText(query.before)
    };
    try {
      const list = await this.engine.requestEvents(q);
      return list.map((e: RequestEvent) => requestEventInfo(e));
    } catch (e) {
      throw mapError(e as Error);
    }
  }

  async pricing(): Promise<ModelPriceInfo[]> {
    return this.wrap<ModelPriceInfo[]>(() => this.engine.pricing().map((p: ModelPrice) => modelPriceInfo(p)));
  }

  async setPricing(prices: ModelPriceInfo[]): Promise<void> {
    // 校验由引擎做（field 是 prices[<下标>].<字段>）
    const list: ModelPrice[] = prices.map((p: ModelPriceInfo) => modelPriceOf(p));
    this.wrap<void>(() => {
      this.engine.setPricing(list);
    });
  }

  async spendSummary(): Promise<SpendSummaryInfo> {
    try {
      return spendSummaryInfo(await this.engine.spendSummary());
    } catch (e) {
      throw mapError(e as Error);
    }
  }

  // —— 体检（G09） ——

  async runDoctor(mode: DoctorModeKind): Promise<DoctorReportInfo> {
    try {
      const r = doctorReportInfo(await this.engine.runDoctor(doctorModeOf(mode)));
      // 引擎事件 Doctor 也会再报同一份，EngineBus 按时间去重
      publishDoctor(r);
      return r;
    } catch (e) {
      throw mapError(e as Error);
    }
  }

  async diagnose(checkIds: string[]): Promise<DiagnosisInfo[]> {
    return this.wrap<DiagnosisInfo[]>(() => this.engine.diagnose(checkIds.slice()).map((d: Diagnosis) => diagnosisInfo(d)));
  }

  async sessionDiagnose(sessionId: string | null, kind: DiagType | null, limit: number): Promise<DiagFindingInfo[]> {
    const sid: string | undefined = sessionId !== null ? optText(sessionId) : undefined;
    const k: DiagKind | undefined = kind !== null ? diagKindOf(kind) : undefined;
    try {
      const list = await this.engine.sessionDiagnose(sid, k, u32(limit));
      return list.map((f: DiagFinding) => diagFindingInfo(f));
    } catch (e) {
      throw mapError(e as Error);
    }
  }

  async layersStatus(): Promise<LayerStatusInfo[]> {
    return this.wrap<LayerStatusInfo[]>(() => this.engine.layersStatus().map((l: LayerStatus) => layerStatusInfo(l)));
  }

  // —— 自主（G11） ——

  async autonomySettings(): Promise<AutonomyConfig> {
    return this.wrap<AutonomyConfig>(() => autonomyConfig(this.engine.autonomySettings()));
  }

  async setAutonomy(settings: AutonomyConfig): Promise<void> {
    // 安静时段的小时在绑定里是 u8、其余是 u32：负数、小数先挡在这里，范围和会话存不存在由引擎判
    validateAutonomyConfig(settings);
    const s = autonomySettingsOf(settings);
    this.wrap<void>(() => {
      this.engine.setAutonomy(s);
    });
  }

  async autonomyStatus(): Promise<AutonomyStatusInfo> {
    return this.wrap<AutonomyStatusInfo>(() => autonomyStatusInfo(this.engine.autonomyStatus()));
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
      case 'Doctor': {
        // 体检报告（runDoctor 的结果、心跳里的体检）：记成最近一次，体检页 / 六层状态用
        publishDoctor(doctorReportInfo(ev.report));
        return false;
      }
      default:
        // 不认识的变体安全跳过，不抛、不打断循环（FFI 17 的引擎事件没有新变体；MemoryRecall 是回合事件，在 toUpdate 里接）
        return false;
    }
  }

  /** 把一个（已经不会再进新事件的）旧队列里剩下的事件取完、照常分发。 */
  private async drainEvents(q: EngineEventQueue): Promise<void> {
    for (let round = 0; round < DRAIN_ROUNDS; round++) {
      let batch: EngineEvent[] = [];
      try {
        batch = await q.nextBatch(256, BigInt(0));
      } catch (e) {
        console.warn(`AgentSoul 取旧引擎剩下的事件出错：${(e as Error).message}`);
        return;
      }
      if (batch.length === 0) {
        return;
      }
      for (const ev of batch) {
        try {
          this.dispatchEvent(ev);
        } catch (e) {
          console.warn(`AgentSoul 分发旧引擎事件出错：${(e as Error).message}`);
        }
      }
    }
  }

  // —— 引擎生命周期（FFI 17 §1.17 H） ——

  /**
   * 关掉再打开（EngineHolder.restartEngine 调；调之前 EngineHolder 已经 stopEvents()，成功后由它 startEvents()）。
   * 1. shutdown（同步，最多 timeoutMs）：在跑的回合一律取消，各自的 TurnEventQueue 收到 Finished(Cancelled)，
   *    拉取循环随之把 Finished 推给界面、释放句柄（这些都在本函数让出 JS 线程之后发生）；放掉单写锁、撤掉已打开表；
   * 2. 紧接着用同一套配置、同一个加密器、新的事件队列 open（换根在这一步）。两步之间不让出 JS 线程，
   *    所以不会有调用落到已经关掉的引擎上；
   * 3. 换上新引擎、释放旧的原生引擎对象；旧事件队列里剩下的事件（被取消回合的 TurnFinished 等）照常分发后再释放。
   * 打不开时抛 EngineError：this.engine 留着已关闭的旧引擎（调用报 ENGINE_CLOSED），再调一次就是重试（shutdown 幂等）。
   */
  async reopen(timeoutMs: number): Promise<ReopenInfo> {
    this.stopEvents();
    // 旧引擎的远程连接随 shutdown 断开（§1.18 F）：它的拉取循环取完剩下的事件就退出；界面按引擎代数重连
    this.stopRemotePumps(null);
    const old = this.engine;
    const oldEvents = this.events;
    let cancelled = 0;
    let forced = false;
    try {
      const r: ShutdownReport = old.shutdown(u32(timeoutMs));
      cancelled = r.cancelledTurns;
      forced = r.forced;
    } catch (e) {
      // shutdown 不抛错；万一原生层出了意外，照样试着打开（打不开会在下面报出来）
      console.warn(`AgentSoul 关引擎出错：${mapError(e as Error).message}`);
    }
    const freshEvents = new EngineEventQueue();
    let failure: EngineError | null = null;
    try {
      const fresh = SoulEngine.open(this.config, this.cipher, freshEvents.events());
      this.engine = fresh;
      this.events = freshEvents;
      this.lastDropped = 0;
      this.restoreNote = restoreNoteOf(fresh);
      // 旧引擎对象只有这里拿着：释放 JS 侧的引用（还在路上的异步调用各自持有一份克隆，不受影响）
      old.destroy();
    } catch (e) {
      freshEvents.destroy();
      const m = mapError(e as Error);
      failure = new EngineError(`引擎没能重新打开：${m.message}`, m.code.length > 0 ? m.code : 'ENGINE_REOPEN', m.field);
    }
    await this.drainEvents(oldEvents);
    if (failure !== null) {
      throw failure;
    }
    // 旧的事件循环可能还在等旧队列的 nextBatch（最多 1 秒）：过一会儿再释放
    setTimeout(() => {
      try {
        oldEvents.destroy();
      } catch (e) {
        console.warn(`AgentSoul 释放旧事件队列出错：${(e as Error).message}`);
      }
    }, RETIRE_QUEUE_MS);
    const x: ReopenInfo = {
      restoreNote: this.restoreNote !== null ? this.restoreNote : undefined,
      cancelledTurns: cancelled,
      forced: forced
    };
    return x;
  }

  lastRestoreNote(): string | null {
    return this.restoreNote;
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

  // —— 远程灵魂（FFI 18，契约 §1.18） ——
  // 观察者用 Rust 实现的 RemoteEventQueue（§1.16 / §1.18 F）：ArkTS 只有一个 JS 线程，Rust 不能同步回调 JS。
  // 每次 remoteConnect 新建一个队列，起一个 nextBatch(64, 1000) 的拉取循环，把 11 种事件转成 App 类型交给监听者。

  private remoteWrap<T>(f: () => T): T {
    try {
      return f();
    } catch (e) {
      throw remoteFail(e as Error);
    }
  }

  async remoteConnect(url: string, pin: string | null, auth: RemoteAuthInput): Promise<RemoteHello> {
    const target: LinkTarget = { kind: LinkKind.Remote, address: '', url: url, pin: pin !== null ? pin : undefined };
    const a: RemoteAuth = { header: auth.header, prefix: auth.prefix, source: auth.source };
    // 先起循环再连：连接过程中的状态（连接中、失败原因）实时送到界面
    const queue = new RemoteEventQueue();
    const pump = new RemotePump(queue);
    this.remotePumps.push(pump);
    this.remotePump(pump);
    try {
      const info = await this.engine.remoteConnect(target, queue.observer(), a);
      // 连上了：旧观察者之后不再收到回调，旧循环取完剩下的事件就退出
      this.stopRemotePumps(pump);
      return remoteHello(info);
    } catch (e) {
      const f = remoteFail(e as Error);
      if (f instanceof RemoteError && (f as RemoteError).kind === RemoteFailKind.Invalid) {
        // 参数没过校验（地址、pin、鉴权）：引擎没碰旧连接，新队列用不上
        pump.stopped = true;
      } else {
        // 已经动过连接（旧的先断开了）：以新队列为准
        this.stopRemotePumps(pump);
      }
      throw f;
    }
  }

  remoteDisconnect(): void {
    try {
      this.engine.remoteDisconnect();
    } catch (e) {
      console.warn(`AgentSoul 断开远程灵魂出错：${mapError(e as Error).message}`);
    }
  }

  remoteStatus(): RemoteLinkStatus {
    return this.remoteWrap<RemoteLinkStatus>(() => remoteLinkStatus(this.engine.remoteStatus()));
  }

  remoteSetToken(token: string | null): void {
    this.remoteWrap<void>(() => {
      this.engine.remoteSetToken(token !== null ? token : undefined);
    });
  }

  remoteForget(): void {
    try {
      this.engine.remoteForget();
    } catch (e) {
      console.warn(`AgentSoul 忘掉远程地址出错：${mapError(e as Error).message}`);
    }
  }

  async remoteSessions(cursor: string | null): Promise<RemoteSessionBatch> {
    try {
      const p = await this.engine.remoteSessions(cursor !== null ? cursor : undefined);
      return remoteSessionBatch(p);
    } catch (e) {
      throw remoteFail(e as Error);
    }
  }

  async remoteNewSession(cwd: string | null): Promise<RemoteSessionItem> {
    try {
      const s = await this.engine.remoteNewSession(cwd !== null ? cwd : undefined);
      return remoteSessionItem(s);
    } catch (e) {
      throw remoteFail(e as Error);
    }
  }

  async remoteLoad(sessionId: string, afterSeq: number | null): Promise<RemoteLoadInfo> {
    const after: bigint | undefined = afterSeq !== null ? BigInt(Math.max(0, Math.floor(afterSeq))) : undefined;
    try {
      const r = await this.engine.remoteLoad(sessionId, after);
      const x: RemoteLoadInfo = { reset: r.reset, items: r.items };
      return x;
    } catch (e) {
      throw remoteFail(e as Error);
    }
  }

  async remotePrompt(sessionId: string, text: string, requestId: string): Promise<void> {
    // 这一期只发文字；步数由电脑端定（maxSteps 不用）
    const input: UserInput = { text: text, images: [], maxSteps: undefined };
    try {
      await this.engine.remotePrompt(sessionId, input, requestId);
    } catch (e) {
      throw remoteFail(e as Error);
    }
  }

  async remoteCancel(sessionId: string): Promise<void> {
    try {
      await this.engine.remoteCancel(sessionId);
    } catch (e) {
      throw remoteFail(e as Error);
    }
  }

  remoteAnswerPermission(requestKey: string, allow: boolean): boolean {
    try {
      return this.engine.remoteAnswerPermission(requestKey, allow);
    } catch (e) {
      console.warn(`AgentSoul 答远程审批出错：${mapError(e as Error).message}`);
      return false;
    }
  }

  remoteAnswerElicitation(requestKey: string, action: ElicitReply, contentJson: string | null): boolean {
    return this.remoteWrap<boolean>(() => this.engine.remoteAnswerElicitation(requestKey, elicitationAction(action),
      contentJson !== null ? contentJson : undefined));
  }

  remoteConfig(sessionId: string): RemoteConfigInfo | null {
    try {
      const c = this.engine.remoteConfig(sessionId);
      return c !== undefined ? remoteConfigInfo(c) : null;
    } catch (e) {
      console.warn(`AgentSoul 取远程配置项出错：${mapError(e as Error).message}`);
      return null;
    }
  }

  async remoteSetConfig(sessionId: string, configId: string, value: string): Promise<RemoteConfigInfo> {
    try {
      const c = await this.engine.remoteSetConfig(sessionId, configId, value);
      return remoteConfigInfo(c);
    } catch (e) {
      throw remoteFail(e as Error);
    }
  }

  onRemoteEvent(listener: RemoteListener): () => void {
    this.remoteListeners.push(listener);
    return () => {
      const i = this.remoteListeners.indexOf(listener);
      if (i >= 0) {
        this.remoteListeners.splice(i, 1);
      }
    };
  }

  /** 停掉除 keep 以外的远程拉取循环（keep 为 null 时全停）。停掉的循环把剩下的事件取完、分发后退出。 */
  private stopRemotePumps(keep: RemotePump | null): void {
    for (const p of this.remotePumps) {
      if (p !== keep) {
        p.stopped = true;
      }
    }
    this.remotePumps = this.remotePumps.filter((p: RemotePump) => p === keep);
  }

  /**
   * 远程事件的拉取循环：nextBatch(64, 1000) 一批批取，转给监听者。停掉以后改成不等待地取（nextBatch(256, 0)），
   * 取空了就退出并释放队列。dropped() 变大（队列满了丢过事件）时对当前会话 remoteLoad 一次重新对齐（§1.18 F）。
   */
  private async remotePump(p: RemotePump): Promise<void> {
    let drainRounds = 0;
    while (true) {
      const draining = p.stopped;
      let batch: RemoteEvent[] = [];
      try {
        batch = draining ? await p.queue.nextBatch(256, BigInt(0)) : await p.queue.nextBatch(64, BigInt(1000));
      } catch (e) {
        console.warn(`AgentSoul 取远程事件出错：${(e as Error).message}`);
        if (draining) {
          break;
        }
        await sleep(1000);
        continue;
      }
      for (const ev of batch) {
        try {
          this.dispatchRemote(ev);
        } catch (e) {
          console.warn(`AgentSoul 分发远程事件出错：${(e as Error).message}`);
        }
      }
      if (draining) {
        drainRounds += 1;
        if (batch.length === 0 || drainRounds >= REMOTE_DRAIN_ROUNDS) {
          break;
        }
      } else {
        this.checkRemoteDropped(p);
      }
    }
    try {
      p.queue.destroy();
    } catch (e) {
      console.warn(`AgentSoul 释放远程事件队列出错：${(e as Error).message}`);
    }
  }

  /** 一个远程事件 → 各监听者。不认识的变体安全跳过。 */
  private dispatchRemote(ev: RemoteEvent): void {
    const ls = this.remoteListeners.slice();
    switch (ev.tag) {
      case 'Connection': {
        const s = remoteLinkStatus(ev.status);
        ls.forEach((l: RemoteListener) => l.onRemoteConnection(s));
        break;
      }
      case 'Item': {
        const sid = ev.sessionId;
        const item = remoteEntry(ev.item);
        const inserted = ev.inserted;
        ls.forEach((l: RemoteListener) => l.onRemoteItem(sid, item, inserted));
        break;
      }
      case 'Reset': {
        const sid = ev.sessionId;
        ls.forEach((l: RemoteListener) => l.onRemoteReset(sid));
        break;
      }
      case 'Plan': {
        const sid = ev.sessionId;
        const entries = ev.entries.map((e: RemotePlanEntry) => remotePlanStep(e));
        ls.forEach((l: RemoteListener) => l.onRemotePlan(sid, entries));
        break;
      }
      case 'Usage': {
        const sid = ev.sessionId;
        const u = remoteUsageInfo(ev.usage);
        ls.forEach((l: RemoteListener) => l.onRemoteUsage(sid, u));
        break;
      }
      case 'Config': {
        const sid = ev.sessionId;
        const c = remoteConfigInfo(ev.config);
        ls.forEach((l: RemoteListener) => l.onRemoteConfig(sid, c));
        break;
      }
      case 'Permission': {
        const sid = ev.sessionId;
        const r = remotePermissionInfo(ev.request);
        ls.forEach((l: RemoteListener) => l.onRemotePermission(sid, r));
        break;
      }
      case 'Elicitation': {
        const sid: string | null = ev.sessionId !== undefined ? ev.sessionId : null;
        const r = remoteElicitationInfo(ev.request);
        ls.forEach((l: RemoteListener) => l.onRemoteElicitation(sid, r));
        break;
      }
      case 'Withdrawn': {
        const sid: string | null = ev.sessionId !== undefined ? ev.sessionId : null;
        const key = ev.requestKey;
        ls.forEach((l: RemoteListener) => l.onRemoteWithdrawn(sid, key));
        break;
      }
      case 'TurnEnded': {
        const end = remoteTurnEndInfo(ev.end);
        ls.forEach((l: RemoteListener) => l.onRemoteTurnEnded(end));
        break;
      }
      case 'Ext': {
        const method = ev.method;
        const params = ev.paramsJson;
        ls.forEach((l: RemoteListener) => l.onRemoteExt(method, params));
        break;
      }
      default:
        break;
    }
  }

  /** 远程队列满了丢过事件：补一次连接状态，再对当前会话 remoteLoad（不带 afterSeq，整份重放）重新对齐。 */
  private checkRemoteDropped(p: RemotePump): void {
    let d = 0;
    try {
      d = Number(p.queue.dropped());
    } catch (e) {
      console.warn(`AgentSoul 读远程丢弃数出错：${(e as Error).message}`);
      return;
    }
    if (d <= p.lastDropped) {
      return;
    }
    p.lastDropped = d;
    this.realignRemote();
  }

  private async realignRemote(): Promise<void> {
    try {
      const st = this.engine.remoteStatus();
      const s = remoteLinkStatus(st);
      this.remoteListeners.slice().forEach((l: RemoteListener) => l.onRemoteConnection(s));
      const sid = st.currentSessionId;
      if (sid !== undefined && st.state === RemoteState.Connected) {
        await this.engine.remoteLoad(sid, undefined);
      }
    } catch (e) {
      console.warn(`AgentSoul 远程队列丢过事件，重新对齐出错：${mapError(e as Error).message}`);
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
    // 配置和加密器留给 reopen()：重启时不用再走一遍 HUKS（加密器里的数据密钥本来就由引擎一直持有）
    return new LiveEngine(engine, events, config, cipher);
  } catch (e) {
    dataKey.key.fill(0);
    throw mapError(e as Error);
  }
}
