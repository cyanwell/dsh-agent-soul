// 设置 → 模型价格（E40，契约 §1.17 D），照安卓 ui/usage/PricingScreen.kt。
// 单价都按每百万 token 算，只用来估算花费，不影响调用。先列你自己填的（同一个供应商和模型，你填的比内置的优先），再列内置的。
// 内置价目表现在是空的（同电脑端 pricing.mjs，不编造价格）：引导「从用过的模型添加」，照服务商官网填单价。
// 自己填的可以改、删、加；保存用 setPricing 整表替换。没通过时把 `prices[i].字段` 落到第 i 条、标红那一格。
// 币种只有 CNY / USD。模型名末尾带 * 表示前缀匹配。
// 引擎重启（engineGeneration 变了）：价目表跟着数据根走，重读（没保存的改动作废，本来就写不进旧引擎了）。
//
// 挂法：SettingsView 的 navDestination 里 `if (name === PRICING_ROUTE) { PricingPage() }`（本组件自带 NavDestination）。
import {
  EngineApi,
  EngineError,
  ModelPriceInfo,
  PriceSourceKind,
  ProviderItem,
  RequestEventInfo,
  RequestQueryInput,
  UsageGroupKind,
  UsageRangeInput,
  UsageRowInfo,
  describeError,
  validatePrices
} from '../../engine/EngineApi';
import { getEngine } from '../../engine/EngineHolder';
import { Palette, paletteFor } from '../../common/Theme';
import { ErrorLine } from '../Widgets';
import { MemBadge, MemChip } from '../ledger/MemWidgets';
import { currencySymbol } from './UsageFormat';

/** 价目里能选的币种（契约 §1.17 D：CNY / USD）。 */
interface CurrencyInfo {
  code: string;
  name: string;
}

const CURRENCIES: CurrencyInfo[] = [
  { code: 'CNY', name: '人民币' },
  { code: 'USD', name: '美元' }
];

/** 「从用过的模型添加」最多看多少条最近的请求明细（找模型走的哪个供应商）。 */
const SEEN_EVENTS: number = 500;

/**
 * 一条自定义价目的编辑稿。单价先按字符串存，保存时才读成数，免得输到一半被改写。
 * errField / errText：保存没通过时点名的字段（归一成小写、去掉下划线）和原因；空串 = 没出错。
 */
@Observed
export class PriceDraft {
  /** 只在界面里用的编号，删改时认行。 */
  id: number;
  provider: string;
  model: string;
  currency: string;
  input: string = '';
  output: string = '';
  cachedInput: string = '';
  cacheWrite: string = '';
  errField: string = '';
  errText: string = '';

  constructor(id: number, provider: string, model: string, currency: string) {
    this.id = id;
    this.provider = provider;
    this.model = model;
    this.currency = currency;
  }
}

/** 用过、但还没有价目的模型。provider 认不出时是空串，要用户自己填。 */
interface SeenModel {
  provider: string;
  model: string;
  requests: number;
}

/** 字段名统一成小写、去掉下划线：内核用 camelCase 还是 snake_case 都认得（`prices[2].inputPerM` → `inputperm`）。 */
function normField(f: string): string {
  const i = f.lastIndexOf('.');
  const last = i >= 0 ? f.substring(i + 1) : f;
  return last.toLowerCase().replace(/[^a-z0-9]/g, '');
}

/** 单价写回字符串（2.0 → 2，0.50 → 0.5）。 */
function fmtPrice(v: number): string {
  return `${v}`;
}

/** 读一格单价：空串返回 undefined；读不成数返回 NaN。 */
function readNum(raw: string): number | undefined {
  const s = raw.trim();
  if (s.length === 0) {
    return undefined;
  }
  if (!/^[+-]?(\d+\.?\d*|\.\d+)([eE][+-]?\d+)?$/.test(s)) {
    return NaN;
  }
  return Number(s);
}

