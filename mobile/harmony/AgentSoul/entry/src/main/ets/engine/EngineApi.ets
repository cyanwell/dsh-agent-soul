// 界面层唯一依赖的引擎接口（和安卓的 EngineXxx 适配层、iOS 的 EngineApi.swift 同一个思路）。
// 真引擎在 LiveEngine.ets（接 @agentsoul/soulcore 的 ArkTS 绑定），假引擎在 FakeEngine.ets（预览、没接上引擎时的演示模式）。
// 这里的类型都是 App 自己的，界面文件一律不 import 绑定。

/** 引擎错误，已经翻成给人看的一句话（翻译在 LiveEngine 里，同安卓 EngineVm.describe）。 */
export class EngineError extends Error {
  code: string;

  constructor(message: string, code?: string) {
    super(message);
    this.name = 'EngineError';
    this.code = code ?? '';
  }
}

/** 把任意错误翻成一句话：引擎错误直接用它的话，其余加「出错了：」。 */
export function describeError(e: Error): string {
  if (e instanceof EngineError) {
    return e.message;
  }
  return `出错了：${e.message}`;
}

/** 对话模型能不能用（对应 LlmReadiness）。 */
export interface Readiness {
  ready: boolean;
  provider: string;
  model: string;
  reason?: string;
}

export interface AppStatus {
  onboardingDone: boolean;
  ledgerName: string;
  ledgerRows: number;
  llm: Readiness;
}

export interface OnboardingDefaults {
  assistantName: string;
  userCall: string;
}

export enum KeyStatus {
  Missing = 1,
  Stored = 2,
  NeedsReentry = 3,
  NotNeeded = 4
}

/** 供应商（对应 ProviderView）。 */
export interface ProviderItem {
  id: string;
  name: string;
  /** 协议名（openai / anthropic / gemini 等）。 */
  proto: string;
  protocolSupported: boolean;
  baseUrl: string;
  defaultModel: string;
  models: string[];
  keyStatus: KeyStatus;
  active: boolean;
  custom: boolean;
}

/** 自定义供应商表单（只有 openai 兼容协议）。apiKey 只在提交这一下带上，不留存。 */
export interface ProviderDraft {
  id: string;
  name: string;
  baseUrl: string;
  model: string;
  apiKey?: string;
}

export interface ProviderCheckResult {
  model: string;
  replyPreview: string;
  latencyMs: number;
}

export interface ProbeOutcome {
  ok: boolean;
  models: string[];
  error?: string;
  hint?: string;
}

/** 会话（对应 SessionSummary）。 */
export interface SessionItem {
  id: string;
  title?: string;
  updatedAt: number;
  frames: number;
  archived: boolean;
  activeTurn?: string;
}

/** 会话里的一帧（对应 FrameView）。 */
export interface FrameItem {
  seq: number;
  kind: string;
  subKind?: string;
  t: number;
  text: string;
  toolName?: string;
  steer: boolean;
}

export interface FrameBatch {
  frames: FrameItem[];
  hasMore: boolean;
}

/** 账本一行（对应 LedgerEntryView）。 */
export interface LedgerRow {
  rowId: number;
  t: string;
  entryType: string;
  text: string;
  ledgerRef?: string;
  byUser: boolean;
  imported: boolean;
  origin?: string;
  legacyLine?: number;
}

export interface LedgerBatch {
  rows: LedgerRow[];
  total: number;
  name: string;
}

export interface AboutInfo {
  coreVersion: string;
  ffiApiVersion: number;
  gitRev: string;
  /** live：接着真引擎；fake：演示用的假引擎。 */
  engineKind: string;
}

// —— 回合 ——

export enum PhaseKind {
  Queued = 1,
  Requesting = 2,
  Streaming = 3,
  RunningTool = 4,
  WaitingUser = 5,
  WaitingApproval = 6,
  Finishing = 7
}

/** 回合进行到哪了（对应 TurnState）。step / tool 只在相应阶段有意义。 */
export interface TurnPhase {
  kind: PhaseKind;
  step: number;
  tool: string;
}

export enum ToolRunStatus {
  Running = 1,
  Ok = 2,
  Failed = 3,
  Denied = 4,
  Done = 5
}

/** 一次工具调用在界面上的样子。进行中的回合按 id（callId）合并；历史帧里拿不到成败时是 Done。 */
export interface ToolRun {
  id: string;
  name: string;
  args: string;
  result?: string;
  status: ToolRunStatus;
  durationMs?: number;
  level?: string;
}

