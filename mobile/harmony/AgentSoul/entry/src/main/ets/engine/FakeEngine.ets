// 假引擎：数据都在内存里，流式回复是定时吐字。用于预览，以及没接上引擎时的演示模式（界面会标出来）。不联网、不碰 HUKS。
// 另有一组可开关的确定性假场景（FakeScenario），给界面开发和测试用：开局有待续跑的中断、只读告警、收件箱两条未读、
// 320 帧的长会话、正在跑的慢回合、提问 / 审批、导出被拦、步数到顶、方舟扫到密钥、重启失败。
// 开关见 FAKE_SCENARIO_KEY / FAKE_SCENARIO_STATIC；默认都不开，行为同以前。
// FFI 17 的接口不用开场景也有确定的假数据：用户回合第 1 步推一条主动想起（墨:3，echoOpen 能打开、带前后文）、
// 检索、用量与价格（回合会记请求明细）、导出包还原后重启换上「还原来的」数据、体检、自主、会话级模型。
// 事件（只读、未读、待续跑、attention、回合开始 / 结束、体检报告）照真引擎的时机发进 EngineBus。
// 假数据里没有真实的 key、号码、用户名或本机路径。
import fs from '@ohos.file.fs';
import {
  AboutInfo,
  BlindspotItem,
  BlindspotSummary,
  CompileStep,
  FocusInfo,
  FocusPinRequest,
  CheckpointCompareInfo,
  CheckpointItem,
  RewindOutcomeInfo,
  RewindTicketInfo,
  ActiveTurn,
  AppStatus,
  ApprovalPrompt,
  ArkRestoreInfo,
  ArkVerifyInfo,
  AskPrompt,
  AskReply,
  AskReplyKind,
  AttentionEvent,
  AttentionType,
  AutonomyConfig,
  AutonomyStatusInfo,
  BundleType,
  CONTINUE_STEPS,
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
  ECHO_MAX_CONTEXT,
  ECHO_MAX_LIMIT,
  EXPORT_LABEL_MAX_CHARS,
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
  MODEL_NO_VISION_TEXT,
  MemoryRecallInfo,
  ModelChoice,
  ModelPriceInfo,
  ModelProfileInfo,
  NoticeKind,
  NotifyConfig,
  NotifyCueView,
  NotifyKeyState,
  OnboardingDefaults,
  PROVIDER_PROTOCOLS,
  PendingTurn,
  PendingTurnKind,
  PhaseKind,
  PlatformReport,
  PriceSourceKind,
  ProbeOutcome,
  ProviderCheckResult,
  ProviderDraft,
  ProviderItem,
  ReadOnlyInfo,
  ReadOnlyKind,
  Readiness,
  ElicitReply,
  FAKE_REMOTE_TEXT,
  RemoteAuthInput,
  RemoteConfigInfo,
  RemoteHello,
  RemoteLinkState,
  RemoteLinkStatus,
  RemoteListener,
  RemoteLoadInfo,
  RemoteSessionBatch,
  RemoteSessionItem,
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
  AudioFormatKind,
  TtsEngineKind,
  TurnControl,
  TurnEndedEvent,
  TurnOriginKind,
  TurnPhase,
  TurnSink,
  TurnUpdate,
  TypeCountInfo,
  UpdateKind,
  UsageGroupKind,
  UsageOverviewInfo,
  UsageRangeInput,
  UsageRowInfo,
  UsageTotalsInfo,
  WindowSourceKind,
  checkImages,
  checkMaxSteps,
  copyAutonomyConfig,
  copyHuanqiConfig,
  copyNotifyConfig,
  copyPrice,
  copyProvider,
  copyTool,
  defaultAutonomyConfig,
  defaultHuanqiConfig,
  defaultNotifyConfig,
  endOf,
  phaseOf,
  validateAutonomyConfig,
  validateHuanqiConfig,
  validatePrices,
  EmotionInfo,
  EmotionPresetItem,
  HygieneEntryItem,
  HygieneScanInfo
} from './EngineApi';
import {
  lastDoctorReport,
  noteTurnStarted,
  publishAttention,
  publishDoctor,
  publishInboxUnread,
  publishPending,
  publishReadOnly,
  reportTurnEnded
} from './EngineBus';

// —— 假场景开关 ——

/**
 * 启动参数里放假场景的键（字符串值，写法见 parseFakeScenario）。EntryAbility 读 want.parameters[这个键]，非空就不开真引擎、
 * 装带假场景的假引擎。命令行：
 *   hdc shell aa force-stop dev.agentsoul.mobile
 *   hdc shell aa start -a EntryAbility -b dev.agentsoul.mobile --ps agentsoul.fake all
 */
export const FAKE_SCENARIO_KEY: string = 'agentsoul.fake';

/**
 * 静态开关（预览器、本地调试用）：非空时 EngineHolder 的默认引擎和 EntryAbility 都改用带假场景的假引擎。
 * 写法同 parseFakeScenario。提交时保持空串：默认行为不变。
 */
export const FAKE_SCENARIO_STATIC: string = '';

/** 一组确定性的假场景，默认全关。 */
export class FakeScenario {
  /** 开局有两个待处理的中断：s_fake_cut 被中断（Interrupted），s_fake_unsure 结果不明（Unconfirmed）。 */
  interrupted: boolean = false;
  /** 只读告警（账本只读，STORAGE_LOW）：ledgerAppend 抛只读错误，别的照常。 */
  readOnly: boolean = false;
  /** 收件箱两条未读（一条普通、一条审核超时）。 */
  inbox: boolean = false;
  /** 一个 320 帧的长会话 s_fake_long（测「加载更早」；模型 m 窗口只有 4096，打开就到 Alert，测换气）。 */
  longSession: boolean = false;
  /** 假回合先问一个问题、再要一次批准（测提问 / 审批弹窗、attention 事件）。 */
  ask: boolean = false;
  /** 开局在 s_fake_run 有一个正在跑的慢回合（约 90 秒，测 activeTurns / attachTurn 接回）。 */
  running: boolean = false;
  /** 导出被密钥扫描拦下（blocked 非空、path 为空）。 */
  exportBlocked: boolean = false;
  /**
   * 每个用户回合都在第 1 步「步数到顶」（EndKind.StepLimit，测「继续执行」横幅）；continueTurn 开的回合照常做完。
   * 不开这个也能测：发消息时 maxSteps 传 1（假回合要走 2 步）。
   */
  stepLimit: boolean = false;
  /** 方舟还原的文件检查时扫到疑似密钥（arkVerify.blocked 非空、ok = false，arkRestore 什么都不写）。 */
  arkBlocked: boolean = false;
  /** 接下来几次重启引擎（reopen）要失败，测「再试一次」：'restartfail' = 1 次，'restartfailalways' = 一直失败。 */
  restartFailures: number = 0;
  /** 演示导出写假文件的目录（EntryAbility 填 context.cacheDir）；空串时导出报「演示模式不能导出」。 */
  cacheDir: string = '';
}

/**
 * 解析假场景开关：'all'（或 '1'、'true'、'on'）全开；否则是逗号分隔的名字，大小写都行：
 * interrupted、readonly、inbox、long、ask、running、exportblocked、steplimit、arkblocked、restartfail、restartfailalways。
 * 'all' 只开前六个（不含导出被拦、步数到顶、方舟扫到密钥、重启失败）。不认识的名字忽略；空串 = 全关。
 */
export function parseFakeScenario(spec: string): FakeScenario {
  const sc = new FakeScenario();
  const names: string[] = spec.split(',').map((s: string) => s.trim().toLowerCase()).filter((s: string) => s.length > 0);
  const all = names.includes('all') || names.includes('1') || names.includes('true') || names.includes('on');
  sc.interrupted = all || names.includes('interrupted');
  sc.readOnly = all || names.includes('readonly');
  sc.inbox = all || names.includes('inbox');
  sc.longSession = all || names.includes('long');
  sc.ask = all || names.includes('ask');
  sc.running = all || names.includes('running');
  sc.exportBlocked = names.includes('exportblocked');
  sc.stepLimit = names.includes('steplimit');
  sc.arkBlocked = names.includes('arkblocked');
  if (names.includes('restartfailalways')) {
    sc.restartFailures = 1000000;
  } else if (names.includes('restartfail')) {
    sc.restartFailures = 1;
  }
  return sc;
}

// —— FFI 17 假数据用的常量和小工具 ——

/** 一个假回合要走几步（第 1 步查记忆、第 2 步回话）：步数上限小于这个就「到顶」。 */
const FAKE_TURN_STEPS: number = 2;
/** 「继续执行」时引擎落的那条用户帧（同内核 CONTINUE_TEXT）。 */
const CONTINUE_TEXT: string = '请继续完成上一轮没做完的工作。';
/** 主动想起推的那一条：账本第 3 行。 */
const RECALL_ROW: number = 3;
/** 方舟 jsonl 演示导入的行数。 */
const ARK_JSONL_ROWS: number = 12;
/** 演示导出包的标签。 */
const ARK_DEMO_LABEL: string = '演示导出';
/** 演示的备份目录名（只给目录名，不给本机路径）。 */
const ARK_BACKUP_NAME: string = 'agentsoul.before-restore-demo';
/** 演示的清单 sha256（就是空串的 sha256，一眼能看出是假的）。 */
const FAKE_MANIFEST_SHA256: string = 'e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855';
/** 书房里一篇演示笔记（门牌 file:soul/<FAKE_DOC_PATH>:<行>）。 */
const FAKE_DOC_PATH: string = 'soul/10-书房/演示笔记.md';
const FAKE_DOC_LINES: string[] = [
  '# 演示笔记',
  '',
  '这是演示模式里的一篇书房笔记，接上真引擎后是你自己的书房。',
  '周报提醒：周五下午 15:00 最顺手。',
  '读书笔记要先整理成提纲，再写成段落。',
  '换气（检查点压缩）以后，旧的对话还能用门牌找回来。',
  '主动想起只在用户回合的第 1 步出现，自主回合不推。',
  '（完）'
];
/** 账本八种类型（同内核 ledger::TYPES）。 */
const LEDGER_TYPES: string[] = ['fact', 'gain', 'loss', 'shelved', 'persona', 'lead', 'promise', 'container'];
const DAY_MS: number = 24 * 60 * 60 * 1000;

function pad(n: number, width: number): string {
  let s = `${Math.floor(Math.abs(n))}`;
  while (s.length < width) {
    s = '0' + s;
  }
  return s;
}

/** 毫秒时间戳 → 本地时区 ISO（毫秒、带偏移），同引擎给的 t 的写法。 */
function isoLocal(ms: number): string {
  const d = new Date(ms);
  const off = -d.getTimezoneOffset();
  const sign = off >= 0 ? '+' : '-';
  const a = Math.abs(off);
  return `${d.getFullYear()}-${pad(d.getMonth() + 1, 2)}-${pad(d.getDate(), 2)}T${pad(d.getHours(), 2)}:` +
    `${pad(d.getMinutes(), 2)}:${pad(d.getSeconds(), 2)}.${pad(d.getMilliseconds(), 3)}${sign}${pad(Math.floor(a / 60), 2)}:` +
    `${pad(a % 60, 2)}`;
}

/** 去掉首尾空白；空串、不填都当没有。 */
function optText(s: string | null | undefined): string | undefined {
  if (s === undefined || s === null) {
    return undefined;
  }
  const t = s.trim();
  return t.length > 0 ? t : undefined;
}

/** 路径的最后一段（/ 和 \ 都认）。 */
function baseName(path: string): string {
  const p = path.trim();
  const i = Math.max(p.lastIndexOf('/'), p.lastIndexOf('\\'));
  return i >= 0 ? p.substring(i + 1) : p;
}

function clampInt(n: number, lo: number, hi: number): number {
  if (!Number.isFinite(n)) {
    return lo;
  }
  return Math.min(hi, Math.max(lo, Math.floor(n)));
}

/** YYYY-MM-DD？ */
function isDay(s: string): boolean {
  return /^\d{4}-\d{2}-\d{2}$/.test(s);
}

/** 本地日期 YYYY-MM-DD 的 0 点（毫秒）。 */
function dayStartMs(day: string): number {
  const y = Number(day.substring(0, 4));
  const m = Number(day.substring(5, 7));
  const d = Number(day.substring(8, 10));
  return new Date(y, m - 1, d).getTime();
}

/**
 * 检索的时间边界（同引擎 EchoQuery 的口径）：RFC 3339，或纯日期（since 当天 0 点，until 次日 0 点、不含）。
 * 不填返回 NaN；解析不了抛 Invalid(field)。返回的 until 一律是「不含」的上界。
 */
function boundMs(s: string | undefined, field: string, isUntil: boolean): number {
  const t = optText(s);
  if (t === undefined) {
    return NaN;
  }
  if (isDay(t)) {
    return dayStartMs(t) + (isUntil ? DAY_MS : 0);
  }
  const ms = Date.parse(t);
  if (Number.isNaN(ms)) {
    throw new EngineError(`${field} 要写成 RFC 3339（如 2026-12-02T10:22:33+08:00）或 YYYY-MM-DD`, 'INVALID_INPUT', field);
  }
  return isUntil ? ms + 1 : ms;
}

/** 一个假回合怎么跑。 */
class FakeTurnPlan {
  /** 慢慢吐字（假场景 running 的慢回合）。 */
  slow: boolean = false;
  /** 第 1 步推一条主动想起（只有用户发的回合）。 */
  recall: boolean = false;
  /** 第 1 步做完就「步数到顶」。 */
  stopAtLimit: boolean = false;
  /** 「继续执行」开的回合。 */
  continued: boolean = false;
}

/** 用量合计的累加器（同引擎 Totals 的口径：混币种或有用量却全无价目时 cost 为空，一条有用量的都没有为 0）。 */
class UsageAcc {
  requests: number = 0;
  failures: number = 0;
  prompt: number = 0;
  completion: number = 0;
  cached: number = 0;
  cacheWrite: number = 0;
  reasoning: number = 0;
  cost: number = 0;
  used: number = 0;
  priced: number = 0;
  unpriced: number = 0;
  currencies: string[] = [];

  add(e: RequestEventInfo, cost: number | undefined, currency: string): void {
    this.requests += 1;
    if (!e.ok) {
      this.failures += 1;
    }
    this.prompt += e.promptTokens;
    this.completion += e.completionTokens;
    this.cached += e.cachedTokens;
    this.cacheWrite += e.cacheWriteTokens;
    this.reasoning += e.reasoningTokens;
    if (e.promptTokens + e.completionTokens === 0) {
      return;
    }
    this.used += 1;
    if (cost === undefined) {
      this.unpriced += 1;
      return;
    }
    this.priced += 1;
    this.cost += cost;
    if (!this.currencies.includes(currency)) {
      this.currencies.push(currency);
    }
  }

  currency(): string | undefined {
    return this.currencies.length === 1 ? this.currencies[0] : undefined;
  }

  totals(): UsageTotalsInfo {
    let cost: number | undefined = undefined;
    if (this.used === 0) {
      cost = 0;
    } else if (this.priced > 0 && this.currencies.length === 1) {
      cost = Math.round(this.cost * 1000000) / 1000000;
    }
    const t: UsageTotalsInfo = {
      requests: this.requests,
      failures: this.failures,
      promptTokens: this.prompt,
      completionTokens: this.completion,
      cachedTokens: this.cached,
      cacheWriteTokens: this.cacheWrite,
      reasoningTokens: this.reasoning,
      cost: cost
    };
    return t;
  }
}

/** 汇总里的一组（按 key 归拢，保留第一次见到的 label）。 */
class UsageGroupAcc {
  key: string;
  label: string;
  acc: UsageAcc = new UsageAcc();

  constructor(key: string, label: string) {
    this.key = key;
    this.label = label;
  }
}

function sleep(ms: number): Promise<void> {
  return new Promise<void>((resolve) => {
    setTimeout(() => {
      resolve();
    }, ms);
  });
}

function nowMs(): number {
  return Date.now();
}

/** 把一句话切成几个字一段，模拟流式吐字。 */
function pieces(s: string, size: number): string[] {
  const out: string[] = [];
  for (let i = 0; i < s.length; i += size) {
    out.push(s.substring(i, i + size));
  }
  return out;
}