/** 按模型分组的一行 → 用过的模型。key 是 `<供应商 id>/<模型>`（按第一个 / 拆），label 是模型名。 */
function seenOf(r: UsageRowInfo, providerOf: Map<string, string>): SeenModel {
  let model = r.label.trim().length > 0 ? r.label : r.key;
  let provider = '';
  const slash = r.key.indexOf('/');
  if (slash > 0) {
    provider = r.key.substring(0, slash);
    if (model === r.key) {
      model = r.key.substring(slash + 1);
    }
  }
  if (provider.length === 0) {
    // key 里没带供应商：看最近的请求明细里同名模型走的哪个
    const p = providerOf.get(model.toLowerCase());
    if (p !== undefined) {
      provider = p;
    }
  }
  const s: SeenModel = { provider: provider, model: model, requests: r.totals.requests };
  return s;
}

/** 一条价目的单价写成一行。 */
function priceLine(p: ModelPriceInfo): string {
  const sym = currencySymbol(p.currency);
  return `输入 ${sym}${fmtPrice(p.inputPerM)} · 输出 ${sym}${fmtPrice(p.outputPerM)}` +
    (p.cachedInputPerM !== undefined ? ` · 缓存命中 ${sym}${fmtPrice(p.cachedInputPerM)}` : '') +
    (p.cacheWritePerM !== undefined ? ` · 缓存写入 ${sym}${fmtPrice(p.cacheWritePerM)}` : '') +
    '（每百万 token）';
}

/** 一条自定义价目的编辑区。保存没通过、落在这一条上时左边标红，点名的那一格描红，下面写原因。 */
@Component
struct PriceDraftEditor {
  @StorageProp('isDark') isDark: boolean = false;
  @StorageProp('themeId') themeId: string = '';
  @ObjectLink draft: PriceDraft;
  /** 第几条（从 0 起），组件 id 用。 */
  @Prop index: number = 0;
  /** 本机配过的供应商 id，填的时候可以直接点。 */
  @Prop providers: string[] = [];
  @State pickProvider: boolean = false;
  /** 改了任何一格。 */
  onEdited: () => void = () => {};
  onRemove: () => void = () => {};

  get p(): Palette {
    return paletteFor(this.isDark, this.themeId);
  }

  bad(name: string): boolean {
    return this.draft.errField.length > 0 && this.draft.errField === normField(name);
  }

  hasError(): boolean {
    return this.draft.errText.length > 0;
  }

  edited(): void {
    this.draft.errField = '';
    this.draft.errText = '';
    this.onEdited();
  }

