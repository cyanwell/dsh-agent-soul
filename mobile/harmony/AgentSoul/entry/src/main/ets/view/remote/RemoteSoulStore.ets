// 远程灵魂（UI-CONTRACT §1.18，FFI 18）：App 作 ACP 客户端，连电脑上的 soul，手机只当界面。照安卓 ui/remote/RemoteSoulStore.kt。
//
// 这个文件是界面层的「状态中心」（单例 remoteStore()）：
// - RemoteSoulStore 实现 RemoteListener，把引擎的远程事件归约进自己的状态，各页面只读它；
// - 页面要做的动作（连、断、列会话、载入、发、停、答审批和提问、改配置项）都经它转给引擎，错误落到 error / errorCode；
// - 「本机灵魂 / 远程灵魂」的显式切换和上次连的地址记在 AppStorage（PersistentStorage 落盘，不含凭证），不自动降级（§1.18 H）。
//
// 怎么通知界面：状态每变一次，AppStorage 的 REMOTE_REV_KEY（'remoteRev'）加一。组件用 @StorageProp('remoteRev') 绑它，
// 取数据的方法里先读一下这个字段建立依赖（rev 变了，用到它的那几处就会重新取）；列表项的 key 带各自的修订号。
// 模式、地址、当前会话这几个偏好本身也在 AppStorage 里，组件也可以直接 @StorageProp 它们（键见下面的 REMOTE_*_KEY）。
//
// 远程会话的内容只在内存里（引擎不落盘，界面这一期也不缓存），App 被杀后重新载入。
import util from '@ohos.util';
import {
  ElicitReply,
  EngineApi,
  EngineError,
  RemoteAuthInput,
  RemoteConfigInfo,
  RemoteElicitationInfo,
  RemoteError,
  RemoteFailKind,
  RemoteHello,
  RemoteLinkState,
  RemoteLinkStatus,
  RemoteListener,
  RemotePermissionInfo,
  RemotePlanStep,
  RemoteSessionItem,
  RemoteTimelineEntry,
  RemoteTurnEndInfo,
  RemoteUsageInfo
} from '../../engine/EngineApi';
import { engineGeneration, getEngine } from '../../engine/EngineHolder';

// —— AppStorage 键（PersistentStorage 落盘的由 persistRemotePrefs() 登记） ——

/** 状态修订号（number）：状态中心每变一次加一。不落盘。 */
export const REMOTE_REV_KEY: string = 'remoteRev';
/** true = 对话页走电脑上的灵魂。显式切换，电脑离线也不自动回到本机（§1.18 H）。 */
export const REMOTE_MODE_KEY: string = 'remoteMode';
/** 上次连上的地址；空串 = 没记过（对话页的切换条只在记过之后出现）。 */
export const REMOTE_URL_KEY: string = 'remoteUrl';
/** 证书指纹 pin；空串 = 没填。 */
export const REMOTE_PIN_KEY: string = 'remotePin';
export const REMOTE_HEADER_KEY: string = 'remoteAuthHeader';
export const REMOTE_PREFIX_KEY: string = 'remoteAuthPrefix';
export const REMOTE_SOURCE_KEY: string = 'remoteAuthSource';
/** 远程模式下当前打开的会话；空串 = 还没选。 */
export const REMOTE_SESSION_KEY: string = 'remoteSession';

export const DEFAULT_AUTH_HEADER: string = 'Authorization';
export const DEFAULT_AUTH_PREFIX: string = 'Bearer ';
export const AUTH_SOURCE_DEVICE: string = 'device-token';
export const AUTH_SOURCE_ACP: string = 'acp-token';
export const AUTH_SOURCE_NONE: string = 'none';

/** 登记要落盘的偏好（pages/Index.ets 在模块顶层调，同主题、会话改名）。凭证不在这里。 */
export function persistRemotePrefs(): void {
  PersistentStorage.persistProp(REMOTE_MODE_KEY, false);
  PersistentStorage.persistProp(REMOTE_URL_KEY, '');
  PersistentStorage.persistProp(REMOTE_PIN_KEY, '');
  PersistentStorage.persistProp(REMOTE_HEADER_KEY, DEFAULT_AUTH_HEADER);
  PersistentStorage.persistProp(REMOTE_PREFIX_KEY, DEFAULT_AUTH_PREFIX);
  PersistentStorage.persistProp(REMOTE_SOURCE_KEY, AUTH_SOURCE_DEVICE);
  PersistentStorage.persistProp(REMOTE_SESSION_KEY, '');
}