function copyImage(i: ImageBytes): ImageBytes {
  const c: ImageBytes = { mediaType: i.mediaType, bytes: i.bytes.slice() };
  return c;
}

function writeAscii(v: DataView, at: number, s: string): void {
  for (let i = 0; i < s.length; i++) {
    v.setUint8(at + i, s.charCodeAt(i));
  }
}

/** 现算一段很短的提示音（16 位单声道 WAV）：需要操作是上扬两音，完成是下行三音。 */
function chimeWav(kind: NoticeKind): Uint8Array {
  const rate = 22050;
  const freqs: number[] = kind === NoticeKind.Attention ? [659.25, 880.0] : [783.99, 659.25, 523.25];
  const per = Math.floor(rate * 0.18);
  const n = per * freqs.length;
  const buf = new ArrayBuffer(44 + n * 2);
  const v = new DataView(buf);
  writeAscii(v, 0, 'RIFF');
  v.setUint32(4, 36 + n * 2, true);
  writeAscii(v, 8, 'WAVE');
  writeAscii(v, 12, 'fmt ');
  v.setUint32(16, 16, true);
  v.setUint16(20, 1, true);
  v.setUint16(22, 1, true);
  v.setUint32(24, rate, true);
  v.setUint32(28, rate * 2, true);
  v.setUint16(32, 2, true);
  v.setUint16(34, 16, true);
  writeAscii(v, 36, 'data');
  v.setUint32(40, n * 2, true);
  for (let i = 0; i < n; i++) {
    const f = freqs[Math.floor(i / per)];
    const t = (i % per) / rate;
    const s = Math.sin(2 * Math.PI * f * t) * Math.exp(-t * 12) * 0.5;
    v.setInt16(44 + i * 2, Math.round(s * 32767), true);
  }
  return new Uint8Array(buf);
}

const NULL_SINK: TurnSink = {
  onUpdate: (u: TurnUpdate) => {
  }
};

/** 假回合的控制：能换 sink（接回）、能等用户回答 / 批准。 */
class FakeTurnControl implements TurnControl {
  turnId: string;
  sessionId: string;
  origin: TurnOriginKind;
  startedAt: string;
  cancelled: boolean = false;
  ended: boolean = false;
  sink: TurnSink = NULL_SINK;
  lastPhase: TurnPhase = phaseOf(PhaseKind.Queued, 0, '');
  pendingAsk: AskPrompt | null = null;
  pendingApproval: ApprovalPrompt | null = null;
  /** 这一回合推过的主动想起：接回时补发一次（同引擎「重新挂 observer 时可能补发」，界面要按回合 + 内容去重）。 */
  recall: MemoryRecallInfo | null = null;
  onSteer: (text: string) => void = (text: string) => {};
  private waiter: ((v: string) => void) | null = null;

  constructor(turnId: string, sessionId: string, origin: TurnOriginKind, sink: TurnSink) {
    this.turnId = turnId;
    this.sessionId = sessionId;
    this.origin = origin;
    this.startedAt = new Date().toISOString();
    this.sink = sink;
  }

  /** 推一条更新给当前的 sink（记下最新阶段，接回时补发）。 */
  emit(u: TurnUpdate): void {
    const ph = u.phase;
    if (u.kind === UpdateKind.Phase && ph !== undefined) {
      this.lastPhase = ph;
    }
    try {
      this.sink.onUpdate(u);
    } catch (e) {
      console.warn(`AgentSoul 界面处理回合更新出错：${(e as Error).message}`);
    }
  }

  private ensureLive(): void {
    if (this.ended) {
      throw new EngineError('这个回合已经结束了', 'TURN_GONE');
    }
  }

  cancel(): void {
    if (this.ended) {
      return;
    }
    this.cancelled = true;
    this.release('cancel');
  }

  steer(text: string): void {
    this.ensureLive();
    this.onSteer(text);
  }

  answer(askId: string, reply: AskReply): void {
    this.ensureLive();
    const ask = this.pendingAsk;
    if (ask === null || ask.id !== askId) {
      return;
    }
    this.pendingAsk = null;
    let said = '没回答';
    if (reply.kind === AskReplyKind.Choice) {
      const opt = reply.index >= 0 && reply.index < ask.options.length ? ask.options[reply.index] : '';
      said = `选了「${opt}」`;
    } else if (reply.kind === AskReplyKind.Text) {
      said = reply.text;
    }
    this.release(said);
  }

  approve(requestId: string, allow: boolean): void {
    this.ensureLive();
    const ap = this.pendingApproval;
    if (ap === null || ap.id !== requestId) {
      return;
    }
    this.pendingApproval = null;
    this.release(allow ? 'allow' : 'deny');
  }

  detach(): void {
    this.sink = NULL_SINK;
  }

  /** 换上新的 sink：先补发当前阶段和挂起的提问 / 审批（同引擎的 attachObserver）。 */
  attach(sink: TurnSink): void {
    this.sink = sink;
    const p: TurnUpdate = { kind: UpdateKind.Phase, phase: this.lastPhase };
    this.emit(p);
    const rc = this.recall;
    if (rc !== null) {
      const r: TurnUpdate = { kind: UpdateKind.MemoryRecall, recall: rc };
      this.emit(r);
    }
    const ask = this.pendingAsk;
    if (ask !== null) {
      const u: TurnUpdate = { kind: UpdateKind.Ask, ask: ask };
      this.emit(u);
    }
    const ap = this.pendingApproval;
    if (ap !== null) {
      const u: TurnUpdate = { kind: UpdateKind.Approval, approval: ap };
      this.emit(u);
    }
  }

  /** 等用户回答 / 批准（或者取消）。 */
  wait(): Promise<string> {
    return new Promise<string>((resolve) => {
      this.waiter = (v: string) => {
        resolve(v);
      };
    });
  }

  private release(v: string): void {
    const w = this.waiter;
    this.waiter = null;
    if (w !== null) {
      w(v);
    }
  }
}

/**
 * 假引擎：数据都在内存里，流式回复是定时吐字。用于预览，以及没接上引擎时的演示模式（界面会标出来）。
 * 不联网、不碰 HUKS。本机模拟供应商的两个模型：m（不收图、不思考、窗口 4096）、m2（收图、能思考、窗口 32768）。
 */
export class FakeEngine implements EngineApi {
  kind: string = 'fake';

  private onboarded: boolean;
  private scenario: FakeScenario;
  private assistantName: string = '小墨';
  private userCall: string = '你';
  private ledgerName: string = '记忆账本';
  private providerList: ProviderItem[] = [];
  private selectedProvider: string = '';
  private selectedModel: string = '';
  /** 选定的思考挡位；空串 = 不发思考参数。 */
  private selectedEffort: string = '';
  private sessions: SessionItem[] = [];
  private frameStore: Map<string, FrameItem[]> = new Map<string, FrameItem[]>();
  /** 带图的帧：`<会话>#<seq>` → 图。 */
  private imageStore: Map<string, ImageBytes[]> = new Map<string, ImageBytes[]>();
  private ledger: LedgerRow[] = [];
  private pendingList: PendingTurn[] = [];
  private inboxList: InboxEntry[] = [];
  private turns: Map<string, FakeTurnControl> = new Map<string, FakeTurnControl>();
  private notify: NotifyConfig = defaultNotifyConfig();
  private ttsApiKey: boolean = false;
  private ttsBreezeKey: boolean = false;
  private readOnlyOn: ReadOnlyInfo | null = null;
  private runningStarted: boolean = false;
  private nextSeq: number = 1;
  private nextSession: number = 1;
  private nextTurn: number = 1;
  private nextBeat: number = 1;
  // —— FFI 17 ——
  private huanqi: HuanqiConfig = defaultHuanqiConfig();
  private autonomy: AutonomyConfig = defaultAutonomyConfig();
  /** 用户自定义价目（内置价目同真引擎，是空表）。 */
  private userPrices: ModelPriceInfo[] = [];
  /** 请求明细：假回合每走一步记一条。 */
  private usageLog: RequestEventInfo[] = [];
  private nextRequest: number = 1;
  /** 导过的方舟 jsonl（文件名）：同一个文件导第二次什么都不写。 */
  private importedArk: string[] = [];
  /** 暂存好、等重启换上的导出包标签；null = 没有。 */
  private pendingRestore: string | null = null;
  /** 接下来几次 reopen 要失败（假场景 restartfail，或 failNextRestarts）。 */
  private restartFailures: number = 0;
  /** reopen 失败后引擎处在关闭状态：会抛错的调用一律报 ENGINE_CLOSED。 */
  private closed: boolean = false;
  private restoreNote: string | null = null;

  /**
   * onboarded 为 true 时跳过首启，并预先选好一个免 key 的模拟供应商，可以直接对话。
   * scenario 不传 = 没有任何假场景（默认行为）。
   */
  constructor(onboarded: boolean, scenario?: FakeScenario) {
    this.onboarded = onboarded;
    this.scenario = scenario !== undefined ? scenario : new FakeScenario();
    this.restartFailures = this.scenario.restartFailures;
    const deepseek: ProviderItem = {
      id: 'deepseek', name: 'DeepSeek', proto: 'openai', protocolSupported: true,
      baseUrl: 'https://api.deepseek.com/v1', defaultModel: 'deepseek-chat',
      models: ['deepseek-chat', 'deepseek-reasoner'], keyStatus: KeyStatus.Missing, active: false, custom: false
    };
    const claude: ProviderItem = {
      id: 'claude', name: 'Claude 官方', proto: 'anthropic', protocolSupported: true,
      baseUrl: 'https://api.anthropic.com', defaultModel: 'claude-sonnet-5-5',
      models: ['claude-sonnet-5-5', 'claude-haiku-4-5'], keyStatus: KeyStatus.Missing, active: false, custom: false
    };
    const gemini: ProviderItem = {
      id: 'gemini', name: 'Gemini 官方', proto: 'gemini', protocolSupported: true,
      baseUrl: 'https://generativelanguage.googleapis.com/v1beta', defaultModel: 'gemini-3.8-flash',
      models: ['gemini-3.8-flash'], keyStatus: KeyStatus.Missing, active: false, custom: false
    };
    const local: ProviderItem = {
      id: 'mock-local', name: '本机模拟', proto: 'openai', protocolSupported: true,
      baseUrl: 'http://127.0.0.1:11434/v1', defaultModel: 'm',
      models: ['m', 'm2'], keyStatus: KeyStatus.NotNeeded, active: false, custom: true
    };
    this.providerList = [deepseek, claude, gemini, local];
    if (onboarded) {
      this.selectedProvider = 'mock-local';
      this.selectedModel = 'm';
      this.seedLedger();
      this.seedUsage();
    }
    this.seedScenario();
  }

  /** 让接下来 n 次重启（reopen）失败（测「再试一次」；同假场景 restartfail）。 */
  failNextRestarts(n: number): void {
    this.restartFailures = Math.max(0, Math.floor(n));
  }

  /** reopen 失败后处在关闭状态：同真引擎，会抛错的调用报 Busy(ENGINE_CLOSED)。 */
  private alive(): void {
    if (this.closed) {
      throw new EngineError('正忙：引擎已经关闭：请改用重新打开的引擎', 'ENGINE_CLOSED');
    }
  }

  /** 演示账本：第 1 行初始化，再四行演示数据（第 3 行是主动想起推的那一条）。 */
  private seedLedger(): void {
    this.ledger.push(this.seedRow());
    this.pushRow('2026-12-09T09:05:00+08:00', 'container', '运行环境：演示设备 / 演示系统 / AgentSoul 演示版（演示数据）', false, undefined);
    this.pushRow('2026-12-09T20:30:00+08:00', 'fact', '你说过周五下午写周报最顺手，提醒定在周五 15:00（演示数据）', true, undefined);
    this.pushRow('2026-12-10T08:10:00+08:00', 'shelved', '想把读书笔记整理成提纲，还没开始：等这周忙完再说（演示数据）', false, undefined);
    this.pushRow('2026-12-10T09:00:00+08:00', 'promise', '答应下周一前把提纲初稿给你看（演示数据）', false, '墨:4');
  }

  private pushRow(t: string, entryType: string, text: string, byUser: boolean, ledgerRef: string | undefined): LedgerRow {
    const r: LedgerRow = {
      rowId: this.ledger.length + 1,
      t: t,
      entryType: entryType,
      text: text,
      ledgerRef: ledgerRef,
      byUser: byUser,
      imported: false
    };
    this.ledger.push(r);
    return r;
  }

  /** 演示的历史请求明细（固定的时间和用量）。 */
  private seedUsage(): void {
    this.usageLog.push(this.fakeRequest('2026-12-08T10:00:00.000+08:00', 's_fake_demo', 'turn-fake-demo-1',
      TurnOriginKind.User, true, ''));
    this.usageLog.push(this.fakeRequest('2026-12-08T10:00:05.000+08:00', 's_fake_demo', 'turn-fake-demo-1',
      TurnOriginKind.User, true, ''));
    this.usageLog.push(this.fakeRequest('2026-12-09T03:00:00.000+08:00', 's_fake_demo', 'turn-fake-demo-2',
      TurnOriginKind.Autonomy, true, ''));
    this.usageLog.push(this.fakeRequest('2026-12-09T21:15:00.000+08:00', 's_fake_demo', 'turn-fake-demo-3',
      TurnOriginKind.User, false, 'HTTP_429'));
  }

  /** 一条假请求：用量按序号算（确定性），失败的没有输出。 */
  private fakeRequest(t: string, sessionId: string, turnId: string, origin: TurnOriginKind, ok: boolean,
    errorCode: string): RequestEventInfo {
    const n = this.nextRequest;
    this.nextRequest += 1;
    const sel = this.modelFor(sessionId);
    const e: RequestEventInfo = {
      t: t,
      sessionId: sessionId,
      turnId: turnId,
      origin: origin,
      provider: sel.provider.length > 0 ? sel.provider : 'mock-local',
      model: sel.model.length > 0 ? sel.model : 'm',
      promptTokens: ok ? 1200 + 40 * n : 1200,
      completionTokens: ok ? 180 + 10 * n : 0,
      cachedTokens: ok ? 800 : 0,
      cacheWriteTokens: 0,
      reasoningTokens: ok ? 60 : 0,
      latencyMs: ok ? 900 + 20 * n : 300,
      ok: ok,
      errorCode: ok ? undefined : errorCode
    };
    return e;
  }

  // —— 假场景的初始数据（全部确定性的） ——

  private addSession(id: string, title: string): string {
    const s: SessionItem = { id: id, title: title, updatedAt: nowMs(), frames: 0, archived: false };
    this.sessions.push(s);
    this.frameStore.set(id, []);
    return id;
  }

