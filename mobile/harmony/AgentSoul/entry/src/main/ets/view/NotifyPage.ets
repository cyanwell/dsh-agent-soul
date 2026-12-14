// 设置 → 提示与语音（V-13，照安卓 ui/settings/NotifyScreen.kt；电脑端 notify/panel.rs；契约 §1.7a）。
// 该不该响由引擎判，界面只改设置、试响和试听；播放在 common/platform/Notifier.ets。
// - 整份读、整份存：有一项不合规引擎报错（field 是点分字段名，如 done.text），一项都不改，这里把那一项标出来；
// - 语音密钥进密钥柜，不回显明文：输入框里的字提交后立刻清空；「需要重新输入」（存过但解不开）单独提示；
// - 和电脑端有意不同：没有 Edge 引擎、没有常用语音库、没有播放端选择（只有本机）；
// - 鸿蒙上没有本机朗读（OpenHarmony 12 的 SDK 里没有系统朗读接口）：选了也只会放默认提示音，页面上写明了。
import {
  AudioFormatKind,
  EngineApi,
  EngineError,
  NoticeKind,
  NotifyConfig,
  NotifyEventConfig,
  NotifyKeyState,
  SoundModeKind,
  TtsApiKind,
  TtsEngineKind,
  TtsPreset,
  copyNotifyConfig,
  defaultNotifyConfig,
  describeError
} from '../engine/EngineApi';
import { getEngine } from '../engine/EngineHolder';
import { Palette, paletteFor } from '../common/Theme';
import { LOCAL_TTS_AVAILABLE, LOCAL_TTS_NOTE, previewSpeech, testNotice } from '../common/platform/Notifier';
import { requestNotificationPermission, refreshNotificationPermission } from '../common/platform/SystemNotice';
import { ErrorLine } from './Widgets';

@Extend(Button)
function chip(p: Palette, on: boolean) {
  .backgroundColor(on ? p.accentPrimary : p.surface2)
  .fontColor(on ? p.onAccent : p.textPrimary)
  .fontSize(13)
  .height(30)
  .margin({ right: 8, bottom: 6 })
}

@Extend(Button)
function plainButton(p: Palette) {
  .backgroundColor(p.surface2)
  .fontColor(p.textPrimary)
  .fontSize(13)
  .height(32)
}

/** 语音引擎的一个选项。tag 用在控件 id 上（同安卓 testTag 的写法）。 */
interface EngineChoice {
  kind: TtsEngineKind;
  label: string;
  tag: string;
}

const ENGINE_CHOICES: EngineChoice[] = [
  { kind: TtsEngineKind.Local, label: '本机语音', tag: 'LOCAL' },
  { kind: TtsEngineKind.Breezeblue, label: 'BreezeBlue', tag: 'BREEZEBLUE' },
  { kind: TtsEngineKind.Api, label: '在线 API', tag: 'API' }
];

interface ApiChoice {
  kind: TtsApiKind;
  label: string;
}

const API_CHOICES: ApiChoice[] = [
  { kind: TtsApiKind.Openai, label: 'openai' },
  { kind: TtsApiKind.Fish, label: 'fish' },
  { kind: TtsApiKind.Cosyvoice, label: 'cosyvoice' },
  { kind: TtsApiKind.Gptsovits, label: 'gptsovits' },
  { kind: TtsApiKind.Doubao, label: 'doubao' }
];

interface FormatChoice {
  kind: AudioFormatKind;
  label: string;
}

const FORMAT_CHOICES: FormatChoice[] = [
  { kind: AudioFormatKind.Wav, label: 'wav' },
  { kind: AudioFormatKind.Mp3, label: 'mp3' },
  { kind: AudioFormatKind.Auto, label: 'auto' }
];

const EMPTY_KEYS: NotifyKeyState = {
  apiHasKey: false,
  breezeblueHasKey: false,
  apiKeyNeedsReentry: false,
  breezeblueKeyNeedsReentry: false,
  presets: []
};

