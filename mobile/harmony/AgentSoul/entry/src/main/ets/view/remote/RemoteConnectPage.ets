// 设置 → 连接 → 远程灵魂（UI-CONTRACT §1.18 A，照安卓 ui/remote/RemoteConnectScreen.kt）：
// 填电脑上 soul 的 ACP 地址，连上、断开，看连接状态和对方能力。
// - 保护等级徽章常驻（局域网明文 / 公共证书 / 已钉证书）；
// - 凭证默认用「连接电脑」配对换来的设备凭证；报了没配对时写明要先配对（鸿蒙这一版还没有「连接电脑」页，不给入口）；
// - 从对话页过来的（切换开关、远程对话页的「去设置」），连上就回对话页；从设置进来的留在这页看状态和能力。
// 这页只管连接本身；对话页用不用远程灵魂，由对话页顶上的 SoulModeSwitch 显式切换。
import promptAction from '@ohos.promptAction';
import { RemoteHello, RemoteLinkState, RemoteLinkStatus, RemoteProtectionKind } from '../../engine/EngineApi';
import { Palette, paletteFor } from '../../common/Theme';
import { MemBadge, MemChip } from '../ledger/MemWidgets';
import { RemoteSyncInterval } from '../ffi20/Ffi20Views';
import {
  AUTH_SOURCE_ACP,
  AUTH_SOURCE_DEVICE,
  AUTH_SOURCE_NONE,
  DEFAULT_AUTH_HEADER,
  DEFAULT_AUTH_PREFIX,
  RemoteEndpoint,
  remoteCodeText,
  remoteStore,
  RemoteSoulStore
} from './RemoteSoulStore';

/** 设置页的路由名：从设置进来。 */
export const REMOTE_CONNECT_ROUTE: string = 'remote';
/** 设置页的路由名：从对话页过来（连上就回对话页）。 */
export const REMOTE_CONNECT_FROM_CHAT_ROUTE: string = 'remote_from_chat';
/** AppStorage（number）：从对话页过来、连上以后写一次（时间戳），MainTabs 据此切回「对话」页签。 */
export const REMOTE_BACK_TO_CHAT_KEY: string = 'remoteBackToChat';

@Extend(Button)
function connectButton(bg: string, fg: string) {
  .backgroundColor(bg)
  .fontColor(fg)
  .fontSize(14)
  .height(36)
}

/** 按填的地址推保护等级（还没连过、或者正在改地址时用）。 */
export function guessProtection(urlText: string, pin: string): RemoteProtectionKind | null {
  const u = urlText.trim().toLowerCase();
  if (u.startsWith('ws://')) {
    return RemoteProtectionKind.Plaintext;
  }
  if (u.startsWith('wss://')) {
    return pin.trim().length > 0 ? RemoteProtectionKind.Pinned : RemoteProtectionKind.PublicCa;
  }
  return null;
}

function urlHint(urlText: string, pin: string): string {
  const g = guessProtection(urlText, pin);
  if (g === RemoteProtectionKind.Plaintext) {
    return '局域网明文（ws://）：只收局域网 IP，只在自己信得过的网络里用' +
      (pin.trim().length > 0 ? '；ws:// 不用证书指纹，到「高级」里清掉' : '');
  }
  if (g === RemoteProtectionKind.PublicCa) {
    return '加密（wss://），按公共证书校验；自签证书要到「高级」里填证书指纹';
  }
  if (g === RemoteProtectionKind.Pinned) {
    return '加密（wss://），只认「高级」里填的证书指纹';
  }
  return '局域网写 ws://局域网IP:端口/api/acp/ws；隧道写 wss://主机名/api/acp/ws';
}

/** 只做格式上的粗查（局域网 IP、pin 这些由引擎校验，报错再翻成人话）。空串表示没问题。 */
function urlProblem(urlText: string): string {
  const u = urlText.trim();
  if (u.length === 0) {
    return '';
  }
  const lower = u.toLowerCase();
  if (lower.startsWith('http://') || lower.startsWith('https://')) {
    return '这一期只支持 ws:// 和 wss://，不支持 http(s)://';
  }
  if (!lower.startsWith('ws://') && !lower.startsWith('wss://')) {
    return '要以 ws:// 或 wss:// 开头';
  }
  if (u.includes('?') || u.includes('#')) {
    return '地址里不能带问号参数或 # 片段';
  }
  const afterScheme = u.substring(u.indexOf('://') + 3);
  const slash = afterScheme.indexOf('/');
  const authority = slash >= 0 ? afterScheme.substring(0, slash) : afterScheme;
  if (authority.includes('@')) {
    return '地址里不能带用户名密码：凭证走鉴权头，不进地址';
  }
  return '';
}