  private seedScenario(): void {
    const sc = this.scenario;
    const now = nowMs();
    if (sc.longSession) {
      const sid = this.addSession('s_fake_long', '演示：长会话（320 帧）');
      const base = now - 320 * 60000;
      for (let i = 0; i < 320; i++) {
        const user = i % 2 === 0;
        const text = user ?
          `（演示长会话）第 ${i + 1} 帧：用户说的话。往前翻能一直翻到第 1 帧。` :
          `（演示长会话）第 ${i + 1} 帧：灵魂的回复。这一段故意写得长一点，好让上下文水位涨起来，测肺活量条和换气。`;
        this.pushFrame(sid, user ? 'user' : 'assistant', text, '', '', false, 0, base + i * 60000);
      }
    }
    if (sc.interrupted) {
      const a = this.addSession('s_fake_cut', '演示：被中断的回合');
      this.pushFrame(a, 'user', '帮我把这周的待办按轻重缓急排一下', '', '', false, 0, now - 600000);
      const la = this.pushFrame(a, 'assistant', '好的，我先把待办列出来……', '', '', false, 0, now - 590000);
      this.pendingList.push({
        sessionId: a, turnId: `${a}#${la}`, kind: PendingTurnKind.Interrupted, lastSeq: la, at: now - 590000,
        detail: '回合被中断了（演示：进程被系统收回）'
      });
      const b = this.addSession('s_fake_unsure', '演示：结果不明的请求');
      const lb = this.pushFrame(b, 'user', '把刚才那段话翻成英文', '', '', false, 0, now - 300000);
      this.pendingList.push({
        sessionId: b, turnId: `${b}#${lb}`, kind: PendingTurnKind.Unconfirmed, lastSeq: lb, at: now - 300000,
        detail: '请求已发出、结果不明（演示：发出后网络断了）'
      });
    }
    if (sc.inbox) {
      this.inboxList.push({
        id: 'inbox-fake-1', at: '2026-12-09T08:30:00+08:00', tier: 'ask',
        title: '演示：要不要把周报提醒改到周五下午？', facts: '最近三周的周报都是周五下午写的。',
        why: '提醒时间和习惯对不上，提醒常被忽略。', status: InboxState.Pending, overdue: false, charter: 'ask'
      });
      this.inboxList.push({
        id: 'inbox-fake-2', at: '2026-12-08T21:10:00+08:00', tier: 'audit',
        title: '演示：一条承诺等你确认', facts: '账本里新写了一条 promise（演示数据）。',
        why: 'promise 要本人签字才算数。', status: InboxState.Pending, auditDeadline: '2026-12-09T09:00:00+08:00',
        overdue: true, charter: 'pass'
      });
    }
    if (sc.readOnly) {
      const r: ReadOnlyInfo = { level: ReadOnlyKind.LedgerOnly, code: 'STORAGE_LOW', reason: '演示：存储空间不足，账本暂时只读' };
      this.readOnlyOn = r;
    }
    if (sc.running) {
      const sid = this.addSession('s_fake_run', '演示：正在跑的回合');
      this.pushFrame(sid, 'user', '帮我把这周的读书笔记整理成提纲', '', '', false, 0, now - 5000);
    }
  }

  private seedRow(): LedgerRow {
    const r: LedgerRow = {
      rowId: 1,
      t: '2026-12-09T09:00:00+08:00',
      entryType: 'fact',
      text: `《${this.ledgerName}》初始化完成（演示数据，接上真引擎后是真的账本）`,
      byUser: false,
      imported: false
    };
    return r;
  }

  private findProvider(id: string): ProviderItem | undefined {
    return this.providerList.find((p: ProviderItem) => p.id === id);
  }

  /** 这个会话实际用的模型：会话单独设了就用它，否则跟随全局选的。 */
  private modelFor(sessionId: string): ModelChoice {
    const s = this.sessions.find((x: SessionItem) => x.id === sessionId);
    const m = s !== undefined ? s.model : undefined;
    if (m !== undefined) {
      const c: ModelChoice = { provider: m.provider, model: m.model, reasoningEffort: m.reasoningEffort };
      return c;
    }
    const g: ModelChoice = {
      provider: this.selectedProvider,
      model: this.selectedModel,
      reasoningEffort: this.selectedEffort.length > 0 ? this.selectedEffort : undefined
    };
    return g;
  }

  /** 这个会话能不能开回合（会话级模型优先）。 */
  private readinessFor(sessionId: string): Readiness {
    const s = this.sessions.find((x: SessionItem) => x.id === sessionId);
    const m = s !== undefined ? s.model : undefined;
    if (m === undefined) {
      return this.readiness();
    }
    const p = this.findProvider(m.provider);
    const hasKey = p !== undefined && (p.keyStatus === KeyStatus.Stored || p.keyStatus === KeyStatus.NotNeeded);
    const r: Readiness = {
      ready: hasKey,
      provider: m.provider,
      model: m.model,
      reasoningEffort: m.reasoningEffort,
      reason: hasKey ? undefined : '这个会话单独选的供应商还没有 API Key'
    };
    return r;
  }

  private readiness(): Readiness {
    const p = this.findProvider(this.selectedProvider);
    if (p === undefined || this.selectedModel.length === 0) {
      const r: Readiness = { ready: false, provider: 'deepseek', model: 'deepseek-chat', reason: '还没有 API Key' };
      return r;
    }
    if (!p.protocolSupported) {
      const r: Readiness = { ready: false, provider: p.id, model: this.selectedModel, reason: `${p.proto} 协议手机端还没实现` };
      return r;
    }
    const hasKey = p.keyStatus === KeyStatus.Stored || p.keyStatus === KeyStatus.NotNeeded;
    const r: Readiness = {
      ready: hasKey,
      provider: p.id,
      model: this.selectedModel,
      reasoningEffort: this.selectedEffort.length > 0 ? this.selectedEffort : undefined,
      reason: hasKey ? undefined : '还没有 API Key'
    };
    return r;
  }

  /** 假的模型能力：按模型名定（确定性）。m 什么都不支持、窗口很小；m2 收图、能思考。 */
  private profileOf(provider: string, model: string): ModelProfileInfo {
    const m = model.trim().toLowerCase();
    const vision = m === 'm2' || m.includes('claude') || m.includes('gemini') || m.includes('-vl') || m.includes('gpt-4o');
    const reasoning = m === 'm2' || m.includes('reasoner') || m.includes('claude') || m.includes('gemini');
    let efforts: string[] = [];
    if (reasoning) {
      efforts = m.includes('claude') ? ['low', 'medium', 'high', 'max'] : ['low', 'medium', 'high'];
    }
    let win = 131072;
    if (m === 'm') {
      win = 4096;
    } else if (m === 'm2') {
      win = 32768;
    } else if (m.includes('claude')) {
      win = 200000;
    } else if (m.includes('gemini')) {
      win = 1048576;
    }
    // 预算口径同契约 §1.10「有效预算」
    const reserve = Math.min(win * 0.35, 4096);
    const margin = Math.min(win * 0.2, 4096);
    const floor = Math.min(win * 0.5, 4096);
    const budget = Math.min(40000, Math.max(floor, Math.floor(win * 0.8 - reserve - margin)));
    const p: ModelProfileInfo = {
      provider: provider,
      model: model,
      name: model,
      contextWindow: win,
      windowSource: m === 'm' || m === 'm2' ? WindowSourceKind.Default : WindowSourceKind.Preset,
      maxOutputTokens: 4096,
      maxOutputLimit: reasoning ? 32768 : undefined,
      supportsVision: vision,
      supportsReasoning: reasoning,
      reasoningEfforts: efforts,
      defaultReasoningEffort: reasoning ? 'medium' : 'off',
      disableThinkingCompat: false,
      budgetTokens: Math.floor(budget),
      hasOverride: false
    };
    return p;
  }

  // —— 状态与首启 ——

  async status(): Promise<AppStatus> {
    this.alive();
    const s: AppStatus = {
      onboardingDone: this.onboarded,
      ledgerName: this.ledgerName,
      ledgerRows: this.ledger.length,
      llm: this.readiness()
    };
    return s;
  }

  async onboardingDefaults(): Promise<OnboardingDefaults> {
    const d: OnboardingDefaults = { assistantName: this.assistantName, userCall: this.userCall };
    return d;
  }

  async completeOnboarding(assistantName: string, userCall: string, ledgerName: string): Promise<void> {
    const name = assistantName.trim();
    const call = userCall.trim();
    if (name.length === 0 || call.length === 0) {
      throw new EngineError('名字和称呼都要填', 'INVALID_INPUT');
    }
    this.assistantName = name;
    this.userCall = call;
    if (ledgerName.trim().length > 0) {
      this.ledgerName = ledgerName.trim();
    }
    if (this.ledger.length === 0) {
      this.seedLedger();
    }
    this.onboarded = true;
  }

  // —— 供应商 ——

  async providers(): Promise<ProviderItem[]> {
    return this.providerList.map((p: ProviderItem) => {
      const c = copyProvider(p);
      c.active = p.id === this.selectedProvider;
      return c;
    });
  }

  async saveProvider(draft: ProviderDraft): Promise<ProviderItem> {
    const url = draft.baseUrl.trim();
    if (!url.startsWith('http://') && !url.startsWith('https://')) {
      throw new EngineError('Base URL 要以 http:// 或 https:// 开头', 'INVALID_INPUT');
    }
    const proto = (draft.protocol ?? 'openai').trim().toLowerCase();
    if (!PROVIDER_PROTOCOLS.includes(proto)) {
      throw new EngineError(`协议 ${proto} 手机端还没实现（只支持 openai / anthropic / gemini）`, 'PROTOCOL_NOT_IMPLEMENTED', 'protocol');
    }
    const local = url.includes('127.0.0.1') || url.includes('localhost');
    const hasKey = (draft.apiKey ?? '').length > 0;
    const old = this.findProvider(draft.id);
    let keyStatus = hasKey ? KeyStatus.Stored : (local ? KeyStatus.NotNeeded : KeyStatus.Missing);
    if (!hasKey && old !== undefined && old.keyStatus === KeyStatus.Stored) {
      keyStatus = KeyStatus.Stored;
    }
    const item: ProviderItem = {
      id: draft.id,
      name: draft.name,
      proto: proto,
      protocolSupported: true,
      baseUrl: url,
      defaultModel: draft.model,
      models: draft.model.length > 0 ? [draft.model] : [],
      keyStatus: keyStatus,
      active: draft.id === this.selectedProvider,
      custom: true
    };
    const i = this.providerList.findIndex((p: ProviderItem) => p.id === draft.id);
    if (i >= 0) {
      this.providerList[i] = item;
    } else {
      this.providerList.push(item);
    }
    return copyProvider(item);
  }

  async removeProvider(id: string): Promise<void> {
    this.providerList = this.providerList.filter((p: ProviderItem) => !(p.id === id && p.custom));
    if (this.selectedProvider === id) {
      this.selectedProvider = '';
      this.selectedModel = '';
    }
  }

  async setApiKey(provider: string, key: string): Promise<void> {
    const p = this.findProvider(provider);
    if (p === undefined) {
      throw new EngineError(`找不到：${provider}`);
    }
    p.keyStatus = key.length > 0 ? KeyStatus.Stored : KeyStatus.Missing;
  }

  async clearApiKey(provider: string): Promise<void> {
    const p = this.findProvider(provider);
    if (p !== undefined && p.keyStatus !== KeyStatus.NotNeeded) {
      p.keyStatus = KeyStatus.Missing;
    }
  }

  async testProvider(id: string): Promise<ProviderCheckResult> {
    await sleep(300);
    const p = this.findProvider(id);
    if (p === undefined) {
      throw new EngineError(`找不到：${id}`);
    }
    if (p.keyStatus === KeyStatus.Missing || p.keyStatus === KeyStatus.NeedsReentry) {
      throw new EngineError(`还没配好模型：${p.name} 还没有 API Key`, 'LLM_NOT_READY');
    }
    const r: ProviderCheckResult = { model: p.defaultModel, replyPreview: '你好，我在。', latencyMs: 320 };
    return r;
  }

  async probeModels(provider: ProviderItem): Promise<ProbeOutcome> {
    await sleep(300);
    const r: ProbeOutcome = { ok: true, models: provider.models.length > 0 ? provider.models.slice() : ['m', 'm2'] };
    return r;
  }

  async selectModel(provider: string, model: string, reasoningEffort?: string | null): Promise<Readiness> {
    if (this.findProvider(provider) === undefined) {
      throw new EngineError(`找不到：${provider}`, 'NOT_FOUND');
    }
    this.selectedProvider = provider;
    this.selectedModel = model;
    this.selectedEffort = reasoningEffort !== undefined && reasoningEffort !== null ? reasoningEffort.trim() : '';
    return this.readiness();
  }

  async modelProfile(provider: string, model: string): Promise<ModelProfileInfo> {
    if (this.findProvider(provider) === undefined) {
      throw new EngineError(`找不到：供应商 ${provider}`, 'NOT_FOUND');
    }
    const m = model.trim();
    if (m.length === 0 || m.length > 160 || m.includes('\n')) {
      throw new EngineError('模型名不能为空、不能超过 160 字、不能换行', 'INVALID_INPUT', 'model');
    }
    return this.profileOf(provider, m);
  }

  // —— 会话 ——

  async listSessions(): Promise<SessionItem[]> {
    this.alive();
    const list = this.sessions.filter((s: SessionItem) => !s.archived);
    list.sort((a: SessionItem, b: SessionItem) => b.updatedAt - a.updatedAt);
    return list;
  }

  async createSession(): Promise<SessionItem> {
    this.alive();
    const s: SessionItem = {
      id: `s_fake${this.nextSession}`,
      updatedAt: nowMs(),
      frames: 0,
      archived: false
    };
    this.nextSession += 1;
    this.sessions.push(s);
    this.frameStore.set(s.id, []);
    return s;
  }

  async deleteSession(id: string): Promise<void> {
    this.sessions = this.sessions.filter((s: SessionItem) => s.id !== id);
    this.frameStore.delete(id);
  }

  async frames(sessionId: string, limit: number): Promise<FrameBatch> {
    this.alive();
    const all = this.frameStore.get(sessionId);
    if (all === undefined) {
      throw new EngineError(`找不到：会话 ${sessionId}`, 'NOT_FOUND');
    }
    const page = all.slice(Math.max(0, all.length - limit));
    const b: FrameBatch = { frames: page, hasMore: all.length > page.length };
    return b;
  }

  async framesBefore(sessionId: string, beforeSeq: number, limit: number): Promise<FrameBatch> {
    this.alive();
    const all = this.frameStore.get(sessionId);
    if (all === undefined) {
      throw new EngineError(`找不到：会话 ${sessionId}`, 'NOT_FOUND');
    }
    const older = all.filter((f: FrameItem) => f.seq < beforeSeq);
    const n = Math.max(1, Math.floor(limit));
    const page = older.slice(Math.max(0, older.length - n));
    const b: FrameBatch = { frames: page, hasMore: older.length > page.length };
    return b;
  }

  async frameImage(sessionId: string, seq: number, index: number): Promise<ImageBytes> {
    const imgs = this.imageStore.get(`${sessionId}#${seq}`);
    if (imgs === undefined || index < 0 || index >= imgs.length) {
      throw new EngineError(`找不到：${sessionId}#${seq} 的第 ${index} 张图`, 'NOT_FOUND');
    }
    return copyImage(imgs[index]);
  }

  /** 追加一帧，返回它的 seq。subKind / toolName / reasoning 给空串表示没有。 */
  private pushFrame(sessionId: string, kind: string, text: string, subKind: string, toolName: string, steer: boolean,
    images: number, t: number, reasoning: string = ''): number {
    const f: FrameItem = {
      seq: this.nextSeq,
      kind: kind,
      subKind: subKind.length > 0 ? subKind : undefined,
      t: t,
      text: text,
      toolName: toolName.length > 0 ? toolName : undefined,
      steer: steer,
      images: images,
      reasoning: reasoning.length > 0 ? reasoning : undefined
    };
    this.nextSeq += 1;
    const list = this.frameStore.get(sessionId);
    if (list !== undefined) {
      list.push(f);
    }
    const s = this.sessions.find((x: SessionItem) => x.id === sessionId);
    if (s !== undefined) {
      s.updatedAt = f.t;
      s.frames += 1;
      if (s.title === undefined && kind === 'user') {
        s.title = text.substring(0, 20);
      }
    }
    return f.seq;
  }

  private appendFrame(sessionId: string, kind: string, text: string, toolName: string, steer: boolean): number {
    return this.pushFrame(sessionId, kind, text, '', toolName, steer, 0, nowMs());
  }

  /** 这个会话有没有回合在跑。 */
  private busy(sessionId: string): boolean {
    let hit = false;
    this.turns.forEach((c: FakeTurnControl) => {
      if (c.sessionId === sessionId && !c.ended) {
        hit = true;
      }
    });
    return hit;
  }

  /** 用户直接发新消息 = 放弃这个会话待处理的中断（契约 §3.2）。 */
  private dropPending(sessionId: string): void {
    const before = this.pendingList.length;
    this.pendingList = this.pendingList.filter((p: PendingTurn) => p.sessionId !== sessionId);
    if (this.pendingList.length !== before) {
      publishPending(this.pendingList.length);
    }
  }

  private newTurn(sessionId: string, origin: TurnOriginKind, sink: TurnSink): FakeTurnControl {
    const control = new FakeTurnControl(`turn-fake-${this.nextTurn}`, sessionId, origin, sink);
    this.nextTurn += 1;
    control.onSteer = (s: string) => {
      this.appendFrame(sessionId, 'user', s, '', true);
    };
    this.turns.set(control.turnId, control);
    return control;
  }