function engineTag(which: TtsEngineKind): string {
  return which === TtsEngineKind.Api ? 'API' : 'BREEZEBLUE';
}

@Component
export struct NotifyPage {
  @StorageProp('isDark') isDark: boolean = false;
  @StorageProp('themeId') themeId: string = '';
  /** PlatformFacts.PLATFORM_NOTIFY_KEY（装饰器里写字面值）。 */
  @StorageProp('platformNotifyGranted') notifyGranted: boolean = false;
  /** 引擎里存着的设置。 */
  @State saved: NotifyConfig = defaultNotifyConfig();
  /** 正在编辑的一份（改动一律换整份对象，界面才会刷新）。 */
  @State s: NotifyConfig = defaultNotifyConfig();
  @State loaded: boolean = false;
  @State keys: NotifyKeyState = EMPTY_KEYS;
  /** 保存被拒时引擎点名的字段（点分字段名）和原因。 */
  @State fieldName: string = '';
  @State fieldMsg: string = '';
  @State error: string = '';
  @State notice: string = '';
  @State working: boolean = false;
  /** 密钥只在输入框里待到提交：提交后立刻清空，不回显。 */
  @State apiKeyInput: string = '';
  @State breezeKeyInput: string = '';
  @State sample: string = '你好，我是你的 AgentSoul。';
  private engine: EngineApi = getEngine();

  get p(): Palette {
    return paletteFor(this.isDark, this.themeId);
  }

  aboutToAppear(): void {
    this.load();
  }

  async load(): Promise<void> {
    try {
      const cur = await this.engine.notifySettings();
      this.saved = cur;
      this.s = copyNotifyConfig(cur);
      this.keys = await this.engine.notifyStatus();
      this.loaded = true;
    } catch (e) {
      this.error = describeError(e as Error);
    }
    refreshNotificationPermission();
  }

  // —— 编辑 ——

  edit(f: (c: NotifyConfig) => void): void {
    const c = copyNotifyConfig(this.s);
    f(c);
    this.s = c;
  }

  /** 改过没有：两边都先拷成同样字段顺序的普通对象再比（引擎给的对象字段顺序可能不同）。 */
  dirty(): boolean {
    return JSON.stringify(copyNotifyConfig(this.s)) !== JSON.stringify(copyNotifyConfig(this.saved));
  }

  /** 这个字段被引擎点名了就返回原因，否则空串。 */
  fe(field: string): string {
    return this.fieldName === field ? this.fieldMsg : '';
  }

  evOf(key: string): NotifyEventConfig {
    return key === 'done' ? this.s.done : this.s.attention;
  }

  setEv(key: string, f: (e: NotifyEventConfig) => void): void {
    this.edit((c: NotifyConfig) => {
      f(key === 'done' ? c.done : c.attention);
    });
  }

  numOf(key: string): number {
    if (key === 'cooldownSec') {
      return this.s.cooldownSec;
    }
    if (key === 'attention.minTurnSec') {
      return this.s.attention.minTurnSec;
    }
    if (key === 'done.minTurnSec') {
      return this.s.done.minTurnSec;
    }
    return 0;
  }

  setNum(key: string, raw: string): void {
    const n = parseInt(raw.replace(/[^0-9]/g, ''), 10);
    const v = Number.isNaN(n) ? 0 : n;
    this.edit((c: NotifyConfig) => {
      if (key === 'cooldownSec') {
        c.cooldownSec = v;
      } else if (key === 'attention.minTurnSec') {
        c.attention.minTurnSec = v;
      } else if (key === 'done.minTurnSec') {
        c.done.minTurnSec = v;
      }
    });
  }

