// 设置 → 灵魂机制 →「换气与上下文压缩」卡和「主动想起」卡（照安卓 settings/HuanqiCard.kt 和 Settings.kt 的「主动想起」卡；
// 契约 §1.12、§1.17 B）。两张卡共用一份换气设置（HuanqiSettings，整份读、整份存，下一个回合生效）：
// - 换气卡：常用开关直接给，水位线和比例在「高级微调」里；保存时只把卡上那 11 项换成编辑值，其余字段（FFI 17 的主动想起、步数上限、
//   停滞检测等）用最近一次存下的；「恢复推荐默认」也只恢复卡上那几项。越界时引擎点名字段，错误落到那一项。
// - 主动想起卡：开关 recall_switch 点了就把当前设置的 recallEnabled 改掉、整包保存；提示「主动想起已打开，下一轮生效」/「主动想起已关闭」。
//   换气卡上没保存的改动不受影响。
// 引擎代数（engineGeneration）变了就整份重取（没保存的改动丢掉）。
import promptAction from '@ohos.promptAction';
import {
  EngineApi,
  EngineError,
  HuanqiConfig,
  copyHuanqiConfig,
  defaultHuanqiConfig,
  describeError
} from '../../engine/EngineApi';
import { getEngine } from '../../engine/EngineHolder';
import { Palette, paletteFor } from '../../common/Theme';

/** 把卡上那 11 项从 from 拷到 base 的副本上；其余字段取 base 的。 */
function withCardFields(base: HuanqiConfig, from: HuanqiConfig): HuanqiConfig {
  const c = copyHuanqiConfig(base);
  c.autoCompact = from.autoCompact;
  c.watermarkWarn = from.watermarkWarn;
  c.watermarkAlert = from.watermarkAlert;
  c.watermarkEmergency = from.watermarkEmergency;
  c.compactWatermark = from.compactWatermark;
  c.compactRatio = from.compactRatio;
  c.keepTailFrames = from.keepTailFrames;
  c.contextMaxTokens = from.contextMaxTokens;
  c.turnFold = from.turnFold;
  c.processGuard = from.processGuard;
  c.watchdogEnabled = from.watchdogEnabled;
  return c;
}

/** 卡上那 11 项一样不一样。 */
function sameCard(a: HuanqiConfig, b: HuanqiConfig): boolean {
  return a.autoCompact === b.autoCompact &&
    a.watermarkWarn === b.watermarkWarn &&
    a.watermarkAlert === b.watermarkAlert &&
    a.watermarkEmergency === b.watermarkEmergency &&
    a.compactWatermark === b.compactWatermark &&
    a.compactRatio === b.compactRatio &&
    a.keepTailFrames === b.keepTailFrames &&
    a.contextMaxTokens === b.contextMaxTokens &&
    a.turnFold === b.turnFold &&
    a.processGuard === b.processGuard &&
    a.watchdogEnabled === b.watchdogEnabled;
}

/** 非负整数；写错返回 -1。 */
function parseUint(raw: string): number {
  const s = raw.trim();
  if (!/^\d{1,9}$/.test(s)) {
    return -1;
  }
  return Number(s);
}

/** 比例取两位小数（滑块每格 1%）。 */
function round2(v: number): number {
  return Math.round(v * 100) / 100;
}