  async startTurn(sessionId: string, text: string, sink: TurnSink, images?: ImageBytes[],
    maxSteps?: number): Promise<TurnControl> {
    this.alive();
    if (!this.frameStore.has(sessionId)) {
      throw new EngineError(`找不到：会话 ${sessionId}`, 'NOT_FOUND');
    }
    const r = this.readinessFor(sessionId);
    if (!r.ready) {
      throw new EngineError(`还没配好模型：${r.reason ?? '先在「设置 → 模型与供应商」选一个能用的模型'}`, 'LLM_NOT_READY');
    }
    const imgs: ImageBytes[] = images !== undefined ? images : [];
    const bad = checkImages(imgs);
    if (bad.length > 0) {
      throw new EngineError(bad, 'INVALID_IMAGE', 'images');
    }
    if (maxSteps !== undefined) {
      const badSteps = checkMaxSteps(maxSteps);
      if (badSteps.length > 0) {
        throw new EngineError(badSteps, 'INVALID_INPUT', 'maxSteps');
      }
    }
    const sel = this.modelFor(sessionId);
    if (imgs.length > 0 && !this.profileOf(sel.provider, sel.model).supportsVision) {
      throw new EngineError(MODEL_NO_VISION_TEXT, 'MODEL_NO_VISION', 'images');
    }
    if (this.busy(sessionId)) {
      throw new EngineError('正忙：这个会话已经有一个回合在跑', 'TURN_ACTIVE');
    }
    this.dropPending(sessionId);
    const seq = this.pushFrame(sessionId, 'user', text, '', '', false, imgs.length, nowMs());
    if (imgs.length > 0) {
      this.imageStore.set(`${sessionId}#${seq}`, imgs.map((i: ImageBytes) => copyImage(i)));
    }
    const control = this.newTurn(sessionId, TurnOriginKind.User, sink);
    // 步数上限：本轮给的优先，不给用换气设置里的；0 = 不封顶。假回合要走 2 步，上限 1 就「到顶」
    const cap = maxSteps !== undefined ? maxSteps : this.huanqi.maxSteps;
    const plan = new FakeTurnPlan();
    plan.stopAtLimit = this.scenario.stepLimit || (cap !== 0 && cap < FAKE_TURN_STEPS);
    // 主动想起：默认开着（同真引擎），用户回合第 1 步推一条
    plan.recall = this.huanqi.recallEnabled;
    this.runFakeTurn(sessionId, text, control, plan);
    return control;
  }

  /**
   * 步数到顶后「继续执行」：同真引擎，先把这个会话待处理的中断记成续跑，落一条「请继续完成上一轮没做完的工作。」，
   * 再开一个用户回合（默认 80 步；继续执行开的回合照常做完，不推主动想起）。
   */
  async continueTurn(sessionId: string, sink: TurnSink, maxSteps?: number): Promise<TurnControl | null> {
    this.alive();
    if (!this.frameStore.has(sessionId)) {
      throw new EngineError(`找不到：会话 ${sessionId}`, 'NOT_FOUND');
    }
    if (maxSteps !== undefined) {
      const badSteps = checkMaxSteps(maxSteps);
      if (badSteps.length > 0) {
        throw new EngineError(badSteps, 'INVALID_INPUT', 'maxSteps');
      }
    }
    const r = this.readinessFor(sessionId);
    if (!r.ready) {
      throw new EngineError(`还没配好模型：${r.reason ?? '当前供应商还没配好'}`, 'PROVIDER_UNCONFIGURED');
    }
    if (this.busy(sessionId)) {
      throw new EngineError('正忙：这个会话已经有一个回合在跑', 'TURN_ACTIVE');
    }
    this.dropPending(sessionId);
    this.pushFrame(sessionId, 'user', CONTINUE_TEXT, '', '', false, 0, nowMs());
    const control = this.newTurn(sessionId, TurnOriginKind.User, sink);
    const cap = maxSteps !== undefined ? maxSteps : CONTINUE_STEPS;
    const plan = new FakeTurnPlan();
    plan.continued = true;
    plan.stopAtLimit = cap !== 0 && cap < FAKE_TURN_STEPS;
    this.runFakeTurn(sessionId, CONTINUE_TEXT, control, plan);
    return control;
  }

  /** 第 1 步的主动想起：账本第 3 行（门牌 墨:3）。账本没这一行就不推。 */
  private recallOf(): MemoryRecallInfo | null {
    const row = this.ledger.find((x: LedgerRow) => x.rowId === RECALL_ROW);
    if (row === undefined) {
      return null;
    }
    const r: MemoryRecallInfo = {
      ptr: `墨:${RECALL_ROW}`,
      snippet: row.text.substring(0, 200),
      score: 0.72,
      surface: EchoSurfaceKind.Ledger,
      origin: row.origin,
      t: row.t
    };
    return r;
  }

  /** 记一条请求明细（假回合每走一步一条）。 */
  private logRequest(sessionId: string, control: FakeTurnControl, ok: boolean, errorCode: string): void {
    this.usageLog.push(this.fakeRequest(isoLocal(nowMs()), sessionId, control.turnId, control.origin, ok, errorCode));
  }

  private async runFakeTurn(sessionId: string, text: string, control: FakeTurnControl, plan: FakeTurnPlan): Promise<void> {
    const startedMs = nowMs();
    const slow = plan.slow;
    const brief: ActiveTurn = {
      turnId: control.turnId, sessionId: sessionId, origin: control.origin, startedAt: control.startedAt
    };
    noteTurnStarted(brief, startedMs);
    const short = text.substring(0, 20);
    let reply = `收到：${text}。这是演示引擎的回复，接上真引擎以后，就是灵魂自己在说话了。`;
    if (control.origin === TurnOriginKind.Resume) {
      reply = '接着上次被打断的地方继续。这是演示引擎的续跑回复：刚才那件事已经接着做完了。';
    }
    if (plan.continued) {
      reply = '好，接着上一轮没做完的地方往下做。这是演示引擎「继续执行」的回复：剩下的步骤已经做完了。';
    }
    if (slow) {
      reply = '';
      for (let i = 0; i < 26; i++) {
        reply += '这是一个演示用的慢回合，每隔一会儿吐几个字，方便测试离开页面再接回。';
      }
    }
    const toolArgs = `{"query":"${short}"}`;
    const p1: TurnUpdate = { kind: UpdateKind.Phase, phase: phaseOf(PhaseKind.Requesting, 1, '') };
    control.emit(p1);
    // 主动想起：只在用户回合的第 1 步、在 Finished 之前推一次（自主、续跑、继续执行都不推）
    if (plan.recall && !plan.continued && control.origin === TurnOriginKind.User) {
      const rc = this.recallOf();
      if (rc !== null) {
        control.recall = rc;
        const ru: TurnUpdate = { kind: UpdateKind.MemoryRecall, recall: rc };
        control.emit(ru);
      }
    }
    await sleep(200);
    const thought = `先想一想：用户说的是「${short}」，翻一下记忆再回答。`;
    const r1: TurnUpdate = { kind: UpdateKind.Reasoning, text: thought };
    control.emit(r1);
    const tool: ToolRun = {
      id: `call-${control.turnId}`,
      name: 'soul_echo_search',
      args: toolArgs,
      status: ToolRunStatus.Running,
      level: 'L1'
    };
    const p2: TurnUpdate = { kind: UpdateKind.Phase, phase: phaseOf(PhaseKind.RunningTool, 1, tool.name) };
    control.emit(p2);
    const t1: TurnUpdate = { kind: UpdateKind.Tool, tool: copyTool(tool) };
    control.emit(t1);
    await sleep(300);
    tool.status = ToolRunStatus.Ok;
    tool.result = '没有找到相关的旧记忆';
    tool.durationMs = 300;
    const t2: TurnUpdate = { kind: UpdateKind.Tool, tool: copyTool(tool) };
    control.emit(t2);
    this.logRequest(sessionId, control, true, '');
    if (plan.stopAtLimit && !control.cancelled) {
      // 步数到顶：第 1 步做完就停，回合以 StepLimit 结束（界面给「继续执行」→ continueTurn）
      this.appendFrame(sessionId, 'tool_call', toolArgs, tool.name, false);
      this.appendFrame(sessionId, 'tool_result', tool.result ?? '', tool.name, false);
      this.finishTurn(sessionId, control, EndKind.StepLimit, 1);
      return;
    }
    if (this.scenario.ask && !slow && !control.cancelled) {
      await this.askAndApprove(sessionId, control);
    }
    const p3: TurnUpdate = { kind: UpdateKind.Phase, phase: phaseOf(PhaseKind.Streaming, 2, '') };
    control.emit(p3);
    let said = '';
    for (const piece of pieces(reply, 3)) {
      if (control.cancelled) {
        break;
      }
      said += piece;
      const u: TurnUpdate = { kind: UpdateKind.Text, text: piece };
      control.emit(u);
      await sleep(slow ? 300 : 60);
    }
    if (!control.cancelled) {
      this.logRequest(sessionId, control, true, '');
    }
    this.appendFrame(sessionId, 'tool_call', toolArgs, tool.name, false);
    this.appendFrame(sessionId, 'tool_result', tool.result ?? '', tool.name, false);
    if (said.length > 0) {
      // 历史帧里带上这一轮的思考内容（FFI 17 FrameView.reasoning）
      this.pushFrame(sessionId, 'assistant', said, '', '', false, 0, nowMs(), thought);
    }
    this.finishTurn(sessionId, control, control.cancelled ? EndKind.Cancelled : EndKind.Completed, FAKE_TURN_STEPS);
  }

  /** 回合收尾：推 Finished（带步数和用量）、报给 EngineBus。 */
  private finishTurn(sessionId: string, control: FakeTurnControl, kind: EndKind, steps: number): void {
    control.ended = true;
    this.turns.delete(control.turnId);
    const e = endOf(kind, '');
    e.steps = steps;
    e.usage = {
      promptTokens: 1200 * steps,
      completionTokens: kind === EndKind.Completed ? 220 : 0,
      cachedTokens: 800 * steps,
      reasoningTokens: 60 * steps,
      calls: steps,
      cacheWriteTokens: 0,
      cacheMissTokens: 400 * steps
    };
    const end: TurnUpdate = { kind: UpdateKind.Finished, end: e };
    control.emit(end);
    reportTurnEnded(control.turnId, e, steps, sessionId, control.origin);
  }

  /** 假场景 ask：先问一个问题，等回答；再要一次批准，等批准。两次都发 attention（同引擎的标题）。 */
  private async askAndApprove(sessionId: string, control: FakeTurnControl): Promise<void> {
    const ask: AskPrompt = {
      id: `ask-${control.turnId}`,
      question: '演示提问：这件事按哪种方式办？',
      options: ['快一点', '稳一点'],
      allowFreeText: true
    };
    control.pendingAsk = ask;
    const w1: TurnUpdate = { kind: UpdateKind.Phase, phase: phaseOf(PhaseKind.WaitingUser, 0, '') };
    control.emit(w1);
    const a1: TurnUpdate = { kind: UpdateKind.Ask, ask: ask };
    control.emit(a1);
    const ev1: AttentionEvent = {
      kind: AttentionType.Ask, sessionId: sessionId, turnId: control.turnId, title: '灵魂在等你回答', preview: ask.question
    };
    publishAttention(ev1);
    await control.wait();
    if (control.cancelled) {
      return;
    }
    const ap: ApprovalPrompt = {
      id: `req-${control.turnId}`,
      tool: 'patch_file',
      level: 'L2',
      argsPreview: '{"path":"workspace/notes.md","note":"演示"}',
      expiresInSec: 300,
      reason: '要改工作区里的文件（演示）'
    };
    control.pendingApproval = ap;
    const w2: TurnUpdate = { kind: UpdateKind.Phase, phase: phaseOf(PhaseKind.WaitingApproval, 0, '') };
    control.emit(w2);
    const a2: TurnUpdate = { kind: UpdateKind.Approval, approval: ap };
    control.emit(a2);
    const ev2: AttentionEvent = {
      kind: AttentionType.Approval, sessionId: sessionId, turnId: control.turnId, title: '有一个操作需要你批准',
      preview: `${ap.tool}（${ap.level}）：${ap.argsPreview}`
    };
    publishAttention(ev2);
    await control.wait();
  }

  async activeTurns(): Promise<ActiveTurn[]> {
    const out: ActiveTurn[] = [];
    this.turns.forEach((c: FakeTurnControl) => {
      if (!c.ended) {
        const a: ActiveTurn = { turnId: c.turnId, sessionId: c.sessionId, origin: c.origin, startedAt: c.startedAt };
        out.push(a);
      }
    });
    return out;
  }

  async attachTurn(turnId: string, sink: TurnSink): Promise<TurnControl | null> {
    const c = this.turns.get(turnId);
    if (c === undefined || c.ended) {
      return null;
    }
    c.attach(sink);
    return c;
  }

  async cancelTurn(turnId: string): Promise<void> {
    const c = this.turns.get(turnId);
    if (c === undefined) {
      throw new EngineError(`找不到：回合 ${turnId}`, 'NOT_FOUND');
    }
    c.cancel();
  }

  async pendingResolutions(): Promise<PendingTurn[]> {
    return this.pendingList.map((p: PendingTurn) => {
      const c: PendingTurn = {
        sessionId: p.sessionId, turnId: p.turnId, kind: p.kind, lastSeq: p.lastSeq, at: p.at, detail: p.detail
      };
      return c;
    });
  }

  async resolveInterrupted(sessionId: string, action: ResolveAction, sink: TurnSink): Promise<TurnControl | null> {
    const i = this.pendingList.findIndex((p: PendingTurn) => p.sessionId === sessionId);
    if (i < 0) {
      throw new EngineError(`找不到：会话 ${sessionId} 没有待处理的中断`, 'NOT_FOUND');
    }
    if (action === ResolveAction.Abandon) {
      this.pendingList.splice(i, 1);
      publishPending(this.pendingList.length);
      this.pushFrame(sessionId, 'event', '已放弃中断的回合（演示）', 'resolution', '', false, 0, nowMs());
      return null;
    }
    const r = this.readiness();
    if (!r.ready) {
      throw new EngineError(`还没配好模型：${r.reason ?? '当前供应商还没配好'}`, 'PROVIDER_UNCONFIGURED');
    }
    if (this.busy(sessionId)) {
      throw new EngineError('正忙：这个会话已经有一个回合在跑', 'TURN_ACTIVE');
    }
    this.pendingList.splice(i, 1);
    publishPending(this.pendingList.length);
    const control = this.newTurn(sessionId, TurnOriginKind.Resume, sink);
    this.runFakeTurn(sessionId, '', control, new FakeTurnPlan());
    return control;
  }

  // —— 会话级模型（FFI 17） ——

  async setSessionModel(sessionId: string, choice: ModelChoice | null): Promise<void> {
    this.alive();
    const s = this.sessions.find((x: SessionItem) => x.id === sessionId);
    if (s === undefined) {
      throw new EngineError(`找不到：会话 ${sessionId}`, 'NOT_FOUND');
    }
    if (choice === null) {
      s.model = undefined;
      return;
    }
    const p = this.findProvider(choice.provider);
    if (p === undefined) {
      throw new EngineError(`找不到：供应商 ${choice.provider}`, 'NOT_FOUND');
    }
    if (p.keyStatus === KeyStatus.Missing || p.keyStatus === KeyStatus.NeedsReentry) {
      throw new EngineError(`还没配好模型：${p.name} 还没有 API Key`, 'PROVIDER_UNCONFIGURED');
    }
    const model = choice.model.trim();
    if (model.length === 0) {
      throw new EngineError('模型名不能为空', 'INVALID_INPUT', 'model');
    }
    const effort = optText(choice.reasoningEffort);
    const efforts: string[] = ['off', 'minimal', 'low', 'medium', 'high', 'xhigh', 'max'];
    if (effort !== undefined && !efforts.includes(effort)) {
      throw new EngineError(`不认识的思考挡位：${effort}`, 'INVALID_INPUT', 'reasoningEffort');
    }
    const m: ModelChoice = { provider: p.id, model: model, reasoningEffort: effort };
    s.model = m;
  }