  textOf(key: string): string {
    const t = this.s.tts;
    if (key === 'attention.text') {
      return this.s.attention.text;
    }
    if (key === 'done.text') {
      return this.s.done.text;
    }
    if (key === 'tts.local.voice') {
      return t.local.voice;
    }
    if (key === 'tts.breezeblue.baseUrl') {
      return t.breezeblue.baseUrl;
    }
    if (key === 'tts.breezeblue.voiceId') {
      return t.breezeblue.voiceId;
    }
    if (key === 'tts.breezeblue.voiceIdEn') {
      return t.breezeblue.voiceIdEn;
    }
    if (key === 'tts.breezeblue.voiceIdJa') {
      return t.breezeblue.voiceIdJa;
    }
    if (key === 'tts.api.baseUrl') {
      return t.api.baseUrl;
    }
    if (key === 'tts.api.model') {
      return t.api.model;
    }
    if (key === 'tts.api.voice') {
      return t.api.voice;
    }
    return '';
  }

  setText(key: string, v: string): void {
    this.edit((c: NotifyConfig) => {
      const t = c.tts;
      if (key === 'attention.text') {
        c.attention.text = v;
      } else if (key === 'done.text') {
        c.done.text = v;
      } else if (key === 'tts.local.voice') {
        t.local.voice = v;
      } else if (key === 'tts.breezeblue.baseUrl') {
        t.breezeblue.baseUrl = v;
      } else if (key === 'tts.breezeblue.voiceId') {
        t.breezeblue.voiceId = v;
      } else if (key === 'tts.breezeblue.voiceIdEn') {
        t.breezeblue.voiceIdEn = v;
      } else if (key === 'tts.breezeblue.voiceIdJa') {
        t.breezeblue.voiceIdJa = v;
      } else if (key === 'tts.api.baseUrl') {
        t.api.baseUrl = v;
      } else if (key === 'tts.api.model') {
        t.api.model = v;
      } else if (key === 'tts.api.voice') {
        t.api.voice = v;
      }
    });
  }

  presetFor(kind: TtsApiKind): TtsPreset | undefined {
    return this.keys.presets.find((x: TtsPreset) => x.provider === kind);
  }

  applyPreset(): void {
    const pre = this.presetFor(this.s.tts.api.provider);
    if (pre === undefined) {
      return;
    }
    this.edit((c: NotifyConfig) => {
      c.tts.api.baseUrl = pre.baseUrl;
      c.tts.api.model = pre.model;
      c.tts.api.voice = pre.voice;
      c.tts.api.format = pre.format;
    });
  }

  hasKey(which: TtsEngineKind): boolean {
    return which === TtsEngineKind.Api ? this.keys.apiHasKey : this.keys.breezeblueHasKey;
  }

  needsReentry(which: TtsEngineKind): boolean {
    return which === TtsEngineKind.Api ? this.keys.apiKeyNeedsReentry : this.keys.breezeblueKeyNeedsReentry;
  }

  keyInput(which: TtsEngineKind): string {
    return which === TtsEngineKind.Api ? this.apiKeyInput : this.breezeKeyInput;
  }

  keyPlaceholder(which: TtsEngineKind): string {
    if (this.needsReentry(which)) {
      return '密钥（需要重新输入）';
    }
    if (this.hasKey(which)) {
      return '密钥（已保存；重新填会覆盖）';
    }
    return '密钥（只存加密后的密文）';
  }

  // —— 动作 ——

  /** 做一件事：成功显示结果，失败显示错误。 */
  async run(body: () => Promise<string>): Promise<void> {
    this.working = true;
    this.error = '';
    try {
      this.notice = await body();
    } catch (e) {
      this.notice = '';
      this.error = describeError(e as Error);
    }
    this.working = false;
  }

  async save(): Promise<void> {
    this.working = true;
    this.error = '';
    this.fieldName = '';
    this.fieldMsg = '';
    try {
      const r = await this.engine.setNotifySettings(this.s);
      this.saved = r;
      this.s = copyNotifyConfig(r);
      this.notice = '已保存';
    } catch (e) {
      const err = e as Error;
      if (err instanceof EngineError) {
        const ee = err as EngineError;
        if (ee.field.length > 0) {
          this.fieldName = ee.field;
          this.fieldMsg = ee.message;
        }
      }
      this.notice = '';
      this.error = describeError(err);
    }
    this.working = false;
  }

