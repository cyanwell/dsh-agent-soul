// 远程回合的审批卡和提问卡（UI-CONTRACT §1.18 E，照安卓 ui/remote/RemoteCards.kt）。
// - 审批：只有「允许一次」「拒绝」，不给「总是允许 / 总是拒绝」（那会改电脑端的策略，只能在电脑上点）。
// - 提问：form 模式按平铺的受限 JSON Schema 画表单（解析和校验在 RemoteForm.ets），先在本地校验再交给引擎，
//   引擎还会再校验一遍；url 模式先给用户看主机名和完整网址，同意并二次确认后才用系统浏览器打开
//   （startAbility + ohos.want.action.viewData），不用 Web 组件，也不预取。
// 一个页面里可能同时挂几张卡：控件 id 带调用方给的后缀（第一张不带，和安卓 testTag 同名）。
import common from '@ohos.app.ability.common';
import Want from '@ohos.app.ability.Want';
import promptAction from '@ohos.promptAction';
import { ElicitReply, RemoteElicitationInfo, RemotePermissionInfo } from '../../engine/EngineApi';
import { Palette, paletteFor } from '../../common/Theme';
import { MemBadge, MemChip } from '../ledger/MemWidgets';
import { mixColor } from '../Widgets';
import {
  ElicitUrl,
  FieldType,
  FormChoice,
  FormField,
  MODE_FORM,
  MODE_URL,
  RemoteFormState,
  fieldHint,
  parseElicitUrl,
  rangeHint
} from './RemoteForm';
import { toolKindLabel } from './RemoteTimelineItems';

@Extend(Button)
function cardButton(bg: string, fg: string) {
  .backgroundColor(bg)
  .fontColor(fg)
  .fontSize(13)
  .height(34)
  .margin({ right: 8, bottom: 6 })
}

// —— 审批卡 ——

/**
 * 远程审批卡。点了任一按钮就先把两个按钮都置灰（防连点），卡片由状态中心收起。
 * onAnswer：true = 允许一次；false = 拒绝（对方没给「拒绝一次」时，引擎改走「停下这一轮」）。
 * canLocate：有 toolKey 且时间线里找得到那一项，给「看是哪一步」（onLocate 滚过去）。
 */
@Component
export struct RemotePermissionCard {
  @StorageProp('isDark') isDark: boolean = false;
  @StorageProp('themeId') themeId: string = '';
  request: RemotePermissionInfo = { requestKey: '', title: '', canAllow: false, canReject: false };
  @Prop canLocate: boolean = false;
  @Prop tagSuffix: string = '';
  @State answered: boolean = false;
  onAnswer: (allow: boolean) => void = (allow: boolean) => {};
  onLocate: () => void = () => {};

  get p(): Palette {
    return paletteFor(this.isDark, this.themeId);
  }

  high(): boolean {
    return this.request.level === 'L3';
  }

  accent(): string {
    return this.high() ? this.p.err : this.p.warn;
  }

  levelColor(level: string): string {
    if (level === 'L3') {
      return this.p.err;
    }
    if (level === 'L2') {
      return this.p.warn;
    }
    if (level === 'L1') {
      return this.p.accentSecondary;
    }
    return this.p.textMuted;
  }

  levelText(level: string): string {
    return level === 'L3' ? 'L3 高风险' : level;
  }