  async sessionModel(sessionId: string): Promise<ModelChoice | null> {
    this.alive();
    const s = this.sessions.find((x: SessionItem) => x.id === sessionId);
    if (s === undefined) {
      throw new EngineError(`找不到：会话 ${sessionId}`, 'NOT_FOUND');
    }
    const m = s.model;
    if (m === undefined) {
      return null;
    }
    const c: ModelChoice = { provider: m.provider, model: m.model, reasoningEffort: m.reasoningEffort };
    return c;
  }

  // —— 换气 ——

  /** 从最后一个检查点（summary 帧）起估 token：文字长度 ÷ 2.2 向上取整（同契约 §1.10 的旧口径）。 */
  private estimate(all: FrameItem[], start: number): number {
    let tokens = 0;
    for (let i = start; i < all.length; i++) {
      tokens += Math.ceil(all[i].text.length / 2.2);
    }
    return tokens;
  }

  private lastSummary(all: FrameItem[]): number {
    let start = 0;
    for (let i = 0; i < all.length; i++) {
      if (all[i].kind === 'summary') {
        start = i;
      }
    }
    return start;
  }

  async contextStats(sessionId: string): Promise<ContextSlotsInfo | null> {
    // 假引擎不算六槽：肺活量照旧一整段
    return null;
  }

  async contextVitals(sessionId: string): Promise<ContextVitalsInfo> {
    const all = this.frameStore.get(sessionId);
    if (all === undefined) {
      throw new EngineError(`找不到：会话 ${sessionId}`, 'NOT_FOUND');
    }
    const start = this.lastSummary(all);
    const cp = start < all.length && all[start].kind === 'summary' ? all[start].seq : undefined;
    const tokens = this.estimate(all, start);
    const prof = this.profileOf(this.selectedProvider, this.selectedModel);
    const ratio = Math.min(1.5, tokens / prof.contextWindow);
    let level = ContextLevelKind.Ok;
    if (ratio >= 0.8) {
      level = ContextLevelKind.Emergency;
    } else if (ratio >= 0.6) {
      level = ContextLevelKind.Alert;
    } else if (ratio >= 0.45) {
      level = ContextLevelKind.Warn;
    }
    const v: ContextVitalsInfo = {
      sessionId: sessionId,
      provider: this.selectedProvider,
      model: this.selectedModel,
      estimatedTokens: tokens,
      windowTokens: prof.contextWindow,
      windowSource: prof.windowSource,
      budgetTokens: prof.budgetTokens,
      usageRatio: ratio,
      level: level,
      watermarkWarn: 0.45,
      watermarkAlert: 0.6,
      watermarkEmergency: 0.8,
      frameCount: all.length - start,
      lastCheckpointSeq: cp,
      calibrated: false,
      canCompact: level === ContextLevelKind.Alert || level === ContextLevelKind.Emergency
    };
    return v;
  }

  async compactSession(sessionId: string, useModel: boolean): Promise<CompactResult> {
    const all = this.frameStore.get(sessionId);
    if (all === undefined) {
      throw new EngineError(`找不到：会话 ${sessionId}`, 'NOT_FOUND');
    }
    if (this.busy(sessionId)) {
      throw new EngineError('正忙：这个会话有回合在跑，等它结束再换气', 'TURN_ACTIVE');
    }
    if (useModel) {
      await sleep(800);
    }
    const reason = useModel ? 'manual-compact' : 'manual-lung-huanqi';
    const start = this.lastSummary(all);
    const live = all.length - start;
    const before = this.estimate(all, start);
    if (live < 8) {
      const skip: CompactResult = {
        compacted: false, reason: 'below-min-frames', compactedFrames: 0, keptTailFrames: 0,
        beforeTokens: before, afterTokens: before, savedTokens: 0, usedModel: false
      };
      return skip;
    }
    const keep = Math.min(12, live - 1);
    const fromSeq = all[start].seq;
    const toSeq = all[all.length - keep - 1].seq;
    const tailStart = all[all.length - keep].seq;
    const compacted = live - keep;
    const summarySeq = this.pushFrame(sessionId, 'summary',
      `【检查点】（演示）第 ${fromSeq}–${toSeq} 帧压成了这一段：用户在测长会话，灵魂一直在回话，没有未决事项。`,
      'native-checkpoint', '', false, 0, nowMs());
    const after = this.estimate(all, this.lastSummary(all));
    const saved = Math.max(0, before - after);
    this.pushFrame(sessionId, 'event',
      `[换气检查点压缩] reason=${reason} 压缩 ${compacted} 帧，节省约 ${saved} tokens，检查点 seq=${summarySeq}`,
      'huanqi-native-compact', '', false, 0, nowMs());
    const r: CompactResult = {
      compacted: true,
      reason: reason,
      summarySeq: summarySeq,
      coveredFromSeq: fromSeq,
      coveredToSeq: toSeq,
      tailStartSeq: tailStart,
      compactedFrames: compacted,
      keptTailFrames: keep,
      beforeTokens: before,
      afterTokens: after,
      savedTokens: saved,
      usedModel: useModel
    };
    return r;
  }

  async huanqiSettings(): Promise<HuanqiConfig> {
    return copyHuanqiConfig(this.huanqi);
  }

  async setHuanqiSettings(settings: HuanqiConfig): Promise<HuanqiConfig> {
    this.alive();
    // 规则同引擎：有一项不合规抛 INVALID_INPUT（field 是字段名），一项都不改
    validateHuanqiConfig(settings);
    this.huanqi = copyHuanqiConfig(settings);
    return copyHuanqiConfig(this.huanqi);
  }

  // —— 检查点时间旅行（FFI 19）：假引擎不做，一律报「不支持」；时间轴页把它当普通错误显示 ——

  async checkpoints(sessionId: string): Promise<CheckpointItem[]> {
    throw new EngineError('假引擎不支持检查点时间轴', 'UNSUPPORTED');
  }

  async createCheckpoint(sessionId: string, label?: string): Promise<CheckpointItem> {
    throw new EngineError('假引擎不支持检查点时间轴', 'UNSUPPORTED');
  }

  async checkpointDiff(sessionId: string, fromId: string, toId: string): Promise<CheckpointCompareInfo> {
    throw new EngineError('假引擎不支持检查点时间轴', 'UNSUPPORTED');
  }

  async rewindPreview(sessionId: string, checkpointId: string): Promise<RewindTicketInfo> {
    throw new EngineError('假引擎不支持检查点时间轴', 'UNSUPPORTED');
  }

  async rewindToCheckpoint(sessionId: string, checkpointId: string, confirmToken: string): Promise<RewindOutcomeInfo> {
    throw new EngineError('假引擎不支持检查点时间轴', 'UNSUPPORTED');
  }

  // —— FFI 20：假引擎读的给空、写的报「不支持」 ——

  async focusState(sessionId: string): Promise<FocusInfo> {
    const f: FocusInfo = { constraints: [], activeFiles: [], notes: [], renderTokens: 0, truncated: false };
    return f;
  }

  async focusPin(sessionId: string, request: FocusPinRequest): Promise<FocusInfo> {
    throw new EngineError('假引擎不支持这项操作', 'UNSUPPORTED');
  }

  async focusUnpin(sessionId: string, pinId: string): Promise<FocusInfo> {
    throw new EngineError('假引擎不支持这项操作', 'UNSUPPORTED');
  }

  async blindspots(limit: number): Promise<BlindspotSummary | null> {
    return null;
  }

  async resolveBlindspot(topic: string, sourcePtr?: string): Promise<BlindspotItem | null> {
    throw new EngineError('假引擎不支持这项操作', 'UNSUPPORTED');
  }

  async compileManifests(sessionId: string, limit: number): Promise<CompileStep[]> {
    return [];
  }

  async remoteSyncInterval(): Promise<number> {
    return 60;
  }

  async setRemoteSyncInterval(secs: number): Promise<void> {
    throw new EngineError('假引擎不支持这项操作', 'UNSUPPORTED');
  }

  // —— FFI 21（§1.21）：假引擎扫不出东西；手动隔离、恢复、气质预设记在内存里 ——

  private quarantinedItems: HygieneEntryItem[] = [];
  private emotionPresetCode: string = 'balanced';

  async hygieneScan(limit: number): Promise<HygieneScanInfo | null> {
    const manual = this.quarantinedItems.length;
    const x: HygieneScanInfo = {
      scannedUnits: 0,
      findings: { injection: 0, secondhandTranscript: 0, duplicateLedger: 0, manual: 0 },
      quarantined: { injection: 0, secondhandTranscript: 0, duplicateLedger: 0, manual: manual },
      samples: []
    };
    return x;
  }

  async hygienePurify(limit: number): Promise<number> {
    return 0;
  }

  async hygieneQuarantined(limit: number): Promise<HygieneEntryItem[]> {
    return this.quarantinedItems.slice(0, Math.max(1, limit));
  }

  async hygieneQuarantine(pointers: string[]): Promise<number> {
    if (pointers.length === 0) {
      throw new EngineError('要给至少一个门牌', 'INVALID_INPUT', 'pointers');
    }
    let added = 0;
    for (const p of pointers) {
      if (this.quarantinedItems.some((e: HygieneEntryItem) => e.pointer === p)) {
        continue;
      }
      const e: HygieneEntryItem = { pointer: p, kind: 'manual', reason: '你说别再用这条', quarantinedAt: new Date().toISOString() };
      this.quarantinedItems.unshift(e);
      added++;
    }
    return added;
  }

  async hygieneRestore(pointers: string[], all: boolean): Promise<number> {
    const before = this.quarantinedItems.length;
    this.quarantinedItems = all ? [] : this.quarantinedItems.filter((e: HygieneEntryItem) => !pointers.includes(e.pointer));
    return before - this.quarantinedItems.length;
  }

  async emotionState(): Promise<EmotionInfo | null> {
    const x: EmotionInfo = { valence: 0.2, arousal: 0.3, intensity: 0.25, dominant: 'warm', dominantLabel: '温柔关切', preset: this.emotionPresetCode };
    return x;
  }

  async emotionPresets(): Promise<EmotionPresetItem[]> {
    const all: string[][] = [
      ['balanced', '均衡', '起伏适中'],
      ['lively', '活泼', '情绪来得快、表现得明显'],
      ['gentle', '温柔', '起伏平缓，偏暖'],
      ['tsundere', '傲娇', '嘴硬心软'],
      ['calm', '沉静', '不太外露']
    ];
    return all.map((a: string[]) => {
      const x: EmotionPresetItem = { code: a[0], label: a[1], description: a[2], current: a[0] === this.emotionPresetCode };
      return x;
    });
  }

  async setEmotionPreset(code: string): Promise<void> {
    this.emotionPresetCode = code;
  }

  // —— 检索与门牌（FFI 17）：在内存里的会话帧、账本、一篇演示笔记上做子串匹配 ——

  /** 给一段文字打分：整串命中 1；否则按命中词的比例（All 要全中，Any 要 ≥ 0.34）。0 = 没命中。 */
  private matchScore(text: string, whole: string, terms: string[], mode: SearchModeKind): number {
    const lower = text.toLowerCase();
    if (lower.includes(whole)) {
      return 1;
    }
    if (terms.length === 0) {
      return 0;
    }
    let hit = 0;
    for (const t of terms) {
      if (lower.includes(t)) {
        hit += 1;
      }
    }
    const ratio = hit / terms.length;
    if (mode === SearchModeKind.Any) {
      return ratio >= 0.34 ? Math.round(ratio * 100) / 100 : 0;
    }
    return ratio >= 1 ? 0.9 : 0;
  }

  /** 命中处前后截一段（前 60 字起，最多 300 字，换行压成空格）。 */
  private snippetOf(text: string, whole: string, terms: string[]): string {
    const lower = text.toLowerCase();
    let at = lower.indexOf(whole);
    for (let i = 0; at < 0 && i < terms.length; i++) {
      at = lower.indexOf(terms[i]);
    }
    const start = Math.max(0, at - 60);
    return text.substring(start, start + 300).replace(/\s+/g, ' ');
  }

  async echoSearch(q: EchoQueryInput): Promise<EchoResultInfo> {
    this.alive();
    const whole = q.query.trim().toLowerCase();
    if (whole.length === 0) {
      throw new EngineError('检索词不能为空', 'INVALID_INPUT', 'query');
    }
    const since = boundMs(q.since, 'since', false);
    const until = boundMs(q.until, 'until', true);
    const inRange = (t: number): boolean => (Number.isNaN(since) || t >= since) && (Number.isNaN(until) || t < until);
    const terms: string[] = whole.split(/\s+/).filter((s: string) => s.length > 0);
    const mode = q.mode !== undefined ? q.mode : SearchModeKind.All;
    const only = optText(q.sessionId);
    if (only !== undefined && !this.frameStore.has(only)) {
      throw new EngineError(`找不到：会话 ${only}`, 'NOT_FOUND');
    }
    const want: EchoSurfaceKind[] = q.surfaces !== undefined && q.surfaces.length > 0 && only === undefined ?
      q.surfaces : [EchoSurfaceKind.Sessions, EchoSurfaceKind.Ledger, EchoSurfaceKind.Docs];
    const kinds: string[] = q.kinds !== undefined ? q.kinds.filter((k: string) => k.trim().length > 0) : [];
    const limit = clampInt(q.limit !== undefined ? q.limit : ECHO_DEFAULT_LIMIT, 1, ECHO_MAX_LIMIT);
    const hits: EchoHitItem[] = [];
    if (only !== undefined || want.includes(EchoSurfaceKind.Sessions)) {
      for (const s of this.sessions) {
        if (only !== undefined && s.id !== only) {
          continue;
        }
        const list = this.frameStore.get(s.id);
        if (list === undefined) {
          continue;
        }
        for (const f of list) {
          if ((kinds.length > 0 && !kinds.includes(f.kind)) || !inRange(f.t)) {
            continue;
          }
          const score = this.matchScore(f.text, whole, terms, mode);
          if (score <= 0) {
            continue;
          }
          const h: EchoHitItem = {
            ptr: `v4log:${s.id}#seq=${f.seq}`, surface: EchoSurfaceKind.Sessions, sessionId: s.id, sessionTitle: s.title,
            seq: f.seq, kind: f.kind, t: isoLocal(f.t), snippet: this.snippetOf(f.text, whole, terms), score: score,
            archived: s.archived
          };
          hits.push(h);
        }
      }
    }
    if (only === undefined && want.includes(EchoSurfaceKind.Ledger)) {
      for (const r of this.ledger) {
        const t = Date.parse(r.t);
        if ((kinds.length > 0 && !kinds.includes(r.entryType)) || !inRange(Number.isNaN(t) ? 0 : t)) {
          continue;
        }
        const score = this.matchScore(r.text, whole, terms, mode);
        if (score <= 0) {
          continue;
        }
        const h: EchoHitItem = {
          ptr: `墨:${r.rowId}`, surface: EchoSurfaceKind.Ledger, row: r.rowId, kind: r.entryType, t: r.t,
          snippet: this.snippetOf(r.text, whole, terms), score: score, archived: false, origin: r.origin
        };
        hits.push(h);
      }
    }
    if (only === undefined && want.includes(EchoSurfaceKind.Docs) && (kinds.length === 0 || kinds.includes('doc'))) {
      for (let i = 0; i < FAKE_DOC_LINES.length; i++) {
        const score = this.matchScore(FAKE_DOC_LINES[i], whole, terms, mode);
        if (score <= 0) {
          continue;
        }
        const h: EchoHitItem = {
          ptr: `file:${FAKE_DOC_PATH}:${i + 1}`, surface: EchoSurfaceKind.Docs, kind: 'doc',
          snippet: this.snippetOf(FAKE_DOC_LINES[i], whole, terms), score: score, archived: false
        };
        hits.push(h);
      }
    }
    // 分数降序、时间升序（书房没有时间，排在同分的最后）
    hits.sort((a: EchoHitItem, b: EchoHitItem) => {
      if (a.score !== b.score) {
        return b.score - a.score;
      }
      const ta = a.t !== undefined ? Date.parse(a.t) : Number.MAX_SAFE_INTEGER;
      const tb = b.t !== undefined ? Date.parse(b.t) : Number.MAX_SAFE_INTEGER;
      return ta - tb;
    });
    let units = this.ledger.length + FAKE_DOC_LINES.length;
    this.frameStore.forEach((list: FrameItem[]) => {
      units += list.length;
    });
    const r: EchoResultInfo = { hits: hits.slice(0, limit), indexedUnits: units, indexUpdatedAt: isoLocal(nowMs()) };
    return r;
  }