  build() {
    Column({ space: 6 }) {
      Row({ space: 8 }) {
        TextInput({ text: this.draft.provider, placeholder: '供应商 id，如 deepseek' })
          .layoutWeight(1)
          .fontSize(14)
          .border({ width: this.bad('provider') ? 1 : 0, color: this.p.err, radius: 8 })
          .onChange((v: string) => {
            this.draft.provider = v;
            this.edited();
          })
          .id(`pricing_provider_${this.index}`)
        if (this.providers.length > 0) {
          Text(this.pickProvider ? '收起' : '选')
            .fontSize(13)
            .fontColor(this.p.accentPrimary)
            .padding({ left: 4, right: 4, top: 6, bottom: 6 })
            .onClick(() => {
              this.pickProvider = !this.pickProvider;
            })
            .id(`pricing_provider_pick_${this.index}`)
        }
        Text('删掉')
          .fontSize(13)
          .fontColor(this.p.err)
          .padding({ left: 4, right: 4, top: 6, bottom: 6 })
          .onClick(() => {
            this.onRemove();
          })
          .id(`pricing_remove_${this.index}`)
      }
      .width('100%')
      if (this.pickProvider) {
        Flex({ wrap: FlexWrap.Wrap }) {
          ForEach(this.providers, (id: string) => {
            MemChip({
              label: id,
              selected: this.draft.provider === id,
              chipId: `pricing_provider_${this.index}_${id}`,
              onTap: () => {
                this.draft.provider = id;
                this.pickProvider = false;
                this.edited();
              }
            })
          }, (id: string) => `${id}|${this.draft.provider === id ? 1 : 0}`)
        }
        .width('100%')
      }
      TextInput({ text: this.draft.model, placeholder: '模型，如 deepseek-chat；末尾加 * 是前缀匹配' })
        .fontSize(14)
        .border({ width: this.bad('model') ? 1 : 0, color: this.p.err, radius: 8 })
        .onChange((v: string) => {
          this.draft.model = v;
          this.edited();
        })
        .id(`pricing_model_${this.index}`)
      Text('模型名末尾加 * 表示前缀匹配：比如 deepseek-* 管所有 deepseek- 开头的模型。')
        .fontSize(11)
        .fontColor(this.p.textMuted)
      Flex({ wrap: FlexWrap.Wrap, alignItems: ItemAlign.Center }) {
        Text('币种')
          .fontSize(12)
          .fontColor(this.bad('currency') ? this.p.err : this.p.textSecondary)
          .margin({ right: 8, bottom: 6 })
        ForEach(CURRENCIES, (c: CurrencyInfo) => {
          MemChip({
            label: `${c.code} ${c.name}`,
            selected: this.draft.currency.toUpperCase() === c.code,
            chipId: `pricing_currency_${this.index}_${c.code}`,
            onTap: () => {
              this.draft.currency = c.code;
              this.edited();
            }
          })
        }, (c: CurrencyInfo) => `${c.code}|${this.draft.currency.toUpperCase() === c.code ? 1 : 0}`)
      }
      .width('100%')
      Row({ space: 8 }) {
        Column({ space: 2 }) {
          Text('输入')
            .fontSize(11)
            .fontColor(this.bad('inputPerM') ? this.p.err : this.p.textMuted)
          TextInput({ text: this.draft.input, placeholder: '每百万 token' })
            .fontSize(14)
            .type(InputType.NUMBER_DECIMAL)
            .border({ width: this.bad('inputPerM') ? 1 : 0, color: this.p.err, radius: 8 })
            .onChange((v: string) => {
              this.draft.input = v;
              this.edited();
            })
            .id(`pricing_input_${this.index}`)
        }
        .alignItems(HorizontalAlign.Start)
        .layoutWeight(1)
        Column({ space: 2 }) {
          Text('输出')
            .fontSize(11)
            .fontColor(this.bad('outputPerM') ? this.p.err : this.p.textMuted)
          TextInput({ text: this.draft.output, placeholder: '每百万 token' })
            .fontSize(14)
            .type(InputType.NUMBER_DECIMAL)
            .border({ width: this.bad('outputPerM') ? 1 : 0, color: this.p.err, radius: 8 })
            .onChange((v: string) => {
              this.draft.output = v;
              this.edited();
            })
            .id(`pricing_output_${this.index}`)
        }
        .alignItems(HorizontalAlign.Start)
        .layoutWeight(1)
      }
      .width('100%')
      Row({ space: 8 }) {
        Column({ space: 2 }) {
          Text('缓存命中（可空，空着按输入算）')
            .fontSize(11)
            .fontColor(this.bad('cachedInputPerM') ? this.p.err : this.p.textMuted)
            .maxLines(1)
            .textOverflow({ overflow: TextOverflow.Ellipsis })
          TextInput({ text: this.draft.cachedInput, placeholder: '每百万 token' })
            .fontSize(14)
            .type(InputType.NUMBER_DECIMAL)
            .border({ width: this.bad('cachedInputPerM') ? 1 : 0, color: this.p.err, radius: 8 })
            .onChange((v: string) => {
              this.draft.cachedInput = v;
              this.edited();
            })
            .id(`pricing_cached_input_${this.index}`)
        }
        .alignItems(HorizontalAlign.Start)
        .layoutWeight(1)
        Column({ space: 2 }) {
          Text('缓存写入（可空，空着按输入算）')
            .fontSize(11)
            .fontColor(this.bad('cacheWritePerM') ? this.p.err : this.p.textMuted)
            .maxLines(1)
            .textOverflow({ overflow: TextOverflow.Ellipsis })
          TextInput({ text: this.draft.cacheWrite, placeholder: '每百万 token' })
            .fontSize(14)
            .type(InputType.NUMBER_DECIMAL)
            .border({ width: this.bad('cacheWritePerM') ? 1 : 0, color: this.p.err, radius: 8 })
            .onChange((v: string) => {
              this.draft.cacheWrite = v;
              this.edited();
            })
            .id(`pricing_cache_write_${this.index}`)
        }
        .alignItems(HorizontalAlign.Start)
        .layoutWeight(1)
      }
      .width('100%')
      if (this.hasError()) {
        Text(this.draft.errText)
          .fontSize(12)
          .fontColor(this.p.err)
          .id(`pricing_draft_error_${this.index}`)
      }
    }
    .alignItems(HorizontalAlign.Start)
    .width('100%')
    .padding({ left: this.hasError() ? 8 : 0, top: 6, bottom: 6 })
    .border({ width: { left: this.hasError() ? 3 : 0 }, color: { left: this.p.err } })
    .id(`pricing_draft_${this.index}`)
  }
}

