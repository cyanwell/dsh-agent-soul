// 模型与供应商（同安卓 ui/providers/ProvidersScreen.kt）：内置供应商、自定义供应商（openai / anthropic / gemini 三种协议）、
// 存 / 清 key、测试连接、探测模型、点一个模型选用（模型支持思考时再给一排思考挡位）。
// key 只在输入框里待到提交，提交后立刻清空，不留存。
// 一个面板里切换「列表 / 详情 / 表单」三种视图，首启向导和设置页都直接嵌这个面板。
import {
  EngineApi,
  KeyStatus,
  ModelProfileInfo,
  PROVIDER_PROTOCOLS,
  ProviderDraft,
  ProviderItem,
  Readiness,
  describeError,
  effortChoices,
  protocolLabel,
  reasoningEffortLabel
} from '../engine/EngineApi';
import { getEngine } from '../engine/EngineHolder';
import { deriveProviderId, keyLabel, validProviderId } from '../common/Logic';
import { Palette, paletteFor } from '../common/Theme';
import { ErrorLine } from './Widgets';

@Extend(Button)
function primaryButton(p: Palette) {
  .backgroundColor(p.accentPrimary)
  .fontColor(p.onAccent)
  .fontSize(14)
  .height(36)
}

@Extend(Button)
function plainButton(p: Palette) {
  .backgroundColor(p.surface2)
  .fontColor(p.textPrimary)
  .fontSize(13)
  .height(34)
}

const EMPTY_READINESS: Readiness = { ready: false, provider: '', model: '' };

const EMPTY_PROVIDER: ProviderItem = {
  id: '', name: '', proto: '', protocolSupported: false, baseUrl: '', defaultModel: '',
  models: [], keyStatus: KeyStatus.Missing, active: false, custom: false
};

@Component
export struct ProvidersPanel {
  @StorageProp('isDark') isDark: boolean = false;
  @StorageProp('themeId') themeId: string = '';
  @State providers: ProviderItem[] = [];
  @State readiness: Readiness = EMPTY_READINESS;
  @State readinessLoaded: boolean = false;
  @State notice: string = '';
  @State error: string = '';
  @State working: boolean = false;
  @State probed: string[] = [];
  @State probedFor: string = '';
  /** 详情页看的是哪个供应商；空串是列表。 */
  @State selectedId: string = '';
  /** 表单：'' 不显示，'add' 添加，'edit' 编辑 selectedId。 */
  @State formMode: string = '';
  @State keyInput: string = '';
  @State filter: string = '';
  @State confirmDelete: boolean = false;
  @State formName: string = '';
  /** 表单里选的协议：openai / anthropic / gemini。 */
  @State formProto: string = 'openai';
  @State formUrl: string = '';
  @State formModel: string = '';
  @State formKey: string = '';
  @State formId: string = '';
  @State formIdTouched: boolean = false;
  /** 正在使用的模型能选的思考挡位（off 打头）；模型不支持思考时为空，不显示。 */
  @State efforts: string[] = [];
  /** efforts 是哪个「供应商|模型」的。 */
  @State effortsFor: string = '';
  private engine: EngineApi = getEngine();

  get p(): Palette {
    return paletteFor(this.isDark, this.themeId);
  }

  aboutToAppear(): void {
    this.reload();
  }

  // —— 逻辑 ——

  async load(): Promise<void> {
    this.providers = await this.engine.providers();
    const s = await this.engine.status();
    this.readiness = s.llm;
    this.readinessLoaded = true;
  }

  async reload(): Promise<void> {
    try {
      await this.load();
    } catch (e) {
      this.error = describeError(e as Error);
    }
  }

  /** 做一件事：先显示进度，成功显示结果；失败清掉进度、显示错误。 */
  async run(progress: string, body: () => Promise<string>): Promise<void> {
    this.notice = progress;
    this.error = '';
    this.working = true;
    try {
      this.notice = await body();
    } catch (e) {
      this.notice = '';
      this.error = describeError(e as Error);
    }
    this.working = false;
  }

  findProvider(id: string): ProviderItem | undefined {
    return this.providers.find((x: ProviderItem) => x.id === id);
  }

  /** 详情页里一律用 cur() 现取（@Builder 参数按值传，存 key 之后状态不会刷新）。 */
  cur(): ProviderItem {
    const pv = this.selected();
    return pv !== undefined ? pv : EMPTY_PROVIDER;
  }