  async searchSessions(query: string, limit: number): Promise<EchoResultInfo> {
    const q: EchoQueryInput = {
      query: query, surfaces: [EchoSurfaceKind.Sessions], mode: SearchModeKind.All, limit: limit, fresh: true
    };
    return this.echoSearch(q);
  }

  /**
   * 打开门牌：`墨:<行>`、`v4log:<会话>#seq=<n>` / `#seq=<a>-<b>`（最多 50 帧）、`file:soul/<路径>:<行>`（演示笔记）。
   * 格式不对抛 PTR_INVALID(field = ptr)，不存在抛 NOT_FOUND。context 夹到 0..20。
   */
  async echoOpen(pointer: string, context: number): Promise<EchoOpenedInfo> {
    this.alive();
    const ptr = pointer.trim();
    const ctx = clampInt(context, 0, ECHO_MAX_CONTEXT);
    const bad = (): EngineError => new EngineError(`门牌格式不对：${ptr}`, 'PTR_INVALID', 'ptr');
    if (ptr.startsWith('墨:')) {
      const row = Number(ptr.substring(2).trim());
      if (!Number.isInteger(row) || row <= 0) {
        throw bad();
      }
      const i = this.ledger.findIndex((r: LedgerRow) => r.rowId === row);
      if (i < 0) {
        throw new EngineError(`找不到：账本第 ${row} 行`, 'NOT_FOUND');
      }
      const segs: EchoSegmentItem[] = [];
      for (let k = Math.max(0, i - ctx); k <= Math.min(this.ledger.length - 1, i + ctx); k++) {
        const r = this.ledger[k];
        const seg: EchoSegmentItem = {
          ptr: `墨:${r.rowId}`, label: `墨:${r.rowId} · ${r.entryType} · ${r.t}`, text: r.text, focus: k === i
        };
        segs.push(seg);
      }
      const o: EchoOpenedInfo = {
        ptr: `墨:${row}`, kind: EchoTargetKind.Ledger, source: `${row}`, archived: false, segments: segs, truncated: false
      };
      return o;
    }
    if (ptr.startsWith('v4log:')) {
      const rest = ptr.substring(6);
      const at = rest.indexOf('#seq=');
      if (at <= 0) {
        throw bad();
      }
      const sid = rest.substring(0, at);
      const range = rest.substring(at + 5);
      const dash = range.indexOf('-');
      const a = Number(dash >= 0 ? range.substring(0, dash) : range);
      let b = Number(dash >= 0 ? range.substring(dash + 1) : range);
      if (!Number.isInteger(a) || !Number.isInteger(b) || a <= 0 || b < a) {
        throw bad();
      }
      const list = this.frameStore.get(sid);
      if (list === undefined) {
        throw new EngineError(`找不到：会话 ${sid}`, 'NOT_FOUND');
      }
      let truncated = false;
      if (b - a + 1 > 50) {
        b = a + 49;
        truncated = true;
      }
      const first = list.findIndex((f: FrameItem) => f.seq >= a && f.seq <= b);
      if (first < 0) {
        throw new EngineError(`找不到：${ptr} 指的帧`, 'NOT_FOUND');
      }
      let last = first;
      while (last + 1 < list.length && list[last + 1].seq <= b) {
        last += 1;
      }
      const segs: EchoSegmentItem[] = [];
      for (let k = Math.max(0, first - ctx); k <= Math.min(list.length - 1, last + ctx); k++) {
        const f = list[k];
        const seg: EchoSegmentItem = {
          ptr: `v4log:${sid}#seq=${f.seq}`, label: `#${f.seq} · ${f.kind}`, text: f.text, focus: k >= first && k <= last
        };
        segs.push(seg);
      }
      const o: EchoOpenedInfo = {
        ptr: a === b ? `v4log:${sid}#seq=${a}` : `v4log:${sid}#seq=${a}-${b}`, kind: EchoTargetKind.Frames, source: sid,
        archived: false, segments: segs, truncated: truncated
      };
      return o;
    }
    if (ptr.startsWith('file:')) {
      const body = ptr.substring(5);
      const colon = body.lastIndexOf(':');
      if (!body.startsWith('soul/') || colon <= 0) {
        throw new EngineError('只能打开书房（soul/ 下）的文件', 'PTR_INVALID', 'ptr');
      }
      const path = body.substring(0, colon);
      const line = Number(body.substring(colon + 1));
      if (!Number.isInteger(line) || line <= 0) {
        throw bad();
      }
      if (path !== FAKE_DOC_PATH || line > FAKE_DOC_LINES.length) {
        throw new EngineError(`找不到：${path} 第 ${line} 行（演示书房只有一篇 ${FAKE_DOC_PATH}）`, 'NOT_FOUND');
      }
      const segs: EchoSegmentItem[] = [];
      for (let k = Math.max(1, line - ctx); k <= Math.min(FAKE_DOC_LINES.length, line + ctx); k++) {
        const seg: EchoSegmentItem = {
          ptr: `file:${path}:${k}`, label: `第 ${k} 行`, text: FAKE_DOC_LINES[k - 1], focus: k === line
        };
        segs.push(seg);
      }
      const o: EchoOpenedInfo = {
        ptr: `file:${path}:${line}`, kind: EchoTargetKind.File, source: path, archived: false, segments: segs, truncated: false
      };
      return o;
    }
    throw bad();
  }

  // —— 账本 ——

  async ledgerPage(afterRow: number, limit: number, filter?: LedgerFilter): Promise<LedgerBatch> {
    this.alive();
    const et = filter !== undefined ? optText(filter.entryType) : undefined;
    const kwRaw = filter !== undefined ? optText(filter.keyword) : undefined;
    const kw = kwRaw !== undefined ? kwRaw.toLowerCase() : undefined;
    const matching = this.ledger.filter((r: LedgerRow) => {
      if (r.rowId <= afterRow) {
        return false;
      }
      if (et !== undefined && r.entryType !== et) {
        return false;
      }
      if (kw !== undefined) {
        const ref = r.ledgerRef !== undefined ? r.ledgerRef : '';
        return r.text.toLowerCase().includes(kw) || ref.toLowerCase().includes(kw);
      }
      return true;
    });
    const rows = matching.slice(0, Math.max(0, Math.floor(limit)));
    const b: LedgerBatch = { rows: rows, total: this.ledger.length, name: this.ledgerName, hasMore: matching.length > rows.length };
    return b;
  }

  async ledgerStats(): Promise<LedgerStatsInfo> {
    this.alive();
    const now = nowMs();
    const byType: TypeCountInfo[] = LEDGER_TYPES.map((t: string) => {
      const c: TypeCountInfo = { entryType: t, count: this.ledger.filter((r: LedgerRow) => r.entryType === t).length };
      return c;
    });
    const open = this.ledger.filter((r: LedgerRow) => r.entryType === 'promise' || r.entryType === 'shelved');
    const stale = open.filter((r: LedgerRow) => {
      const t = Date.parse(r.t);
      return !Number.isNaN(t) && now - t > 7 * DAY_MS;
    });
    let lead: number | undefined = undefined;
    for (const r of this.ledger) {
      if (r.entryType === 'lead') {
        lead = r.rowId;
      }
    }
    const imported = this.ledger.filter((r: LedgerRow) => r.imported).length;
    const s: LedgerStatsInfo = {
      total: this.ledger.length,
      local: this.ledger.length - imported,
      imported: imported,
      byType: byType,
      firstT: this.ledger.length > 0 ? this.ledger[0].t : undefined,
      lastT: this.ledger.length > 0 ? this.ledger[this.ledger.length - 1].t : undefined,
      openPromises: open.filter((r: LedgerRow) => r.entryType === 'promise').length,
      openShelved: open.filter((r: LedgerRow) => r.entryType === 'shelved').length,
      staleOpen: stale.length,
      currentLeadRow: lead
    };
    return s;
  }

  async ledgerAppend(d: LedgerDraftInput): Promise<LedgerRow> {
    this.alive();
    const ro = this.readOnlyOn;
    if (ro !== null) {
      throw new EngineError(`只读：${ro.reason}`, ro.code);
    }
    if (d.entryType.trim().length === 0) {
      throw new EngineError('要选条目类型', 'INVALID_INPUT', 'entryType');
    }
    if (d.text.trim().length === 0) {
      throw new EngineError('内容不能为空', 'INVALID_INPUT', 'text');
    }
    const r: LedgerRow = {
      rowId: this.ledger.length + 1,
      t: new Date().toISOString(),
      entryType: d.entryType.trim(),
      text: d.text.trim(),
      ledgerRef: d.ledgerRef,
      byUser: true,
      imported: false
    };
    this.ledger.push(r);
    const c: LedgerRow = {
      rowId: r.rowId, t: r.t, entryType: r.entryType, text: r.text, ledgerRef: r.ledgerRef, byUser: r.byUser,
      imported: r.imported
    };
    return c;
  }

  // —— 收件箱 ——

  private unreadCount(): number {
    return this.inboxList.filter((i: InboxEntry) => i.status === InboxState.Pending).length;
  }

  private copyInbox(i: InboxEntry): InboxEntry {
    const c: InboxEntry = {
      id: i.id, at: i.at, tier: i.tier, title: i.title, facts: i.facts, why: i.why, status: i.status,
      auditDeadline: i.auditDeadline, overdue: i.overdue, charter: i.charter
    };
    return c;
  }

  async inbox(includeDone: boolean): Promise<InboxEntry[]> {
    return this.inboxList
      .filter((i: InboxEntry) => includeDone || i.status === InboxState.Pending || i.status === InboxState.Blocked)
      .map((i: InboxEntry) => this.copyInbox(i));
  }

  async inboxAck(id: string): Promise<void> {
    const it = this.inboxList.find((i: InboxEntry) => i.id === id);
    if (it === undefined) {
      throw new EngineError(`找不到：收件箱 ${id}`, 'NOT_FOUND');
    }
    if (it.status === InboxState.Pending) {
      it.status = InboxState.Seen;
    }
    publishInboxUnread(this.unreadCount());
  }

  async inboxReply(id: string | null, text: string): Promise<void> {
    if (text.trim().length === 0) {
      throw new EngineError('回复不能为空', 'EMPTY', 'text');
    }
    if (id !== null) {
      const it = this.inboxList.find((i: InboxEntry) => i.id === id);
      if (it === undefined) {
        throw new EngineError(`找不到：收件箱 ${id}`, 'NOT_FOUND');
      }
      it.status = InboxState.Replied;
    }
    publishInboxUnread(this.unreadCount());
  }

  // —— 导出 ——

  async exportBundle(label?: string): Promise<ExportResult> {
    this.alive();
    const l = optText(label);
    // 标签规则同引擎：不超过 80 字、不能有换行等控制字符
    if (l !== undefined && (l.length > EXPORT_LABEL_MAX_CHARS || /[\u0000-\u001f\u007f]/.test(l))) {
      throw new EngineError(`标签不超过 ${EXPORT_LABEL_MAX_CHARS} 个字，不能有换行等控制字符`, 'INVALID_INPUT', 'label');
    }
    await sleep(300);
    if (this.scenario.exportBlocked) {
      const blocked: ExportResult = {
        path: '', files: 0, bytes: 0, excluded: [],
        blocked: [{ location: 'config/providers.json（演示）', kind: 'api-key' }],
        manifestSha256: ''
      };
      return blocked;
    }
    if (this.scenario.cacheDir.length === 0) {
      throw new EngineError('演示模式没有真的数据可以导出', 'FAKE_EXPORT');
    }
    // 写一个假文件，界面可以走一遍「存出去 → 删缓存」
    const path = `${this.scenario.cacheDir}/agentsoul-demo-export.tar`;
    const file = fs.openSync(path, fs.OpenMode.CREATE | fs.OpenMode.WRITE_ONLY | fs.OpenMode.TRUNC);
    try {
      fs.writeSync(file.fd, `演示导出${l !== undefined ? `「${l}」` : ''}：这不是真的方舟包。`);
    } finally {
      fs.closeSync(file);
    }
    const r: ExportResult = {
      path: path, files: 1, bytes: fs.statSync(path).size, excluded: ['secrets/（演示）'], blocked: [],
      manifestSha256: FAKE_MANIFEST_SHA256
    };
    return r;
  }

  // —— 方舟还原（FFI 17）：按文件名认种类（真引擎按内容认）：名字里带 jsonl → 电脑端账本；带 unknown 或 .txt → 认不出；
  //    其余当手机导出包。假场景 arkblocked 时扫到疑似密钥。 ——

  private arkKind(path: string): BundleType {
    const name = baseName(path).toLowerCase();
    if (name.includes('jsonl')) {
      return BundleType.DesktopLedgerJsonl;
    }
    if (name.includes('unknown') || name.endsWith('.txt')) {
      return BundleType.Unknown;
    }
    return BundleType.MobileExport;
  }

  private verifyOf(path: string): ArkVerifyInfo {
    if (path.trim().length === 0) {
      throw new EngineError('没给要还原的文件', 'INVALID_INPUT', 'path');
    }
    const kind = this.arkKind(path);
    if (kind === BundleType.Unknown) {
      const u: ArkVerifyInfo = {
        kind: kind, ok: false, files: 0, bytes: 0, ledgerRows: 0, sessions: 0,
        problems: ['认不出这个文件（演示：文件名里带 unknown 或是 .txt）'], blocked: []
      };
      return u;
    }
    const blocked: SecretHit[] = [];
    if (this.scenario.arkBlocked) {
      const h: SecretHit = { location: kind === BundleType.DesktopLedgerJsonl ? 'mo-ledger.jsonl 第 7 行（演示）' :
        'config/providers.json（演示）', kind: 'api-key' };
      blocked.push(h);
    }
    if (kind === BundleType.DesktopLedgerJsonl) {
      const j: ArkVerifyInfo = {
        kind: kind, ok: blocked.length === 0, files: 1, bytes: 4096, ledgerRows: ARK_JSONL_ROWS, sessions: 0,
        problems: [], blocked: blocked
      };
      return j;
    }
    const m: ArkVerifyInfo = {
      kind: kind, ok: blocked.length === 0, label: ARK_DEMO_LABEL, createdAt: '2026-12-01T20:00:00+08:00', files: 42,
      bytes: 524288, ledgerRows: 6, sessions: 1, manifestOk: true, problems: [], blocked: blocked
    };
    return m;
  }

  async arkVerify(path: string): Promise<ArkVerifyInfo> {
    this.alive();
    await sleep(300);
    return this.verifyOf(path);
  }

  async arkRestore(path: string, dryRun: boolean): Promise<ArkRestoreInfo> {
    this.alive();
    await sleep(dryRun ? 300 : 600);
    const v = this.verifyOf(path);
    const r: ArkRestoreInfo = {
      kind: v.kind, dryRun: dryRun, importedRows: 0, skippedRows: 0, restoredFiles: 0, restartRequired: false,
      problems: v.problems.slice()
    };
    if (!v.ok) {
      if (v.blocked.length > 0) {
        r.problems.push(`扫到 ${v.blocked.length} 处疑似密钥，不能还原（位置见 arkVerify 的 blocked）`);
      }
      if (r.problems.length === 0) {
        r.problems.push('校验没通过，不能还原');
      }
      return r;
    }
    const key = baseName(path);
    if (v.kind === BundleType.DesktopLedgerJsonl) {
      const done = this.importedArk.includes(key);
      if (!dryRun) {
        const ro = this.readOnlyOn;
        if (ro !== null) {
          throw new EngineError(`只读：${ro.reason}`, ro.code);
        }
        if (!done) {
          for (let i = 1; i <= ARK_JSONL_ROWS; i++) {
            const row = this.pushRow(`2026-11-${pad(i, 2)}T21:00:00+08:00`, LEDGER_TYPES[(i - 1) % 3],
              `从电脑端方舟导入的第 ${i} 行（演示数据）`, false, undefined);
            row.imported = true;
          }
          this.importedArk.push(key);
        }
      }
      // 同一个文件导第二次什么都不写
      r.importedRows = done ? 0 : ARK_JSONL_ROWS;
      r.skippedRows = done ? 0 : 1;
      return r;
    }
    // 手机导出包：演练只统计；真还原解到「暂存区」，要重启引擎才换上
    r.restoredFiles = v.files;
    if (!dryRun) {
      r.restartRequired = true;
      r.backupPath = ARK_BACKUP_NAME;
      this.pendingRestore = v.label !== undefined ? v.label : '';
    }
    return r;
  }