@Component
export struct PricingPage {
  @StorageProp('isDark') isDark: boolean = false;
  @StorageProp('themeId') themeId: string = '';
  /** 引擎代数（EngineHolder.ENGINE_GENERATION_KEY）：变了重读价目表。 */
  @StorageProp('engineGeneration') @Watch('onEngineGeneration') engineGen: number = 0;
  /** 内置价目，只读（目前是空表）。 */
  @State presets: ModelPriceInfo[] = [];
  /** 用户自己填的，保存时整表交给 setPricing。 */
  @State drafts: PriceDraft[] = [];
  @State dirty: boolean = false;
  @State loaded: boolean = false;
  @State busy: boolean = false;
  @State error: string = '';
  @State notice: string = '';
  /** 保存没通过时的总说法（哪一条、为什么）；具体那一格在那一条里标红。 */
  @State saveError: string = '';
  /** 用过、但还没有价目的模型；seenLoaded = false 表示还没查。 */
  @State seen: SeenModel[] = [];
  @State seenLoaded: boolean = false;
  /** 本机配过的供应商 id。 */
  @State providers: string[] = [];
  @State presetsOpen: boolean = true;
  private nextId: number = 1;

  get p(): Palette {
    return paletteFor(this.isDark, this.themeId);
  }

  get engine(): EngineApi {
    return getEngine();
  }

  aboutToAppear(): void {
    this.load();
  }

  onEngineGeneration(): void {
    this.seen = [];
    this.seenLoaded = false;
    this.notice = '';
    this.load();
  }

  newDraft(provider: string, model: string, currency: string): PriceDraft {
    const d = new PriceDraft(this.nextId, provider, model, currency);
    this.nextId += 1;
    return d;
  }

  draftOf(p: ModelPriceInfo): PriceDraft {
    const d = this.newDraft(p.provider, p.model, p.currency.toUpperCase());
    d.input = fmtPrice(p.inputPerM);
    d.output = fmtPrice(p.outputPerM);
    d.cachedInput = p.cachedInputPerM !== undefined ? fmtPrice(p.cachedInputPerM) : '';
    d.cacheWrite = p.cacheWritePerM !== undefined ? fmtPrice(p.cacheWritePerM) : '';
    return d;
  }

  /** 读价目表和本机的供应商。会丢掉没保存的改动，所以只在进页面、保存成功、引擎重启或用户要求时调。 */
  async load(): Promise<void> {
    this.busy = true;
    try {
      const all = await this.engine.pricing();
      this.presets = all.filter((x: ModelPriceInfo) => x.source === PriceSourceKind.Preset);
      this.drafts = all.filter((x: ModelPriceInfo) => x.source === PriceSourceKind.User)
        .map((x: ModelPriceInfo) => this.draftOf(x));
      this.dirty = false;
      this.saveError = '';
      this.loaded = true;
    } catch (e) {
      this.error = describeError(e as Error);
    }
    try {
      const list = await this.engine.providers();
      this.providers = list.map((x: ProviderItem) => x.id);
    } catch (e) {
      console.warn(`AgentSoul 取供应商列表出错：${(e as Error).message}`);
    }
    this.busy = false;
  }

  markDirty(): void {
    this.dirty = true;
    this.notice = '';
  }