  selected(): ProviderItem | undefined {
    return this.findProvider(this.selectedId);
  }

  saveKey(id: string): void {
    // key 只在输入框里待到提交：交出去就清空
    const k = this.keyInput;
    this.keyInput = '';
    this.run('', async (): Promise<string> => {
      await this.engine.setApiKey(id, k);
      await this.load();
      return 'key 已加密保存（只存加密后的密文）';
    });
  }

  clearKey(id: string): void {
    this.run('', async (): Promise<string> => {
      await this.engine.clearApiKey(id);
      await this.load();
      return '已清除 key';
    });
  }

  test(id: string): void {
    this.run('正在测试连接……', async (): Promise<string> => {
      const c = await this.engine.testProvider(id);
      return `连接正常：${c.model} 回复「${c.replyPreview.trim()}」，用时 ${c.latencyMs} 毫秒`;
    });
  }

  probe(pv: ProviderItem): void {
    this.run('正在探测模型……', async (): Promise<string> => {
      const r = await this.engine.probeModels(pv);
      if (r.ok) {
        this.probed = r.models;
        this.probedFor = pv.id;
        return `探测到 ${r.models.length} 个模型，点一个就会选用`;
      }
      const hint = r.hint !== undefined ? `（${r.hint}）` : '';
      return `探测没成功：${r.error ?? '原因不明'}${hint}`;
    });
  }

  /** 取模型能力；取不到（模型名不合规之类）当作不支持思考，不报错。 */
  async profileFor(id: string, model: string): Promise<ModelProfileInfo | null> {
    try {
      return await this.engine.modelProfile(id, model);
    } catch (e) {
      return null;
    }
  }

  /**
   * 点一个模型选用：模型支持思考就带上挡位（还是这个模型就沿用当前挡位，否则用模型的默认挡位），
   * 不支持就传 null（不发思考参数）。选完显示这个模型能选的挡位。
   */
  select(id: string, model: string): void {
    this.run('', async (): Promise<string> => {
      const prof = await this.profileFor(id, model);
      const choices: string[] = prof !== null ? effortChoices(prof) : [];
      let effort: string | null = null;
      if (prof !== null && choices.length > 0) {
        const same = this.readiness.provider === id && this.readiness.model === model;
        const cur = same ? this.readiness.reasoningEffort : undefined;
        effort = cur !== undefined && choices.includes(cur) ? cur : prof.defaultReasoningEffort;
      }
      const r = await this.engine.selectModel(id, model, effort);
      this.efforts = choices;
      this.effortsFor = `${id}|${model}`;
      await this.load();
      const pv = this.findProvider(id);
      const name = pv !== undefined ? pv.name : id;
      const thinking = effort !== null ? ` · 思考：${reasoningEffortLabel(effort)}` : '';
      if (r.ready) {
        return `已选用：${name} / ${r.model}${thinking}`;
      }
      return `已选用，但还不能用：${r.reason ?? '没配好'}`;
    });
  }

  /** 换思考挡位：同一个模型再选一次，带上新挡位。 */
  setEffort(effort: string): void {
    const id = this.cur().id;
    const model = this.readiness.model;
    this.run('', async (): Promise<string> => {
      const r = await this.engine.selectModel(id, model, effort);
      await this.load();
      if (r.ready) {
        return `思考强度：${reasoningEffortLabel(effort)}`;
      }
      return `已改，但还不能用：${r.reason ?? '没配好'}`;
    });
  }

  /** 打开正在使用的供应商时，取一次当前模型能选的挡位。 */
  loadEfforts(pv: ProviderItem): void {
    const model = this.readiness.model;
    if (!pv.active || model.length === 0) {
      this.efforts = [];
      this.effortsFor = '';
      return;
    }
    this.profileFor(pv.id, model).then((prof: ModelProfileInfo | null) => {
      this.efforts = prof !== null ? effortChoices(prof) : [];
      this.effortsFor = `${pv.id}|${model}`;
    });
  }

  /** 挡位那一排显示不显示：只在正在使用的供应商、当前模型支持思考时显示。 */
  showEfforts(): boolean {
    const pv = this.cur();
    return pv.active && this.efforts.length > 0 && this.effortsFor === `${pv.id}|${this.readiness.model}`;
  }

  remove(id: string): void {
    this.confirmDelete = false;
    this.selectedId = '';
    this.run('', async (): Promise<string> => {
      await this.engine.removeProvider(id);
      await this.load();
      return '已删除（它保存的 key 一起删了）';
    });
  }

