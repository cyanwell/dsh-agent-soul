// 假引擎：数据都在内存里，流式回复是定时吐字。用于预览，以及没接上引擎时的演示模式（界面会标出来）。不联网、不碰 HUKS。
// 另有一组可开关的确定性假场景（FakeScenario），给界面开发和测试用：开局有待续跑的中断、只读告警、收件箱两条未读、
// 320 帧的长会话、正在跑的慢回合、提问 / 审批、导出被拦。开关见 FAKE_SCENARIO_KEY / FAKE_SCENARIO_STATIC；默认都不开，行为同以前。
// 事件（只读、未读、待续跑、attention、回合开始 / 结束）照真引擎的时机发进 EngineBus。
import fs from '@ohos.file.fs';
import {
  AboutInfo,
  ActiveTurn,
  AppStatus,
  ApprovalPrompt,
  AskPrompt,
  AskReply,
  AskReplyKind,
  AttentionEvent,
  AttentionType,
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
  ImageBytes,
  InboxEntry,
  InboxState,
  KeyStatus,
  LedgerBatch,
  LedgerDraftInput,
  LedgerRow,
  MODEL_NO_VISION_TEXT,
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
  ProbeOutcome,
  ProviderCheckResult,
  ProviderDraft,
  ProviderItem,
  ReadOnlyInfo,
  ReadOnlyKind,
  Readiness,
  ResolveAction,
  SessionItem,
  SoundModeKind,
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
  UpdateKind,
  WindowSourceKind,
  checkImages,
  copyNotifyConfig,
  copyProvider,
  copyTool,
  defaultNotifyConfig,
  endOf,
  phaseOf
} from './EngineApi';
import {
  noteTurnStarted,
  publishAttention,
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
  /** 演示导出写假文件的目录（EntryAbility 填 context.cacheDir）；空串时导出报「演示模式不能导出」。 */
  cacheDir: string = '';
}