  build() {
    Column({ space: 6 }) {
      Flex({ wrap: FlexWrap.Wrap, alignItems: ItemAlign.Center }) {
        MemBadge({ text: '电脑上的灵魂要你批准', badgeColor: this.accent() })
        // 第三方 agent 不给等级（level 为空）：照常显示，只是没有这个徽章
        if (this.request.level !== undefined) {
          MemBadge({
            text: this.levelText(this.request.level ?? ''),
            badgeColor: this.levelColor(this.request.level ?? ''),
            badgeId: `remote_permission_level${this.tagSuffix}`
          })
        }
        if (this.request.toolKind !== undefined) {
          MemBadge({
            text: toolKindLabel(this.request.toolKind ?? ''),
            badgeColor: this.p.accentSecondary,
            badgeId: `remote_permission_kind${this.tagSuffix}`
          })
        }
      }
      Text(this.request.title)
        .fontSize(15)
        .fontWeight(FontWeight.Bold)
        .fontColor(this.p.textPrimary)
        .id(`remote_permission_title${this.tagSuffix}`)
      if (this.high()) {
        Text('L3：高风险操作，看清楚再批。')
          .fontSize(13)
          .fontWeight(FontWeight.Bold)
          .fontColor(this.p.err)
      }
      Flex({ wrap: FlexWrap.Wrap, alignItems: ItemAlign.Center }) {
        Button('允许一次')
          .cardButton(this.p.accentPrimary, this.p.onAccent)
          .enabled(this.request.canAllow && !this.answered)
          .opacity(this.request.canAllow && !this.answered ? 1 : 0.45)
          .onClick(() => {
            this.answered = true;
            this.onAnswer(true);
          })
          .id(`remote_allow${this.tagSuffix}`)
        Button(this.request.canReject ? '拒绝' : '拒绝并停下这一轮')
          .cardButton(this.p.surface2, this.request.canReject ? this.p.textPrimary : (this.answered ? this.p.textMuted : this.p.err))
          .enabled(!this.answered)
          .opacity(!this.answered ? 1 : 0.45)
          .onClick(() => {
            this.answered = true;
            this.onAnswer(false);
          })
          .id(`remote_reject${this.tagSuffix}`)
        if (this.canLocate) {
          Button('看是哪一步')
            .cardButton(this.p.surface1, this.p.accentPrimary)
            .onClick(() => {
              this.onLocate();
            })
            .id(`remote_locate_tool${this.tagSuffix}`)
        }
      }
      if (!this.request.canAllow) {
        Text('对方没给「允许一次」选项：只能拒绝，或者到电脑上处理。')
          .fontSize(11)
          .fontColor(this.p.textMuted)
          .id(`remote_allow_note${this.tagSuffix}`)
      }
      if (!this.request.canReject) {
        Text('对方没给「拒绝一次」选项：在这里拒绝会停下这一轮（和点「停止」一样）。')
          .fontSize(11)
          .fontColor(this.p.warn)
          .id(`remote_reject_note${this.tagSuffix}`)
      }
      Text('「总是允许 / 总是拒绝」会改电脑端的策略，只能在电脑上点。')
        .fontSize(11)
        .fontColor(this.p.textMuted)
    }
    .alignItems(HorizontalAlign.Start)
    .width('100%')
    .padding({ left: 15, right: 12, top: 10, bottom: 10 })
    .backgroundColor(mixColor(this.p.surface1, this.accent(), this.high() ? 0.14 : (this.p.isLight ? 0.06 : 0.09)))
    .borderRadius(10)
    .border({
      width: { left: this.high() ? 4 : 3, top: this.high() ? 1.5 : 0, right: this.high() ? 1.5 : 0, bottom: this.high() ? 1.5 : 0 },
      color: this.accent(),
      radius: 10
    })
    .id(`remote_permission${this.tagSuffix}`)
  }
}

// —— 提问卡 ——

/**
 * 远程提问卡（form / url 两种模式）。
 * onAnswer：用户点了提交 / 同意并打开（Accept）、拒绝（Decline）、取消（Cancel）。表单模式 Accept 时带 contentJson。
 * errorText：上一次答复失败的说明（比如引擎报 REMOTE_FORM_INVALID）：卡片留着，写在按钮上面，改好可以再交。
 * answering：答复正在送出，按钮置灰防连点。
 * form：表单的填写状态。页面按 requestKey 留着它（卡片在列表里滚出屏幕再滚回来，填的东西不丢）。
 */
@Component
export struct RemoteElicitationCard {
  @StorageProp('isDark') isDark: boolean = false;
  @StorageProp('themeId') themeId: string = '';
  request: RemoteElicitationInfo = { requestKey: '', message: '', mode: '' };
  form: RemoteFormState = new RemoteFormState(null);
  @Prop errorText: string = '';
  @Prop answering: boolean = false;
  @Prop tagSuffix: string = '';
  /** 表单改一次加一：读表单值的地方先读它，改了就重画。 */
  @State formRev: number = 0;
  /** url 模式的二次确认。 */
  @State consent: boolean = false;
  onAnswer: (action: ElicitReply, contentJson: string | null) => void = (action: ElicitReply, contentJson: string | null) => {};
  private elicitLink: ElicitUrl = parseElicitUrl('');