  openForm(mode: string): void {
    this.formMode = mode;
    this.formKey = '';
    const pv = this.selected();
    if (mode === 'edit' && pv !== undefined) {
      this.formName = pv.name;
      this.formProto = PROVIDER_PROTOCOLS.includes(pv.proto) ? pv.proto : 'openai';
      this.formUrl = pv.baseUrl;
      this.formModel = pv.defaultModel;
      this.formId = pv.id;
      this.formIdTouched = true;
    } else {
      this.formName = '';
      this.formProto = 'openai';
      this.formUrl = '';
      this.formModel = '';
      this.formId = '';
      this.formIdTouched = false;
    }
  }

  /** 表单说明随协议变；「局域网 Ollama 免 key」只在 openai 下说。 */
  formIntro(): string {
    if (this.formProto === 'anthropic') {
      return '走 Anthropic Messages 接口：Claude 官方、DeepSeek 的 Anthropic 接口，或者支持这个接口的中转站。';
    }
    if (this.formProto === 'gemini') {
      return '走 Gemini 接口：Gemini 官方，或者支持这个接口的中转站。';
    }
    return '任何 OpenAI 兼容的地址都行：中转站、公司网关、自建服务；局域网里的 Ollama 也行，免 key。';
  }

  urlPlaceholder(): string {
    if (this.formProto === 'anthropic') {
      return 'Base URL，如 https://api.anthropic.com';
    }
    if (this.formProto === 'gemini') {
      return 'Base URL，如 https://generativelanguage.googleapis.com/v1beta';
    }
    return 'Base URL，如 https://relay.example.com/v1';
  }

  modelPlaceholder(): string {
    if (this.formProto === 'anthropic') {
      return '默认模型，如 claude-haiku-4-5';
    }
    if (this.formProto === 'gemini') {
      return '默认模型，如 gemini-3.8-flash';
    }
    return '默认模型，如 deepseek-v4.1-flash';
  }

  keyPlaceholder(): string {
    if (this.formMode === 'edit') {
      return 'API Key（留空不改）';
    }
    return this.formProto === 'openai' ? 'API Key（本机或局域网地址可以不填）' : 'API Key';
  }

  effectiveId(): string {
    if (this.formIdTouched || this.formMode === 'edit') {
      return this.formId;
    }
    return deriveProviderId(this.formName, this.formUrl, this.providers.map((x: ProviderItem) => x.id));
  }

  urlOk(): boolean {
    const t = this.formUrl.trim().toLowerCase();
    return t.startsWith('http://') || t.startsWith('https://');
  }

  canSave(): boolean {
    return this.formName.trim().length > 0 && this.urlOk() && validProviderId(this.effectiveId()) && !this.working;
  }

  saveForm(): void {
    // key 只在输入框里待到提交：交出去就清空
    const k = this.formKey;
    this.formKey = '';
    const draft: ProviderDraft = {
      id: this.effectiveId().trim(),
      name: this.formName.trim(),
      protocol: this.formProto,
      baseUrl: this.formUrl.trim(),
      model: this.formModel.trim(),
      apiKey: k.length > 0 ? k : undefined
    };
    this.run('', async (): Promise<string> => {
      const v = await this.engine.saveProvider(draft);
      await this.load();
      this.probed = [];
      this.probedFor = '';
      this.formMode = '';
      this.selectedId = v.id;
      return `已保存「${v.name}」。下一步：测试连接，或者探测模型后点一个选用`;
    });
  }

  readinessLine(): string {
    if (!this.readinessLoaded) {
      return '';
    }
    const r = this.readiness;
    const pv = this.findProvider(r.provider);
    const name = pv !== undefined ? pv.name : r.provider;
    if (r.ready) {
      return `正在使用：${name} / ${r.model} · 可以对话`;
    }
    return `正在使用：${name} / ${r.model} · 还不能用：${r.reason ?? '没配好'}`;
  }

  rowSubtitle(pv: ProviderItem): string {
    if (!pv.protocolSupported) {
      return `${pv.proto} 协议手机端还没实现`;
    }
    const using = pv.active ? '使用中 · ' : '';
    const model = pv.defaultModel.length > 0 ? ` · ${pv.defaultModel}` : '';
    return using + keyLabel(pv.keyStatus) + model;
  }