@Component
export struct SoulHuanqiCards {
  @StorageProp('isDark') isDark: boolean = false;
  @StorageProp('themeId') themeId: string = '';
  /** EngineHolder.ENGINE_GENERATION_KEY：引擎代数，变了就整份重取。 */
  @StorageProp('engineGeneration') @Watch('onGeneration') generation: number = 0;
  @State loaded: boolean = false;
  /** 最近一次存下的（引擎规整过的）。 */
  @State saved: HuanqiConfig = defaultHuanqiConfig();
  /** 换气卡上编辑中的值（只有卡上那 11 项有意义）。 */
  @State draft: HuanqiConfig = defaultHuanqiConfig();
  /** 两个整数输入框的原文（写错时先留着，保存时再报）。 */
  @State maxTokensText: string = '';
  @State tailText: string = '';
  /** 主动想起开关（双向绑定；保存失败时拨回去）。 */
  @State recallOn: boolean = true;
  @State advanced: boolean = false;
  @State saving: boolean = false;
  /** 引擎点名的字段和原因（换气卡）。 */
  @State fieldName: string = '';
  @State fieldDetail: string = '';
  @State huanqiError: string = '';
  @State huanqiNotice: string = '';
  @State recallError: string = '';
  @State recallNotice: string = '';
  private engine: EngineApi = getEngine();

  get p(): Palette {
    return paletteFor(this.isDark, this.themeId);
  }

  aboutToAppear(): void {
    this.load();
  }

  onGeneration(): void {
    this.huanqiNotice = '';
    this.recallNotice = '';
    this.huanqiError = '';
    this.recallError = '';
    this.clearFieldError();
    this.load();
  }

  async load(): Promise<void> {
    try {
      const s = await this.engine.huanqiSettings();
      this.saved = s;
      this.resetDraft(s);
      this.recallOn = s.recallEnabled;
      this.loaded = true;
    } catch (e) {
      this.huanqiError = describeError(e as Error);
    }
  }

  resetDraft(s: HuanqiConfig): void {
    this.draft = copyHuanqiConfig(s);
    this.maxTokensText = `${s.contextMaxTokens}`;
    this.tailText = `${s.keepTailFrames}`;
  }

  clearFieldError(): void {
    this.fieldName = '';
    this.fieldDetail = '';
  }

  /** 输入框里的字和编辑值对不上（写错了、还没记进去）。 */
  textDirty(): boolean {
    return this.maxTokensText.trim() !== `${this.draft.contextMaxTokens}` || this.tailText.trim() !== `${this.draft.keepTailFrames}`;
  }

  cardDirty(): boolean {
    return !sameCard(this.draft, this.saved) || this.textDirty();
  }

  /** 卡上那几项已经都是推荐默认了。 */
  atDefaults(): boolean {
    return sameCard(this.draft, withCardFields(this.draft, defaultHuanqiConfig())) && !this.textDirty();
  }

  /** 整包写入，返回规整后的设置；出错照抛（错误由调用方按卡显示）。 */
  async persist(s: HuanqiConfig): Promise<HuanqiConfig> {
    this.saving = true;
    try {
      const r = await this.engine.setHuanqiSettings(s);
      this.saved = r;
      return r;
    } finally {
      this.saving = false;
    }
  }

  /** 换气卡「保存生效」：卡上那几项用编辑值，其余字段用最近一次存下的。 */
  async saveCard(): Promise<void> {
    this.huanqiError = '';
    this.huanqiNotice = '';
    this.clearFieldError();
    const max = parseUint(this.maxTokensText);
    if (max < 0) {
      this.fieldName = 'contextMaxTokens';
      this.fieldDetail = '要填整数：0（只按模型窗口算），或者 2000 到 1000000';
      return;
    }
    const tail = parseUint(this.tailText);
    if (tail < 0) {
      this.fieldName = 'keepTailFrames';
      this.fieldDetail = '要填 2 到 60 的整数';
      return;
    }
    const s = withCardFields(this.saved, this.draft);
    s.contextMaxTokens = max;
    s.keepTailFrames = tail;
    try {
      const r = await this.persist(s);
      this.resetDraft(r);
      this.recallOn = r.recallEnabled;
      this.huanqiNotice = '换气设置已保存，下一步生效';
      promptAction.showToast({ message: this.huanqiNotice });
    } catch (e) {
      const err = e as Error;
      if (err instanceof EngineError && err.field.length > 0) {
        this.fieldName = err.field;
        this.fieldDetail = err.message;
      } else {
        this.huanqiError = describeError(err);
      }
    }
  }