/**
 * 解析假场景开关：'all'（或 '1'、'true'、'on'）全开；否则是逗号分隔的名字，大小写都行：
 * interrupted、readonly、inbox、long、ask、running、exportblocked。不认识的名字忽略；空串 = 全关。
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
  return sc;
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

  /**
   * onboarded 为 true 时跳过首启，并预先选好一个免 key 的模拟供应商，可以直接对话。
   * scenario 不传 = 没有任何假场景（默认行为）。
   */
  constructor(onboarded: boolean, scenario?: FakeScenario) {
    this.onboarded = onboarded;
    this.scenario = scenario !== undefined ? scenario : new FakeScenario();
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
      this.ledger.push(this.seedRow());
    }
    this.seedScenario();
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
      this.ledger.push(this.seedRow());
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
    const list = this.sessions.filter((s: SessionItem) => !s.archived);
    list.sort((a: SessionItem, b: SessionItem) => b.updatedAt - a.updatedAt);
    return list;
  }

  async createSession(): Promise<SessionItem> {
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
    const all = this.frameStore.get(sessionId);
    if (all === undefined) {
      throw new EngineError(`找不到：会话 ${sessionId}`, 'NOT_FOUND');
    }
    const page = all.slice(Math.max(0, all.length - limit));
    const b: FrameBatch = { frames: page, hasMore: all.length > page.length };
    return b;
  }

  async framesBefore(sessionId: string, beforeSeq: number, limit: number): Promise<FrameBatch> {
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

  /** 追加一帧，返回它的 seq。subKind / toolName 给空串表示没有。 */
  private pushFrame(sessionId: string, kind: string, text: string, subKind: string, toolName: string, steer: boolean,
    images: number, t: number): number {
    const f: FrameItem = {
      seq: this.nextSeq,
      kind: kind,
      subKind: subKind.length > 0 ? subKind : undefined,
      t: t,
      text: text,
      toolName: toolName.length > 0 ? toolName : undefined,
      steer: steer,
      images: images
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

  async startTurn(sessionId: string, text: string, sink: TurnSink, images?: ImageBytes[]): Promise<TurnControl> {
    if (!this.frameStore.has(sessionId)) {
      throw new EngineError(`找不到：会话 ${sessionId}`, 'NOT_FOUND');
    }
    const r = this.readiness();
    if (!r.ready) {
      throw new EngineError(`还没配好模型：${r.reason ?? '先在「设置 → 模型与供应商」选一个能用的模型'}`, 'LLM_NOT_READY');
    }
    const imgs: ImageBytes[] = images !== undefined ? images : [];
    const bad = checkImages(imgs);
    if (bad.length > 0) {
      throw new EngineError(bad, 'INVALID_IMAGE', 'images');
    }
    if (imgs.length > 0 && !this.profileOf(this.selectedProvider, this.selectedModel).supportsVision) {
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
    this.runFakeTurn(sessionId, text, control, false);
    return control;
  }

  private async runFakeTurn(sessionId: string, text: string, control: FakeTurnControl, slow: boolean): Promise<void> {
    const startedMs = nowMs();
    const brief: ActiveTurn = {
      turnId: control.turnId, sessionId: sessionId, origin: control.origin, startedAt: control.startedAt
    };
    noteTurnStarted(brief, startedMs);
    const short = text.substring(0, 20);
    let reply = `收到：${text}。这是演示引擎的回复，接上真引擎以后，就是灵魂自己在说话了。`;
    if (control.origin === TurnOriginKind.Resume) {
      reply = '接着上次被打断的地方继续。这是演示引擎的续跑回复：刚才那件事已经接着做完了。';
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
    await sleep(200);
    const r1: TurnUpdate = { kind: UpdateKind.Reasoning, text: `先想一想：用户说的是「${short}」，翻一下记忆再回答。` };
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
    this.appendFrame(sessionId, 'tool_call', toolArgs, tool.name, false);
    this.appendFrame(sessionId, 'tool_result', tool.result ?? '', tool.name, false);
    if (said.length > 0) {
      this.appendFrame(sessionId, 'assistant', said, '', false);
    }
    control.ended = true;
    this.turns.delete(control.turnId);
    const e = endOf(control.cancelled ? EndKind.Cancelled : EndKind.Completed, '');
    e.steps = 2;
    const end: TurnUpdate = { kind: UpdateKind.Finished, end: e };
    control.emit(end);
    reportTurnEnded(control.turnId, e, 2, sessionId, control.origin);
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
      expiresInSec: 300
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
    this.runFakeTurn(sessionId, '', control, false);
    return control;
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

  // —— 账本 ——

  async ledgerPage(afterRow: number, limit: number): Promise<LedgerBatch> {
    const rows = this.ledger.filter((r: LedgerRow) => r.rowId > afterRow).slice(0, limit);
    const b: LedgerBatch = { rows: rows, total: this.ledger.length, name: this.ledgerName };
    return b;
  }

  async ledgerAppend(d: LedgerDraftInput): Promise<LedgerRow> {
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

  async exportBundle(): Promise<ExportResult> {
    await sleep(300);
    if (this.scenario.exportBlocked) {
      const blocked: ExportResult = {
        path: '', files: 0, bytes: 0, excluded: [],
        blocked: [{ location: 'config/providers.json（演示）', kind: 'api-key' }]
      };
      return blocked;
    }
    if (this.scenario.cacheDir.length === 0) {
      throw new EngineError('演示模式没有真的数据可以导出', 'FAKE_EXPORT');
    }
    // 写一个假文件，界面可以走一遍「存出去 → 删缓存」
    const path = `${this.scenario.cacheDir}/agentsoul-demo-export.zip`;
    const file = fs.openSync(path, fs.OpenMode.CREATE | fs.OpenMode.WRITE_ONLY | fs.OpenMode.TRUNC);
    try {
      fs.writeSync(file.fd, '演示导出：这不是真的方舟包。');
    } finally {
      fs.closeSync(file);
    }
    const r: ExportResult = { path: path, files: 1, bytes: fs.statSync(path).size, excluded: ['secrets/（演示）'], blocked: [] };
    return r;
  }

  // —— 心跳与平台 ——

  async heartbeat(trigger: HeartbeatKind, deadlineMs?: number): Promise<HeartbeatResult> {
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
    const p: HeartbeatSchedule = { periodicMinutes: 60, flexMinutes: 15, autonomyEnabled: false, autonomyPeriodicMinutes: 120 };
    return p;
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
      this.runFakeTurn('s_fake_run', '帮我把这周的读书笔记整理成提纲', control, true);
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

  // —— 关于 ——

  async about(): Promise<AboutInfo> {
    const a: AboutInfo = { coreVersion: '演示', ffiApiVersion: 16, gitRev: '-', engineKind: this.kind };
    return a;
  }
}
