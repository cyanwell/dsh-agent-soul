// 首启三步（同安卓 OnboardingScreen，源自电脑端「首启 3 步引导」）：① 认识 → ② 配置模型 → ③ 启程。
// 模型那一步可以跳过，以后在设置里配。
import { EngineApi, Readiness, describeError } from '../engine/EngineApi';
import { getEngine } from '../engine/EngineHolder';
import { DEFAULT_LEDGER_NAME } from '../common/Logic';
import { Palette, paletteFor } from '../common/Theme';
import { ProvidersPanel } from './ProvidersPanel';
import { ErrorLine } from './Widgets';

@Extend(Button)
function primaryButton(p: Palette) {
  .backgroundColor(p.accentPrimary)
  .fontColor(p.onAccent)
  .fontSize(15)
  .height(40)
}

@Extend(Button)
function plainButton(p: Palette) {
  .backgroundColor(p.surface2)
  .fontColor(p.textPrimary)
  .fontSize(15)
  .height(40)
}

const STEPS: string[] = ['1 认识', '2 配置模型', '3 启程'];

@Component
export struct OnboardingView {
  @StorageProp('isDark') isDark: boolean = false;
  @StorageProp('themeId') themeId: string = '';
  onDone: () => void = () => {};
  @State step: number = 0;
  @State name: string = '';
  @State call: string = '';
  @State ledger: string = '';
  @State llmLoaded: boolean = false;
  @State llm: Readiness = { ready: false, provider: '', model: '' };
  @State error: string = '';
  @State busy: boolean = false;
  private engine: EngineApi = getEngine();

  get p(): Palette {
    return paletteFor(this.isDark, this.themeId);
  }

  aboutToAppear(): void {
    this.loadDefaults();
  }

  async loadDefaults(): Promise<void> {
    try {
      const d = await this.engine.onboardingDefaults();
      if (this.name.length === 0) {
        this.name = d.assistantName;
      }
      if (this.call.length === 0) {
        this.call = d.userCall;
      }
    } catch (e) {
      this.error = describeError(e as Error);
    }
  }

  namesFilled(): boolean {
    return this.name.trim().length > 0 && this.call.trim().length > 0;
  }

  goStep(s: number): void {
    this.step = s;
    if (s === 2) {
      this.refreshLlm();
    }
  }

  async refreshLlm(): Promise<void> {
    try {
      const s = await this.engine.status();
      this.llm = s.llm;
      this.llmLoaded = true;
    } catch (e) {
      this.error = describeError(e as Error);
    }
  }

  llmLine(): string {
    if (!this.llmLoaded) {
      return '对话模型：读取中…';
    }
    if (this.llm.ready) {
      return `对话模型：${this.llm.provider} / ${this.llm.model} · 可以对话`;
    }
    return `对话模型：还不能用（${this.llm.reason ?? '没配好'}），以后在「设置 → 模型与供应商」配`;
  }

  ledgerShown(): string {
    const l = this.ledger.trim();
    return l.length > 0 ? l : DEFAULT_LEDGER_NAME;
  }

  async finish(): Promise<void> {
    this.busy = true;
    try {
      await this.engine.completeOnboarding(this.name.trim(), this.call.trim(), this.ledger.trim());
      this.onDone();
    } catch (e) {
      this.error = describeError(e as Error);
    }
    this.busy = false;
  }

  @Builder
  stepper() {
    Row({ space: 6 }) {
      ForEach(STEPS, (label: string, i: number) => {
        Row({ space: 4 }) {
          Circle()
            .width(10)
            .height(10)
            .fill(i <= this.step ? this.p.accentPrimary : this.p.textMuted)
          Text(label)
            .fontSize(12)
            .fontColor(i <= this.step ? this.p.accentPrimary : this.p.textMuted)
        }
        .layoutWeight(1)
      }, (label: string, i: number) => `${i}:${label}`)
    }
    .width('100%')
  }

  @Builder
  label(text: string) {
    Text(text)
      .fontSize(14)
      .fontColor(this.p.textSecondary)
  }