  modelsOf(pv: ProviderItem): string[] {
    if (this.probedFor === pv.id && this.probed.length > 0) {
      return this.probed;
    }
    return pv.models;
  }

  shownModels(pv: ProviderItem): string[] {
    const f = this.filter.trim().toLowerCase();
    const all = this.modelsOf(pv);
    const hit = f.length === 0 ? all : all.filter((m: string) => m.toLowerCase().includes(f));
    return hit.slice(0, 40);
  }

  hiddenCount(pv: ProviderItem): number {
    const f = this.filter.trim().toLowerCase();
    const all = this.modelsOf(pv);
    const hit = f.length === 0 ? all.length : all.filter((m: string) => m.toLowerCase().includes(f)).length;
    return Math.max(0, hit - 40);
  }

  // —— 界面 ——

  @Builder
  providerRow(pv: ProviderItem) {
    Column({ space: 3 }) {
      Text(pv.name)
        .fontSize(15)
        .fontColor(pv.protocolSupported ? this.p.textPrimary : this.p.textMuted)
      Text(this.rowSubtitle(pv))
        .fontSize(12)
        .fontColor(pv.active ? this.p.ok : this.p.textMuted)
    }
    .alignItems(HorizontalAlign.Start)
    .width('100%')
    .padding(12)
    .backgroundColor(this.p.surface1)
    .borderRadius(this.p.cardRadius)
    .onClick(() => {
      this.selectedId = pv.id;
      this.keyInput = '';
      this.filter = '';
      this.confirmDelete = false;
      this.notice = '';
      this.error = '';
      this.loadEfforts(pv);
    })
    .id(`provider_${pv.id}`)
  }

  @Builder
  listView() {
    Column({ space: 8 }) {
      Text('模型供应商快速选型')
        .fontSize(16)
        .fontWeight(FontWeight.Bold)
        .fontColor(this.p.textPrimary)
      Text('点一张卡片看详情、存 key、探测模型。OpenAI 兼容、Anthropic、Gemini 三种协议都能用；中转站、自建服务请加「自定义供应商」，并选对协议。')
        .fontSize(13)
        .fontColor(this.p.textSecondary)
      if (this.readinessLine().length > 0) {
        Text(this.readinessLine())
          .fontSize(13)
          .fontColor(this.readiness.ready ? this.p.ok : this.p.warn)
          .id('providers_readiness')
      }
      Text('内置供应商')
        .fontSize(13)
        .fontColor(this.p.textMuted)
        .margin({ top: 6 })
      ForEach(this.providers.filter((x: ProviderItem) => !x.custom), (pv: ProviderItem) => {
        this.providerRow(pv)
      }, (pv: ProviderItem) => `${pv.id}|${pv.keyStatus}|${pv.active}`)
      Text('自定义供应商')
        .fontSize(13)
        .fontColor(this.p.textMuted)
        .margin({ top: 6 })
      if (this.providers.filter((x: ProviderItem) => x.custom).length === 0) {
        Text('还没有自定义供应商。中转站或自建服务的 Base URL 一般形如 https://relay.example.com/v1。')
          .fontSize(13)
          .fontColor(this.p.textMuted)
      }
      ForEach(this.providers.filter((x: ProviderItem) => x.custom), (pv: ProviderItem) => {
        this.providerRow(pv)
      }, (pv: ProviderItem) => `${pv.id}|${pv.keyStatus}|${pv.active}`)
      Button('＋ 添加自定义供应商')
        .plainButton(this.p)
        .onClick(() => {
          this.openForm('add');
        })
        .id('custom_add')
    }
    .alignItems(HorizontalAlign.Start)
    .width('100%')
  }