  get p(): Palette {
    return paletteFor(this.isDark, this.themeId);
  }

  aboutToAppear(): void {
    this.elicitLink = parseElicitUrl(this.request.url);
  }

  isForm(): boolean {
    return this.request.mode === MODE_FORM;
  }

  isUrl(): boolean {
    return this.request.mode === MODE_URL;
  }

  // —— 读表单（先读 formRev 建立依赖） ——

  textOf(name: string): string {
    if (this.formRev < 0) {
      return '';
    }
    return this.form.texts.get(name) ?? '';
  }

  boolOf(name: string): boolean {
    if (this.formRev < 0) {
      return false;
    }
    return this.form.bools.get(name) === true;
  }

  isPicked(f: FormField, value: string): boolean {
    if (this.formRev < 0) {
      return false;
    }
    return this.form.picked(f, value);
  }

  errorOf(name: string): string {
    if (this.formRev < 0) {
      return '';
    }
    return this.form.errors.get(name) ?? '';
  }

  errorCount(): number {
    return this.formRev >= 0 ? this.form.errors.size : 0;
  }

  touched(): void {
    this.formRev += 1;
  }

  schemaTitle(): string {
    const s = this.form.schema;
    return s !== null && s.title !== null ? s.title : '';
  }

  schemaDescription(): string {
    const s = this.form.schema;
    return s !== null && s.description !== null ? s.description : '';
  }

  schemaFields(): FormField[] {
    const s = this.form.schema;
    return s !== null ? s.fields : [];
  }

  hostText(): string {
    return this.elicitLink.host !== null ? this.elicitLink.host : '';
  }

  /** 编码后的主机名和原样的不一样（国际化域名）时给出编码后的；一样或转不了给空串。 */
  asciiHostNote(): string {
    const a = this.elicitLink.asciiHost;
    const h = this.elicitLink.host;
    return a !== null && h !== null && a !== h.toLowerCase() ? a : '';
  }

  labelText(f: FormField): string {
    return f.description !== null ? f.description : '';
  }

  submitForm(): void {
    const json = this.form.submit();
    this.touched();
    if (json !== null) {
      this.onAnswer(ElicitReply.Accept, json);
    }
  }

  /** 用系统浏览器打开（只给 http(s)）。打开了才算同意；没有能打开网址的应用就不答，卡片留着。 */
  async openLink(): Promise<void> {
    this.consent = false;
    const target = this.elicitLink.link;
    let ok = false;
    try {
      const ctx = getContext(this) as common.UIAbilityContext;
      const want: Want = { action: 'ohos.want.action.viewData', entities: ['entity.system.browsable'], uri: target };
      await ctx.startAbility(want);
      ok = true;
    } catch (e) {
      console.warn(`AgentSoul 打开网址出错：${(e as Error).message}`);
    }
    if (ok) {
      this.onAnswer(ElicitReply.Accept, null);
    } else {
      promptAction.showToast({ message: '没找到能打开网址的浏览器' });
    }
  }

  /** 字段名（必填带红色 *）和说明。 */
  @Builder
  fieldLabel(f: FormField) {
    Row({ space: 2 }) {
      Text(f.label)
        .fontSize(15)
        .fontWeight(FontWeight.Medium)
        .fontColor(this.p.textPrimary)
      if (f.required) {
        Text('*')
          .fontSize(15)
          .fontWeight(FontWeight.Bold)
          .fontColor(this.p.err)
      }
    }
    if (this.labelText(f).length > 0) {
      Text(this.labelText(f))
        .fontSize(11)
        .fontColor(this.p.textMuted)
    }
  }