/** 连电脑上的 soul 要的参数（不含凭证，可以落盘）。 */
export class RemoteEndpoint {
  url: string;
  /** 空串 = 没填。 */
  pin: string;
  header: string;
  prefix: string;
  /** device-token / acp-token / none（none 只给 debug 构建连本机测试）。 */
  source: string;

  constructor(url: string, pin: string, header: string, prefix: string, source: string) {
    this.url = url;
    this.pin = pin;
    this.header = header;
    this.prefix = prefix;
    this.source = source;
  }

  pinOrNull(): string | null {
    const p = this.pin.trim();
    return p.length > 0 ? p : null;
  }

  auth(): RemoteAuthInput {
    const a: RemoteAuthInput = { header: this.header.trim(), prefix: this.prefix, source: this.source };
    return a;
  }
}

/** 时间线的一项加上修订号：同一个 key 每变一次 rev 加一，列表的 key 带上它，变了的那一项重画。 */
export class RemoteRow {
  entry: RemoteTimelineEntry;
  rev: number;

  constructor(entry: RemoteTimelineEntry, rev: number) {
    this.entry = entry;
    this.rev = rev;
  }
}

/** 一个远程会话在界面上的样子。所有字段都由监听回调归约而来。 */
export class RemoteTimeline {
  /** 时间线，按 entry.key upsert，保持第一次出现的顺序。 */
  items: RemoteRow[] = [];
  plan: RemotePlanStep[] = [];
  /** 计划每整份替换一次加一。 */
  planRev: number = 0;
  usage: RemoteUsageInfo | null = null;
  config: RemoteConfigInfo | null = null;
  /** 配置项每变一次加一。 */
  configRev: number = 0;
  /** 挂着的审批卡（同一个 toolKey 引擎只留最新一张）。 */
  permissions: RemotePermissionInfo[] = [];
  /** 挂着的提问卡。 */
  elicitations: RemoteElicitationInfo[] = [];
  /** 这台手机发出、还没收尾的回合的 requestId；空串 = 没有。电脑本机发起的回合引擎不知道（§1.18 C）。 */
  inflight: string = '';
  /** 上一轮收尾的结果（stopReason、错误、结果不明），界面据此显示横幅。 */
  lastEnd: RemoteTurnEndInfo | null = null;
  /** 这次连接里收到过几次 onReset；界面可以用来重置滚动位置。 */
  resets: number = 0;
  /** 已经载入过（remoteLoad 或 remoteNewSession 成功过）。 */
  loaded: boolean = false;
}

function sleep(ms: number): Promise<void> {
  return new Promise<void>((resolve) => {
    setTimeout(() => {
      resolve();
    }, ms);
  });
}

/**
 * 远程灵魂的状态中心，App 里只有一份（remoteStore()）。
 * 引擎的远程事件在 LiveEngine 的拉取循环里（JS 线程上）送来，这里只做归约，不在回调里同步调引擎。
 */
export class RemoteSoulStore implements RemoteListener {
  /** 当前连接状态；还没问过引擎时为 null。 */
  status: RemoteLinkStatus | null = null;
  /** 最近一次握手的结果（对方名字、能力、扩展）。断开后保留，供界面判断降级。 */
  info: RemoteHello | null = null;
  /** 电脑上的会话（session/list），按页累积。 */
  sessions: RemoteSessionItem[] = [];
  nextCursor: string | null = null;
  sessionsLoaded: boolean = false;
  /** 不挂在会话上的提问（sessionId 为空，规范允许按请求挂）。 */
  looseElicitations: RemoteElicitationInfo[] = [];
  /** 电脑端的自家扩展通知（`_dev.agentsoul/…`），只留最近一条，这一期不接到灵境。 */
  lastExtMethod: string = '';
  lastExtParams: string = '';
  /** 最近一次动作失败的人话说明（空串 = 没有），界面显示后调 dismissError()。 */
  error: string = '';
  /** 和 error 同时出现的错误码（§1.18 G，比如 LINK_NOT_PAIRED、REMOTE_CWD_REQUIRED），页面按码分支，别比对人话。 */
  errorCode: string = '';
  private timelines: Map<string, RemoteTimeline> = new Map<string, RemoteTimeline>();
  private busyCount: number = 0;
  /** 正在跑 remoteConnect（防重入，ensureConnected 用）。 */
  private connecting: boolean = false;
  private boundEngine: EngineApi | null = null;
  private unbind: (() => void) | null = null;
  /** 上次看到的引擎代数；-1 = 还没看过。 */
  private seenGen: number = -1;
  private revision: number = 0;

  // —— 通知 ——

  private notify(): void {
    this.revision += 1;
    AppStorage.setOrCreate<number>(REMOTE_REV_KEY, this.revision);
  }