  revert(): void {
    this.s = copyNotifyConfig(this.saved);
    this.fieldName = '';
    this.fieldMsg = '';
  }

  saveKey(which: TtsEngineKind): void {
    const k = this.keyInput(which);
    // 交出去就清空，不回显
    if (which === TtsEngineKind.Api) {
      this.apiKeyInput = '';
    } else {
      this.breezeKeyInput = '';
    }
    this.run(async (): Promise<string> => {
      await this.engine.setTtsKey(which, k);
      this.keys = await this.engine.notifyStatus();
      return '密钥已加密保存';
    });
  }

  clearKey(which: TtsEngineKind): void {
    this.run(async (): Promise<string> => {
      await this.engine.clearTtsKey(which);
      this.keys = await this.engine.notifyStatus();
      return '已清除密钥';
    });
  }

  test(kind: NoticeKind): void {
    const name = kind === NoticeKind.Attention ? '「需要你操作」' : '「任务完成」';
    this.notice = `正在试响${name}……`;
    testNotice(kind).then((why: string) => {
      this.notice = why.length === 0 ? `已试响${name}` : `没响出来：${why}`;
    });
  }

  preview(): void {
    this.notice = '正在试听……';
    previewSpeech(this.sample).then((why: string) => {
      this.notice = why.length === 0 ? '试听已播放' : `试听没成功：${why}`;
    });
  }

  askPermission(): void {
    requestNotificationPermission().then((ok: boolean) => {
      this.notice = ok ? '系统通知已允许' : '还是没允许：可以到系统设置 → 通知里给 AgentSoul 打开';
    });
  }

  // —— 界面 ——

  @Builder
  cardTitle(title: string) {
    Text(title)
      .fontSize(15)
      .fontWeight(FontWeight.Medium)
      .fontColor(this.p.textPrimary)
  }

  @Builder
  fieldError(field: string) {
    if (this.fe(field).length > 0) {
      Text(this.fe(field))
        .fontSize(12)
        .fontColor(this.p.err)
    }
  }

  @Builder
  numField(label: string, key: string, id: string) {
    Column({ space: 4 }) {
      Text(label)
        .fontSize(12)
        .fontColor(this.p.textMuted)
      TextInput({ text: `${this.numOf(key)}` })
        .type(InputType.Number)
        .maxLength(6)
        .onChange((v: string) => {
          this.setNum(key, v);
        })
        .id(id)
      this.fieldError(key)
    }
    .alignItems(HorizontalAlign.Start)
    .width('100%')
  }

  @Builder
  textField(label: string, key: string, id: string) {
    Column({ space: 4 }) {
      Text(label)
        .fontSize(12)
        .fontColor(this.p.textMuted)
      TextInput({ text: this.textOf(key) })
        .onChange((v: string) => {
          this.setText(key, v);
        })
        .id(id)
      this.fieldError(key)
    }
    .alignItems(HorizontalAlign.Start)
    .width('100%')
  }

  /** 开关的当前值（@Builder 参数按值传，开关状态不走参数，现取）。 */
  switchOf(key: string): boolean {
    if (key === 'enabled') {
      return this.s.enabled;
    }
    if (key === 'attention.enabled') {
      return this.s.attention.enabled;
    }
    if (key === 'done.enabled') {
      return this.s.done.enabled;
    }
    if (key === 'includeAutonomy') {
      return this.s.includeAutonomy;
    }
    if (key === 'tts.breezeblue.cleanMarkdown') {
      return this.s.tts.breezeblue.cleanMarkdown;
    }
    return false;
  }