  /** 表单的一项。输入控件的 id 是 `remote_field_<字段名>`；选项是 `remote_field_<字段名>_<值>`（再带卡片后缀）。 */
  @Builder
  fieldView(f: FormField) {
    if (f.type === FieldType.Text || f.type === FieldType.Number || f.type === FieldType.Integer) {
      Column({ space: 4 }) {
        Text(f.required ? `${f.label} *` : f.label)
          .fontSize(13)
          .fontColor(this.errorOf(f.name).length > 0 ? this.p.err : this.p.textSecondary)
        // 普通文字可以多行；有格式要求的、数字都是单行
        if (f.type === FieldType.Text && f.format === null) {
          TextArea({ text: this.textOf(f.name) })
            .constraintSize({ maxHeight: 120 })
            .enabled(!this.answering)
            .onChange((v: string) => {
              this.form.setText(f.name, v);
              this.touched();
            })
            .id(`remote_field_${f.name}${this.tagSuffix}`)
        } else {
          TextInput({ text: this.textOf(f.name) })
            .type(f.type === FieldType.Integer ? InputType.Number :
              (f.type === FieldType.Number ? InputType.NUMBER_DECIMAL : (f.format === 'email' ? InputType.Email : InputType.Normal)))
            .enabled(!this.answering)
            .onChange((v: string) => {
              this.form.setText(f.name, v);
              this.touched();
            })
            .id(`remote_field_${f.name}${this.tagSuffix}`)
        }
        if (this.errorOf(f.name).length > 0) {
          Text(this.errorOf(f.name))
            .fontSize(11)
            .fontColor(this.p.err)
        } else if (fieldHint(f) !== null) {
          Text(fieldHint(f) ?? '')
            .fontSize(11)
            .fontColor(this.p.textMuted)
        }
      }
      .alignItems(HorizontalAlign.Start)
      .width('100%')
    } else if (f.type === FieldType.Choice || f.type === FieldType.Multi) {
      Column({ space: 4 }) {
        this.fieldLabel(f)
        Flex({ wrap: FlexWrap.Wrap }) {
          ForEach(f.choices, (c: FormChoice) => {
            MemChip({
              label: c.label,
              selected: this.isPicked(f, c.value),
              off: this.answering,
              chipId: `remote_field_${f.name}_${c.value}${this.tagSuffix}`,
              onTap: () => {
                this.form.pick(f, c.value);
                this.touched();
              }
            })
          }, (c: FormChoice) => c.value)
        }
        if (this.errorOf(f.name).length > 0) {
          Text(this.errorOf(f.name))
            .fontSize(11)
            .fontColor(this.p.err)
        } else if (f.type === FieldType.Multi && rangeHint(f) !== null) {
          Text(rangeHint(f) ?? '')
            .fontSize(11)
            .fontColor(this.p.textMuted)
        }
      }
      .alignItems(HorizontalAlign.Start)
      .width('100%')
      .id(`remote_field_${f.name}${this.tagSuffix}`)
    } else if (f.type === FieldType.Boolean) {
      Row({ space: 8 }) {
        Column({ space: 2 }) {
          this.fieldLabel(f)
        }
        .alignItems(HorizontalAlign.Start)
        .layoutWeight(1)
        Toggle({ type: ToggleType.Switch, isOn: this.boolOf(f.name) })
          .enabled(!this.answering)
          .onChange((on: boolean) => {
            this.form.setBool(f.name, on);
            this.touched();
          })
          .id(`remote_field_${f.name}${this.tagSuffix}`)
      }
      .width('100%')
    } else {
      Column({ space: 2 }) {
        this.fieldLabel(f)
        Text('这一项的类型手机上填不了' + (f.required ? '（必填：只能拒绝、取消，或者到电脑上答）' : '（选填，不填就是）'))
          .fontSize(13)
          .fontColor(this.p.warn)
        if (this.errorOf(f.name).length > 0) {
          Text(this.errorOf(f.name))
            .fontSize(11)
            .fontColor(this.p.err)
        }
      }
      .alignItems(HorizontalAlign.Start)
      .width('100%')
      .id(`remote_field_${f.name}${this.tagSuffix}`)
    }
  }