  add(provider: string, model: string): void {
    this.drafts = this.drafts.concat([this.newDraft(provider, model, 'CNY')]);
    this.markDirty();
  }

  /** 内置的删不掉，只能复制一条到自定义里改（同一个供应商和模型，自定义的优先）。 */
  override(p: ModelPriceInfo): void {
    this.drafts = this.drafts.concat([this.draftOf(p)]);
    this.markDirty();
  }

  remove(id: number): void {
    this.drafts = this.drafts.filter((d: PriceDraft) => d.id !== id);
    this.saveError = '';
    this.markDirty();
  }

  /**
   * 「从用过的模型添加」：按模型汇总全部用量，花费算不出来（cost 是 undefined）的就是没有价目的。
   * 按模型分组的 key 是 `<供应商 id>/<模型>`；拆不出供应商时再看最近 500 条请求明细，同名模型最近一次走的哪个供应商就先填哪个。
   */
  async findSeen(): Promise<void> {
    this.busy = true;
    this.error = '';
    try {
      const range: UsageRangeInput = { groupBy: UsageGroupKind.Model };
      const o = await this.engine.usageOverview(range);
      const q: RequestQueryInput = { limit: SEEN_EVENTS };
      const events: RequestEventInfo[] = await this.engine.requestEvents(q);
      const providerOf = new Map<string, string>();
      for (const ev of events) {
        const k = ev.model.toLowerCase();
        if (ev.provider.length > 0 && !providerOf.has(k)) {
          providerOf.set(k, ev.provider);
        }
      }
      this.seen = o.rows
        .filter((r: UsageRowInfo) => r.totals.cost === undefined && r.totals.requests > 0)
        .map((r: UsageRowInfo) => seenOf(r, providerOf));
      this.seenLoaded = true;
    } catch (e) {
      this.error = describeError(e as Error);
    }
    this.busy = false;
  }

  /** 用过的模型里，还没加到自己填的价目里的。 */
  pendingSeen(): SeenModel[] {
    return this.seen.filter((s: SeenModel) => !this.drafts.some((d: PriceDraft) =>
      d.model.trim().toLowerCase() === s.model.toLowerCase() && (s.provider.length === 0 || d.provider.trim() === s.provider)));
  }

  addAllSeen(): void {
    const add: PriceDraft[] = this.pendingSeen().map((s: SeenModel) => this.newDraft(s.provider, s.model, 'CNY'));
    this.drafts = this.drafts.concat(add);
    this.markDirty();
  }

  overridden(p: ModelPriceInfo): boolean {
    return this.drafts.some((d: PriceDraft) => d.provider.trim() === p.provider && d.model.trim() === p.model);
  }

  /** 一条编辑稿读成价目；单价读不成数时标在那一格，返回 null。 */
  priceOf(d: PriceDraft): ModelPriceInfo | null {
    const input = readNum(d.input);
    if (input === undefined || Number.isNaN(input)) {
      d.errField = normField('inputPerM');
      d.errText = input === undefined ? '输入单价要填一个数' : `输入单价「${d.input.trim()}」不是数`;
      return null;
    }
    const output = readNum(d.output);
    if (output === undefined || Number.isNaN(output)) {
      d.errField = normField('outputPerM');
      d.errText = output === undefined ? '输出单价要填一个数' : `输出单价「${d.output.trim()}」不是数`;
      return null;
    }
    const cached = readNum(d.cachedInput);
    if (cached !== undefined && Number.isNaN(cached)) {
      d.errField = normField('cachedInputPerM');
      d.errText = `缓存命中单价「${d.cachedInput.trim()}」不是数；不填就按输入单价算`;
      return null;
    }
    const write = readNum(d.cacheWrite);
    if (write !== undefined && Number.isNaN(write)) {
      d.errField = normField('cacheWritePerM');
      d.errText = `缓存写入单价「${d.cacheWrite.trim()}」不是数；不填就按输入单价算`;
      return null;
    }
    const p: ModelPriceInfo = {
      provider: d.provider.trim(),
      model: d.model.trim(),
      currency: d.currency.trim().toUpperCase(),
      inputPerM: input,
      outputPerM: output,
      cachedInputPerM: cached,
      cacheWritePerM: write,
      // setPricing 时内核忽略这一项，一律当用户自定义
      source: PriceSourceKind.User
    };
    return p;
  }

