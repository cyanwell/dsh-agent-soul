// 会话级模型（A31 / F05，FFI 17 setSessionModel / sessionModel；照安卓 chat/TurnControls.kt 的 SessionModelSheet）：
// 这个会话「跟随全局」，或者单独用一个供应商 + 模型 + 思考强度。
// - 供应商只列配好 key 或免 key、手机端实现了协议的；模型取会话原来用的、供应商的默认模型和它已知的模型（多于 8 个给筛选）。
// - 思考挡位规则同供应商页（pickEffort）：换了模型就查它的能力，原来那一挡这个模型也有就沿用，否则用它的默认挡；不支持思考就不发。
// - 回合在跑时整块置灰。底下留「去供应商页管理」。
// 自绘盖层：铺满父容器（半透明底 + 底部面板），点空白处或「关闭」调 onClose；保存成功调 onSaved 再 onClose。
import promptAction from '@ohos.promptAction';
import {
  EngineError,
  KeyStatus,
  ModelChoice,
  ProviderItem,
  describeError,
  effortChoices,
  protocolLabel,
  reasoningEffortLabel
} from '../../engine/EngineApi';
import { getEngine } from '../../engine/EngineHolder';
import { effortSuffix, pickEffort } from '../../common/chat/TurnControls';
import { Palette, paletteFor } from '../../common/Theme';

const SCRIM: string = '#80000000';
/** 模型多于这么多个时给筛选框；一次最多列这么多个。 */
const FILTER_FROM: number = 8;
const SHOW_MAX: number = 40;

/** 能给会话单独用的供应商：手机端实现了协议，而且配好了 key 或者免 key。 */
function usableProvider(pv: ProviderItem): boolean {
  return pv.protocolSupported && (pv.keyStatus === KeyStatus.Stored || pv.keyStatus === KeyStatus.NotNeeded);
}

@Component
export struct SessionModelPanel {
  @StorageProp('isDark') isDark: boolean = false;
  @StorageProp('themeId') themeId: string = '';
  sessionId: string = '';
  /** 这个会话现在单独用的；curProvider 为空 = 跟随全局。curEffort 为空 = 不发思考参数。 */
  curProvider: string = '';
  curModel: string = '';
  curEffort: string = '';
  /** 全局现在用的，写在「跟随全局」后面（如「deepseek-chat · 思考 高」）；不知道是空串。 */
  globalLabel: string = '';
  /** 全局选的思考挡位：这个会话还在跟随全局时，挑挡位从它起步（同安卓）。 */
  globalEffort: string = '';
  /** 有回合在跑：整块置灰。 */
  @Prop running: boolean = false;
  onClose: () => void = () => {};
  /** 保存成功：choice 为 null 表示改回跟随全局。 */
  onSaved: (choice: ModelChoice | null) => void = (choice: ModelChoice | null) => {};
  /** 去供应商页（填 key、探测模型、改全局）。 */
  onManage: () => void = () => {};

  @State loaded: boolean = false;
  @State providers: ProviderItem[] = [];
  @State pickedProvider: string = '';
  @State pickedModel: string = '';
  /** 选的思考挡位；空串 = 不发。 */
  @State effort: string = '';
  /** 这个模型可选的挡位（先 off 再接它支持的）；空 = 不支持思考或读不到能力。 */
  @State efforts: string[] = [];
  @State profileLoaded: boolean = false;
  @State visionOff: boolean = false;
  @State filter: string = '';
  @State working: boolean = false;
  @State err: string = '';
  private profileSeq: number = 0;

  get p(): Palette {
    return paletteFor(this.isDark, this.themeId);
  }

  aboutToAppear(): void {
    this.pickedProvider = this.curProvider;
    this.pickedModel = this.curModel;
    this.effort = this.curProvider.length > 0 ? this.curEffort : this.globalEffort;
    this.loadProviders();
    if (this.pickedProvider.length > 0 && this.pickedModel.length > 0) {
      this.loadProfile();
    }
  }

  async loadProviders(): Promise<void> {
    try {
      this.providers = await getEngine().providers();
    } catch (e) {
      this.providers = [];
    }
    this.loaded = true;
  }

  /** 查选中模型的能力：挡位按供应商页的规则重挑，记下看不看图。 */
  async loadProfile(): Promise<void> {
    this.profileSeq += 1;
    const mine = this.profileSeq;
    this.profileLoaded = false;
    this.efforts = [];
    this.visionOff = false;
    const pv = this.pickedProvider;
    const m = this.pickedModel;
    if (pv.length === 0 || m.length === 0) {
      return;
    }
    try {
      const prof = await getEngine().modelProfile(pv, m);
      if (mine !== this.profileSeq) {
        return;
      }
      this.efforts = effortChoices(prof);
      this.effort = pickEffort(prof, this.effort);
      this.visionOff = !prof.supportsVision;
    } catch (e) {
      if (mine !== this.profileSeq) {
        return;
      }
      this.efforts = [];
      this.effort = '';
    }
    this.profileLoaded = true;
  }