/** 保护等级的文字（没有地址时写「还没有地址」）。 */
export function protectionLabel(p: RemoteProtectionKind | null, none: string): string {
  if (p === RemoteProtectionKind.Plaintext) {
    return '局域网明文';
  }
  if (p === RemoteProtectionKind.PublicCa) {
    return '公共证书';
  }
  if (p === RemoteProtectionKind.Pinned) {
    return '已钉证书';
  }
  return none;
}

@Component
export struct RemoteConnectPage {
  @StorageProp('isDark') isDark: boolean = false;
  @StorageProp('themeId') themeId: string = '';
  /** RemoteSoulStore 的 REMOTE_REV_KEY。 */
  @StorageProp('remoteRev') @Watch('onRev') rev: number = 0;
  /** RemoteSoulStore 的 REMOTE_MODE_KEY。 */
  @StorageProp('remoteMode') remoteOn: boolean = false;
  /** EngineHolder.ENGINE_GENERATION_KEY。 */
  @StorageProp('engineGeneration') @Watch('onGeneration') generation: number = 0;
  @State urlText: string = '';
  @State pinText: string = '';
  @State headerText: string = DEFAULT_AUTH_HEADER;
  @State prefixText: string = DEFAULT_AUTH_PREFIX;
  @State sourceText: string = AUTH_SOURCE_DEVICE;
  @State advancedOpen: boolean = false;
  /** 专用凭证的明文：不落盘，存完立刻清空，不回显。 */
  @State tokenText: string = '';
  @State connectingNow: boolean = false;
  /** Reconnecting 时还有几秒重试；-1 = 不在重连。 */
  @State retryLeft: number = -1;
  /** 从对话页过来的：连上就退回去、切回对话页。 */
  fromChat: boolean = false;
  private store: RemoteSoulStore = remoteStore();
  /** 所在的导航栈（NavDestination.onReady 时拿到）。 */
  private navStack: NavPathStack | null = null;
  private lastStatus: RemoteLinkStatus | null = null;
  private retryDeadline: number = 0;
  private timer: number = -1;

  get p(): Palette {
    return paletteFor(this.isDark, this.themeId);
  }

  aboutToAppear(): void {
    this.store.syncEngine();
    this.store.refreshStatus();
    // 表单初值：上次连上时记下的参数（不含凭证）
    const saved = this.store.endpoint();
    if (saved !== null) {
      this.urlText = saved.url;
      this.pinText = saved.pin;
      this.headerText = saved.header;
      this.prefixText = saved.prefix;
      // 「不带凭证」只给 debug 构建；鸿蒙这一版不区分构建，读到它就退回配对凭证
      this.sourceText = saved.source !== AUTH_SOURCE_NONE ? saved.source : AUTH_SOURCE_DEVICE;
      this.advancedOpen = saved.pin.trim().length > 0 || saved.header !== DEFAULT_AUTH_HEADER ||
        saved.prefix !== DEFAULT_AUTH_PREFIX || saved.source !== AUTH_SOURCE_DEVICE;
    }
    this.onRev();
    this.timer = setInterval(() => {
      this.tick();
    }, 250);
  }

  aboutToDisappear(): void {
    if (this.timer >= 0) {
      clearInterval(this.timer);
      this.timer = -1;
    }
  }

  onGeneration(): void {
    this.store.syncEngine();
  }

  /** 状态变了：引擎记得上次连上的地址（config/link.json）、App 这边没记时拿来填；重连倒计时按新状态重算。 */
  onRev(): void {
    const s = this.store.status;
    if (s !== this.lastStatus) {
      this.lastStatus = s;
      if (s !== null && s.state === RemoteLinkState.Reconnecting && s.retryInMs !== undefined) {
        this.retryDeadline = Date.now() + s.retryInMs;
        this.tick();
      } else {
        this.retryDeadline = 0;
        this.retryLeft = -1;
      }
      if (this.urlText.trim().length === 0 && s !== null && s.url !== undefined) {
        this.urlText = s.url;
      }
    }
  }