  /** 重启时换上「导出包里的」数据：会话、账本、收件箱、用量都换成包里的；供应商、密钥、设置（config/）照旧。 */
  private applyRestore(label: string): void {
    this.sessions = [];
    this.frameStore = new Map<string, FrameItem[]>();
    this.imageStore = new Map<string, ImageBytes[]>();
    this.pendingList = [];
    this.inboxList = [];
    this.usageLog = [];
    this.importedArk = [];
    this.ledger = [];
    this.seedLedger();
    const tag = label.length > 0 ? `「${label}」` : '';
    this.pushRow('2026-12-01T20:00:00+08:00', 'fact', `这本账是从导出包${tag}还原来的（演示数据）`, false, undefined);
    const sid = this.addSession('s_fake_restored', '还原来的会话（演示）');
    this.pushFrame(sid, 'user', '这是导出包里的一条旧消息（演示）', '', '', false, 0, Date.parse('2026-12-01T19:58:00+08:00'));
    this.pushFrame(sid, 'assistant', '这是导出包里的旧回复（演示）', '', '', false, 0, Date.parse('2026-12-01T19:58:30+08:00'));
  }

  // —— 用量与价格（FFI 17） ——

  private priceFor(provider: string, model: string): ModelPriceInfo | null {
    for (const p of this.userPrices) {
      if (p.provider !== provider) {
        continue;
      }
      const prefix = p.model.endsWith('*');
      if (prefix ? model.startsWith(p.model.substring(0, p.model.length - 1)) : p.model === model) {
        return p;
      }
    }
    return null;
  }

  /** 按当前价目算一条的花费；没有价目或没有用量时是 undefined。 */
  private costOf(e: RequestEventInfo): number | undefined {
    if (e.promptTokens + e.completionTokens === 0) {
      return undefined;
    }
    const p = this.priceFor(e.provider, e.model);
    if (p === null) {
      return undefined;
    }
    const cachedIn = p.cachedInputPerM !== undefined ? p.cachedInputPerM : p.inputPerM;
    const writeIn = p.cacheWritePerM !== undefined ? p.cacheWritePerM : p.inputPerM;
    const fresh = Math.max(0, e.promptTokens - e.cachedTokens - e.cacheWriteTokens);
    const cost = (fresh * p.inputPerM + e.cachedTokens * cachedIn + e.cacheWriteTokens * writeIn +
      e.completionTokens * p.outputPerM) / 1000000;
    return Math.round(cost * 1000000) / 1000000;
  }

  private currencyOf(e: RequestEventInfo): string {
    const p = this.priceFor(e.provider, e.model);
    return p !== null ? p.currency : '';
  }

  private withCost(e: RequestEventInfo): RequestEventInfo {
    const c: RequestEventInfo = {
      t: e.t, sessionId: e.sessionId, turnId: e.turnId, origin: e.origin, provider: e.provider, model: e.model,
      promptTokens: e.promptTokens, completionTokens: e.completionTokens, cachedTokens: e.cachedTokens,
      cacheWriteTokens: e.cacheWriteTokens, reasoningTokens: e.reasoningTokens, latencyMs: e.latencyMs, ok: e.ok,
      errorCode: e.errorCode, cost: this.costOf(e)
    };
    return c;
  }

  private groupKey(e: RequestEventInfo, by: UsageGroupKind): string {
    if (by === UsageGroupKind.Model) {
      return `${e.provider}/${e.model}`;
    }
    if (by === UsageGroupKind.Provider) {
      return e.provider;
    }
    if (by === UsageGroupKind.Session) {
      return e.sessionId;
    }
    if (by === UsageGroupKind.Origin) {
      return e.origin === TurnOriginKind.Autonomy ? 'autonomy' : (e.origin === TurnOriginKind.Resume ? 'resume' : 'user');
    }
    return e.t.substring(0, 10);
  }

  private groupLabel(e: RequestEventInfo, by: UsageGroupKind, key: string): string {
    if (by === UsageGroupKind.Model) {
      return e.model;
    }
    if (by === UsageGroupKind.Provider) {
      const p = this.findProvider(e.provider);
      return p !== undefined ? p.name : e.provider;
    }
    if (by === UsageGroupKind.Session) {
      const s = this.sessions.find((x: SessionItem) => x.id === e.sessionId);
      return s !== undefined && s.title !== undefined ? s.title : e.sessionId.substring(0, 8);
    }
    if (by === UsageGroupKind.Origin) {
      return key === 'autonomy' ? '自主' : (key === 'resume' ? '续跑' : '对话');
    }
    return key;
  }

  async usageOverview(range: UsageRangeInput): Promise<UsageOverviewInfo> {
    this.alive();
    const since = optText(range.since);
    const until = optText(range.until);
    if (since !== undefined && !isDay(since)) {
      throw new EngineError('since 要写成 YYYY-MM-DD', 'INVALID_INPUT', 'since');
    }
    if (until !== undefined && !isDay(until)) {
      throw new EngineError('until 要写成 YYYY-MM-DD', 'INVALID_INPUT', 'until');
    }
    if (since !== undefined && until !== undefined && until < since) {
      throw new EngineError('结束日期不能早于开始日期', 'INVALID_INPUT', 'until');
    }
    const all = new UsageAcc();
    const groups: UsageGroupAcc[] = [];
    for (const e of this.usageLog) {
      const day = e.t.substring(0, 10);
      if ((since !== undefined && day < since) || (until !== undefined && day > until)) {
        continue;
      }
      const cost = this.costOf(e);
      const cur = this.currencyOf(e);
      all.add(e, cost, cur);
      const key = this.groupKey(e, range.groupBy);
      let g = groups.find((x: UsageGroupAcc) => x.key === key);
      if (g === undefined) {
        g = new UsageGroupAcc(key, this.groupLabel(e, range.groupBy, key));
        groups.push(g);
      }
      g.acc.add(e, cost, cur);
    }
    if (range.groupBy === UsageGroupKind.Day) {
      groups.sort((a: UsageGroupAcc, b: UsageGroupAcc) => a.key < b.key ? -1 : (a.key > b.key ? 1 : 0));
    } else {
      groups.sort((a: UsageGroupAcc, b: UsageGroupAcc) => b.acc.requests - a.acc.requests);
    }
    const o: UsageOverviewInfo = {
      totals: all.totals(),
      rows: groups.map((g: UsageGroupAcc) => {
        const row: UsageRowInfo = { key: g.key, label: g.label, totals: g.acc.totals() };
        return row;
      }),
      currency: all.currency(),
      unpricedRequests: all.unpriced
    };
    return o;
  }

  async requestEvents(query: RequestQueryInput): Promise<RequestEventInfo[]> {
    this.alive();
    const limit = clampInt(query.limit !== undefined ? query.limit : 100, 1, 500);
    const sid = optText(query.sessionId);
    const beforeText = optText(query.before);
    let before = NaN;
    if (beforeText !== undefined) {
      before = Date.parse(beforeText);
      if (Number.isNaN(before)) {
        throw new EngineError('before 要写成带时区偏移的 ISO 时间，例如 2026-12-09T21:30:00+08:00', 'INVALID_INPUT', 'before');
      }
    }
    const failedOnly = query.failedOnly === true;
    const list = this.usageLog.filter((e: RequestEventInfo) => {
      if (sid !== undefined && e.sessionId !== sid) {
        return false;
      }
      if (failedOnly && e.ok) {
        return false;
      }
      return Number.isNaN(before) || Date.parse(e.t) < before;
    });
    list.sort((a: RequestEventInfo, b: RequestEventInfo) => Date.parse(b.t) - Date.parse(a.t));
    return list.slice(0, limit).map((e: RequestEventInfo) => this.withCost(e));
  }

  async pricing(): Promise<ModelPriceInfo[]> {
    // 内置价目同真引擎是空表；只有用户自定义的
    return this.userPrices.map((p: ModelPriceInfo) => copyPrice(p));
  }

  async setPricing(prices: ModelPriceInfo[]): Promise<void> {
    this.alive();
    validatePrices(prices);
    this.userPrices = prices.map((p: ModelPriceInfo) => {
      const c = copyPrice(p);
      c.provider = c.provider.trim();
      c.model = c.model.trim();
      c.currency = c.currency.trim().toUpperCase();
      c.source = PriceSourceKind.User;
      return c;
    });
  }

  async spendSummary(): Promise<SpendSummaryInfo> {
    const today = isoLocal(nowMs()).substring(0, 10);
    const month = today.substring(0, 7);
    const d = new UsageAcc();
    const m = new UsageAcc();
    for (const e of this.usageLog) {
      const day = e.t.substring(0, 10);
      if (day.substring(0, 7) !== month || day > today) {
        continue;
      }
      const cost = this.costOf(e);
      const cur = this.currencyOf(e);
      m.add(e, cost, cur);
      if (day === today) {
        d.add(e, cost, cur);
      }
    }
    const s: SpendSummaryInfo = { today: d.totals(), month: m.totals(), currency: m.currency() };
    return s;
  }

  // —— 心跳与平台 ——

  async heartbeat(trigger: HeartbeatKind, deadlineMs?: number): Promise<HeartbeatResult> {
    if (this.closed) {
      // 同真引擎：关掉以后心跳不再动手，返回 skipped
      const skipped: HeartbeatResult = { ran: false, skipped: '引擎已经关闭', resumed: false, steps: [] };
      return skipped;
    }
    await sleep(200);
    const n = this.nextBeat;
    this.nextBeat += 1;
    const r: HeartbeatResult = {
      runId: `hb-fake-${n}`,
      ran: true,
      resumed: false,
      steps: [
        { step: 'S1', status: StepLevel.Ok, ms: 3, note: '演示：账本完整' },
        { step: 'S2', status: StepLevel.Pending, ms: 0, note: '演示：跳过（不等于通过）' }
      ]
    };
    return r;
  }

  async heartbeatPolicy(): Promise<HeartbeatSchedule> {
    const p: HeartbeatSchedule = {
      periodicMinutes: 60, flexMinutes: 15, autonomyEnabled: this.autonomy.enabled, autonomyPeriodicMinutes: 120
    };
    return p;
  }

  // —— 体检（G09）：确定的假报告。体检项 id 和下面六层的对应关系是演示用的 ——

  private fakeChecks(mode: DoctorModeKind): CheckItemInfo[] {
    const llm = this.readiness();
    const deep = mode === DoctorModeKind.Deep;
    const list: CheckItemInfo[] = [
      {
        id: 'mo', label: '账本完整', status: StepLevel.Ok,
        detail: `《${this.ledgerName}》共 ${this.ledger.length} 行，哈希链连续（演示）`, evidence: ['ledger/mo-ledger.jsonl'], deep: false
      },
      {
        id: 'self-budget', label: 'SELF 体积', status: StepLevel.Ok, detail: '3.1KB / 12KB（演示）', evidence: ['hub/SELF.md'],
        deep: false
      },
      {
        id: 'llm', label: '模型通道', status: llm.ready ? StepLevel.Ok : StepLevel.Warn,
        detail: llm.ready ? `${llm.provider} / ${llm.model} 可用（演示）` : `还不能用：${llm.reason ?? '没选模型'}（演示）`,
        evidence: ['config/providers.json'], deep: false
      },
      {
        id: 'secrets', label: '密钥柜', status: StepLevel.Ok, detail: '存过的密钥都能解开（演示）', evidence: ['config/secrets'],
        deep: false
      },
      {
        id: 'index', label: '检索索引', status: StepLevel.Warn, detail: '索引落后最新的 3 帧，下次心跳会补上（演示）',
        evidence: ['hub/index/meta.json'], deep: false
      },
      {
        id: 'sessions-deep', label: '会话逐帧校验', status: deep ? StepLevel.Ok : StepLevel.Pending,
        detail: deep ? `${this.sessions.length} 个会话逐帧核对过（演示）` : '快检跳过（不等于通过）', evidence: ['sessions/'], deep: true
      },
      {
        id: 'storage', label: '存储空间', status: this.readOnlyOn !== null ? StepLevel.Error : StepLevel.Ok,
        detail: this.readOnlyOn !== null ? '存储空间不足，账本暂时只读（演示）' : '剩余空间充足（演示）', evidence: [], deep: false
      },
      {
        id: 'inbox', label: '收件箱', status: StepLevel.Info, detail: `${this.unreadCount()} 条未读（演示）`, evidence: ['events/inbox'],
        deep: false
      }
    ];
    return list;
  }

  /** 综合判定（同引擎口径）：有 error 即 error，否则有 warn 即 warn，否则有 ok 即 ok；pending、info 不算；都没跑过是 Pending。 */
  private overallOf(statuses: StepLevel[]): StepLevel {
    if (statuses.includes(StepLevel.Error)) {
      return StepLevel.Error;
    }
    if (statuses.includes(StepLevel.Warn)) {
      return StepLevel.Warn;
    }
    if (statuses.includes(StepLevel.Ok)) {
      return StepLevel.Ok;
    }
    return StepLevel.Pending;
  }

  async runDoctor(mode: DoctorModeKind): Promise<DoctorReportInfo> {
    this.alive();
    const started = nowMs();
    await sleep(mode === DoctorModeKind.Deep ? 900 : 300);
    const checks = this.fakeChecks(mode);
    const count = (s: StepLevel): number => checks.filter((c: CheckItemInfo) => c.status === s).length;
    const r: DoctorReportInfo = {
      at: isoLocal(nowMs()),
      mode: mode,
      overall: this.overallOf(checks.map((c: CheckItemInfo) => c.status)),
      counts: {
        ok: count(StepLevel.Ok), warn: count(StepLevel.Warn), error: count(StepLevel.Error), pending: count(StepLevel.Pending),
        info: count(StepLevel.Info)
      },
      ms: nowMs() - started,
      checks: checks
    };
    publishDoctor(r);
    return r;
  }

  async diagnose(checkIds: string[]): Promise<DiagnosisInfo[]> {
    this.alive();
    const checks = this.fakeChecks(DoctorModeKind.Fast).filter((c: CheckItemInfo) => checkIds.length === 0 ?
      (c.status === StepLevel.Warn || c.status === StepLevel.Error) : checkIds.includes(c.id));
    return checks.map((c: CheckItemInfo) => {
      const d: DiagnosisInfo = {
        checkId: c.id,
        says: `${c.label}：${c.detail}`,
        means: c.status === StepLevel.Ok ? '这一项正常，不用处理（演示）' : '这一项需要留意，但不影响对话（演示）',
        locations: c.evidence.slice(),
        fix: c.status === StepLevel.Ok ? '不用处理' : '等下一次心跳自动处理；还不行就去「设置 → 灵魂机制」手动心跳（演示）',
        lookAt: c.evidence.length > 0 ? c.evidence[0] : ''
      };
      return d;
    });
  }