  /** 主动想起开关：把当前设置的 recallEnabled 改掉，整包保存；换气卡上没保存的改动留着。 */
  async toggleRecall(on: boolean): Promise<void> {
    // 拨回去、重取时 onChange 也可能来一次：和存下的一样就什么都不做
    if (on === this.saved.recallEnabled || this.saving) {
      return;
    }
    this.recallError = '';
    this.recallNotice = '';
    const s = copyHuanqiConfig(this.saved);
    s.recallEnabled = on;
    try {
      const r = await this.persist(s);
      // 卡上的编辑值不动，其余字段跟上存下的
      this.draft = withCardFields(r, this.draft);
      this.recallOn = r.recallEnabled;
      this.recallNotice = on ? '主动想起已打开，下一轮生效' : '主动想起已关闭';
      promptAction.showToast({ message: this.recallNotice });
    } catch (e) {
      this.recallOn = this.saved.recallEnabled;
      this.recallError = describeError(e as Error);
    }
  }

  // —— 换气卡的几样输入（@Builder 参数按值传：会变的值不走参数，按 key 现取） ——

  switchOf(key: string): boolean {
    if (key === 'autoCompact') {
      return this.draft.autoCompact;
    }
    if (key === 'turnFold') {
      return this.draft.turnFold;
    }
    if (key === 'watchdogEnabled') {
      return this.draft.watchdogEnabled;
    }
    return this.draft.processGuard;
  }

  setSwitch(key: string, v: boolean): void {
    const c = copyHuanqiConfig(this.draft);
    if (key === 'autoCompact') {
      c.autoCompact = v;
    } else if (key === 'turnFold') {
      c.turnFold = v;
    } else if (key === 'watchdogEnabled') {
      c.watchdogEnabled = v;
    } else {
      c.processGuard = v;
    }
    this.draft = c;
  }

  ratioOf(key: string): number {
    if (key === 'watermarkWarn') {
      return this.draft.watermarkWarn;
    }
    if (key === 'watermarkAlert') {
      return this.draft.watermarkAlert;
    }
    if (key === 'watermarkEmergency') {
      return this.draft.watermarkEmergency;
    }
    if (key === 'compactWatermark') {
      return this.draft.compactWatermark;
    }
    return this.draft.compactRatio;
  }

  setRatio(key: string, v: number): void {
    const c = copyHuanqiConfig(this.draft);
    const r = round2(v);
    if (key === 'watermarkWarn') {
      c.watermarkWarn = r;
    } else if (key === 'watermarkAlert') {
      c.watermarkAlert = r;
    } else if (key === 'watermarkEmergency') {
      c.watermarkEmergency = r;
    } else if (key === 'compactWatermark') {
      c.compactWatermark = r;
    } else {
      c.compactRatio = r;
    }
    this.draft = c;
  }

  setNumText(key: string, v: string): void {
    const n = parseUint(v);
    if (key === 'contextMaxTokens') {
      this.maxTokensText = v;
    } else {
      this.tailText = v;
    }
    if (n < 0) {
      return;
    }
    const c = copyHuanqiConfig(this.draft);
    if (key === 'contextMaxTokens') {
      c.contextMaxTokens = n;
    } else {
      c.keepTailFrames = n;
    }
    this.draft = c;
  }

  numText(key: string): string {
    return key === 'contextMaxTokens' ? this.maxTokensText : this.tailText;
  }

  restoreDefaults(): void {
    this.clearFieldError();
    this.huanqiNotice = '';
    const d = withCardFields(this.draft, defaultHuanqiConfig());
    this.draft = d;
    this.maxTokensText = `${d.contextMaxTokens}`;
    this.tailText = `${d.keepTailFrames}`;
  }