  draftName(i: number): string {
    const d = this.drafts[i];
    const prov = d.provider.trim().length > 0 ? d.provider.trim() : '没填供应商';
    const model = d.model.trim().length > 0 ? d.model.trim() : '没填模型';
    return `第 ${i + 1} 条（${prov} / ${model}）`;
  }

  /** 保存没通过：field 是 `prices[<下标>].<字段>` 时落到那一条、标红那一格；别的写在上面。 */
  markInvalid(e: Error): void {
    if (e instanceof EngineError) {
      const ee = e as EngineError;
      const m = ee.field.match(/^prices\[(\d+)\]\.?(.*)$/);
      if (m !== null) {
        const i = Number(m[1]);
        if (i >= 0 && i < this.drafts.length) {
          const d = this.drafts[i];
          d.errField = normField(m[2] ?? '');
          d.errText = ee.message;
          this.saveError = `${this.draftName(i)}没通过：${ee.message}`;
          return;
        }
      }
      this.saveError = (ee.field.length > 0 ? `没能保存（${ee.field}）：` : '没能保存：') + ee.message;
      return;
    }
    this.saveError = `没能保存：${describeError(e)}`;
  }

  /** 整表替换用户自定义的价目。数读不出来的先在本地拦下；其余照引擎的口径先查一遍，再交给引擎。 */
  async save(): Promise<void> {
    this.saveError = '';
    this.notice = '';
    for (const d of this.drafts) {
      d.errField = '';
      d.errText = '';
    }
    const prices: ModelPriceInfo[] = [];
    for (let i = 0; i < this.drafts.length; i++) {
      const p = this.priceOf(this.drafts[i]);
      if (p === null) {
        this.saveError = `${this.draftName(i)}没通过：${this.drafts[i].errText}`;
        return;
      }
      prices.push(p);
    }
    this.busy = true;
    try {
      validatePrices(prices);
      await this.engine.setPricing(prices);
      await this.load();
      this.notice = '价目已保存，花费按新价目重算';
    } catch (e) {
      this.markInvalid(e as Error);
    }
    this.busy = false;
  }

  @Builder
  intro() {
    Column({ space: 4 }) {
      Text('单价按每百万 token 算')
        .fontSize(15)
        .fontWeight(FontWeight.Medium)
        .fontColor(this.p.textPrimary)
      Text('价目只用来估算花费，不影响调用。没有价目的模型，花费显示「—」，别的统计照常。')
        .fontSize(12)
        .fontColor(this.p.textSecondary)
      Text('模型名末尾加 * 表示前缀匹配：比如 deepseek-* 管所有 deepseek- 开头的模型。同一个供应商和模型，你填的比内置的优先。')
        .fontSize(12)
        .fontColor(this.p.textSecondary)
      Text('币种只有 CNY（人民币）和 USD（美元）。内置价目表现在是空的，不替你编价格：请照服务商官网填。')
        .fontSize(12)
        .fontColor(this.p.textSecondary)
    }
    .alignItems(HorizontalAlign.Start)
    .width('100%')
    .padding(12)
    .backgroundColor(this.p.surface1)
    .borderRadius(this.p.cardRadius)
    .border({ width: { left: 3 }, color: { left: this.p.accentSecondary } })
  }