  @Builder
  formBody() {
    if (this.form.schema === null) {
      Text('表单格式看不懂：只能拒绝或取消，或者到电脑上答。')
        .fontSize(13)
        .fontColor(this.p.err)
        .id(`remote_form_unreadable${this.tagSuffix}`)
    } else {
      Column({ space: 10 }) {
        if (this.schemaTitle().length > 0) {
          Text(this.schemaTitle())
            .fontSize(15)
            .fontWeight(FontWeight.Medium)
            .fontColor(this.p.textPrimary)
        }
        if (this.schemaDescription().length > 0) {
          Text(this.schemaDescription())
            .fontSize(13)
            .fontColor(this.p.textSecondary)
        }
        if (this.schemaFields().length === 0) {
          Text('这张表没有要填的项，点「提交」就是同意。')
            .fontSize(13)
            .fontColor(this.p.textSecondary)
        }
        ForEach(this.schemaFields(), (f: FormField) => {
          this.fieldView(f)
        }, (f: FormField) => f.name)
        if (this.schemaFields().some((f: FormField) => f.required)) {
          Text('带 * 的是必填项。看一遍、改好再提交。')
            .fontSize(11)
            .fontColor(this.p.textMuted)
        }
        if (this.errorCount() > 0) {
          Text(`有 ${this.errorCount()} 项要改，改好再提交（没有发出去）。`)
            .fontSize(13)
            .fontColor(this.p.err)
            .id(`remote_form_errors${this.tagSuffix}`)
        }
      }
      .alignItems(HorizontalAlign.Start)
      .width('100%')
    }
  }

  /** url 模式：主机名醒目、完整网址照原样；不是 http(s) 的不给打开。只是文字，不预取。 */
  @Builder
  urlBody() {
    Column({ space: 4 }) {
      Text('要打开的网站')
        .fontSize(11)
        .fontColor(this.p.textMuted)
      Text(this.hostText().length > 0 ? this.hostText() : '（看不出主机名）')
        .fontSize(18)
        .fontWeight(FontWeight.Bold)
        .fontColor(this.elicitLink.openable() ? this.p.textPrimary : this.p.err)
        .id(`remote_url_host${this.tagSuffix}`)
      // 国际化域名：给出编码后的样子，提防长得像的仿冒网站
      if (this.asciiHostNote().length > 0) {
        Text(`主机名里有非英文字符，编码后是 ${this.asciiHostNote()}，留意长得像的仿冒网站。`)
          .fontSize(13)
          .fontColor(this.p.warn)
      }
      if (this.elicitLink.hasUserInfo) {
        Text('网址里带了「@」前面的一段：真正打开的是上面这个主机。')
          .fontSize(13)
          .fontColor(this.p.warn)
      }
      Text(this.elicitLink.link.length > 0 ? this.elicitLink.link : '（没给网址）')
        .fontSize(12)
        .fontFamily('monospace')
        .fontColor(this.p.textPrimary)
        .copyOption(CopyOptions.LocalDevice)
        .id(`remote_url_full${this.tagSuffix}`)
      if (!this.elicitLink.openable()) {
        Text('这不是 http(s) 网页地址，手机不打开。')
          .fontSize(13)
          .fontColor(this.p.err)
      } else if (!this.elicitLink.secure()) {
        Text('不是 https：传输不加密。')
          .fontSize(13)
          .fontColor(this.p.warn)
      }
      Text('同意后用系统浏览器打开，不在 App 里打开，也不会预先加载。')
        .fontSize(11)
        .fontColor(this.p.textMuted)
    }
    .alignItems(HorizontalAlign.Start)
    .width('100%')
  }