  /**
   * 取当前引擎，顺带把自己登记成它的远程监听者。引擎换了（重试打开装上新的）或者重启过（代数变了）：
   * 旧连接、旧观察者都作废，清掉状态；远程模式下用记下的地址重连（同安卓 engineHolder.generation 的处理）。
   */
  private engineNow(): EngineApi {
    const e = getEngine();
    const gen = engineGeneration();
    const swapped = this.boundEngine !== null && this.boundEngine !== e;
    const reopened = this.seenGen >= 0 && gen !== this.seenGen;
    if (this.boundEngine !== e) {
      const old = this.unbind;
      if (old !== null) {
        old();
      }
      this.boundEngine = e;
      this.unbind = e.onRemoteEvent(this);
    }
    this.seenGen = gen;
    if (swapped || reopened) {
      this.resetState();
      if (swapped) {
        // 换上了另一个引擎（比如演示模式换成真引擎）：旧引擎报的错不再有意义
        this.error = '';
        this.errorCode = '';
      }
      this.notify();
      if (this.remoteMode()) {
        const ep = this.endpoint();
        if (ep !== null) {
          this.connect(ep);
        }
      }
    }
    return e;
  }

  /** 页面进来、引擎代数变了时调：确认登记在当前引擎上（引擎重启过就清状态、按需重连）。 */
  syncEngine(): void {
    this.engineNow();
  }

  private resetState(): void {
    this.status = null;
    this.info = null;
    this.sessions = [];
    this.nextCursor = null;
    this.sessionsLoaded = false;
    this.looseElicitations = [];
    this.lastExtMethod = '';
    this.lastExtParams = '';
    this.timelines = new Map<string, RemoteTimeline>();
  }

  // —— 偏好（AppStorage + PersistentStorage，不含凭证） ——

  remoteMode(): boolean {
    return AppStorage.get<boolean>(REMOTE_MODE_KEY) === true;
  }

  setRemoteMode(on: boolean): void {
    AppStorage.setOrCreate<boolean>(REMOTE_MODE_KEY, on);
    this.notify();
  }

  /** 记过远程地址（连上过一次）。对话页的「本机 / 远程」切换条只在这之后出现。 */
  hasEndpoint(): boolean {
    return this.endpoint() !== null;
  }

  endpoint(): RemoteEndpoint | null {
    const url = AppStorage.get<string>(REMOTE_URL_KEY) ?? '';
    if (url.trim().length === 0) {
      return null;
    }
    return new RemoteEndpoint(
      url,
      AppStorage.get<string>(REMOTE_PIN_KEY) ?? '',
      AppStorage.get<string>(REMOTE_HEADER_KEY) ?? DEFAULT_AUTH_HEADER,
      AppStorage.get<string>(REMOTE_PREFIX_KEY) ?? DEFAULT_AUTH_PREFIX,
      AppStorage.get<string>(REMOTE_SOURCE_KEY) ?? AUTH_SOURCE_DEVICE
    );
  }

  setEndpoint(ep: RemoteEndpoint | null): void {
    if (ep === null) {
      AppStorage.setOrCreate<string>(REMOTE_URL_KEY, '');
      AppStorage.setOrCreate<string>(REMOTE_PIN_KEY, '');
      AppStorage.setOrCreate<string>(REMOTE_HEADER_KEY, DEFAULT_AUTH_HEADER);
      AppStorage.setOrCreate<string>(REMOTE_PREFIX_KEY, DEFAULT_AUTH_PREFIX);
      AppStorage.setOrCreate<string>(REMOTE_SOURCE_KEY, AUTH_SOURCE_DEVICE);
    } else {
      AppStorage.setOrCreate<string>(REMOTE_URL_KEY, ep.url);
      AppStorage.setOrCreate<string>(REMOTE_PIN_KEY, ep.pin);
      AppStorage.setOrCreate<string>(REMOTE_HEADER_KEY, ep.header);
      AppStorage.setOrCreate<string>(REMOTE_PREFIX_KEY, ep.prefix);
      AppStorage.setOrCreate<string>(REMOTE_SOURCE_KEY, ep.source);
    }
    this.notify();
  }

  /** 远程模式下当前打开的会话（切换、新建都会变）；回到对话页时接着开它。没有是 null。 */
  lastSessionId(): string | null {
    const id = AppStorage.get<string>(REMOTE_SESSION_KEY) ?? '';
    return id.length > 0 ? id : null;
  }

  setLastSessionId(id: string | null): void {
    AppStorage.setOrCreate<string>(REMOTE_SESSION_KEY, id !== null ? id : '');
    this.notify();
  }

  // —— 读状态 ——

