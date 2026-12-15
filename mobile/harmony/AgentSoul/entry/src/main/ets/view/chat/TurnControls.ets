// 回合控制的两个小件（照安卓 chat/TurnControls.kt）：
// - StepCapChip：输入区「步数」小选择（A32），点开菜单选本轮步数上限：跟随设置 / 120 / 300 / 不封顶。
//   选了由对话页记在本机，之后每次发新消息都按它（插话不受影响）。几档的定义在 common/chat/TurnControls.ets。
// - StepLimitBanner：步数到顶横幅（A33，FFI 17 continueTurn；电脑端 appendContinueCard）。
//   回合以 StepLimit 结束时放在对话末尾，「继续执行（+80 步）」「继续执行（不封顶）」「不用了」。
//   发了新消息、换了会话、点了继续或「不用了」就收起（由对话页管）。换气进行中、有回合在跑时先不让点（会报忙）。
import { CONTINUE_STEPS, UNLIMITED_STEPS } from '../../engine/EngineApi';
import { STEP_CAPS, StepCap, stepCapOf, stepLimitText } from '../../common/chat/TurnControls';
import { Palette, paletteFor } from '../../common/Theme';

@Component
export struct StepCapChip {
  @StorageProp('isDark') isDark: boolean = false;
  @StorageProp('themeId') themeId: string = '';
  /** 现在选的那一档（STEP_CAPS 的 key）。 */
  @Prop capKey: string = 'follow';
  onPick: (c: StepCap) => void = (c: StepCap) => {};

  get p(): Palette {
    return paletteFor(this.isDark, this.themeId);
  }

  /** 跟随设置用普通字色，不封顶用警示色，定了步数用次强调色。 */
  tone(): string {
    const c = stepCapOf(this.capKey);
    if (c.steps < 0) {
      return this.p.textSecondary;
    }
    return c.steps === UNLIMITED_STEPS ? this.p.warn : this.p.accentSecondary;
  }

  menu(): MenuElement[] {
    const out: MenuElement[] = [];
    for (const c of STEP_CAPS) {
      out.push({
        value: `${c.key === this.capKey ? '● ' : '○ '}${c.label}`,
        action: () => {
          this.onPick(c);
        }
      });
    }
    return out;
  }

  build() {
    Text(`步数 ${stepCapOf(this.capKey).short} ▾`)
      .fontSize(12)
      .fontColor(this.tone())
      .padding({ left: 10, right: 10, top: 3, bottom: 3 })
      .borderRadius(12)
      .border({ width: 1, color: stepCapOf(this.capKey).steps < 0 ? this.p.hairline : this.tone() })
      .bindMenu(this.menu(), { title: '本轮步数上限（发新消息时生效）' })
      .id('chat_step_cap')
  }
}

@Extend(Button)
function limitButton(bg: string, fg: string) {
  .backgroundColor(bg)
  .fontColor(fg)
  .fontSize(13)
  .height(34)
  .margin({ right: 8, bottom: 6 })
}

@Component
export struct StepLimitBanner {
  @StorageProp('isDark') isDark: boolean = false;
  @StorageProp('themeId') themeId: string = '';
  /** 这一轮走了几步（不知道是 0）。 */
  @Prop steps: number = 0;
  /** 能不能点（没在换气、没有回合在跑）。 */
  @Prop canPress: boolean = true;
  /** 正在换气：给一句说明。 */
  @Prop compacting: boolean = false;
  /** 继续执行：maxSteps 是 CONTINUE_STEPS（80）或 UNLIMITED_STEPS（0）。 */
  onContinue: (maxSteps: number) => void = (maxSteps: number) => {};
  onDismiss: () => void = () => {};

  get p(): Palette {
    return paletteFor(this.isDark, this.themeId);
  }

  build() {
    Column({ space: 6 }) {
      Text('步数到了本轮上限')
        .fontSize(14)
        .fontWeight(FontWeight.Bold)
        .fontColor(this.p.warn)
      Text(stepLimitText(this.steps))
        .fontSize(12)
        .fontColor(this.p.textSecondary)
        .width('100%')
        .id('step_limit_text')
      Flex({ wrap: FlexWrap.Wrap }) {
        Button('继续执行（+80 步）')
          .limitButton(this.p.accentPrimary, this.p.onAccent)
          .enabled(this.canPress)
          .onClick(() => {
            this.onContinue(CONTINUE_STEPS);
          })
          .id('turn_continue')
        Button('继续执行（不封顶）')
          .limitButton(this.p.surface1, this.p.textPrimary)
          .enabled(this.canPress)
          .onClick(() => {
            this.onContinue(UNLIMITED_STEPS);
          })
          .id('turn_continue_unlimited')
        Button('不用了')
          .limitButton(this.p.surface1, this.p.textSecondary)
          .onClick(() => {
            this.onDismiss();
          })
          .id('turn_continue_dismiss')
      }
      .width('100%')
      if (this.compacting) {
        Text('正在换气，等它做完再继续。')
          .fontSize(11)
          .fontColor(this.p.textMuted)
      }
    }
    .alignItems(HorizontalAlign.Start)
    .width('100%')
    .padding(10)
    .backgroundColor(this.p.surface2)
    .borderRadius(10)
    .border({ width: { left: 3 }, color: this.p.warn })
    .id('step_limit_banner')
  }
}