  // 输入框直接绑 this.name 等状态（@Builder 的参数是按值传的，异步读到的默认值不会刷新进去）
  @Builder
  meetStep() {
    Scroll() {
      Column({ space: 12 }) {
        Text('第一次见面')
          .fontSize(22)
          .fontWeight(FontWeight.Bold)
          .fontColor(this.p.textPrimary)
          .id('onboarding_title')
        Text('给这个住在手机里的灵魂起个名字，再告诉它怎么称呼你。以后都可以在书房里改（hub/SELF.src.md）。')
          .fontSize(15)
          .fontColor(this.p.textSecondary)
        this.label('它叫什么')
        TextInput({ text: this.name })
          .onChange((v: string) => {
            this.name = v;
          })
          .id('onboarding_name')
        this.label('它怎么称呼你')
        TextInput({ text: this.call })
          .onChange((v: string) => {
            this.call = v;
          })
          .id('onboarding_call')
        this.label('它的账本叫什么（可不填）')
        TextInput({ text: this.ledger, placeholder: `不填就叫「${DEFAULT_LEDGER_NAME}」` })
          .onChange((v: string) => {
            this.ledger = v;
          })
          .id('onboarding_ledger')
        Text('账本只追加、不能改，记着承诺、事实、得失。名字随时能在设置里改。')
          .fontSize(12)
          .fontColor(this.p.textMuted)
      }
      .alignItems(HorizontalAlign.Start)
      .width('100%')
      .padding({ left: 24, right: 24 })
    }
    .align(Alignment.Top)
    .width('100%')
    .height('100%')
  }

  @Builder
  departStep() {
    Column({ space: 10 }) {
      Text('一切准备就绪，即将启程')
        .fontSize(18)
        .fontWeight(FontWeight.Bold)
        .fontColor(this.p.textPrimary)
      Column({ space: 6 }) {
        Text(`它叫：${this.name}`)
          .fontSize(15)
          .fontColor(this.p.textPrimary)
        Text(`它称呼你：${this.call}`)
          .fontSize(15)
          .fontColor(this.p.textPrimary)
        Text(`账本：${this.ledgerShown()}`)
          .fontSize(15)
          .fontColor(this.p.textPrimary)
        Text(this.llmLine())
          .fontSize(15)
          .fontColor(this.llm.ready ? this.p.ok : this.p.warn)
          .id('onboarding_llm')
      }
      .alignItems(HorizontalAlign.Start)
      .width('100%')
      .padding(14)
      .backgroundColor(this.p.surface1)
      .borderRadius(this.p.cardRadius)
    }
    .alignItems(HorizontalAlign.Start)
    .width('100%')
    .padding({ left: 24, right: 24 })
  }

  build() {
    Column() {
      Text('AgentSoul 首启 3 步引导')
        .fontSize(18)
        .fontWeight(FontWeight.Bold)
        .fontColor(this.p.textPrimary)
        .width('100%')
        .padding({ left: 24, right: 24, top: 16 })
      Row() {
        this.stepper()
      }
      .padding({ left: 24, right: 24, top: 12, bottom: 12 })
      Column() {
        if (this.step === 0) {
          this.meetStep()
        } else if (this.step === 1) {
          ProvidersPanel()
        } else {
          this.departStep()
        }
      }
      .layoutWeight(1)
      .width('100%')
      ErrorLine({
        text: this.error,
        onDismiss: () => {
          this.error = '';
        }
      })
        .padding({ left: 24, right: 24 })
      Row({ space: 8 }) {
        if (this.step > 0) {
          Button('上一步')
            .plainButton(this.p)
            .onClick(() => {
              this.goStep(this.step - 1);
            })
            .id('onboarding_back')
        }
        Blank()
        if (this.step === 0) {
          Button('下一步')
            .primaryButton(this.p)
            .enabled(this.namesFilled())
            .onClick(() => {
              this.goStep(1);
            })
            .id('onboarding_next')
        } else if (this.step === 1) {
          Button('下一步')
            .primaryButton(this.p)
            .onClick(() => {
              this.goStep(2);
            })
            .id('onboarding_next_model')
        } else {
          Button(this.busy ? '启程中…' : '完成并启程')
            .primaryButton(this.p)
            .enabled(this.namesFilled() && !this.busy)
            .onClick(() => {
              this.finish();
            })
            .id('onboarding_done')
        }
      }
      .width('100%')
      .padding({ left: 24, right: 24, top: 12, bottom: 16 })
    }
    .width('100%')
    .height('100%')
    .backgroundColor(this.p.surface0)
  }
}