  /** Reconnecting 时「还有几秒重试」：retryInMs 是引擎推状态那一刻的值，这里按时钟往下数。 */
  tick(): void {
    if (this.retryDeadline <= 0) {
      return;
    }
    const rest = Math.max(0, this.retryDeadline - Date.now());
    const sec = Math.ceil(rest / 1000);
    if (sec !== this.retryLeft) {
      this.retryLeft = sec;
    }
  }

  // —— 读状态（先读 rev 建立依赖） ——

  linkStatus(): RemoteLinkStatus | null {
    return this.rev >= 0 ? this.store.status : null;
  }

  hello(): RemoteHello | null {
    return this.rev >= 0 ? this.store.info : null;
  }

  /** 握手结果（0 或 1 项）。 */
  hellos(): RemoteHello[] {
    const i = this.hello();
    return i !== null ? [i] : [];
  }

  helloKey(i: RemoteHello): string {
    const ext = i.ext !== undefined ? `${i.ext.version}` : '-';
    return `${i.agentName}|${i.agentTitle ?? ''}|${i.agentVersion}|${i.protocolVersion}|${i.loadSession}|${i.listSessions}|` +
      `${i.resume}|${ext}|${this.isConnected()}`;
  }

  linkState(): RemoteLinkState | null {
    const s = this.linkStatus();
    return s !== null ? s.state : null;
  }

  isConnected(): boolean {
    return this.linkState() === RemoteLinkState.Connected;
  }

  statusCode(): string {
    const s = this.linkStatus();
    return s !== null && s.errorCode !== undefined ? s.errorCode : '';
  }

  storeError(): string {
    return this.rev >= 0 ? this.store.error : '';
  }

  protection(): RemoteProtectionKind | null {
    const s = this.linkStatus();
    if (s !== null && s.protection !== undefined) {
      return s.protection;
    }
    return guessProtection(this.urlText, this.pinText);
  }

  stateColor(): string {
    const st = this.linkState();
    if (st === RemoteLinkState.Connected) {
      return this.p.ok;
    }
    if (st === RemoteLinkState.Connecting || st === RemoteLinkState.Reconnecting) {
      return this.p.warn;
    }
    if (st === RemoteLinkState.Paused) {
      return this.p.textMuted;
    }
    return this.statusCode().length > 0 ? this.p.err : this.p.textMuted;
  }

  stateText(): string {
    const st = this.linkState();
    if (st === RemoteLinkState.Connecting) {
      return '连接中…';
    }
    if (st === RemoteLinkState.Connected) {
      return '已连上';
    }
    if (st === RemoteLinkState.Reconnecting) {
      if (this.retryLeft < 0) {
        return '断线了，正在重连…';
      }
      return this.retryLeft > 0 ? `断线了，${this.retryLeft} 秒后重试` : '断线了，正在重试…';
    }
    if (st === RemoteLinkState.Paused) {
      return '已暂停：切到后台时断开了，回到前台会自动重连';
    }
    return '未连接';
  }

  connectedToText(): string {
    const s = this.linkStatus();
    let name = this.store.desktopName();
    if (name === null && s !== null && s.agentName !== undefined) {
      name = s.agentName;
    }
    if (name === null) {
      return '';
    }
    const i = this.hello();
    let ver: string | null = i !== null ? i.agentVersion : null;
    if (ver === null && s !== null && s.agentVersion !== undefined) {
      ver = s.agentVersion;
    }
    return `已连到「${name}」` + (ver !== null ? ` · 版本 ${ver}` : '');
  }

  statusUrl(): string {
    const s = this.linkStatus();
    return s !== null && s.url !== undefined ? s.url : '';
  }

  lastOk(): string {
    const s = this.linkStatus();
    return s !== null && s.lastOkAt !== undefined ? s.lastOkAt : '';
  }

  statusErrorText(): string {
    const s = this.linkStatus();
    if (s === null || s.errorCode === undefined) {
      return '';
    }
    return remoteCodeText(s.errorCode, s.errorDetail);
  }

  pairingFailed(): boolean {
    const code = this.statusCode();
    if (code === 'LINK_NOT_PAIRED' || code === 'LINK_UNPAIRED') {
      return true;
    }
    const ec = this.rev >= 0 ? this.store.errorCode : '';
    return ec === 'LINK_NOT_PAIRED' || ec === 'LINK_UNPAIRED';
  }