  @Builder
  userCard() {
    Column({ space: 8 }) {
      Text(`你自己填的（${this.drafts.length} 条）`)
        .fontSize(15)
        .fontWeight(FontWeight.Medium)
        .fontColor(this.p.textPrimary)
      if (this.drafts.length === 0) {
        Text('还没有。可以从下面「从用过的模型添加」，也可以手动加一条，或者覆盖一条内置的。')
          .fontSize(12)
          .fontColor(this.p.textMuted)
      }
      ForEach(this.drafts, (d: PriceDraft, i: number) => {
        Column() {
          if (i > 0) {
            Divider()
              .strokeWidth(1)
              .color(this.p.hairline)
          }
          PriceDraftEditor({
            draft: d,
            index: i,
            providers: this.providers,
            onEdited: () => {
              this.markDirty();
            },
            onRemove: () => {
              this.remove(d.id);
            }
          })
        }
        .width('100%')
      }, (d: PriceDraft, i: number) => `${d.id}|${i}`)
      Row({ space: 10 }) {
        Button('手动加一条')
          .fontSize(13)
          .height(34)
          .backgroundColor(this.p.surface2)
          .fontColor(this.p.textPrimary)
          .enabled(this.loaded)
          .onClick(() => {
            this.add('', '');
          })
          .id('pricing_add')
        Button(this.busy ? '正在保存…' : '保存')
          .fontSize(13)
          .height(34)
          .backgroundColor(this.p.accentPrimary)
          .fontColor(this.p.onAccent)
          .enabled(this.dirty && !this.busy)
          .onClick(() => {
            this.save();
          })
          .id('pricing_save')
        if (this.dirty) {
          Text('放弃改动')
            .fontSize(13)
            .fontColor(this.p.accentPrimary)
            .enabled(!this.busy)
            .onClick(() => {
              this.load();
            })
            .id('pricing_revert')
        }
      }
      if (this.dirty) {
        Text('改了还没保存。保存是整表替换：这里删掉的，保存后就没了。')
          .fontSize(12)
          .fontColor(this.p.warn)
          .id('pricing_dirty')
      }
    }
    .alignItems(HorizontalAlign.Start)
    .width('100%')
    .padding(12)
    .backgroundColor(this.p.surface1)
    .borderRadius(this.p.cardRadius)
    .id('pricing_user')
  }

  @Builder
  seenCard() {
    Column({ space: 8 }) {
      Text('从用过的模型添加')
        .fontSize(15)
        .fontWeight(FontWeight.Medium)
        .fontColor(this.p.textPrimary)
      Text('列出用过、但还没有价目的模型。点「加一条」放进上面你自己填的价目里，再填单价、保存。')
        .fontSize(12)
        .fontColor(this.p.textMuted)
      Button(this.seenLoaded ? '再查一次' : '查一下')
        .fontSize(13)
        .height(32)
        .backgroundColor(this.p.surface2)
        .fontColor(this.p.textPrimary)
        .enabled(!this.busy && this.loaded)
        .onClick(() => {
          this.findSeen();
        })
        .id('pricing_find_seen')
      if (this.seenLoaded) {
        if (this.pendingSeen().length === 0) {
          Text(this.seen.length === 0 ? '用过的模型都有价目了。' : '都已经加到上面了，填好单价记得保存。')
            .fontSize(12)
            .fontColor(this.p.textMuted)
            .id('pricing_seen_none')
        }
        ForEach(this.pendingSeen(), (s: SeenModel, i: number) => {
          Row({ space: 8 }) {
            Column({ space: 2 }) {
              Text(s.model)
                .fontSize(14)
                .fontColor(this.p.textPrimary)
                .maxLines(1)
                .textOverflow({ overflow: TextOverflow.Ellipsis })
              Text((s.provider.length > 0 ? s.provider : '供应商没认出来，加了以后自己填') + ` · 用过 ${s.requests} 次`)
                .fontSize(11)
                .fontColor(this.p.textMuted)
            }
            .alignItems(HorizontalAlign.Start)
            .layoutWeight(1)
            Text('加一条')
              .fontSize(13)
              .fontColor(this.p.accentPrimary)
              .padding({ left: 6, right: 6, top: 6, bottom: 6 })
              .onClick(() => {
                this.add(s.provider, s.model);
              })
              .id(`pricing_seen_add_${i}`)
          }
          .width('100%')
          .id(`pricing_seen_row_${i}`)
        }, (s: SeenModel, i: number) => `${this.drafts.length}|${i}|${s.provider}/${s.model}`)
        if (this.pendingSeen().length > 1) {
          Text(`全部加上（${this.pendingSeen().length} 条）`)
            .fontSize(13)
            .fontColor(this.p.accentPrimary)
            .onClick(() => {
              this.addAllSeen();
            })
            .id('pricing_seen_add_all')
        }
      }
    }
    .alignItems(HorizontalAlign.Start)
    .width('100%')
    .padding(12)
    .backgroundColor(this.p.surface1)
    .borderRadius(this.p.cardRadius)
    .id('pricing_seen')
  }