  /** 一个会话的时间线；还没有时给一份空的（不记下）。 */
  timeline(sessionId: string): RemoteTimeline {
    const t = this.timelines.get(sessionId);
    return t !== undefined ? t : new RemoteTimeline();
  }

  private tlFor(sessionId: string): RemoteTimeline {
    const t = this.timelines.get(sessionId);
    if (t !== undefined) {
      return t;
    }
    const n = new RemoteTimeline();
    this.timelines.set(sessionId, n);
    return n;
  }

  connected(): boolean {
    return this.status !== null && this.status.state === RemoteLinkState.Connected;
  }

  /** 界面上「来自 <电脑名>」：电脑名取 agentTitle，没有就用 agentName（§1.18 H）。没握手过是 null。 */
  desktopName(): string | null {
    const i = this.info;
    if (i === null) {
      return null;
    }
    const t = i.agentTitle;
    if (t !== undefined && t.trim().length > 0) {
      return t;
    }
    return i.agentName;
  }

  /** 有动作在跑（连、列、载入、发……）。 */
  busy(): boolean {
    return this.busyCount > 0;
  }

  /** 等手上的动作做完（最多 maxMs 毫秒）。 */
  async waitIdle(maxMs: number): Promise<void> {
    const deadline = Date.now() + maxMs;
    while (this.busyCount > 0 && Date.now() < deadline) {
      await sleep(100);
    }
  }

  /** 等会话列表取到第一页（最多 maxMs 毫秒）。 */
  async waitSessions(maxMs: number): Promise<void> {
    const deadline = Date.now() + maxMs;
    while (!this.sessionsLoaded && Date.now() < deadline) {
      await sleep(100);
    }
  }

  dismissError(): void {
    this.error = '';
    this.errorCode = '';
    this.notify();
  }

  /**
   * 幂等的「保证连着」：已连上、正在连、在重连、已暂停（回前台引擎自己会连）时什么都不做；
   * 没记过地址也不做。远程对话页进来、模式开关切到远程时都调它，不会两次 remoteConnect 互相顶掉。
   */
  ensureConnected(): void {
    this.engineNow();
    const st = this.status !== null ? this.status.state : null;
    if (st === RemoteLinkState.Connected || st === RemoteLinkState.Connecting || st === RemoteLinkState.Reconnecting ||
      st === RemoteLinkState.Paused) {
      return;
    }
    const ep = this.endpoint();
    if (ep === null) {
      return;
    }
    this.connect(ep);
  }

  /** 取消配对时调（§1.18 H：linkUnpair 会清掉引擎里的远程地址和凭证）：App 这边也忘掉地址、当前会话，状态清空。 */
  forget(): void {
    try {
      // 引擎那边记在 config/link.json 的远程地址也忘掉（remoteForget：幂等、不抛错，连着的先断开）
      this.engineNow().remoteForget();
    } catch (e) {
      console.warn(`AgentSoul 忘掉远程地址出错：${(e as Error).message}`);
    }
    this.setEndpoint(null);
    this.setLastSessionId(null);
    this.setRemoteMode(false);
    this.resetState();
    this.notify();
  }

  // —— 动作（都返回 Promise<boolean>：true = 成功；失败的人话落到 error） ——

  /** 连上并握手。成功后引擎负责断线重连（§1.18 F）；地址等参数记进偏好（不含凭证）。同一时间只跑一次 remoteConnect。 */
  async connect(ep: RemoteEndpoint): Promise<boolean> {
    if (this.connecting) {
      return false;
    }
    this.connecting = true;
    const ok = await this.act(false, async (e: EngineApi): Promise<void> => {
      const info = await e.remoteConnect(ep.url.trim(), ep.pinOrNull(), ep.auth());
      this.connecting = false;
      this.setEndpoint(ep);
      this.info = info;
      this.status = e.remoteStatus();
    }, () => {
      this.connecting = false;
      this.refreshStatus();
    });
    return ok;
  }

  /** 断开并停掉自动重连。电脑上在跑的回合照常跑完。 */
  disconnect(): Promise<boolean> {
    return this.act(false, async (e: EngineApi): Promise<void> => {
      e.remoteDisconnect();
      this.status = e.remoteStatus();
    }, null);
  }

  /** 不联网，读一次当前连接状态（页面进来时用）。 */
  refreshStatus(): Promise<boolean> {
    return this.act(true, async (e: EngineApi): Promise<void> => {
      this.status = e.remoteStatus();
    }, null);
  }

  /** 存或清 ACP 专用凭证（auth.source = acp-token 时用）。明文只经过这一次调用。 */
  setToken(token: string | null): Promise<boolean> {
    return this.act(false, async (e: EngineApi): Promise<void> => {
      e.remoteSetToken(token !== null && token.trim().length > 0 ? token : null);
    }, null);
  }