  @Builder
  switchRow(label: string, detail: string, id: string, key: string) {
    Row({ space: 8 }) {
      Column({ space: 2 }) {
        Text(label)
          .fontSize(14)
          .fontColor(this.p.textPrimary)
        if (detail.length > 0) {
          Text(detail)
            .fontSize(12)
            .fontColor(this.p.textMuted)
        }
      }
      .alignItems(HorizontalAlign.Start)
      .layoutWeight(1)
      Toggle({ type: ToggleType.Switch, isOn: this.switchOf(key) })
        .onChange((v: boolean) => {
          this.setSwitch(key, v);
        })
        .id(id)
    }
    .width('100%')
  }

  setSwitch(key: string, v: boolean): void {
    this.edit((c: NotifyConfig) => {
      if (key === 'enabled') {
        c.enabled = v;
      } else if (key === 'attention.enabled') {
        c.attention.enabled = v;
      } else if (key === 'done.enabled') {
        c.done.enabled = v;
      } else if (key === 'includeAutonomy') {
        c.includeAutonomy = v;
      } else if (key === 'tts.breezeblue.cleanMarkdown') {
        c.tts.breezeblue.cleanMarkdown = v;
      }
    });
  }

  @Builder
  eventCard(title: string, key: string) {
    Column({ space: 8 }) {
      this.switchRow(title, '', `notify_${key}_enabled`, `${key}.enabled`)
      this.numField('回合至少多长才响（秒，0～86400）', `${key}.minTurnSec`, `notify_${key}_min`)
      if (key === 'attention') {
        Text('ask_user、审批不看这一项，一律立即提示。')
          .fontSize(12)
          .fontColor(this.p.textMuted)
      }
      Flex({ wrap: FlexWrap.Wrap }) {
        Button('默认提示音')
          .chip(this.p, this.evOf(key).mode === SoundModeKind.Chime)
          .onClick(() => {
            this.setEv(key, (e: NotifyEventConfig) => {
              e.mode = SoundModeKind.Chime;
            });
          })
          .id(`notify_${key}_chime`)
        Button('念一句话')
          .chip(this.p, this.evOf(key).mode === SoundModeKind.Tts)
          .onClick(() => {
            this.setEv(key, (e: NotifyEventConfig) => {
              e.mode = SoundModeKind.Tts;
            });
          })
          .id(`notify_${key}_tts`)
      }
      if (this.evOf(key).mode === SoundModeKind.Tts) {
        this.textField('播报文字（≤500 字）', `${key}.text`, `notify_${key}_text`)
        if (this.s.tts.engine === TtsEngineKind.Local && !LOCAL_TTS_AVAILABLE) {
          Text(`${LOCAL_TTS_NOTE}：引擎选的是本机语音时，到时会放默认提示音。`)
            .fontSize(12)
            .fontColor(this.p.warn)
        }
      }
    }
    .alignItems(HorizontalAlign.Start)
    .width('100%')
    .padding(12)
    .backgroundColor(this.p.surface1)
    .borderRadius(this.p.cardRadius)
  }

  @Builder
  keyBox(which: TtsEngineKind) {
    Column({ space: 6 }) {
      if (this.needsReentry(which)) {
        // 存过但现在解不开（换机、密钥柜被清）：要重新输入，不是「没有密钥」
        Text('密钥需要重新输入（存过，但现在解不开）')
          .fontSize(12)
          .fontColor(this.p.err)
          .id(`tts_key_reentry_${engineTag(which)}`)
      }
      TextInput({ text: this.keyInput(which), placeholder: this.keyPlaceholder(which) })
        .type(InputType.Password)
        .onChange((v: string) => {
          if (which === TtsEngineKind.Api) {
            this.apiKeyInput = v;
          } else {
            this.breezeKeyInput = v;
          }
        })
        .id(`tts_key_${engineTag(which)}`)
      Row({ space: 8 }) {
        Button('保存密钥')
          .plainButton(this.p)
          .enabled(this.keyInput(which).length > 0 && !this.working)
          .onClick(() => {
            this.saveKey(which);
          })
          .id(`tts_key_save_${engineTag(which)}`)
        if (this.hasKey(which) || this.needsReentry(which)) {
          Button('清除密钥')
            .plainButton(this.p)
            .fontColor(this.p.err)
            .enabled(!this.working)
            .onClick(() => {
              this.clearKey(which);
            })
            .id(`tts_key_clear_${engineTag(which)}`)
        }
      }
    }
    .alignItems(HorizontalAlign.Start)
    .width('100%')
  }