  /** url 模式的二次确认（安卓是 AlertDialog；这里画在卡片里，控件好认）。 */
  @Builder
  consentPanel() {
    Column({ space: 6 }) {
      Text(`用浏览器打开 ${this.hostText()}？`)
        .fontSize(16)
        .fontWeight(FontWeight.Bold)
        .fontColor(this.p.textPrimary)
      Text('会用系统浏览器打开这个主机：')
        .fontSize(15)
        .fontColor(this.p.textPrimary)
      Text(this.hostText())
        .fontSize(16)
        .fontWeight(FontWeight.Medium)
        .fontColor(this.p.textPrimary)
      Text(this.elicitLink.link)
        .fontSize(12)
        .fontFamily('monospace')
        .fontColor(this.p.textSecondary)
      Text('不在 App 里打开。网页那边办完以后，电脑会自己收到结果。')
        .fontSize(13)
        .fontColor(this.p.textSecondary)
      Row() {
        Button('打开')
          .cardButton(this.p.accentPrimary, this.p.onAccent)
          .onClick(() => {
            this.openLink();
          })
          .id(`remote_url_open${this.tagSuffix}`)
        Button('算了')
          .cardButton(this.p.surface2, this.p.textPrimary)
          .onClick(() => {
            this.consent = false;
          })
          .id(`remote_url_back${this.tagSuffix}`)
      }
    }
    .alignItems(HorizontalAlign.Start)
    .width('100%')
    .padding(10)
    .backgroundColor(this.p.surface0)
    .borderRadius(10)
    .border({ width: 1, color: this.p.accentPrimary, radius: 10 })
    .id(`remote_url_confirm${this.tagSuffix}`)
  }

  build() {
    Column({ space: 8 }) {
      MemBadge({
        text: this.isUrl() ? '电脑上的灵魂想让你打开一个网页' : '电脑上的灵魂在问你',
        badgeColor: this.p.accentPrimary
      })
      if (this.request.message.trim().length > 0) {
        Text(this.request.message)
          .fontSize(15)
          .fontColor(this.p.textPrimary)
          .id(`remote_elicit_message${this.tagSuffix}`)
      }
      if (this.isForm()) {
        this.formBody()
      } else if (this.isUrl()) {
        this.urlBody()
      } else {
        Text(`手机看不懂这种提问（${this.request.mode}）：只能拒绝或取消，或者到电脑上答。`)
          .fontSize(13)
          .fontColor(this.p.warn)
      }
      if (this.errorText.length > 0) {
        Text(this.errorText)
          .fontSize(13)
          .fontColor(this.p.err)
          .id(`remote_elicit_error${this.tagSuffix}`)
      }
      if (this.consent && this.elicitLink.openable()) {
        this.consentPanel()
      }
      Flex({ wrap: FlexWrap.Wrap, alignItems: ItemAlign.Center }) {
        if (this.isForm()) {
          // 本地先校验，不合格就不发，错误挂到各字段上
          Button('提交')
            .cardButton(this.p.accentPrimary, this.p.onAccent)
            .enabled(!this.answering && this.form.schema !== null)
            .opacity(!this.answering && this.form.schema !== null ? 1 : 0.45)
            .onClick(() => {
              this.submitForm();
            })
            .id(`remote_elicit_accept${this.tagSuffix}`)
        }
        if (this.isUrl()) {
          Button('同意并打开')
            .cardButton(this.p.accentPrimary, this.p.onAccent)
            .enabled(!this.answering && this.elicitLink.openable())
            .opacity(!this.answering && this.elicitLink.openable() ? 1 : 0.45)
            .onClick(() => {
              this.consent = true;
            })
            .id(`remote_url_consent${this.tagSuffix}`)
        }
        Button('拒绝')
          .cardButton(this.p.surface2, this.p.textPrimary)
          .enabled(!this.answering)
          .onClick(() => {
            this.onAnswer(ElicitReply.Decline, null);
          })
          .id(`remote_elicit_decline${this.tagSuffix}`)
        Button('取消')
          .cardButton(this.p.surface1, this.p.accentPrimary)
          .enabled(!this.answering)
          .onClick(() => {
            this.onAnswer(ElicitReply.Cancel, null);
          })
          .id(`remote_elicit_cancel${this.tagSuffix}`)
      }
      Text('拒绝＝明确不给；取消＝这次先不答。')
        .fontSize(11)
        .fontColor(this.p.textMuted)
    }
    .alignItems(HorizontalAlign.Start)
    .width('100%')
    .padding({ left: 15, right: 12, top: 10, bottom: 10 })
    .backgroundColor(mixColor(this.p.surface1, this.p.accentPrimary, this.p.isLight ? 0.05 : 0.08))
    .borderRadius(10)
    .border({ width: { left: 3 }, color: this.p.accentPrimary, radius: 10 })
    .id(`remote_elicitation${this.tagSuffix}`)
  }
}
