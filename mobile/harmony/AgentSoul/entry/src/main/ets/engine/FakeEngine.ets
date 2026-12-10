import {
  AboutInfo,
  AppStatus,
  AskReply,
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
  TurnSink,
  TurnUpdate,
  UpdateKind,
  copyProvider,
  copyTool,
  endOf,
  phaseOf
} from './EngineApi';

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

class FakeTurnControl implements TurnControl {
  turnId: string;
  cancelled: boolean = false;
  onSteer: (text: string) => void = (text: string) => {};

  constructor(turnId: string) {
    this.turnId = turnId;
  }

  cancel(): void {
    this.cancelled = true;
  }

  steer(text: string): void {
    this.onSteer(text);
  }

  answer(askId: string, reply: AskReply): void {
  }

  approve(requestId: string, allow: boolean): void {
  }
}

/**
 * 假引擎：数据都在内存里，流式回复是定时吐字。用于预览，以及没接上引擎时的演示模式（界面会标出来）。
 * 不联网、不碰 HUKS。
 */
export class FakeEngine implements EngineApi {
  kind: string = 'fake';

  private onboarded: boolean;
  private assistantName: string = '小墨';
  private userCall: string = '你';
  private ledgerName: string = '记忆账本';
  private providerList: ProviderItem[] = [];
  private selectedProvider: string = '';
  private selectedModel: string = '';
  private sessions: SessionItem[] = [];
  private frameStore: Map<string, FrameItem[]> = new Map<string, FrameItem[]>();
  private ledger: LedgerRow[] = [];
  private nextSeq: number = 1;
  private nextSession: number = 1;
  private nextTurn: number = 1;

  /** onboarded 为 true 时跳过首启，并预先选好一个免 key 的模拟供应商，可以直接对话。 */
  constructor(onboarded: boolean) {
    this.onboarded = onboarded;
    const deepseek: ProviderItem = {
      id: 'deepseek', name: 'DeepSeek', proto: 'openai', protocolSupported: true,
      baseUrl: 'https://api.deepseek.com/v1', defaultModel: 'deepseek-chat',
      models: ['deepseek-chat', 'deepseek-reasoner'], keyStatus: KeyStatus.Missing, active: false, custom: false
    };
    const claude: ProviderItem = {
      id: 'claude', name: 'Claude 官方', proto: 'anthropic', protocolSupported: false,
      baseUrl: 'https://api.anthropic.com', defaultModel: 'claude-sonnet-5-5',
      models: [], keyStatus: KeyStatus.Missing, active: false, custom: false
    };
    const local: ProviderItem = {
      id: 'mock-local', name: '本机模拟', proto: 'openai', protocolSupported: true,
      baseUrl: 'http://127.0.0.1:11434/v1', defaultModel: 'm',
      models: ['m', 'm2'], keyStatus: KeyStatus.NotNeeded, active: false, custom: true
    };
    this.providerList = [deepseek, claude, local];
    if (onboarded) {
      this.selectedProvider = 'mock-local';
      this.selectedModel = 'm';
      this.ledger.push(this.seedRow());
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
      const r: Readiness = { ready: false, provider: p.id, model: this.selectedModel, reason: '协议还没做' };
      return r;
    }
    const hasKey = p.keyStatus === KeyStatus.Stored || p.keyStatus === KeyStatus.NotNeeded;
    const r: Readiness = {
      ready: hasKey,
      provider: p.id,
      model: this.selectedModel,
      reason: hasKey ? undefined : '还没有 API Key'
    };
    return r;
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
      proto: 'openai',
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

  async selectModel(provider: string, model: string): Promise<Readiness> {
    if (this.findProvider(provider) === undefined) {
      throw new EngineError(`找不到：${provider}`);
    }
    this.selectedProvider = provider;
    this.selectedModel = model;
    return this.readiness();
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
      throw new EngineError(`找不到：会话 ${sessionId}`);
    }
    const page = all.slice(Math.max(0, all.length - limit));
    const b: FrameBatch = { frames: page, hasMore: all.length > page.length };
    return b;
  }