  @Builder
  toggleRow(title: string, sub: string, key: string, id: string) {
    Row({ space: 8 }) {
      Column({ space: 2 }) {
        Text(title)
          .fontSize(14)
          .fontColor(this.p.textPrimary)
        Text(sub)
          .fontSize(12)
          .fontColor(this.p.textMuted)
      }
      .alignItems(HorizontalAlign.Start)
      .layoutWeight(1)
      Toggle({ type: ToggleType.Switch, isOn: this.switchOf(key) })
        .enabled(!this.saving)
        .onChange((v: boolean) => {
          this.setSwitch(key, v);
        })
        .id(id)
    }
    .width('100%')
  }

  @Builder
  ratioRow(label: string, key: string, min: number, max: number, id: string) {
    Column({ space: 2 }) {
      Text(`${label}：${Math.round(this.ratioOf(key) * 100)}%`)
        .fontSize(12)
        .fontColor(this.fieldName === key ? this.p.err : this.p.textSecondary)
      Slider({ value: this.ratioOf(key), min: min, max: max, step: 0.01, style: SliderStyle.OutSet })
        .width('100%')
        .onChange((v: number) => {
          this.setRatio(key, v);
        })
        .id(id)
    }
    .alignItems(HorizontalAlign.Start)
    .width('100%')
  }

  @Builder
  numRow(label: string, key: string, id: string) {
    Column({ space: 4 }) {
      Text(label)
        .fontSize(12)
        .fontColor(this.fieldName === key ? this.p.err : this.p.textMuted)
      TextInput({ text: this.numText(key) })
        .type(InputType.Number)
        .maxLength(9)
        .onChange((v: string) => {
          this.setNumText(key, v);
        })
        .id(id)
    }
    .alignItems(HorizontalAlign.Start)
    .width('100%')
  }

  @Builder
  huanqiCard() {
    Column({ space: 8 }) {
      Text('换气与上下文压缩')
        .fontSize(15)
        .fontWeight(FontWeight.Medium)
        .fontColor(this.p.textPrimary)
      this.toggleRow('回合中自动换气', '水位到了自动压缩，上下文超长时自愈', 'autoCompact', 'huanqi_auto')
      this.toggleRow('过往回合工具结果折叠', '旧回合的工具结果只给模型摘要和门牌，要原文时它会自己回读；对话记录不变', 'turnFold', 'huanqi_fold')
      this.toggleRow('过程熔断', '思考里出现大段复读时当场掐断这一步', 'processGuard', 'huanqi_guard')
      // 行为监督（H-01，FFI 19 §1.19 C）：阈值用内核默认，不开放
      this.toggleRow('行为监督', '反复出错或一直没有进展时，提醒模型换个做法；提醒次数有上限', 'watchdogEnabled', 'huanqi_watchdog')
      this.numRow('上下文上限（token；0 = 只按模型窗口算，否则 2000～1000000）', 'contextMaxTokens', 'huanqi_max')
      Button(this.advanced ? '收起高级微调' : '高级微调')
        .fontSize(13)
        .height(30)
        .backgroundColor(this.p.surface2)
        .fontColor(this.p.textPrimary)
        .onClick(() => {
          this.advanced = !this.advanced;
        })
        .id('huanqi_advanced')
      if (this.advanced) {
        this.ratioRow('温和水位', 'watermarkWarn', 0.1, 1.5, 'huanqi_warn')
        this.ratioRow('预警水位', 'watermarkAlert', 0.1, 1.5, 'huanqi_alert')
        this.ratioRow('紧急水位', 'watermarkEmergency', 0.1, 1.5, 'huanqi_emergency')
        Text('三档水位后一档要比前一档至少高 5%。')
          .fontSize(11)
          .fontColor(this.p.textMuted)
        this.ratioRow('自动压缩触发线（估算 ÷ 每步预算）', 'compactWatermark', 0.3, 0.98, 'huanqi_compact_mark')
        this.ratioRow('每次压掉的比例', 'compactRatio', 0.2, 0.85, 'huanqi_ratio')
        this.numRow('压缩时原样保留的最近帧数（2～60）', 'keepTailFrames', 'huanqi_tail')
      }
      if (this.fieldName.length > 0) {
        Text(`${this.fieldName}：${this.fieldDetail}`)
          .fontSize(12)
          .fontColor(this.p.err)
          .id('huanqi_field_error')
      }
      if (this.huanqiError.length > 0) {
        Text(this.huanqiError)
          .fontSize(12)
          .fontColor(this.p.err)
          .id('huanqi_error')
      }
      if (this.huanqiNotice.length > 0) {
        Text(this.huanqiNotice)
          .fontSize(12)
          .fontColor(this.p.ok)
          .id('huanqi_notice')
      }
      Row({ space: 8 }) {
        Button(this.saving ? '正在保存…' : '保存生效')
          .fontSize(14)
          .height(36)
          .backgroundColor(this.p.accentPrimary)
          .fontColor(this.p.onAccent)
          .enabled(!this.saving && this.cardDirty())
          .onClick(() => {
            this.saveCard();
          })
          .id('huanqi_save')
        // 只恢复这张卡上的项；主动想起、步数上限这些别处管的设置保持原样
        Button('恢复推荐默认')
          .fontSize(14)
          .height(36)
          .backgroundColor(this.p.surface2)
          .fontColor(this.p.textPrimary)
          .enabled(!this.saving && !this.atDefaults())
          .onClick(() => {
            this.restoreDefaults();
          })
          .id('huanqi_defaults')
      }
    }
    .alignItems(HorizontalAlign.Start)
    .width('100%')
    .padding(12)
    .backgroundColor(this.p.surface1)
    .borderRadius(this.p.cardRadius)
    .id('huanqi_card')
  }