/** 灵魂发起的提问（ask_user）。 */
export interface AskPrompt {
  id: string;
  question: string;
  options: string[];
  allowFreeText: boolean;
}

/** 需要用户批准的工具调用。 */
export interface ApprovalPrompt {
  id: string;
  tool: string;
  level: string;
  argsPreview: string;
  expiresInSec: number;
}

export enum EndKind {
  Completed = 1,
  Cancelled = 2,
  Failed = 3,
  Interrupted = 4,
  Unconfirmed = 5,
  StepLimit = 6,
  LoopFused = 7
}

/** 回合怎么结束的（对应 TurnOutcome）。detail 只在 Failed 时有内容。 */
export interface TurnEnd {
  kind: EndKind;
  detail: string;
}

export enum UpdateKind {
  Phase = 1,
  Text = 2,
  Reasoning = 3,
  Tool = 4,
  Ask = 5,
  Approval = 6,
  Finished = 7
}

/** 进行中回合推给界面的一条更新：按 kind 取对应的字段。 */
export interface TurnUpdate {
  kind: UpdateKind;
  phase?: TurnPhase;
  text?: string;
  tool?: ToolRun;
  ask?: AskPrompt;
  approval?: ApprovalPrompt;
  end?: TurnEnd;
}

/** 回合更新的接收方。ArkTS 只有一个 JS 线程：引擎实现保证在这个线程上按顺序调用。 */
export interface TurnSink {
  onUpdate: (u: TurnUpdate) => void;
}

export enum AskReplyKind {
  Choice = 1,
  Text = 2,
  Dismissed = 3
}

export interface AskReply {
  kind: AskReplyKind;
  index: number;
  text: string;
}

/** 控制一个进行中的回合。 */
export interface TurnControl {
  turnId: string;
  cancel(): void;
  /** 回合进行中再发消息是插话，不是开新回合。 */
  steer(text: string): void;
  answer(askId: string, reply: AskReply): void;
  approve(requestId: string, allow: boolean): void;
}

/** 界面用到的全部引擎能力（MVP）。 */
export interface EngineApi {
  /** live 或 fake。 */
  kind: string;

  status(): Promise<AppStatus>;
  onboardingDefaults(): Promise<OnboardingDefaults>;
  completeOnboarding(assistantName: string, userCall: string, ledgerName: string): Promise<void>;

  providers(): Promise<ProviderItem[]>;
  saveProvider(draft: ProviderDraft): Promise<ProviderItem>;
  removeProvider(id: string): Promise<void>;
  setApiKey(provider: string, key: string): Promise<void>;
  clearApiKey(provider: string): Promise<void>;
  testProvider(id: string): Promise<ProviderCheckResult>;
  probeModels(provider: ProviderItem): Promise<ProbeOutcome>;
  selectModel(provider: string, model: string): Promise<Readiness>;

  listSessions(): Promise<SessionItem[]>;
  createSession(): Promise<SessionItem>;
  deleteSession(id: string): Promise<void>;
  frames(sessionId: string, limit: number): Promise<FrameBatch>;
  /** 开一个回合；更新经 sink 推给界面，最后一条是 Finished。 */
  startTurn(sessionId: string, text: string, sink: TurnSink): Promise<TurnControl>;

  ledgerPage(afterRow: number, limit: number): Promise<LedgerBatch>;

  about(): Promise<AboutInfo>;
}

// —— 构造小工具（ArkTS 不让用对象展开，复制要一项项写） ——

export function phaseOf(kind: PhaseKind, step: number, tool: string): TurnPhase {
  const p: TurnPhase = { kind: kind, step: step, tool: tool };
  return p;
}

export function endOf(kind: EndKind, detail: string): TurnEnd {
  const e: TurnEnd = { kind: kind, detail: detail };
  return e;
}

export function askReply(kind: AskReplyKind, index: number, text: string): AskReply {
  const r: AskReply = { kind: kind, index: index, text: text };
  return r;
}

export function copyTool(t: ToolRun): ToolRun {
  const c: ToolRun = {
    id: t.id,
    name: t.name,
    args: t.args,
    result: t.result,
    status: t.status,
    durationMs: t.durationMs,
    level: t.level
  };
  return c;
}

export function copyProvider(p: ProviderItem): ProviderItem {
  const c: ProviderItem = {
    id: p.id,
    name: p.name,
    proto: p.proto,
    protocolSupported: p.protocolSupported,
    baseUrl: p.baseUrl,
    defaultModel: p.defaultModel,
    models: p.models.slice(),
    keyStatus: p.keyStatus,
    active: p.active,
    custom: p.custom
  };
  return c;
}