  canDisconnect(): boolean {
    // 连着、在连、在重连、暂停都能断开（断开也停掉自动重连）
    const st = this.linkState();
    return st !== null && st !== RemoteLinkState.Disconnected;
  }

  sourceNote(): string {
    if (this.sourceText === AUTH_SOURCE_ACP) {
      return '专用凭证：电脑端 ACP 适配器单独给的凭证，存在这台手机的 Keystore 里。';
    }
    if (this.sourceText === AUTH_SOURCE_NONE) {
      return '不带凭证：只在调试版里有，连本机测试用的 agent。';
    }
    return '配对凭证（默认）：「连接电脑」配对时换来的设备凭证，和局域网手机通道同一份。';
  }

  async doConnect(): Promise<void> {
    this.store.dismissError();
    this.connectingNow = true;
    const ep = new RemoteEndpoint(
      this.urlText.trim(),
      this.pinText.trim(),
      this.headerText.trim().length > 0 ? this.headerText.trim() : DEFAULT_AUTH_HEADER,
      // 前缀不去空格：「Bearer 」末尾的空格是有意的
      this.prefixText,
      this.sourceText
    );
    const ok = await this.store.connect(ep);
    this.connectingNow = false;
    if (ok) {
      if (this.fromChat) {
        const st = this.navStack;
        if (st !== null) {
          st.pop();
        }
        AppStorage.setOrCreate<number>(REMOTE_BACK_TO_CHAT_KEY, Date.now());
      }
    } else {
      this.store.refreshStatus();
    }
  }

  async saveToken(): Promise<void> {
    const t = this.tokenText.trim();
    this.tokenText = '';
    const ok = await this.store.setToken(t);
    if (ok) {
      promptAction.showToast({ message: '专用凭证已存（不回显）' });
    }
  }

  async clearToken(): Promise<void> {
    const ok = await this.store.setToken(null);
    if (ok) {
      promptAction.showToast({ message: '专用凭证已清掉' });
    }
  }

  @Builder
  cardTitle(text: string) {
    Text(text)
      .fontSize(15)
      .fontWeight(FontWeight.Bold)
      .fontColor(this.p.textPrimary)
  }

  @Builder
  fieldNote(text: string) {
    Text(text)
      .fontSize(11)
      .fontColor(this.p.textMuted)
  }

  @Builder
  capabilityRow(on: boolean, yes: string, no: string, tag: string) {
    Row({ space: 6 }) {
      Column()
        .width(7)
        .height(7)
        .borderRadius(4)
        .backgroundColor(on ? this.p.ok : this.p.textMuted)
      Text(on ? yes : no)
        .fontSize(13)
        .fontColor(on ? this.p.textPrimary : this.p.textMuted)
    }
    .id(tag)
  }

  /** 握手结果：电脑名、版本、对方声明的能力，以及缺能力时的降级说明（§1.18 A、H）。断开后保留上一次的。 */
  @Builder
  infoCard(i: RemoteHello) {
    Column({ space: 6 }) {
      this.cardTitle(this.isConnected() ? '对方' : '对方（上次连上时）')
      Text(this.store.desktopName() ?? i.agentName)
        .fontSize(15)
        .fontWeight(FontWeight.Bold)
        .fontColor(this.p.textPrimary)
        .id('remote_desktop_name')
      Text(`版本 ${i.agentVersion} · ACP 协议 v${i.protocolVersion}` +
        ((this.store.desktopName() ?? i.agentName) !== i.agentName ? ` · ${i.agentName}` : ''))
        .fontSize(13)
        .fontColor(this.p.textSecondary)
      this.capabilityRow(i.loadSession, '能载入历史', '不能载入历史', 'remote_cap_load')
      this.capabilityRow(i.listSessions, '能列出电脑上的会话', '不能列出会话', 'remote_cap_list')
      this.capabilityRow(i.resume, '能接回会话', '不能接回会话', 'remote_cap_resume')
      this.capabilityRow(i.ext !== undefined, i.ext !== undefined ? `有 soul 扩展（第 ${i.ext.version} 版）` : '',
        '没有 soul 扩展', 'remote_cap_ext')
      if (i.ext === undefined || !i.loadSession || !i.listSessions) {
        Column({ space: 4 }) {
          if (i.ext === undefined) {
            Text('对方不是新版 soul（第三方 agent 或旧版电脑端）：不显示扩展功能；断线后要整份重新载入；手动重发前会先提示可能重复发送。')
              .fontSize(13)
              .fontColor(this.p.warn)
          }
          if (!i.loadSession && i.resume) {
            Text('对方只能接回会话、不回放历史：断线期间的内容要到电脑上看。')
              .fontSize(13)
              .fontColor(this.p.warn)
          }
          if (!i.loadSession && !i.resume) {
            Text('对方既不能载入历史也不能接回：只能看这次连接里新开的会话。')
              .fontSize(13)
              .fontColor(this.p.warn)
          }
          if (!i.listSessions) {
            Text('对方不能列出会话：会话列表里看不到电脑上已有的会话，但可以新建。')
              .fontSize(13)
              .fontColor(this.p.warn)
          }
        }
        .alignItems(HorizontalAlign.Start)
        .id('remote_degrade')
      }
    }
    .alignItems(HorizontalAlign.Start)
    .width('100%')
    .padding(12)
    .backgroundColor(this.p.surface1)
    .borderRadius(this.p.cardRadius)
    .border({ width: { left: 3 }, color: this.isConnected() ? this.p.ok : this.p.textMuted, radius: this.p.cardRadius })
    .id('remote_info')
  }