  @Builder
  detailView() {
    Column({ space: 8 }) {
      Button('‹ 返回供应商列表')
        .plainButton(this.p)
        .onClick(() => {
          this.selectedId = '';
          this.keyInput = '';
        })
        .id('provider_back')
      Text(`当前选中：${this.cur().name}`)
        .fontSize(16)
        .fontWeight(FontWeight.Bold)
        .fontColor(this.p.textPrimary)
      Text(`地址：${this.cur().baseUrl}`)
        .fontSize(13)
        .fontColor(this.p.textSecondary)
        .copyOption(CopyOptions.LocalDevice)
        .id('provider_url')
      Text('协议：' + (this.cur().protocolSupported ? protocolLabel(this.cur().proto) : `${this.cur().proto}（手机端还没实现）`))
        .fontSize(13)
        .fontColor(this.p.textSecondary)
        .id('provider_protocol')
      Text(keyLabel(this.cur().keyStatus))
        .fontSize(13)
        .fontColor(this.cur().keyStatus === KeyStatus.NeedsReentry ? this.p.warn : this.p.textSecondary)
      if (this.cur().keyStatus !== KeyStatus.NotNeeded) {
        TextInput({
          text: this.keyInput,
          placeholder: this.cur().keyStatus === KeyStatus.Stored ? 'API Key（已保存；重新填会覆盖）' : 'API Key（只存加密后的密文）'
        })
          .type(InputType.Password)
          .onChange((v: string) => {
            this.keyInput = v;
          })
          .id('provider_key')
        Row({ space: 8 }) {
          Button('保存 key')
            .primaryButton(this.p)
            .enabled(this.keyInput.length > 0 && !this.working)
            .onClick(() => {
              this.saveKey(this.cur().id);
            })
            .id('provider_save_key')
          if (this.cur().keyStatus === KeyStatus.Stored || this.cur().keyStatus === KeyStatus.NeedsReentry) {
            Button('清除 key')
              .plainButton(this.p)
              .fontColor(this.p.err)
              .enabled(!this.working)
              .onClick(() => {
                this.clearKey(this.cur().id);
              })
          }
        }
      }
      Row({ space: 8 }) {
        Button('测试连接')
          .plainButton(this.p)
          .enabled(this.cur().protocolSupported && !this.working)
          .onClick(() => {
            this.test(this.cur().id);
          })
          .id('provider_test')
        Button('探测模型')
          .plainButton(this.p)
          .enabled(this.cur().protocolSupported && !this.working)
          .onClick(() => {
            this.probe(this.cur());
          })
          .id('provider_probe')
      }
      if (this.showEfforts()) {
        Text(`思考强度（${this.readiness.model}）：`)
          .fontSize(13)
          .fontColor(this.p.textMuted)
          .margin({ top: 6 })
        Row({ space: 6 }) {
          ForEach(this.efforts, (e: string) => {
            Button(reasoningEffortLabel(e))
              .plainButton(this.p)
              .backgroundColor(this.readiness.reasoningEffort === e ? this.p.accentPrimary : this.p.surface2)
              .fontColor(this.readiness.reasoningEffort === e ? this.p.onAccent : this.p.textPrimary)
              .enabled(!this.working)
              .onClick(() => {
                this.setEffort(e);
              })
              .id(`effort_${e}`)
          }, (e: string) => e)
        }
        .id('provider_efforts')
      }
      if (this.modelsOf(this.cur()).length > 0) {
        Text('点一个模型就选用：')
          .fontSize(13)
          .fontColor(this.p.textMuted)
          .margin({ top: 6 })
        if (this.modelsOf(this.cur()).length > 8) {
          TextInput({ text: this.filter, placeholder: '筛选模型' })
            .onChange((v: string) => {
              this.filter = v;
            })
        }
        ForEach(this.shownModels(this.cur()), (m: string) => {
          Row() {
            Text(m)
              .fontSize(14)
              .fontColor(this.p.textPrimary)
              .layoutWeight(1)
            if (this.cur().active && this.readiness.model === m) {
              Text('（正在使用）')
                .fontSize(12)
                .fontColor(this.p.ok)
            }
          }
          .width('100%')
          .padding(10)
          .backgroundColor(this.p.surface1)
          .borderRadius(8)
          .enabled(this.cur().protocolSupported && !this.working)
          .onClick(() => {
            this.select(this.cur().id, m);
          })
          .id(`model_${m}`)
        }, (m: string) => m)
        if (this.hiddenCount(this.cur()) > 0) {
          Text(`还有 ${this.hiddenCount(this.cur())} 个，输入关键字筛选`)
            .fontSize(12)
            .fontColor(this.p.textMuted)
        }
      }
      if (this.cur().custom) {
        Row({ space: 8 }) {
          Button('编辑')
            .plainButton(this.p)
            .onClick(() => {
              this.openForm('edit');
            })
          Button('删除')
            .plainButton(this.p)
            .fontColor(this.p.err)
            .onClick(() => {
              this.confirmDelete = true;
            })
            .id('provider_delete')
        }
        .margin({ top: 6 })
        if (this.confirmDelete) {
          Column({ space: 6 }) {
            Text(`删除「${this.cur().name}」？它保存的 key 也会一起删掉。正在使用它的话，会回到默认供应商。`)
              .fontSize(13)
              .fontColor(this.p.err)
            Row({ space: 8 }) {
              Button('删除')
                .primaryButton(this.p)
                .backgroundColor(this.p.err)
                .onClick(() => {
                  this.remove(this.cur().id);
                })
              Button('取消')
                .plainButton(this.p)
                .onClick(() => {
                  this.confirmDelete = false;
                })
            }
          }
          .alignItems(HorizontalAlign.Start)
        }
      }
    }
    .alignItems(HorizontalAlign.Start)
    .width('100%')
  }