  @Builder
  localParams() {
    Column({ space: 8 }) {
      if (!LOCAL_TTS_AVAILABLE) {
        Text(LOCAL_TTS_NOTE)
          .fontSize(13)
          .fontColor(this.p.warn)
          .id('tts_local_unsupported')
        Text('OpenHarmony 12 的 SDK 里没有系统朗读接口。下面的参数照样保存（以后系统支持了就生效），现在选「念一句话」也只会放默认提示音。')
          .fontSize(12)
          .fontColor(this.p.textMuted)
      }
      this.textField('系统语音名（空着 = 系统默认）', 'tts.local.voice', 'tts_local_voice')
      Text(`语速 ${this.s.tts.local.rate}（-10～10）`)
        .fontSize(12)
        .fontColor(this.p.textMuted)
      Slider({ value: this.s.tts.local.rate, min: -10, max: 10, step: 1 })
        .onChange((v: number) => {
          this.edit((c: NotifyConfig) => {
            c.tts.local.rate = Math.round(v);
          });
        })
        .id('tts_local_rate')
      Text(`语音音量 ${this.s.tts.local.volume}`)
        .fontSize(12)
        .fontColor(this.p.textMuted)
      Slider({ value: this.s.tts.local.volume, min: 0, max: 100, step: 1 })
        .onChange((v: number) => {
          this.edit((c: NotifyConfig) => {
            c.tts.local.volume = Math.round(v);
          });
        })
        .id('tts_local_volume')
    }
    .alignItems(HorizontalAlign.Start)
    .width('100%')
  }

  @Builder
  breezeParams() {
    Column({ space: 8 }) {
      this.textField('服务地址（空着用默认）', 'tts.breezeblue.baseUrl', 'tts_breeze_url')
      this.textField('音色 ID（中文）', 'tts.breezeblue.voiceId', 'tts_breeze_voice')
      this.textField('音色 ID（英文，可空）', 'tts.breezeblue.voiceIdEn', 'tts_breeze_voice_en')
      this.textField('音色 ID（日文，可空）', 'tts.breezeblue.voiceIdJa', 'tts_breeze_voice_ja')
      Text(`稳定度 ${this.s.tts.breezeblue.stability.toFixed(2)}`)
        .fontSize(12)
        .fontColor(this.p.textMuted)
      Slider({ value: this.s.tts.breezeblue.stability, min: 0, max: 1, step: 0.01 })
        .onChange((v: number) => {
          this.edit((c: NotifyConfig) => {
            c.tts.breezeblue.stability = Math.round(v * 100) / 100;
          });
        })
        .id('tts_breeze_stability')
      this.fieldError('tts.breezeblue.stability')
      Text(`相似度 ${this.s.tts.breezeblue.similarityBoost.toFixed(2)}`)
        .fontSize(12)
        .fontColor(this.p.textMuted)
      Slider({ value: this.s.tts.breezeblue.similarityBoost, min: 0, max: 1, step: 0.01 })
        .onChange((v: number) => {
          this.edit((c: NotifyConfig) => {
            c.tts.breezeblue.similarityBoost = Math.round(v * 100) / 100;
          });
        })
        .id('tts_breeze_similarity')
      this.fieldError('tts.breezeblue.similarityBoost')
      this.switchRow('念之前去掉 Markdown 记号', '', 'tts_breeze_clean_md', 'tts.breezeblue.cleanMarkdown')
      this.keyBox(TtsEngineKind.Breezeblue)
    }
    .alignItems(HorizontalAlign.Start)
    .width('100%')
  }