  @Builder
  presetsCard() {
    Column({ space: 8 }) {
      Row() {
        Text(`内置价目（${this.presets.length} 条）`)
          .fontSize(15)
          .fontWeight(FontWeight.Medium)
          .fontColor(this.p.textPrimary)
          .layoutWeight(1)
        Text(this.presetsOpen ? '收起' : '展开')
          .fontSize(13)
          .fontColor(this.p.accentPrimary)
          .onClick(() => {
            this.presetsOpen = !this.presetsOpen;
          })
          .id('pricing_presets_toggle')
      }
      .width('100%')
      if (this.presetsOpen) {
        if (this.presets.length === 0) {
          Text('内置价目表现在是空的（不编造价格）。用过的模型请从上面添加，照服务商官网填单价。')
            .fontSize(12)
            .fontColor(this.p.textMuted)
            .id('pricing_presets_empty')
        }
        ForEach(this.presets, (pr: ModelPriceInfo, i: number) => {
          Column({ space: 2 }) {
            if (i > 0) {
              Divider()
                .strokeWidth(1)
                .color(this.p.hairline)
                .margin({ bottom: 4 })
            }
            Row({ space: 6 }) {
              Text(`${pr.provider} / ${pr.model}`)
                .fontSize(14)
                .fontWeight(FontWeight.Medium)
                .fontColor(this.p.textPrimary)
                .maxLines(1)
                .textOverflow({ overflow: TextOverflow.Ellipsis })
                .layoutWeight(1)
              MemBadge({ text: '内置', badgeColor: this.p.textMuted, badgeId: `pricing_preset_badge_${i}` })
              if (this.overridden(pr)) {
                MemBadge({ text: '已被你填的覆盖', badgeColor: this.p.accentPrimary, badgeId: `pricing_preset_overridden_${i}` })
              } else {
                Text('覆盖')
                  .fontSize(13)
                  .fontColor(this.p.accentPrimary)
                  .padding({ left: 6, right: 6, top: 4, bottom: 4 })
                  .onClick(() => {
                    this.override(pr);
                  })
                  .id(`pricing_override_${i}`)
              }
            }
            .width('100%')
            Text(priceLine(pr))
              .fontSize(12)
              .fontColor(this.p.textSecondary)
          }
          .alignItems(HorizontalAlign.Start)
          .width('100%')
          .id(`pricing_preset_row_${i}`)
        }, (pr: ModelPriceInfo, i: number) => `${this.drafts.length}|${i}|${pr.provider}/${pr.model}`)
      }
    }
    .alignItems(HorizontalAlign.Start)
    .width('100%')
    .padding(12)
    .backgroundColor(this.p.surface1)
    .borderRadius(this.p.cardRadius)
    .id('pricing_presets')
  }

  build() {
    NavDestination() {
      Scroll() {
        Column({ space: 12 }) {
          this.intro()
          ErrorLine({
            text: this.error,
            onDismiss: () => {
              this.error = '';
            }
          })
          if (this.saveError.length > 0) {
            Text(this.saveError)
              .fontSize(13)
              .fontColor(this.p.err)
              .width('100%')
              .id('pricing_invalid')
          }
          if (this.notice.length > 0) {
            Text(this.notice)
              .fontSize(13)
              .fontColor(this.p.ok)
              .width('100%')
              .id('pricing_notice')
          }
          if (!this.loaded && this.busy) {
            LoadingProgress()
              .width(28)
              .height(28)
          }
          this.userCard()
          this.seenCard()
          this.presetsCard()
        }
        .alignItems(HorizontalAlign.Start)
        .padding(16)
        .width('100%')
      }
      .width('100%')
      .height('100%')
      .align(Alignment.Top)
      .backgroundColor(this.p.surface0)
      .id('pricing_page')
    }
    .title('模型价格')
  }
}