  /** 「高级」：证书指纹、鉴权头名、前缀、凭证来源（§1.18 A 的 pin 和 RemoteAuth）。 */
  @Builder
  advancedFields() {
    Column({ space: 6 }) {
      Text('证书指纹 pin（可不填）')
        .fontSize(13)
        .fontColor(this.p.textSecondary)
      TextInput({ text: this.pinText, placeholder: 'sha256/…' })
        .onChange((v: string) => {
          this.pinText = v.trim();
        })
        .id('remote_pin')
      this.fieldNote('自签证书必须填：服务器证书公钥（SPKI）的 SHA-256，base64，可带 sha256/ 前缀；填了就只认这个公钥。Cloudflare Tunnel、Tailscale 这类隧道用公共证书、还会定期换，不用填。ws:// 不填。')
      Text('鉴权头名')
        .fontSize(13)
        .fontColor(this.p.textSecondary)
        .margin({ top: 4 })
      TextInput({ text: this.headerText, placeholder: DEFAULT_AUTH_HEADER })
        .onChange((v: string) => {
          this.headerText = v.trim();
        })
        .id('remote_auth_header')
      this.fieldNote(`凭证放在连接请求的这个头里。不能是 Host、Origin、Connection、Upgrade、Content-Length，也不能以 Sec-WebSocket- 开头；空着用 ${DEFAULT_AUTH_HEADER}。`)
      Text('前缀（可不填）')
        .fontSize(13)
        .fontColor(this.p.textSecondary)
        .margin({ top: 4 })
      TextInput({ text: this.prefixText, placeholder: '比如 Bearer 加一个空格' })
        .onChange((v: string) => {
          this.prefixText = v;
        })
        .id('remote_auth_prefix')
      this.fieldNote('放在凭证前面，最多 32 个字符，只能是英文字母、数字、符号和空格。')
      Text('凭证从哪来')
        .fontSize(13)
        .fontWeight(FontWeight.Medium)
        .fontColor(this.p.textPrimary)
        .margin({ top: 4 })
      Flex({ wrap: FlexWrap.Wrap }) {
        MemChip({
          label: '配对凭证',
          selected: this.sourceText === AUTH_SOURCE_DEVICE,
          chipId: 'remote_source_device',
          onTap: () => {
            this.sourceText = AUTH_SOURCE_DEVICE;
          }
        })
        MemChip({
          label: '专用凭证',
          selected: this.sourceText === AUTH_SOURCE_ACP,
          chipId: 'remote_source_acp',
          onTap: () => {
            this.sourceText = AUTH_SOURCE_ACP;
          }
        })
      }
      Text(this.sourceNote())
        .fontSize(13)
        .fontColor(this.p.textSecondary)
      if (this.sourceText === AUTH_SOURCE_ACP) {
        Text('专用凭证')
          .fontSize(13)
          .fontColor(this.p.textSecondary)
          .margin({ top: 4 })
        TextInput({ text: this.tokenText, placeholder: '粘贴电脑端给的凭证' })
          .type(InputType.Password)
          .onChange((v: string) => {
            this.tokenText = v;
          })
          .id('remote_token')
        this.fieldNote('明文只经过这一次，存进 Keystore 加密；存过的不回显，重新存会覆盖。')
        Row({ space: 8 }) {
          Button('存凭证')
            .connectButton(this.p.accentPrimary, this.p.onAccent)
            .enabled(this.tokenText.trim().length > 0)
            .opacity(this.tokenText.trim().length > 0 ? 1 : 0.45)
            .onClick(() => {
              this.saveToken();
            })
            .id('remote_token_save')
          Button('清掉已存的')
            .connectButton(this.p.surface2, this.p.textPrimary)
            .onClick(() => {
              this.clearToken();
            })
            .id('remote_token_clear')
        }
      }
      // 定时同步间隔（FFI 20 §1.20 E）：view/ffi20/Ffi20Views.ets
      RemoteSyncInterval()
    }
    .alignItems(HorizontalAlign.Start)
    .width('100%')
    .id('remote_advanced_fields')
  }