  @Builder
  recallCard() {
    Column({ space: 8 }) {
      Text('主动想起')
        .fontSize(15)
        .fontWeight(FontWeight.Medium)
        .fontColor(this.p.textPrimary)
      Row({ space: 8 }) {
        Column({ space: 2 }) {
          Text('聊着聊着想起旧事')
            .fontSize(14)
            .fontColor(this.p.textPrimary)
          Text(`你每说一句，先拿这句话查一遍记忆。同一个话题聊满 ${this.saved.recallDwellTurns} 轮、又找到足够贴近的一条，` +
            '就把它带进这一轮的上下文；对话页上会出现一条线索，点开能看原文。' +
            `每轮最多想起一条，同一条 ${this.saved.recallCooldownTurns} 轮内不再提。`)
            .fontSize(12)
            .fontColor(this.p.textMuted)
            .id('recall_desc')
        }
        .alignItems(HorizontalAlign.Start)
        .layoutWeight(1)
        Toggle({ type: ToggleType.Switch, isOn: $$this.recallOn })
          .enabled(!this.saving)
          .onChange((v: boolean) => {
            this.toggleRecall(v);
          })
          .id('recall_switch')
      }
      .width('100%')
      Text('想起的那条会随这一轮一起发给模型服务。')
        .fontSize(11)
        .fontColor(this.p.textMuted)
      if (this.recallNotice.length > 0) {
        Text(this.recallNotice)
          .fontSize(12)
          .fontColor(this.p.ok)
          .id('recall_notice')
      }
      if (this.recallError.length > 0) {
        Text(this.recallError)
          .fontSize(12)
          .fontColor(this.p.err)
          .id('recall_error')
      }
    }
    .alignItems(HorizontalAlign.Start)
    .width('100%')
    .padding(12)
    .backgroundColor(this.p.surface1)
    .borderRadius(this.p.cardRadius)
    // recall_card 是对话页线索卡的 id（同安卓 testTag），这里另起名
    .id('recall_settings_card')
  }

  build() {
    Column({ space: 12 }) {
      if (this.loaded) {
        this.huanqiCard()
        this.recallCard()
      } else if (this.huanqiError.length > 0) {
        Text(this.huanqiError)
          .fontSize(12)
          .fontColor(this.p.err)
          .id('huanqi_load_error')
      }
    }
    .width('100%')
  }
}