  @Builder
  apiParams() {
    Column({ space: 8 }) {
      Text('协议')
        .fontSize(12)
        .fontColor(this.p.textMuted)
      Flex({ wrap: FlexWrap.Wrap }) {
        ForEach(API_CHOICES, (a: ApiChoice) => {
          Button(a.label)
            .chip(this.p, this.s.tts.api.provider === a.kind)
            .onClick(() => {
              this.edit((c: NotifyConfig) => {
                c.tts.api.provider = a.kind;
              });
            })
            .id(`tts_api_${a.label}`)
        }, (a: ApiChoice) => a.label)
      }
      if (this.presetFor(this.s.tts.api.provider) !== undefined) {
        Button(`套用「${(this.presetFor(this.s.tts.api.provider) as TtsPreset).name}」模板`)
          .plainButton(this.p)
          .onClick(() => {
            this.applyPreset();
          })
          .id('tts_api_preset')
        if ((this.presetFor(this.s.tts.api.provider) as TtsPreset).note.length > 0) {
          Text((this.presetFor(this.s.tts.api.provider) as TtsPreset).note)
            .fontSize(12)
            .fontColor(this.p.textMuted)
        }
      }
      this.textField('Base URL', 'tts.api.baseUrl', 'tts_api_url')
      this.textField('模型', 'tts.api.model', 'tts_api_model')
      this.textField('音色', 'tts.api.voice', 'tts_api_voice')
      Text('音频格式')
        .fontSize(12)
        .fontColor(this.p.textMuted)
      Flex({ wrap: FlexWrap.Wrap }) {
        ForEach(FORMAT_CHOICES, (f: FormatChoice) => {
          Button(f.label)
            .chip(this.p, this.s.tts.api.format === f.kind)
            .onClick(() => {
              this.edit((c: NotifyConfig) => {
                c.tts.api.format = f.kind;
              });
            })
            .id(`tts_format_${f.label}`)
        }, (f: FormatChoice) => f.label)
      }
      this.keyBox(TtsEngineKind.Api)
    }
    .alignItems(HorizontalAlign.Start)
    .width('100%')
  }