  /** 电脑上的会话列表；more 为 true 时接着上一页的游标往下取。 */
  loadSessions(more: boolean): Promise<boolean> {
    return this.act(false, async (e: EngineApi): Promise<void> => {
      const cursor = more ? this.nextCursor : null;
      if (more && cursor === null) {
        return;
      }
      const page = await e.remoteSessions(cursor);
      if (more) {
        const merged: RemoteSessionItem[] = [];
        const seen = new Set<string>();
        this.sessions.concat(page.items).forEach((s: RemoteSessionItem) => {
          if (!seen.has(s.sessionId)) {
            seen.add(s.sessionId);
            merged.push(s);
          }
        });
        this.sessions = merged;
      } else {
        this.sessions = page.items.slice();
      }
      this.nextCursor = page.nextCursor !== undefined ? page.nextCursor : null;
      this.sessionsLoaded = true;
    }, null);
  }

  /** 开新会话，它成为「当前会话」。cwd 为 null 或空用电脑端给的默认目录。成功返回会话 id，失败返回 null。 */
  async newSession(cwd: string | null): Promise<string | null> {
    let opened: string | null = null;
    await this.act(false, async (e: EngineApi): Promise<void> => {
      const c = cwd !== null ? cwd.trim() : '';
      const info = await e.remoteNewSession(c.length > 0 ? c : null);
      this.setLastSessionId(info.sessionId);
      const cfg = e.remoteConfig(info.sessionId);
      this.sessions = [info].concat(this.sessions.filter((s: RemoteSessionItem) => s.sessionId !== info.sessionId));
      const t = this.tlFor(info.sessionId);
      t.loaded = true;
      t.config = cfg;
      t.configRev += 1;
      opened = info.sessionId;
    }, null);
    return opened;
  }

  /**
   * 载入一个会话的历史，它成为「当前会话」。对方声明了扩展、时间线里已经有带 seq 的项时增量补拉，
   * 否则整份重放（引擎先发 onReset）。
   */
  open(sessionId: string): Promise<boolean> {
    return this.act(false, async (e: EngineApi): Promise<void> => {
      this.setLastSessionId(sessionId);
      let maxSeq = -1;
      const i = this.info;
      if (i !== null && i.ext !== undefined) {
        for (const r of this.timeline(sessionId).items) {
          const s = r.entry.seq;
          if (s !== undefined && s > maxSeq) {
            maxSeq = s;
          }
        }
      }
      await e.remoteLoad(sessionId, maxSeq >= 0 ? maxSeq : null);
      const cfg = e.remoteConfig(sessionId);
      const t = this.tlFor(sessionId);
      t.loaded = true;
      if (cfg !== null) {
        t.config = cfg;
        t.configRev += 1;
      }
    }, null);
  }

  /**
   * 会话抽屉里选中（或刚新建）一个会话后调：一般就是 open（载入，成为「当前会话」）。两种情况不再载入，只把它记成当前会话：
   * - 刚新建的：newSession 已经把它设成当前会话、标了已载入，再 load 一次是白跑，对方不支持 load 时还会报错；
   * - 对方既不能载入也不能接回（§1.18 B）：本次连接里开过、内存里已有的会话，直接看内存里的。
   */
  openFromSheet(sessionId: string): void {
    const inMemory = this.timeline(sessionId).loaded;
    const i = this.info;
    const cannotLoad = i !== null && !i.loadSession && !i.resume;
    if (inMemory && (this.lastSessionId() === sessionId || cannotLoad)) {
      this.setLastSessionId(sessionId);
    } else {
      this.open(sessionId);
    }
  }

  /**
   * 发一轮（发出即返回，过程和结果走监听回调）。requestId 由调用方生成（newRequestId）；手动「重发」同一条时传回同一个。
   * 结果不明时绝不自动重发（§1.18 C）。
   */
  send(sessionId: string, text: string, requestId: string): Promise<boolean> {
    return this.act(false, async (e: EngineApi): Promise<void> => {
      const t = this.tlFor(sessionId);
      t.inflight = requestId;
      t.lastEnd = null;
      this.notify();
      try {
        await e.remotePrompt(sessionId, text, requestId);
      } catch (x) {
        // 没发出去：撤掉「在跑」标记；发出后结果不明（Network AfterSend）的，等 onRemoteTurnEnded(unconfirmed) 来定
        const unsure = x instanceof RemoteError && (x as RemoteError).kind === RemoteFailKind.NetworkAfterSend;
        if (!unsure) {
          const t2 = this.tlFor(sessionId);
          if (t2.inflight === requestId) {
            t2.inflight = '';
          }
        }
        throw x as Error;
      }
      this.setLastSessionId(sessionId);
    }, null);
  }

