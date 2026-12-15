// 「本机灵魂 / 远程灵魂」的显式切换（UI-CONTRACT §1.18 H，照安卓 ui/remote/SoulModeSwitch.kt），读写 AppStorage 的 remoteMode。
// - 切到远程：还没配过地址 → 去远程灵魂页（openConnect）；配过地址但没连上 → 用记下的地址连。
// - 切回本机：不断开远程连接（连不连由用户在远程灵魂页管）。
// - 电脑离线时这里只显示圆点状态，绝不自动切回本机。
import { RemoteLinkState, RemoteLinkStatus } from '../../engine/EngineApi';
import { Palette, paletteFor } from '../../common/Theme';
import { mixColor } from '../Widgets';
import { remoteStore, RemoteSoulStore } from './RemoteSoulStore';

@Component
export struct SoulModeSwitch {
  @StorageProp('isDark') isDark: boolean = false;
  @StorageProp('themeId') themeId: string = '';
  /** RemoteSoulStore 的 REMOTE_REV_KEY：状态每变一次加一。 */
  @StorageProp('remoteRev') rev: number = 0;
  /** RemoteSoulStore 的 REMOTE_MODE_KEY。 */
  @StorageProp('remoteMode') remoteOn: boolean = false;
  /** EngineHolder.ENGINE_GENERATION_KEY：引擎重启过，状态中心清状态、按需重连。 */
  @StorageProp('engineGeneration') @Watch('onGeneration') generation: number = 0;
  /** 去「设置 → 远程灵魂」。没给时切到远程只改模式，由远程对话页给「去设置」。 */
  openConnect: (() => void) | null = null;
  private store: RemoteSoulStore = remoteStore();

  get p(): Palette {
    return paletteFor(this.isDark, this.themeId);
  }

  aboutToAppear(): void {
    // 进来读一次连接状态（不联网）：圆点和「要不要连」都按它判断
    this.store.refreshStatus();
  }

  onGeneration(): void {
    this.store.syncEngine();
  }

  /** 读一次 rev 建立依赖：状态变了，用到它的地方会重新取。 */
  linkStatus(): RemoteLinkStatus | null {
    return this.rev >= 0 ? this.store.status : null;
  }

  dotColor(): string {
    const s = this.linkStatus();
    const st = s !== null ? s.state : null;
    if (st === RemoteLinkState.Connected) {
      return this.p.ok;
    }
    if (st === RemoteLinkState.Connecting || st === RemoteLinkState.Reconnecting) {
      return this.p.warn;
    }
    return s !== null && s.errorCode !== undefined ? this.p.err : this.p.textMuted;
  }

  remoteLabel(): string {
    const s = this.linkStatus();
    let name = this.store.desktopName();
    if (name === null && s !== null && s.agentName !== undefined) {
      name = s.agentName;
    }
    return name !== null ? `远程灵魂（${name}）` : '远程灵魂';
  }

  segmentBg(selected: boolean): string {
    return selected ? mixColor(this.p.surface2, this.p.accentPrimary, this.p.isLight ? 0.16 : 0.22) : '#00000000';
  }

  pickLocal(): void {
    if (this.remoteOn) {
      this.store.setRemoteMode(false);
    }
  }

  pickRemote(): void {
    this.store.setRemoteMode(true);
    const ep = this.store.endpoint();
    const s = this.linkStatus();
    const st = s !== null ? s.state : null;
    if (ep === null) {
      const go = this.openConnect;
      if (go !== null) {
        go();
      }
    } else if (st === null || st === RemoteLinkState.Disconnected) {
      // 连着、在连、在重连的不动；暂停的回到前台引擎自己会重连
      this.store.connect(ep);
    }
  }

  build() {
    Row() {
      Row() {
        Text('本机灵魂')
          .fontSize(13)
          .maxLines(1)
          .fontColor(!this.remoteOn ? this.p.textPrimary : this.p.textSecondary)
          .fontWeight(!this.remoteOn ? FontWeight.Bold : FontWeight.Normal)
      }
      .constraintSize({ minHeight: 36 })
      .padding({ left: 12, right: 12, top: 4, bottom: 4 })
      .borderRadius(18)
      .backgroundColor(this.segmentBg(!this.remoteOn))
      .onClick(() => {
        this.pickLocal();
      })
      .id('soul_mode_local')

      Row({ space: 6 }) {
        Column()
          .width(7)
          .height(7)
          .borderRadius(4)
          .backgroundColor(this.dotColor())
        Text(this.remoteLabel())
          .fontSize(13)
          .maxLines(1)
          .textOverflow({ overflow: TextOverflow.Ellipsis })
          .fontColor(this.remoteOn ? this.p.textPrimary : this.p.textSecondary)
          .fontWeight(this.remoteOn ? FontWeight.Bold : FontWeight.Normal)
          .flexShrink(1)
      }
      .flexShrink(1)
      .constraintSize({ minHeight: 36 })
      .padding({ left: 12, right: 12, top: 4, bottom: 4 })
      .borderRadius(18)
      .backgroundColor(this.segmentBg(this.remoteOn))
      .onClick(() => {
        this.pickRemote();
      })
      .id('soul_mode_remote')
    }
    .borderRadius(18)
    .backgroundColor(this.p.surface2)
    .border({ width: 1, color: this.p.hairline, radius: 18 })
    .clip(true)
    .id('soul_mode_switch')
  }
}