  /**
   * 会话诊断：确定的假候选。帧数 ≥ 4 的会话给一条「空转」；长会话（假场景 long）再给「重复」「重影」各一条。
   * sessionId 为 null 取最近更新的会话；给了就按完整 id、再按唯一片段找。
   */
  async sessionDiagnose(sessionId: string | null, kind: DiagType | null, limit: number): Promise<DiagFindingInfo[]> {
    this.alive();
    await sleep(200);
    const want = sessionId !== null ? optText(sessionId) : undefined;
    let target: SessionItem | undefined = undefined;
    if (want === undefined) {
      for (const s of this.sessions) {
        if (target === undefined || s.updatedAt > target.updatedAt) {
          target = s;
        }
      }
    } else {
      target = this.sessions.find((s: SessionItem) => s.id === want);
      if (target === undefined) {
        const part = this.sessions.filter((s: SessionItem) => s.id.includes(want));
        if (part.length === 1) {
          target = part[0];
        } else if (part.length > 1) {
          throw new EngineError(`找不到：片段「${want}」对上了 ${part.length} 个会话，请写完整的会话 id`, 'NOT_FOUND');
        }
      }
    }
    if (target === undefined) {
      throw new EngineError(`找不到：会话 ${want ?? '（还没有会话）'}`, 'NOT_FOUND');
    }
    const sid = target.id;
    const list = this.frameStore.get(sid);
    const frames: FrameItem[] = list !== undefined ? list : [];
    const out: DiagFindingInfo[] = [];
    if (frames.length >= 4) {
      const a = frames[frames.length - 4].seq;
      const b = frames[frames.length - 1].seq;
      out.push({
        sessionId: sid, kind: DiagType.Empty, fromSeq: a, toSeq: b, ptr: `v4log:${sid}#seq=${a}-${b}`,
        summary: '连续 4 条几乎没有内容的助手输出（演示）', score: 4, count: 4
      });
    }
    if (sid === 's_fake_long' && frames.length >= 40) {
      const a = frames[10].seq;
      const b = frames[30].seq;
      out.push({
        sessionId: sid, kind: DiagType.Repeat, fromSeq: a, toSeq: b, ptr: `v4log:${sid}#seq=${a}-${b}`,
        summary: '同一大段文字出现了 3 次（演示）', score: 3, count: 3, sample: '演示文本指纹 3f9a…'
      });
      const c = frames[35].seq;
      out.push({
        sessionId: sid, kind: DiagType.Dup, fromSeq: c, toSeq: c, ptr: `v4log:${sid}#seq=${c}`,
        summary: '同一个 seq 被写了 2 次（演示）', score: 2, count: 2, alive: false
      });
    }
    const filtered = kind !== null ? out.filter((f: DiagFindingInfo) => f.kind === kind) : out;
    filtered.sort((x: DiagFindingInfo, y: DiagFindingInfo) => y.score - x.score);
    return filtered.slice(0, clampInt(limit, 1, 100));
  }

  /** 六层的健康状况：取自 EngineBus 里这个引擎最近一次体检（同真引擎；重启后清空，回到「还没体检过」）。 */
  async layersStatus(): Promise<LayerStatusInfo[]> {
    const last = lastDoctorReport();
    const layer = (id: string, name: string, resource: string, checks: string[], authority: string[]): LayerStatusInfo => {
      let health: StepLevel = StepLevel.Pending;
      let tail = '还没体检过';
      if (last !== null) {
        const items: CheckItemInfo[] = last.checks;
        const statuses: StepLevel[] = checks.map((c: string) => {
          const hit = items.find((x: CheckItemInfo) => x.id === c);
          return hit !== undefined ? hit.status : StepLevel.Pending;
        });
        health = this.overallOf(statuses);
        tail = `最近一次体检（${last.at}）`;
      }
      const l: LayerStatusInfo = {
        id: id, name: name, health: health, summary: `${resource}。${tail}`, checks: checks, authority: authority
      };
      return l;
    };
    return [
      layer('echo', 'I 回声（演示）', '检索索引和门牌', ['index'], ['hub/index/**']),
      layer('vital', 'II 生命体征（演示）', 'SELF 体积和模型通道', ['self-budget', 'llm'], ['hub/SELF.md']),
      layer('capability', 'III 能力（演示）', '密钥和工具能力', ['secrets'], []),
      layer('archive', 'IV 档案（演示）', '账本和会话', ['mo', 'sessions-deep'], ['ledger/**', 'sessions/**']),
      layer('ops', 'V 运维（演示）', '存储空间', ['storage'], ['config/**']),
      layer('event', 'VI 事件（演示）', '收件箱', ['inbox'], ['events/**'])
    ];
  }

  // —— 自主（G11） ——

  async autonomySettings(): Promise<AutonomyConfig> {
    return copyAutonomyConfig(this.autonomy);
  }

  async setAutonomy(settings: AutonomyConfig): Promise<void> {
    this.alive();
    validateAutonomyConfig(settings);
    const target = optText(settings.targetSession);
    if (target !== undefined && !this.frameStore.has(target)) {
      throw new EngineError(`找不到：会话 ${target}`, 'NOT_FOUND');
    }
    // 夹取范围同引擎
    const c = copyAutonomyConfig(settings);
    c.idleThresholdMinutes = clampInt(c.idleThresholdMinutes, 1, 24 * 60);
    c.warmupMinutes = clampInt(c.warmupMinutes, 0, 24 * 60);
    c.maxRunsPerDay = clampInt(c.maxRunsPerDay, 1, 96);
    c.targetSession = target;
    this.autonomy = c;
  }

  async autonomyStatus(): Promise<AutonomyStatusInfo> {
    const a = this.autonomy;
    let decision = 'USER_PRESENT';
    let reason = `你刚还在，静默不到 ${a.idleThresholdMinutes} 分钟（演示）`;
    if (!a.enabled) {
      decision = 'DISABLED';
      reason = '自主没打开';
    } else if (this.readOnlyOn !== null && this.readOnlyOn.level === ReadOnlyKind.Whole) {
      decision = 'READ_ONLY';
      reason = '整体只读，不会主动找你';
    } else if (!this.readiness().ready) {
      decision = 'NO_CHANNEL';
      reason = '供应商还没配好';
    } else if (this.sessions.length === 0) {
      decision = 'NO_TARGET';
      reason = '还没有可以发消息的会话';
    }
    const s: AutonomyStatusInfo = {
      enabled: a.enabled,
      decision: decision,
      reason: reason,
      runsToday: 0,
      dailyBudget: a.maxRunsPerDay,
      targetSession: a.targetSession
    };
    return s;
  }

  setAppVisible(visible: boolean): void {
  }

  reportPlatform(status: PlatformReport): void {
  }

  // —— 提示音与语音（该不该响的规则是引擎 notify.rs 的简化版） ——

  async notifySettings(): Promise<NotifyConfig> {
    return copyNotifyConfig(this.notify);
  }

  async setNotifySettings(s: NotifyConfig): Promise<NotifyConfig> {
    if (s.volume < 0 || s.volume > 100) {
      throw new EngineError('音量要在 0 到 100 之间', 'INVALID_INPUT', 'volume');
    }
    if (s.cooldownSec < 0 || s.cooldownSec > 3600) {
      throw new EngineError('冷却时间要在 0 到 3600 秒之间', 'INVALID_INPUT', 'cooldownSec');
    }
    if (s.attention.mode === SoundModeKind.Tts && s.attention.text.trim().length === 0) {
      throw new EngineError('选了念文字，播报文字就不能空', 'INVALID_INPUT', 'attention.text');
    }
    if (s.done.mode === SoundModeKind.Tts && s.done.text.trim().length === 0) {
      throw new EngineError('选了念文字，播报文字就不能空', 'INVALID_INPUT', 'done.text');
    }
    if (s.tts.local.rate < -10 || s.tts.local.rate > 10) {
      throw new EngineError('语速要在 -10 到 10 之间', 'INVALID_INPUT', 'tts.local.rate');
    }
    const c = copyNotifyConfig(s);
    c.attention.text = c.attention.text.trim();
    c.done.text = c.done.text.trim();
    c.tts.api.baseUrl = c.tts.api.baseUrl.trim();
    if (c.tts.breezeblue.baseUrl.trim().length === 0) {
      c.tts.breezeblue.baseUrl = defaultNotifyConfig().tts.breezeblue.baseUrl;
    }
    this.notify = c;
    return copyNotifyConfig(c);
  }

  async notifyStatus(): Promise<NotifyKeyState> {
    const s: NotifyKeyState = {
      apiHasKey: this.ttsApiKey,
      breezeblueHasKey: this.ttsBreezeKey,
      apiKeyNeedsReentry: false,
      breezeblueKeyNeedsReentry: false,
      presets: [
        {
          provider: TtsApiKind.Openai, name: 'OpenAI 兼容（演示）', baseUrl: 'https://api.example.com/v1',
          model: 'tts-1', voice: 'alloy', format: AudioFormatKind.Wav, note: '演示模板'
        }
      ]
    };
    return s;
  }

  async setTtsKey(which: TtsEngineKind, key: string): Promise<void> {
    if (which === TtsEngineKind.Local) {
      throw new EngineError('系统语音不用密钥', 'INVALID_INPUT', 'engine');
    }
    if (which === TtsEngineKind.Api) {
      this.ttsApiKey = key.length > 0;
    } else {
      this.ttsBreezeKey = key.length > 0;
    }
  }

  async clearTtsKey(which: TtsEngineKind): Promise<void> {
    if (which === TtsEngineKind.Local) {
      throw new EngineError('系统语音不用密钥', 'INVALID_INPUT', 'engine');
    }
    if (which === TtsEngineKind.Api) {
      this.ttsApiKey = false;
    } else {
      this.ttsBreezeKey = false;
    }
  }

  private cue(kind: NoticeKind, title: string, text: string, test: boolean): NotifyCueView {
    const ev = kind === NoticeKind.Done ? this.notify.done : this.notify.attention;
    const c: NotifyCueView = {
      kind: kind,
      title: title.substring(0, 60),
      text: text.substring(0, 160),
      speak: ev.mode === SoundModeKind.Tts && ev.text.length > 0 ? ev.text : undefined,
      engine: this.notify.tts.engine,
      volume: this.notify.volume,
      test: test
    };
    return c;
  }

  async notifyTest(kind: NoticeKind): Promise<NotifyCueView> {
    const text = kind === NoticeKind.Done ? '这是一条「任务完成」的测试' : '这是一条「需要你操作」的测试';
    return this.cue(kind, '测试提示音', text, true);
  }

  async notifyChimeWav(kind: NoticeKind): Promise<Uint8Array> {
    return chimeWav(kind);
  }

  async notifySynthesize(text: string): Promise<Uint8Array> {
    if (this.notify.tts.engine === TtsEngineKind.Local) {
      throw new EngineError('还没配好模型：系统语音由 App 自己念，不走合成', 'TTS_LOCAL');
    }
    await sleep(300);
    // 演示：拿提示音当合成结果，播放端照样能走一遍
    return chimeWav(NoticeKind.Done);
  }

  async notifyTurnEnded(e: TurnEndedEvent): Promise<NotifyCueView | null> {
    if (!this.notify.enabled || e.outcome === EndKind.Cancelled || e.outcome === EndKind.Interrupted) {
      return null;
    }
    const done = e.outcome === EndKind.Completed;
    const ev = done ? this.notify.done : this.notify.attention;
    if (!ev.enabled || e.durationMs < ev.minTurnSec * 1000) {
      return null;
    }
    if (done && e.origin === TurnOriginKind.Autonomy && !this.notify.includeAutonomy) {
      return null;
    }
    if (done) {
      return this.cue(NoticeKind.Done, '任务完成', `这一轮做完了（用时 ${e.durationSec} 秒）`, false);
    }
    return this.cue(NoticeKind.Attention, '需要你来处理', '这一轮停在半路了，去看看', false);
  }

  async notifyAttention(e: AttentionEvent): Promise<NotifyCueView | null> {
    if (!this.notify.enabled || !this.notify.attention.enabled) {
      return null;
    }
    const title = e.title.trim().length > 0 ? e.title : '需要你来处理';
    return this.cue(NoticeKind.Attention, title, e.preview, false);
  }

  // —— 引擎事件：假引擎直接把状态写进 EngineBus ——

  startEvents(): void {
    this.publishState();
    if (this.scenario.running && !this.runningStarted) {
      // 假场景 running：装上引擎时开一个慢回合（没人跟着，等界面 attachTurn 接回）
      this.runningStarted = true;
      const control = this.newTurn('s_fake_run', TurnOriginKind.User, NULL_SINK);
      const plan = new FakeTurnPlan();
      plan.slow = true;
      this.runFakeTurn('s_fake_run', '帮我把这周的读书笔记整理成提纲', control, plan);
    }
  }

  stopEvents(): void {
  }

  async refreshEvents(): Promise<void> {
    this.publishState();
  }

  private publishState(): void {
    publishReadOnly(this.readOnlyOn);
    publishInboxUnread(this.unreadCount());
    publishPending(this.pendingList.length);
  }

  // —— 引擎生命周期（FFI 17）：模拟真引擎的「关掉再打开」 ——

  /**
   * 在跑的回合一律取消（各自的 sink 随后收到 Finished(Cancelled)），停一会儿模拟 shutdown，再「打开」：
   * 有暂存好的导出包就换上（会话、账本、收件箱、用量换成包里的；供应商、密钥、设置照旧），返回换根说明。
   * 假场景 restartfail / failNextRestarts(n)：这几次打开失败，抛 EngineError，之后会抛错的调用报 ENGINE_CLOSED，再调一次就是重试。
   */
  async reopen(timeoutMs: number): Promise<ReopenInfo> {
    let cancelled = 0;
    this.turns.forEach((c: FakeTurnControl) => {
      if (!c.ended) {
        cancelled += 1;
        c.cancel();
      }
    });
    this.closed = true;
    await sleep(Math.min(400, Math.max(0, timeoutMs)));
    if (this.restartFailures > 0) {
      this.restartFailures -= 1;
      throw new EngineError('引擎没能重新打开：演示（假场景 restartfail）：数据根暂时打不开，再试一次就好', 'ENGINE_REOPEN');
    }
    this.closed = false;
    let note: string | null = null;
    const label = this.pendingRestore;
    if (label !== null) {
      this.applyRestore(label);
      this.pendingRestore = null;
      const tag = label.length > 0 ? `「${label}」` : '';
      note = `已换上还原的数据${tag}；原来的数据挪到了旁边的 ${ARK_BACKUP_NAME}；本机的供应商、密钥和设置照旧`;
    }
    this.restoreNote = note;
    const r: ReopenInfo = { restoreNote: note !== null ? note : undefined, cancelledTurns: cancelled, forced: false };
    return r;
  }

  lastRestoreNote(): string | null {
    return this.restoreNote;
  }

  // —— 远程灵魂（FFI 18）：演示模式不连电脑。连接、开会话、发消息、改配置报「演示模式不支持远程灵魂」，其余返回空 ——

  async remoteConnect(url: string, pin: string | null, auth: RemoteAuthInput): Promise<RemoteHello> {
    throw new EngineError(FAKE_REMOTE_TEXT, 'FAKE_REMOTE');
  }

  remoteDisconnect(): void {
  }

  remoteStatus(): RemoteLinkStatus {
    const s: RemoteLinkStatus = { state: RemoteLinkState.Disconnected, plaintext: false };
    return s;
  }

  remoteSetToken(token: string | null): void {
  }

  remoteForget(): void {
  }

  async remoteSessions(cursor: string | null): Promise<RemoteSessionBatch> {
    const b: RemoteSessionBatch = { items: [] };
    return b;
  }

  async remoteNewSession(cwd: string | null): Promise<RemoteSessionItem> {
    throw new EngineError(FAKE_REMOTE_TEXT, 'FAKE_REMOTE');
  }

  async remoteLoad(sessionId: string, afterSeq: number | null): Promise<RemoteLoadInfo> {
    const r: RemoteLoadInfo = { reset: false, items: 0 };
    return r;
  }

  async remotePrompt(sessionId: string, text: string, requestId: string): Promise<void> {
    throw new EngineError(FAKE_REMOTE_TEXT, 'FAKE_REMOTE');
  }

  async remoteCancel(sessionId: string): Promise<void> {
  }

  remoteAnswerPermission(requestKey: string, allow: boolean): boolean {
    return false;
  }

  remoteAnswerElicitation(requestKey: string, action: ElicitReply, contentJson: string | null): boolean {
    return false;
  }

  remoteConfig(sessionId: string): RemoteConfigInfo | null {
    return null;
  }

  async remoteSetConfig(sessionId: string, configId: string, value: string): Promise<RemoteConfigInfo> {
    throw new EngineError(FAKE_REMOTE_TEXT, 'FAKE_REMOTE');
  }

  onRemoteEvent(listener: RemoteListener): () => void {
    return () => {
    };
  }

  // —— 关于 ——

  async about(): Promise<AboutInfo> {
    const a: AboutInfo = { coreVersion: '演示', ffiApiVersion: 17, gitRev: '-', engineKind: this.kind };
    return a;
  }
}