  /** 停下这个会话的回合；挂着的审批、提问由引擎一并按取消答掉。 */
  cancel(sessionId: string): Promise<boolean> {
    return this.act(false, async (e: EngineApi): Promise<void> => {
      await e.remoteCancel(sessionId);
    }, null);
  }

  /**
   * 答审批。手机只给「允许一次 / 拒绝」；对方没给「拒绝一次」（canReject = false）时，
   * 拒绝由引擎走「停下这一轮」（§1.18 E）。没送出去（已答、已撤回、已断线）时卡片照样收起。
   */
  answerPermission(sessionId: string, requestKey: string, allow: boolean): Promise<boolean> {
    return this.act(false, async (e: EngineApi): Promise<void> => {
      e.remoteAnswerPermission(requestKey, allow);
      const t = this.tlFor(sessionId);
      t.permissions = t.permissions.filter((p: RemotePermissionInfo) => p.requestKey !== requestKey);
    }, null);
  }

  /** 答提问。表单模式 Accept 时带 contentJson（引擎按 schema 校验，不合规什么都不发）。 */
  answerElicitation(sessionId: string | null, requestKey: string, action: ElicitReply,
    contentJson: string | null): Promise<boolean> {
    return this.act(false, async (e: EngineApi): Promise<void> => {
      e.remoteAnswerElicitation(requestKey, action, contentJson);
      this.dropElicitation(sessionId, requestKey);
    }, null);
  }

  /** 设一个配置项（模型、思考档位）。值只能从 choices 里选，引擎不发列表外的值。 */
  setConfig(sessionId: string, configId: string, value: string): Promise<boolean> {
    return this.act(false, async (e: EngineApi): Promise<void> => {
      const c = await e.remoteSetConfig(sessionId, configId, value);
      const t = this.tlFor(sessionId);
      t.config = c;
      t.configRev += 1;
    }, null);
  }

  // —— RemoteListener（引擎的远程事件，§1.18 F） ——

  onRemoteConnection(status: RemoteLinkStatus): void {
    this.status = status;
    this.notify();
  }

  onRemoteItem(sessionId: string, item: RemoteTimelineEntry, inserted: boolean): void {
    const t = this.tlFor(sessionId);
    const i = t.items.findIndex((r: RemoteRow) => r.entry.key === item.key);
    if (i < 0) {
      t.items.push(new RemoteRow(item, 0));
    } else {
      t.items[i] = new RemoteRow(item, t.items[i].rev + 1);
    }
    this.notify();
  }

  onRemoteReset(sessionId: string): void {
    const t = this.tlFor(sessionId);
    t.items = [];
    t.plan = [];
    t.planRev += 1;
    t.resets += 1;
    this.notify();
  }

  onRemotePlan(sessionId: string, entries: RemotePlanStep[]): void {
    const t = this.tlFor(sessionId);
    t.plan = entries;
    t.planRev += 1;
    this.notify();
  }

  onRemoteUsage(sessionId: string, usage: RemoteUsageInfo): void {
    this.tlFor(sessionId).usage = usage;
    this.notify();
  }

  onRemoteConfig(sessionId: string, config: RemoteConfigInfo): void {
    const t = this.tlFor(sessionId);
    t.config = config;
    t.configRev += 1;
    this.notify();
  }

  onRemotePermission(sessionId: string, request: RemotePermissionInfo): void {
    const t = this.tlFor(sessionId);
    t.permissions = t.permissions.filter((p: RemotePermissionInfo) => p.requestKey !== request.requestKey).concat([request]);
    this.notify();
  }

  onRemoteElicitation(sessionId: string | null, request: RemoteElicitationInfo): void {
    if (sessionId === null) {
      this.looseElicitations = this.looseElicitations
        .filter((x: RemoteElicitationInfo) => x.requestKey !== request.requestKey).concat([request]);
    } else {
      const t = this.tlFor(sessionId);
      t.elicitations = t.elicitations.filter((x: RemoteElicitationInfo) => x.requestKey !== request.requestKey)
        .concat([request]);
    }
    this.notify();
  }

  onRemoteWithdrawn(sessionId: string | null, requestKey: string): void {
    if (sessionId === null) {
      // 不知道挂在哪个会话：每个会话都找一遍
      this.looseElicitations = this.looseElicitations.filter((x: RemoteElicitationInfo) => x.requestKey !== requestKey);
      this.timelines.forEach((t: RemoteTimeline) => {
        withoutRequest(t, requestKey);
      });
    } else {
      withoutRequest(this.tlFor(sessionId), requestKey);
    }
    this.notify();
  }