  locked(): boolean {
    return this.running || this.working;
  }

  usable(): ProviderItem[] {
    return this.providers.filter((pv: ProviderItem) => usableProvider(pv));
  }

  nameOf(id: string): string {
    const hit = this.providers.find((pv: ProviderItem) => pv.id === id);
    return hit !== undefined ? hit.name : id;
  }

  /** 选中的供应商（只认能用的）。 */
  pickedItem(): ProviderItem | undefined {
    return this.usable().find((pv: ProviderItem) => pv.id === this.pickedProvider);
  }

  /** 选中供应商的模型：会话原来用的在前，其次是默认模型和它已知的模型（去空、去重）。 */
  modelsOf(pv: ProviderItem): string[] {
    const out: string[] = [];
    const add = (m: string): void => {
      const t = m.trim();
      if (t.length > 0 && !out.includes(t)) {
        out.push(t);
      }
    };
    if (pv.id === this.curProvider) {
      add(this.curModel);
    }
    add(pv.defaultModel);
    for (const m of pv.models) {
      add(m);
    }
    return out;
  }

  pickedModels(): string[] {
    const pv = this.pickedItem();
    return pv !== undefined ? this.modelsOf(pv) : [];
  }

  shownModels(): string[] {
    const q = this.filter.trim().toLowerCase();
    const all = this.pickedModels();
    const hit = q.length === 0 ? all : all.filter((m: string) => m.toLowerCase().includes(q));
    return hit.slice(0, SHOW_MAX);
  }

  /** 会话原来选的供应商现在不能用了（没了 key）：说一声，免得以为还在用。 */
  stale(): boolean {
    return this.loaded && this.curProvider.length > 0 && !this.usable().some((pv: ProviderItem) => pv.id === this.curProvider);
  }

  currentText(): string {
    if (this.curProvider.length > 0) {
      return `现在：这个会话单独用 ${this.nameOf(this.curProvider)} / ${this.curModel}${effortSuffix(this.curEffort)}`;
    }
    return this.globalLabel.length > 0 ? `现在：跟随全局（${this.globalLabel}）` : '现在：跟随全局';
  }

  pickProvider(pv: ProviderItem): void {
    if (this.locked() || this.pickedProvider === pv.id) {
      return;
    }
    this.pickedProvider = pv.id;
    this.pickedModel = pv.id === this.curProvider && this.curModel.length > 0 ? this.curModel : pv.defaultModel.trim();
    this.filter = '';
    this.err = '';
    this.loadProfile();
  }

  pickModel(m: string): void {
    if (this.locked() || this.pickedModel === m) {
      return;
    }
    this.pickedModel = m;
    this.err = '';
    this.loadProfile();
  }

  canApply(): boolean {
    if (this.locked() || !this.profileLoaded || this.pickedItem() === undefined || this.pickedModel.length === 0) {
      return false;
    }
    // 和现在一样就不用存
    return !(this.pickedProvider === this.curProvider && this.pickedModel === this.curModel && this.effort === this.curEffort);
  }

  apply(): void {
    if (!this.canApply()) {
      return;
    }
    const c: ModelChoice = {
      provider: this.pickedProvider,
      model: this.pickedModel,
      reasoningEffort: this.effort.length > 0 ? this.effort : undefined
    };
    this.save(c);
  }

  async save(choice: ModelChoice | null): Promise<void> {
    if (this.locked()) {
      return;
    }
    this.working = true;
    this.err = '';
    try {
      await getEngine().setSessionModel(this.sessionId, choice);
      this.working = false;
      promptAction.showToast({
        message: choice === null ? '这个会话改回跟随全局' :
          `这个会话改用 ${this.nameOf(choice.provider)} / ${choice.model}${effortSuffix(choice.reasoningEffort ?? '')}，下一轮起生效`,
        duration: 2500
      });
      this.onSaved(choice);
      this.onClose();
      return;
    } catch (e) {
      const x = e as Error;
      if (x instanceof EngineError && x.code === 'PROVIDER_UNCONFIGURED') {
        const name = choice !== null ? this.nameOf(choice.provider) : '这个供应商';
        this.err = `「${name}」还没有可用的 API Key，也不是免 key 的本机服务，这个会话用不了它。先到供应商页填 key，再回来选。`;
      } else if (x instanceof EngineError && x.code === 'TURN_ACTIVE') {
        this.err = '这个会话有回合在跑，等这一轮结束再换模型。';
      } else {
        this.err = describeError(x);
      }
    }
    this.working = false;
  }

