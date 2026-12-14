// 花费胶囊（E33，契约 §1.17 D），照安卓 ui/usage/SpendCapsule.kt：「今天 ¥x · 本月 ¥y」。
// 没有价目或混了币种时写 token 数（连 token 都没有就写请求数）。字多时自己省略（单行、限宽）。
// 进页面读一次 spendSummary()，之后每个回合结束（EngineBus.onTurnEnded）、引擎重启（engineGeneration 变了）再读一次。
// 读不到就一直显示上一次的数，不报错：它只是个摘要。
//
// 用法（设置首页「用量与花费」那一行）：SpendCapsule({ maxWidth: 200 })。
// 不传 onTap 时胶囊自己不接点击，点它等于点它所在的那一行；传了 onTap 就由胶囊自己处理点击。
import { SpendSummaryInfo, UsageTotalsInfo } from '../../engine/EngineApi';
import { onTurnEnded } from '../../engine/EngineBus';
import { getEngine } from '../../engine/EngineHolder';
import { Palette, paletteFor } from '../../common/Theme';
import { mixColor } from '../Widgets';
import { fmtMoney, fmtTokens, totalTokens } from './UsageFormat';

/** 胶囊上的一段：有币种和花费写钱，否则写 token 数，连 token 都没有写请求数。 */
function spendPart(t: UsageTotalsInfo, currency: string | undefined): string {
  if (currency !== undefined && t.cost !== undefined) {
    return fmtMoney(t.cost, currency);
  }
  const tokens = totalTokens(t);
  if (tokens > 0 || t.requests === 0) {
    return `${fmtTokens(tokens)} token`;
  }
  return `${t.requests} 次请求`;
}

/** 胶囊上的一句话。 */
export function spendText(s: SpendSummaryInfo): string {
  return `今天 ${spendPart(s.today, s.currency)} · 本月 ${spendPart(s.month, s.currency)}`;
}

@Component
export struct SpendCapsule {
  @StorageProp('isDark') isDark: boolean = false;
  @StorageProp('themeId') themeId: string = '';
  /** 引擎代数（EngineHolder.ENGINE_GENERATION_KEY）：变了重读（用量跟着数据根走）。 */
  @StorageProp('engineGeneration') @Watch('onEngineGeneration') engineGen: number = 0;
  /** 最宽多少 vp；字多时省略。 */
  @Prop maxWidth: number = 200;
  @State text: string = '用量读取中…';
  /** 点胶囊；不给（undefined）时胶囊不接点击，交给外面那一行。 */
  onTap: (() => void) | undefined = undefined;
  private unsubscribe: (() => void) | null = null;
  /** 每读一次加一：晚回来的旧结果不盖掉新的。 */
  private seq: number = 0;

  get p(): Palette {
    return paletteFor(this.isDark, this.themeId);
  }

  aboutToAppear(): void {
    this.load();
    this.unsubscribe = onTurnEnded(() => {
      this.load();
    });
  }

  aboutToDisappear(): void {
    const off = this.unsubscribe;
    this.unsubscribe = null;
    if (off !== null) {
      off();
    }
  }

  onEngineGeneration(): void {
    this.load();
  }

  async load(): Promise<void> {
    this.seq += 1;
    const mine = this.seq;
    try {
      const s = await getEngine().spendSummary();
      if (mine === this.seq) {
        this.text = spendText(s);
      }
    } catch (e) {
      // 读不到就保持原样：它只是个摘要
      console.warn(`AgentSoul 读花费摘要出错：${(e as Error).message}`);
    }
  }

  tap(): void {
    const f = this.onTap;
    if (f !== undefined) {
      f();
    }
  }

  build() {
    Text(this.text)
      .fontSize(12)
      .fontWeight(FontWeight.Medium)
      .fontColor(this.p.textPrimary)
      .maxLines(1)
      .textOverflow({ overflow: TextOverflow.Ellipsis })
      .constraintSize({ maxWidth: this.maxWidth })
      .padding({ left: 10, right: 10, top: 5, bottom: 5 })
      .backgroundColor(mixColor(this.p.surface2, this.p.accentPrimary, this.p.isLight ? 0.10 : 0.16))
      .border({ width: 1, color: this.p.hairline, radius: 14 })
      // 没给 onTap 时不参与触摸测试：点胶囊等于点外面那一行
      .hitTestBehavior(this.onTap !== undefined ? HitTestMode.Default : HitTestMode.None)
      .onClick(() => {
        this.tap();
      })
      .id('spend_capsule')
  }
}