  onRemoteTurnEnded(end: RemoteTurnEndInfo): void {
    const t = this.tlFor(end.sessionId);
    if (t.inflight === end.requestId) {
      t.inflight = '';
    }
    t.lastEnd = end;
    this.notify();
  }

  onRemoteExt(method: string, paramsJson: string): void {
    this.lastExtMethod = method;
    this.lastExtParams = paramsJson;
    this.notify();
  }

  // —— 内部 ——

  private dropElicitation(sessionId: string | null, requestKey: string): void {
    if (sessionId === null) {
      this.looseElicitations = this.looseElicitations.filter((x: RemoteElicitationInfo) => x.requestKey !== requestKey);
    } else {
      const t = this.tlFor(sessionId);
      t.elicitations = t.elicitations.filter((x: RemoteElicitationInfo) => x.requestKey !== requestKey);
    }
  }

  /** 调引擎；失败的人话落到 error（quiet 时不报），再调 onFail。返回 true = 成功。 */
  private async act(quiet: boolean, block: (e: EngineApi) => Promise<void>, onFail: (() => void) | null): Promise<boolean> {
    this.busyCount += 1;
    this.notify();
    let ok = true;
    try {
      await block(this.engineNow());
    } catch (x) {
      ok = false;
      const err = x as Error;
      if (!quiet) {
        this.errorCode = remoteErrorCode(err);
        this.error = remoteErrorText(err);
      } else {
        console.warn(`AgentSoul 远程灵魂：${err.message}`);
      }
      if (onFail !== null) {
        onFail();
      }
    } finally {
      this.busyCount -= 1;
      this.notify();
    }
    return ok;
  }
}

function withoutRequest(t: RemoteTimeline, requestKey: string): void {
  t.permissions = t.permissions.filter((p: RemotePermissionInfo) => p.requestKey !== requestKey);
  t.elicitations = t.elicitations.filter((x: RemoteElicitationInfo) => x.requestKey !== requestKey);
}

let storeInstance: RemoteSoulStore | null = null;

/** 远程灵魂的状态中心（单例）。 */
export function remoteStore(): RemoteSoulStore {
  const cur = storeInstance;
  if (cur !== null) {
    return cur;
  }
  const s = new RemoteSoulStore();
  storeInstance = s;
  return s;
}

/** App 生成的 requestId：字母、数字、`-`，36 个字符（§1.18 C 要求 1..=64）。 */
export function newRequestId(): string {
  return util.generateRandomUUID(false);
}

// —— 这个进程里发过的 requestId → 原文，「重发」用（状态中心不记原文）。只留最近 32 条 ——

const SENT_KEEP: number = 32;
const sentTexts: Map<string, string> = new Map<string, string>();
/** 记下的先后（最早的在前）。 */
let sentOrder: string[] = [];

export function rememberSentText(requestId: string, text: string): void {
  sentOrder = sentOrder.filter((k: string) => k !== requestId);
  sentOrder.push(requestId);
  sentTexts.set(requestId, text);
  while (sentOrder.length > SENT_KEEP) {
    const first = sentOrder.shift();
    if (first !== undefined) {
      sentTexts.delete(first);
    }
  }
}

export function sentText(requestId: string): string | null {
  const t = sentTexts.get(requestId);
  return t !== undefined ? t : null;
}

// —— 错误码 → 人话（§1.18 G） ——

/** 异常里的错误码（没有码的类型返回空串）。 */
export function remoteErrorCode(e: Error): string {
  if (e instanceof RemoteError) {
    const r = e as RemoteError;
    if (r.kind === RemoteFailKind.Invalid || r.kind === RemoteFailKind.Gate || r.kind === RemoteFailKind.NotConfigured ||
      r.kind === RemoteFailKind.Busy || r.kind === RemoteFailKind.ReadOnly) {
      return r.code;
    }
  }
  return '';
}