  @Builder
  formView() {
    Column({ space: 8 }) {
      Text(this.formMode === 'edit' ? '编辑自定义供应商' : '添加自定义供应商')
        .fontSize(16)
        .fontWeight(FontWeight.Bold)
        .fontColor(this.p.textPrimary)
      Text('协议')
        .fontSize(13)
        .fontColor(this.p.textMuted)
      Row({ space: 8 }) {
        ForEach(PROVIDER_PROTOCOLS, (proto: string) => {
          Button(protocolLabel(proto))
            .plainButton(this.p)
            .backgroundColor(this.formProto === proto ? this.p.accentPrimary : this.p.surface2)
            .fontColor(this.formProto === proto ? this.p.onAccent : this.p.textPrimary)
            .onClick(() => {
              this.formProto = proto;
            })
            .id(`custom_proto_${proto}`)
        }, (proto: string) => proto)
      }
      Text(this.formIntro())
        .fontSize(13)
        .fontColor(this.p.textSecondary)
        .id('custom_intro')
      TextInput({ text: this.formName, placeholder: '名称' })
        .onChange((v: string) => {
          this.formName = v;
        })
        .id('custom_name')
      TextInput({ text: this.formUrl, placeholder: this.urlPlaceholder() })
        .onChange((v: string) => {
          this.formUrl = v;
        })
        .id('custom_url')
      if (this.formUrl.length > 0 && !this.urlOk()) {
        Text('要以 http:// 或 https:// 开头')
          .fontSize(12)
          .fontColor(this.p.err)
      }
      TextInput({ text: this.formModel, placeholder: this.modelPlaceholder() })
        .onChange((v: string) => {
          this.formModel = v;
        })
        .id('custom_model')
      Text('保存后也能探测模型再选')
        .fontSize(12)
        .fontColor(this.p.textMuted)
      TextInput({
        text: this.formKey,
        placeholder: this.keyPlaceholder()
      })
        .type(InputType.Password)
        .onChange((v: string) => {
          this.formKey = v;
        })
        .id('custom_key')
      TextInput({ text: this.effectiveId(), placeholder: '标识（英文小写，自动生成）' })
        .enabled(this.formMode !== 'edit')
        .onChange((v: string) => {
          if (v !== this.effectiveId()) {
            this.formId = v;
            this.formIdTouched = true;
          }
        })
        .id('custom_id')
      if (!validProviderId(this.effectiveId())) {
        Text('小写字母或数字开头，只含小写字母、数字、_、-，最多 48 位')
          .fontSize(12)
          .fontColor(this.p.err)
      }
      Row({ space: 8 }) {
        Button('保存')
          .primaryButton(this.p)
          .enabled(this.canSave())
          .onClick(() => {
            this.saveForm();
          })
          .id('custom_save')
        Button('取消')
          .plainButton(this.p)
          .onClick(() => {
            this.formMode = '';
            this.formKey = '';
          })
      }
    }
    .alignItems(HorizontalAlign.Start)
    .width('100%')
  }

  build() {
    Scroll() {
      Column({ space: 10 }) {
        if (this.formMode.length > 0) {
          this.formView()
        } else if (this.selected() !== undefined) {
          this.detailView()
        } else {
          this.listView()
        }
        if (this.notice.length > 0) {
          Text(this.notice)
            .fontSize(13)
            .fontColor(this.p.textSecondary)
            .id('providers_notice')
        }
        ErrorLine({
          text: this.error,
          onDismiss: () => {
            this.error = '';
          }
        })
      }
      .alignItems(HorizontalAlign.Start)
      .padding(16)
      .width('100%')
    }
    .width('100%')
    .height('100%')
    .align(Alignment.Top)
    .backgroundColor(this.p.surface0)
    .id('providers_page')
  }
}