  build() {
    NavDestination() {
      Scroll() {
        Column({ space: 12 }) {
          if (!this.loaded) {
            LoadingProgress()
              .width(32)
              .height(32)
          } else {
            if (this.notice.length > 0) {
              Text(this.notice)
                .fontSize(13)
                .fontColor(this.p.textSecondary)
                .id('notify_notice')
            }

            // —— 提示音 ——
            Column({ space: 8 }) {
              this.switchRow('提示音', '总开关：关了什么都不响', 'notify_enabled', 'enabled')
              Text(`音量 ${this.s.volume}`)
                .fontSize(12)
                .fontColor(this.p.textMuted)
              Slider({ value: this.s.volume, min: 0, max: 100, step: 1 })
                .onChange((v: number) => {
                  this.edit((c: NotifyConfig) => {
                    c.volume = Math.round(v);
                  });
                })
                .id('notify_volume')
              this.fieldError('volume')
              this.numField('两次提示至少间隔（秒，0～3600）', 'cooldownSec', 'notify_cooldown')
              Row({ space: 8 }) {
                Button('测试：需要你操作')
                  .plainButton(this.p)
                  .onClick(() => {
                    this.test(NoticeKind.Attention);
                  })
                  .id('notify_test_attention')
                Button('测试：完成')
                  .plainButton(this.p)
                  .onClick(() => {
                    this.test(NoticeKind.Done);
                  })
                  .id('notify_test_done')
              }
              Text('测试用的是已保存的设置。声音走系统「通知」音量，静音模式下不出声。')
                .fontSize(12)
                .fontColor(this.p.textMuted)
            }
            .alignItems(HorizontalAlign.Start)
            .width('100%')
            .padding(12)
            .backgroundColor(this.p.surface1)
            .borderRadius(this.p.cardRadius)

            this.eventCard('需要你操作时（ask_user、审批、回合停在半路）', 'attention')
            this.eventCard('任务完成时', 'done')

            Column() {
              this.switchRow('自主回合做完也响', '默认关', 'notify_include_autonomy', 'includeAutonomy')
            }
            .width('100%')
            .padding(12)
            .backgroundColor(this.p.surface1)
            .borderRadius(this.p.cardRadius)

            // —— 系统通知 ——
            Column({ space: 8 }) {
              this.cardTitle('系统通知')
              Text(this.notifyGranted ?
                '已允许。App 在后台时，等你回答、要你批准、或者做完了，会发一条静音通知；点它回到 App。声音只按上面的设置放，不会响两声。' :
                '还没允许：App 在后台时的提醒在通知栏里看不到（声音照常）。')
                .fontSize(13)
                .fontColor(this.notifyGranted ? this.p.textSecondary : this.p.warn)
                .id('notify_system_state')
              if (!this.notifyGranted) {
                Button('申请通知权限')
                  .plainButton(this.p)
                  .onClick(() => {
                    this.askPermission();
                  })
                  .id('notify_permission')
              }
            }
            .alignItems(HorizontalAlign.Start)
            .width('100%')
            .padding(12)
            .backgroundColor(this.p.surface1)
            .borderRadius(this.p.cardRadius)

            // —— 语音播报引擎 ——
            Column({ space: 8 }) {
              this.cardTitle('语音播报引擎')
              Flex({ wrap: FlexWrap.Wrap }) {
                ForEach(ENGINE_CHOICES, (c: EngineChoice) => {
                  Button(c.label)
                    .chip(this.p, this.s.tts.engine === c.kind)
                    .onClick(() => {
                      this.edit((x: NotifyConfig) => {
                        x.tts.engine = c.kind;
                      });
                    })
                    .id(`tts_engine_${c.tag}`)
                }, (c: EngineChoice) => c.tag)
              }
              if (this.s.tts.engine === TtsEngineKind.Local) {
                this.localParams()
              } else if (this.s.tts.engine === TtsEngineKind.Breezeblue) {
                this.breezeParams()
              } else {
                this.apiParams()
              }
              TextInput({ text: this.sample, placeholder: '试听文字' })
                .onChange((v: string) => {
                  this.sample = v;
                })
                .id('tts_sample')
              Button('立即试听（用已保存的引擎）')
                .plainButton(this.p)
                .enabled(this.sample.trim().length > 0)
                .onClick(() => {
                  this.preview();
                })
                .id('tts_preview')
            }
            .alignItems(HorizontalAlign.Start)
            .width('100%')
            .padding(12)
            .backgroundColor(this.p.surface1)
            .borderRadius(this.p.cardRadius)

            if (this.fieldName.length > 0) {
              Text(`${this.fieldName}：${this.fieldMsg}`)
                .fontSize(12)
                .fontColor(this.p.err)
                .id('notify_field_error')
            }
            ErrorLine({
              text: this.error,
              onDismiss: () => {
                this.error = '';
              }
            })
            Row({ space: 8 }) {
              Button(this.working ? '正在保存…' : '保存')
                .fontSize(14)
                .height(36)
                .backgroundColor(this.p.accentPrimary)
                .fontColor(this.p.onAccent)
                .enabled(this.dirty() && !this.working)
                .onClick(() => {
                  this.save();
                })
                .id('notify_save')
              Button('还原')
                .plainButton(this.p)
                .enabled(this.dirty() && !this.working)
                .onClick(() => {
                  this.revert();
                })
                .id('notify_revert')
            }
          }
        }
        .alignItems(HorizontalAlign.Start)
        .padding(16)
        .width('100%')
      }
      .width('100%')
      .height('100%')
      .align(Alignment.Top)
      .backgroundColor(this.p.surface0)
      .id('notify_page')
    }
    .title('提示与语音')
  }
}