/** 远程灵魂的错误 → 人话（§1.18 G）。别处没有的码原样带上，便于排查。 */
export function remoteErrorText(e: Error): string {
  if (e instanceof RemoteError) {
    const r = e as RemoteError;
    switch (r.kind) {
      case RemoteFailKind.Invalid:
      case RemoteFailKind.Gate:
      case RemoteFailKind.NotConfigured:
      case RemoteFailKind.Busy:
        return remoteCodeText(r.code, r.detail);
      case RemoteFailKind.ReadOnly:
        return `数据整体只读，这一项存不了：${r.detail}`;
      case RemoteFailKind.NotFound:
        return `电脑上没有这个会话了（${r.what}）`;
      case RemoteFailKind.NetworkAfterSend:
        return '已经发出，但连接断了或超时，结果不明。重连后看结果，先别重发';
      case RemoteFailKind.NetworkBeforeSend:
        return `连不上电脑：${r.detail}`;
      case RemoteFailKind.Http:
        return `电脑那边拒绝了连接（HTTP ${r.status}）：${r.detail}`;
      case RemoteFailKind.Tls:
        return `证书对不上：${r.detail}。用了隧道的话，看看地址和证书指纹（pin）是不是填对了`;
      case RemoteFailKind.Cancelled:
        return '已取消';
      default:
        return r.message;
    }
  }
  if (e instanceof EngineError) {
    // 演示模式等：适配层已经给了人话
    return e.message;
  }
  return `出错了：${e.message}`;
}

function codeTextOf(code: string): string | null {
  switch (code) {
    case 'LINK_URL_INVALID':
      return '地址不对：要写成 ws://局域网IP:端口/api/acp/ws 或 wss://主机名/api/acp/ws，不能带用户名密码、问号参数';
    case 'LINK_ADDRESS_NOT_LAN':
      return 'ws:// 只能连局域网地址；跨网请用隧道的 wss:// 地址';
    case 'LINK_PIN_INVALID':
      return '证书指纹不对：要 base64 的 SHA-256（可带 sha256/ 前缀），ws:// 不用填';
    case 'REMOTE_AUTH_INVALID':
      return '鉴权设置不对';
    case 'REMOTE_TOKEN_MISSING':
      return '选了「专用凭证」，但还没存凭证';
    case 'LINK_KIND_MISMATCH':
      return '连接类型不对';
    case 'LINK_NOT_PAIRED':
      return '这台手机还没和电脑配对：先在「连接电脑」里配对';
    case 'LINK_UNPAIRED':
      return '电脑那边取消了这台手机，或者凭证解不开了：要重新配对';
    case 'LINK_FORBIDDEN':
      return '电脑拒绝了这台手机（403）：看看电脑上的远程灵魂设置有没有放行这台设备';
    case 'REMOTE_NOT_AVAILABLE':
      return '电脑上的 soul 没开远程灵魂（ACP）端点，或者版本太旧';
    case 'LINK_HOST_REJECTED':
      return '电脑拒绝了这个主机名（Host 不在允许列表里）';
    case 'LINK_TLS':
      return '证书对不上';
    case 'LINK_UNREACHABLE':
      return '连不上电脑：看看电脑开着没有、在不在同一个网络、地址对不对';
    case 'ACP_CLOSED':
      return '还没连上电脑，消息没有发出去（不会改由本机灵魂回答）';
    case 'ACP_RPC':
      return '电脑那边报错';
    case 'ACP_AUTH_REQUIRED':
      return '电脑上这个后端要先登录：请在电脑上登录后再试';
    case 'ACP_DECODE':
      return '电脑回的内容看不懂（协议对不上）';
    case 'ACP_VERSION':
      return '电脑上的 soul 协议版本对不上，两边要升级到同一代';
    case 'ACP_UNSUPPORTED':
      return '电脑那边不支持这个操作';
    case 'ACP_INVALID':
      return '这个值电脑那边不接受';
    case 'REMOTE_CWD_REQUIRED':
      return '电脑没给默认工作目录：先刷新一次会话列表，或者手动填一个目录';
    case 'REMOTE_BUSY':
      return '这个会话正在载入，稍等一下';
    case 'TURN_ACTIVE':
      return '这个会话上一轮还没结束';
    case 'REMOTE_FORM_INVALID':
      return '表单没填完整或格式不对';
    case 'REMOTE_NO_IMAGES':
      return '远程灵魂这一期只能发文字';
    case 'INVALID_INPUT':
      return '输入不合规';
    default:
      return null;
  }
}

/** 错误码 → 人话。回调里的错误码（RemoteLinkStatus.errorCode、RemoteTurnEndInfo.error.code）也用这一套。 */
export function remoteCodeText(code: string | null | undefined, detail: string | null | undefined): string {
  const d = detail !== null && detail !== undefined && detail.trim().length > 0 ? detail : null;
  const c = code !== null && code !== undefined && code.length > 0 ? code : null;
  const text = c !== null ? codeTextOf(c) : null;
  if (text === null) {
    const parts: string[] = [];
    if (c !== null) {
      parts.push(c);
    }
    if (d !== null) {
      parts.push(d);
    }
    return parts.length > 0 ? parts.join('：') : '出错了';
  }
  return d === null ? text : `${text}（${d}）`;
}
