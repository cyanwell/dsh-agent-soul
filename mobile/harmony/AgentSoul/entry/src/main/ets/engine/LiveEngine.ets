// 真引擎：把 @agentsoul/soulcore（UniFFI 生成的 ArkTS 绑定，FFI 16）转成界面用的 EngineApi。
// ArkTS 只有一个 JS 线程，Rust 不能在别的线程上同步调 JS，所以照 UI-CONTRACT §1.16：
// - 加密器用 Rust 实现的 memoryKeyCipher(数据密钥)，数据密钥由 KeyVault 用 HUKS 保管；
// - 引擎事件用 EngineEventQueue().events()，不自己实现 EngineEvents；
// - 回合用 TurnEventQueue：observer() 交给 startTurn，循环 nextBatch(64, 1000) 直到拿到 Finished，再推给界面。
// 错误翻成一句人话（同安卓 EngineVm.describe）。u64 在绑定里是 bigint，这里转成 number（行号、帧号、时间戳都远小于 2^53）。
import common from '@ohos.app.ability.common';
import bundleManager from '@ohos.bundle.bundleManager';
import deviceInfo from '@ohos.deviceInfo';
import fs from '@ohos.file.fs';
import i18n from '@ohos.i18n';
import {
  ApprovalDecision,
  AskAnswer,
  CapabilityLevel,
  CipherError,
  DeleteConfirm,
  EngineConfig,
  EngineEventQueue,
  FrameView,
  KeyState,
  LedgerEntryView,
  LedgerQuery,
  LlmReadiness,
  ModelSelection,
  OnboardingAnswers,
  ProbeInput,
  ProviderInput,
  ProviderView,
  SessionFilter,
  SessionSummary,
  SoulEngine,
  SoulError,
  SoulErrorBusyPayload,
  SoulErrorCipherPayload,
  SoulErrorGatePayload,
  SoulErrorHttpPayload,
  SoulErrorInvalidPayload,
  SoulErrorNetworkPayload,
  SoulErrorNotConfiguredPayload,
  SoulErrorNotFoundPayload,
  SoulErrorReadOnlyPayload,
  ToolEvent,
  ToolPhase,
  TurnEvent,
  TurnEventQueue,
  TurnHandle,
  TurnOutcome,
  TurnState,
  TurnSummary,
  UserInput,
  memoryKeyCipher,
  uniffiLoad
} from '@agentsoul/soulcore';
import {
  AboutInfo,
  AppStatus,
  AskReply,
  AskReplyKind,
  EndKind,
  EngineApi,
  EngineError,
  FrameBatch,
  FrameItem,
  KeyStatus,
  LedgerBatch,
  LedgerRow,
  OnboardingDefaults,
  PhaseKind,
  ProbeOutcome,
  ProviderCheckResult,
  ProviderDraft,
  ProviderItem,
  Readiness,
  SessionItem,
  ToolRun,
  ToolRunStatus,
  TurnControl,
  TurnEnd,
  TurnPhase,
  TurnSink,
  TurnUpdate,
  UpdateKind,
  endOf,
  phaseOf
} from './EngineApi';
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
    return new EngineError(x.detail, x.code);
  }
  if (pl instanceof SoulErrorNotFoundPayload) {
    const x = pl as SoulErrorNotFoundPayload;
    return new EngineError(`找不到：${x.what}`);
  }
  if (pl instanceof SoulErrorNetworkPayload) {
    const x = pl as SoulErrorNetworkPayload;
    return new EngineError(`网络：${x.detail}`);
  }
  if (pl instanceof SoulErrorHttpPayload) {
    const x = pl as SoulErrorHttpPayload;
    return new EngineError(`服务商返回 ${x.status}：${x.detail}`);
  }
  if (pl instanceof SoulErrorCipherPayload) {
    const x = pl as SoulErrorCipherPayload;
    return new EngineError(`密钥需要重新输入：${x.detail}`, 'CIPHER');
  }
  return new EngineError(`出错了：${e.variant} ${e.message}`);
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
  const x: Readiness = { ready: r.ready, provider: r.provider, model: r.model, reason: r.reason };
  return x;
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
    steer: f.steer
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