  private appendFrame(sessionId: string, kind: string, text: string, toolName: string, steer: boolean): void {
    const f: FrameItem = {
      seq: this.nextSeq,
      kind: kind,
      t: nowMs(),
      text: text,
      toolName: toolName.length > 0 ? toolName : undefined,
      steer: steer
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
  }

  async startTurn(sessionId: string, text: string, sink: TurnSink): Promise<TurnControl> {
    if (!this.frameStore.has(sessionId)) {
      throw new EngineError(`找不到：会话 ${sessionId}`);
    }
    const r = this.readiness();
    if (!r.ready) {
      throw new EngineError(`还没配好模型：${r.reason ?? '先在「设置 → 模型与供应商」选一个能用的模型'}`, 'LLM_NOT_READY');
    }
    this.appendFrame(sessionId, 'user', text, '', false);
    const control = new FakeTurnControl(`turn-fake-${this.nextTurn}`);
    this.nextTurn += 1;
    control.onSteer = (s: string) => {
      this.appendFrame(sessionId, 'user', s, '', true);
    };
    this.runFakeTurn(sessionId, text, sink, control);
    return control;
  }

  private emit(sink: TurnSink, u: TurnUpdate): void {
    sink.onUpdate(u);
  }

  private async runFakeTurn(sessionId: string, text: string, sink: TurnSink, control: FakeTurnControl): Promise<void> {
    const short = text.substring(0, 20);
    const reply = `收到：${text}。这是演示引擎的回复，接上真引擎以后，就是灵魂自己在说话了。`;
    const toolArgs = `{"query":"${short}"}`;
    const p1: TurnUpdate = { kind: UpdateKind.Phase, phase: phaseOf(PhaseKind.Requesting, 1, '') };
    this.emit(sink, p1);
    await sleep(200);
    const r1: TurnUpdate = { kind: UpdateKind.Reasoning, text: `先想一想：用户说的是「${short}」，翻一下记忆再回答。` };
    this.emit(sink, r1);
    const tool: ToolRun = {
      id: `call-${control.turnId}`,
      name: 'soul_echo_search',
      args: toolArgs,
      status: ToolRunStatus.Running,
      level: 'L1'
    };
    const p2: TurnUpdate = { kind: UpdateKind.Phase, phase: phaseOf(PhaseKind.RunningTool, 1, tool.name) };
    this.emit(sink, p2);
    const t1: TurnUpdate = { kind: UpdateKind.Tool, tool: copyTool(tool) };
    this.emit(sink, t1);
    await sleep(300);
    tool.status = ToolRunStatus.Ok;
    tool.result = '没有找到相关的旧记忆';
    tool.durationMs = 300;
    const t2: TurnUpdate = { kind: UpdateKind.Tool, tool: copyTool(tool) };
    this.emit(sink, t2);
    const p3: TurnUpdate = { kind: UpdateKind.Phase, phase: phaseOf(PhaseKind.Streaming, 2, '') };
    this.emit(sink, p3);
    let said = '';
    for (const piece of pieces(reply, 3)) {
      if (control.cancelled) {
        break;
      }
      said += piece;
      const u: TurnUpdate = { kind: UpdateKind.Text, text: piece };
      this.emit(sink, u);
      await sleep(60);
    }
    this.appendFrame(sessionId, 'tool_call', toolArgs, tool.name, false);
    this.appendFrame(sessionId, 'tool_result', tool.result ?? '', tool.name, false);
    if (said.length > 0) {
      this.appendFrame(sessionId, 'assistant', said, '', false);
    }
    const end: TurnUpdate = {
      kind: UpdateKind.Finished,
      end: endOf(control.cancelled ? EndKind.Cancelled : EndKind.Completed, '')
    };
    this.emit(sink, end);
  }

  // —— 账本 ——

  async ledgerPage(afterRow: number, limit: number): Promise<LedgerBatch> {
    const rows = this.ledger.filter((r: LedgerRow) => r.rowId > afterRow).slice(0, limit);
    const b: LedgerBatch = { rows: rows, total: this.ledger.length, name: this.ledgerName };
    return b;
  }

  // —— 关于 ——

  async about(): Promise<AboutInfo> {
    const a: AboutInfo = { coreVersion: '演示', ffiApiVersion: 15, gitRev: '-', engineKind: this.kind };
    return a;
  }
}