  /** 远程灵魂要用「连接电脑」配对换来的凭证：连接报了没配对时写明。鸿蒙这一版还没有「连接电脑」页，不给「去配对」按钮。 */
  @Builder
  pairingEntry() {
    Column({ space: 4 }) {
      Text('要先到「连接电脑」和电脑配对：远程灵魂用配对换来的凭证，自己不再配对。')
        .fontSize(13)
        .fontColor(this.p.warn)
    }
    .alignItems(HorizontalAlign.Start)
    .id('remote_pairing')
  }

  build() {
    NavDestination() {
      Scroll() {
        Column({ space: 12 }) {
          // —— 状态 ——
          Column({ space: 6 }) {
            Row({ space: 8 }) {
              Text('状态')
                .fontSize(15)
                .fontWeight(FontWeight.Bold)
                .fontColor(this.p.textPrimary)
                .layoutWeight(1)
              MemBadge({
                text: protectionLabel(this.protection(), '还没有地址'),
                badgeColor: this.protection() === RemoteProtectionKind.Plaintext ? this.p.warn :
                  (this.protection() === null ? this.p.textMuted : this.p.ok),
                badgeId: 'remote_protection'
              })
            }
            .width('100%')
            Text('状态：' + this.stateText())
              .fontSize(15)
              .fontColor(this.stateColor())
              .id('remote_status')
            if (this.protection() === RemoteProtectionKind.Plaintext) {
              Text('局域网明文传输，只在自己信得过的网络里用。')
                .fontSize(13)
                .fontColor(this.p.warn)
                .id('remote_plaintext')
            }
            if (this.isConnected() && this.connectedToText().length > 0) {
              Text(this.connectedToText())
                .fontSize(15)
                .fontColor(this.p.textPrimary)
                .id('remote_connected_to')
            }
            if (this.statusUrl().length > 0) {
              Text(`地址：${this.statusUrl()}`)
                .fontSize(13)
                .fontColor(this.p.textSecondary)
            }
            if (this.lastOk().length > 0) {
              Text(`最近一次连上：${this.lastOk()}`)
                .fontSize(13)
                .fontColor(this.p.textSecondary)
            }
            if (this.statusErrorText().length > 0) {
              Text(this.statusErrorText())
                .fontSize(13)
                .fontColor(this.p.err)
                .id('remote_status_error')
            }
            if (this.pairingFailed()) {
              this.pairingEntry()
            }
            Text(this.remoteOn ? '对话页现在用的是远程灵魂；到对话页顶上点「本机灵魂」切回，切回不会断开这条连接。' :
              '对话页现在用的是本机灵魂：到对话页顶上点「远程灵魂」才会用这条连接。')
              .fontSize(13)
              .fontColor(this.p.textSecondary)
          }
          .alignItems(HorizontalAlign.Start)
          .width('100%')
          .padding(12)
          .backgroundColor(this.p.surface1)
          .borderRadius(this.p.cardRadius)
          .border({ width: { left: 3 }, color: this.stateColor(), radius: this.p.cardRadius })

          // —— 地址和鉴权 ——
          Column({ space: 6 }) {
            this.cardTitle('电脑上的 soul')
            Text('地址')
              .fontSize(13)
              .fontColor(urlProblem(this.urlText).length > 0 ? this.p.err : this.p.textSecondary)
            TextInput({ text: this.urlText, placeholder: 'ws://局域网IP:端口/api/acp/ws' })
              .type(InputType.Normal)
              .onChange((v: string) => {
                this.urlText = v.trim();
              })
              .id('remote_url')
            Text(urlProblem(this.urlText).length > 0 ? urlProblem(this.urlText) : urlHint(this.urlText, this.pinText))
              .fontSize(11)
              .fontColor(urlProblem(this.urlText).length > 0 ? this.p.err : this.p.textMuted)
            Row({ space: 6 }) {
              Text('高级：证书指纹、鉴权')
                .fontSize(15)
                .fontWeight(FontWeight.Medium)
                .fontColor(this.p.textPrimary)
                .layoutWeight(1)
              Text(this.advancedOpen ? '▾' : '▸')
                .fontSize(15)
                .fontColor(this.p.textMuted)
            }
            .width('100%')
            .constraintSize({ minHeight: 44 })
            .onClick(() => {
              this.advancedOpen = !this.advancedOpen;
            })
            .id('remote_advanced')
            if (this.advancedOpen) {
              this.advancedFields()
            }
            Row({ space: 8 }) {
              Button(this.connectingNow ? '连接中…' : (this.isConnected() ? '重新连接' : '连接'))
                .connectButton(this.p.accentPrimary, this.p.onAccent)
                .enabled(!this.connectingNow && this.urlText.trim().length > 0 && urlProblem(this.urlText).length === 0)
                .opacity(!this.connectingNow && this.urlText.trim().length > 0 && urlProblem(this.urlText).length === 0 ? 1 : 0.45)
                .onClick(() => {
                  this.doConnect();
                })
                .id('remote_connect')
              Button('断开')
                .connectButton(this.p.surface2, this.p.textPrimary)
                .enabled(this.canDisconnect())
                .opacity(this.canDisconnect() ? 1 : 0.45)
                .onClick(() => {
                  this.store.disconnect();
                })
                .id('remote_disconnect')
            }
            .margin({ top: 4 })
            if (this.storeError().length > 0) {
              Row({ space: 8 }) {
                Text(this.storeError())
                  .fontSize(13)
                  .fontColor(this.p.err)
                  .layoutWeight(1)
                  .id('remote_error')
                Button('知道了')
                  .connectButton(this.p.surface2, this.p.textPrimary)
                  .onClick(() => {
                    this.store.dismissError();
                  })
              }
              .width('100%')
            }
          }
          .alignItems(HorizontalAlign.Start)
          .width('100%')
          .padding(12)
          .backgroundColor(this.p.surface1)
          .borderRadius(this.p.cardRadius)

          // —— 对方是谁、能做什么（握手结果，断开后保留上一次的）——
          // @Builder 的参数按值传：握手结果或连没连上变了，卡片整个重建
          ForEach(this.hellos(), (i: RemoteHello) => {
            this.infoCard(i)
          }, (i: RemoteHello) => this.helloKey(i))

          Column({ space: 6 }) {
            this.cardTitle('远程灵魂是什么')
            Text('手机只当界面，经 ACP 连电脑上的 soul：灵魂、模型、费用、工具都在电脑那边，手机的供应商设置不参与。')
              .fontSize(13)
              .fontColor(this.p.textSecondary)
            Text('和本机灵魂分开：在对话页顶上显式切换。电脑离线时只显示断开和重连，不会改由本机灵魂回答。')
              .fontSize(13)
              .fontColor(this.p.textSecondary)
            Text('凭证默认用「连接电脑」配对换来的设备凭证，不用另外配对；凭证只放在连接请求的头里，绝不进地址。')
              .fontSize(13)
              .fontColor(this.p.textSecondary)
            Text('切到后台超过 30 秒会断开，回到前台自动重连；电脑上在跑的回合不受影响。')
              .fontSize(13)
              .fontColor(this.p.textSecondary)
          }
          .alignItems(HorizontalAlign.Start)
          .width('100%')
          .padding(12)
          .backgroundColor(this.p.surface1)
          .borderRadius(this.p.cardRadius)
        }
        .alignItems(HorizontalAlign.Start)
        .padding(16)
        .width('100%')
      }
      .width('100%')
      .height('100%')
      .align(Alignment.Top)
      .backgroundColor(this.p.surface0)
      .id('remote_connect_page')
    }
    .title('远程灵魂')
    .onReady((ctx: NavDestinationContext) => {
      this.navStack = ctx.pathStack;
    })
  }
}