  @Builder
  dot(on: boolean) {
    Text(on ? '●' : '○')
      .fontSize(14)
      .fontColor(on ? this.p.accentPrimary : this.p.textMuted)
  }

  build() {
    Stack({ alignContent: Alignment.Bottom }) {
      Column()
        .width('100%')
        .height('100%')
        .backgroundColor(SCRIM)
        .onClick(() => {
          this.onClose();
        })

      Column({ space: 8 }) {
        Row({ space: 8 }) {
          Text('这个会话用哪个模型')
            .fontSize(17)
            .fontWeight(FontWeight.Bold)
            .fontColor(this.p.textPrimary)
            .layoutWeight(1)
          Button('关闭')
            .backgroundColor(this.p.surface2)
            .fontColor(this.p.textPrimary)
            .fontSize(13)
            .height(32)
            .onClick(() => {
              this.onClose();
            })
            .id('session_model_close')
        }
        .width('100%')

        Scroll() {
          Column({ space: 10 }) {
            Text(this.currentText())
              .fontSize(13)
              .fontColor(this.p.textPrimary)
              .width('100%')
              .id('session_model_current')
            if (this.running) {
              Column({ space: 2 }) {
                Text('回合进行中')
                  .fontSize(13)
                  .fontWeight(FontWeight.Bold)
                  .fontColor(this.p.warn)
                Text('这一轮还在跑，先不能换模型；等它结束再来。')
                  .fontSize(12)
                  .fontColor(this.p.textSecondary)
              }
              .alignItems(HorizontalAlign.Start)
              .width('100%')
              .padding(8)
              .backgroundColor(this.p.surface2)
              .border({ width: { left: 3 }, color: this.p.warn })
              .id('session_model_busy')
            }

            // 跟随全局
            Row({ space: 8 }) {
              this.dot(this.curProvider.length === 0)
              Column({ space: 2 }) {
                Text('跟随全局')
                  .fontSize(15)
                  .fontWeight(FontWeight.Bold)
                  .fontColor(this.locked() ? this.p.textMuted : this.p.textPrimary)
                Text('用「设置 → 模型与供应商」里选的模型，那边换了这里跟着换。')
                  .fontSize(12)
                  .fontColor(this.p.textSecondary)
              }
              .alignItems(HorizontalAlign.Start)
              .layoutWeight(1)
            }
            .width('100%')
            .padding({ top: 6, bottom: 6 })
            .enabled(!this.locked() && this.curProvider.length > 0)
            .onClick(() => {
              this.save(null);
            })
            .id('session_model_follow')

            Text('或者这个会话单独用：')
              .fontSize(13)
              .fontColor(this.p.textPrimary)
            if (!this.loaded) {
              Text('读取中……')
                .fontSize(12)
                .fontColor(this.p.textMuted)
            } else if (this.usable().length === 0) {
              Text('还没有配好 key 的供应商，也没有免 key 的本机服务。先到供应商页填 key。')
                .fontSize(12)
                .fontColor(this.p.textMuted)
            } else {
              Flex({ wrap: FlexWrap.Wrap }) {
                ForEach(this.usable(), (pv: ProviderItem) => {
                  Text(pv.name)
                    .fontSize(13)
                    .fontColor(this.pickedProvider === pv.id ? this.p.onAccent : this.p.textPrimary)
                    .backgroundColor(this.pickedProvider === pv.id ? this.p.accentPrimary : this.p.surface2)
                    .padding({ left: 10, right: 10, top: 5, bottom: 5 })
                    .borderRadius(14)
                    .margin({ right: 8, bottom: 6 })
                    .opacity(this.locked() ? 0.5 : 1)
                    .onClick(() => {
                      this.pickProvider(pv);
                    })
                    .id(`session_model_provider_${pv.id}`)
                }, (pv: ProviderItem) => pv.id)
              }
              .width('100%')
            }
            if (this.loaded && this.providers.length > this.usable().length) {
              Text(`另有 ${this.providers.length - this.usable().length} 个供应商还没填 key（或者协议手机端还没做），没有列出来。`)
                .fontSize(11)
                .fontColor(this.p.textMuted)
            }
            if (this.stale()) {
              Text(`这个会话选的「${this.nameOf(this.curProvider)}」现在没有可用的 key，这个会话发消息会报错。换一个，或者改回跟随全局。`)
                .fontSize(12)
                .fontColor(this.p.err)
                .id('session_model_stale')
            }

            if (this.pickedItem() !== undefined) {
              Text(`${this.nameOf(this.pickedProvider)}（${protocolLabel((this.pickedItem() as ProviderItem).proto)}）的模型：`)
                .fontSize(13)
                .fontColor(this.p.textPrimary)
              if (this.pickedModels().length > FILTER_FROM) {
                TextInput({ text: this.filter, placeholder: '筛选模型' })
                  .onChange((v: string) => {
                    this.filter = v;
                  })
                  .id('session_model_filter')
              }
              if (this.pickedModels().length === 0) {
                Text('这个供应商还没有已知的模型。到供应商页「探测模型」选一个，再回来。')
                  .fontSize(12)
                  .fontColor(this.p.textMuted)
              }
              ForEach(this.shownModels(), (m: string) => {
                Row({ space: 8 }) {
                  this.dot(this.pickedModel === m)
                  Text(m + ((this.pickedItem() as ProviderItem).defaultModel === m ? '（默认）' : ''))
                    .fontSize(14)
                    .fontColor(this.locked() ? this.p.textMuted : this.p.textPrimary)
                    .maxLines(1)
                    .textOverflow({ overflow: TextOverflow.Ellipsis })
                    .layoutWeight(1)
                }
                .width('100%')
                .padding({ top: 5, bottom: 5 })
                .onClick(() => {
                  this.pickModel(m);
                })
                .id(`session_model_model_${m}`)
              }, (m: string) => `${this.pickedProvider}/${m}`)
              if (this.pickedModels().length > this.shownModels().length) {
                Text(`还有 ${this.pickedModels().length - this.shownModels().length} 个，输入关键字筛选`)
                  .fontSize(11)
                  .fontColor(this.p.textMuted)
              }

              // 思考挡位：只给支持思考的模型显示
              if (this.pickedModel.length > 0 && this.profileLoaded && this.efforts.length > 0) {
                Text('思考强度')
                  .fontSize(13)
                  .fontColor(this.p.textPrimary)
                Flex({ wrap: FlexWrap.Wrap }) {
                  ForEach(this.efforts, (e: string) => {
                    Text(reasoningEffortLabel(e))
                      .fontSize(13)
                      .fontColor(this.effort === e ? this.p.onAccent : this.p.textPrimary)
                      .backgroundColor(this.effort === e ? this.p.accentPrimary : this.p.surface2)
                      .padding({ left: 10, right: 10, top: 5, bottom: 5 })
                      .borderRadius(14)
                      .margin({ right: 6, bottom: 6 })
                      .opacity(this.locked() ? 0.5 : 1)
                      .onClick(() => {
                        if (!this.locked()) {
                          this.effort = e;
                        }
                      })
                      .id(`session_model_effort_${e}`)
                  }, (e: string) => e)
                }
                .width('100%')
              } else if (this.pickedModel.length > 0 && this.profileLoaded) {
                Text('这个模型没有思考挡位（或者读不到它的能力），不带思考参数。')
                  .fontSize(11)
                  .fontColor(this.p.textMuted)
              }
              if (this.profileLoaded && this.visionOff) {
                Text('这个模型没开图片识别：这个会话贴图会被拦下。')
                  .fontSize(11)
                  .fontColor(this.p.textMuted)
              }
            }

            Button(this.working ? '正在保存……' : '这个会话用它')
              .backgroundColor(this.p.accentPrimary)
              .fontColor(this.p.onAccent)
              .fontSize(14)
              .height(38)
              .width('100%')
              .enabled(this.canApply())
              .opacity(this.canApply() ? 1 : 0.5)
              .onClick(() => {
                this.apply();
              })
              .id('session_model_apply')
            if (this.err.length > 0) {
              Text(this.err)
                .fontSize(12)
                .fontColor(this.p.err)
                .width('100%')
                .id('session_model_error')
            }
            Button('去供应商页管理（填 key、探测模型、改全局）')
              .backgroundColor(this.p.surface2)
              .fontColor(this.p.textPrimary)
              .fontSize(13)
              .height(34)
              .onClick(() => {
                this.onClose();
                this.onManage();
              })
              .id('session_model_manage')
          }
          .alignItems(HorizontalAlign.Start)
          .width('100%')
          .padding({ bottom: 12 })
        }
        .layoutWeight(1)
        .width('100%')
        .scrollBar(BarState.Off)
        .align(Alignment.Top)
      }
      .alignItems(HorizontalAlign.Start)
      .width('100%')
      .height('85%')
      .padding({ left: 16, right: 16, top: 14, bottom: 8 })
      .backgroundColor(this.p.surface1)
      .borderRadius({ topLeft: 16, topRight: 16 })
      .id('session_model_panel')
    }
    .width('100%')
    .height('100%')
  }
}