function turnEnd(s: TurnSummary): TurnEnd {
  if (s.outcome === TurnOutcome.Completed) {
    return endOf(EndKind.Completed, '');
  }
  if (s.outcome === TurnOutcome.Cancelled) {
    return endOf(EndKind.Cancelled, '');
  }
  if (s.outcome === TurnOutcome.Interrupted) {
    return endOf(EndKind.Interrupted, '');
  }
  if (s.outcome === TurnOutcome.Unconfirmed) {
    return endOf(EndKind.Unconfirmed, '');
  }
  if (s.outcome === TurnOutcome.StepLimit) {
    return endOf(EndKind.StepLimit, '');
  }
  if (s.outcome === TurnOutcome.LoopFused) {
    return endOf(EndKind.LoopFused, '');
  }
  const why = s.error !== undefined ? `${s.error.code}：${s.error.detail}` : '回合失败';
  return endOf(EndKind.Failed, why);
}

/** 回合事件 → 界面更新；用量（Usage）界面暂时不显示，返回 null。 */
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
    case 'Finished': {
      const u: TurnUpdate = { kind: UpdateKind.Finished, end: turnEnd(ev.summary) };
      return u;
    }
    default:
      return null;
  }
}

// —— 回合控制 ——

class LiveTurnControl implements TurnControl {
  turnId: string;
  finished: boolean = false;
  private handle: TurnHandle;

  constructor(handle: TurnHandle) {
    this.handle = handle;
    this.turnId = handle.turnId();
  }

  cancel(): void {
    if (!this.finished) {
      this.handle.cancel();
    }
  }

  steer(text: string): void {
    try {
      this.handle.steer(text);
    } catch (e) {
      throw mapError(e as Error);
    }
  }

  answer(askId: string, reply: AskReply): void {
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
    try {
      this.handle.approve(requestId, allow ? ApprovalDecision.Approve : ApprovalDecision.Deny);
    } catch (e) {
      throw mapError(e as Error);
    }
  }

  /** 回合结束：之后的操作都不再碰原生句柄，并释放它。 */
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
  /** 引擎事件队列：MVP 先不消费（容量 256，满了丢最旧的），留着引用免得被释放。 */
  private events: EngineEventQueue;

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
    const input: ProviderInput = {
      id: draft.id,
      name: draft.name,
      protocol: 'openai',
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

  async selectModel(providerId: string, model: string): Promise<Readiness> {
    const sel: ModelSelection = { provider: providerId, model: model };
    return this.wrap<Readiness>(() => readiness(this.engine.selectModel(sel)));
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

  async startTurn(sessionId: string, text: string, sink: TurnSink): Promise<TurnControl> {
    const queue = new TurnEventQueue();
    const input: UserInput = { text: text, images: [] };
    let handle: TurnHandle;
    try {
      handle = this.engine.startTurn(sessionId, input, queue.observer());
    } catch (e) {
      queue.destroy();
      throw mapError(e as Error);
    }
    const control = new LiveTurnControl(handle);
    this.pump(queue, sink, control);
    return control;
  }

  /** 拉取循环：一批批取回合事件推给界面，直到 Finished；取完释放队列和句柄。 */
  private async pump(queue: TurnEventQueue, sink: TurnSink, control: LiveTurnControl): Promise<void> {
    let done = false;
    while (!done) {
      let batch: TurnEvent[] = [];
      try {
        batch = await queue.nextBatch(64, BigInt(1000));
      } catch (e) {
        const u: TurnUpdate = { kind: UpdateKind.Finished, end: endOf(EndKind.Failed, mapError(e as Error).message) };
        sink.onUpdate(u);
        break;
      }
      for (const ev of batch) {
        const u = toUpdate(ev);
        if (u !== null) {
          sink.onUpdate(u);
        }
        if (ev.tag === 'Finished') {
          done = true;
        }
      }
      // 回合已经结束且全部取完：nextBatch 会立即返回空列表
      if (!done && batch.length === 0 && queue.isFinished()) {
        done = true;
      }
    }
    control.close();
    queue.destroy();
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
