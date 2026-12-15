// FFI 20（契约 §1.20）的鸿蒙界面，照安卓 f56054d5 和聚焦弹层、iOS f22d1bba：
// - FocusPanel（A）：肺活量条展开后「聚焦 · 目标和约束」，盖在对话页上；
// - BlindspotsView（B）：记忆页第三个页签「盲区」，我不确定的事；
// - CompilePanel（D）：肺活量条展开后「这一步的上下文怎么拼的」（鸿蒙没有单独的体征页）；
// - RemoteSyncInterval（E）：远程连接页高级区「定时同步」。
import {
  BlindspotItem,
  BlindspotSummary,
  CompileStep,
  EngineApi,
  EngineError,
  FocusConstraintItem,
  FocusFileItem,
  FocusInfo,
  FocusNoteItem,
  FocusPinRequest,
  FocusPinWhat,
  LedgerDraftInput,
  describeError
} from '../../engine/EngineApi';
import { getEngine } from '../../engine/EngineHolder';
import { compactNum } from '../../common/chat/TimelineText';
import { Palette, paletteFor } from '../../common/Theme';

// —— 文字规则（和安卓、iOS 同一套） ——

export function focusSourceLabel(s: string): string {
  if (s === 'auto') {
    return '自动';
  }
  if (s === 'manual') {
    return '手写';
  }
  if (s === 'hard_constraint') {
    return '硬约束';
  }
  if (s === 'high_surprise') {
    return '意外发现';
  }
  return s;
}

export function focusStepLabel(s: string): string {
  if (s === 'pending') {
    return '还没开始';
  }
  if (s === 'running') {
    return '进行中';
  }
  if (s === 'done') {
    return '完成了';
  }
  return s;
}

export function focusErrorText(e: Error): string {
  if (e instanceof EngineError) {
    if (e.code === 'FOCUS_PIN_LIMIT') {
      return '便签最多 8 条：先删掉一条';
    }
    if (e.code === 'FOCUS_PIN_BUDGET') {
      return '置顶的内容合计超过 600 token 了：先取消一些置顶，或者写短一点';
    }
    if (e.field === 'path') {
      return '这个文件路径不能置顶';
    }
    if (e.field === 'text') {
      return '还没有目标：先写一个目标再置顶';
    }
  }
  return describeError(e);
}

/** 定时同步：0 或 10..3600 才合法；不合法返回 -1（不悄悄夹值）。 */
export function parseSyncSecs(raw: string): number {
  const t = raw.trim();
  if (!/^\d{1,5}$/.test(t)) {
    return -1;
  }
  const n = Number(t);
  return n === 0 || (n >= 10 && n <= 3600) ? n : -1;
}

export function syncLabel(secs: number): string {
  if (secs === 0) {
    return '关掉了（只在连上、切会话时同步）';
  }
  if (secs >= 60 && secs % 60 === 0) {
    return `每 ${secs / 60} 分钟`;
  }
  return `每 ${secs} 秒`;
}

/** 编译清单堆叠条每段的比例：分母取预算和合计里大的那个；全 0 给空。 */
export function compileFractions(segs: number[], budget: number): number[] {
  const total = segs.reduce((a: number, b: number) => a + b, 0);
  const denom = Math.max(total, budget);
  if (denom <= 0) {
    return [];
  }
  return segs.map((x: number) => x / denom);
}

const SEGMENT_NAMES: string[] = ['固定核心', '聚焦态', '编译记忆', '热对话', '当前输入'];

function segmentsOf(m: CompileStep): number[] {
  return [m.staticCore, m.focusState, m.compiledMemory, m.hotDialog, m.currentInput];
}

function breakText(code: string): string {
  switch (code) {
    case 'model-switch':
      return '换了模型';
    case 'tools-changed':
      return '工具列表变了';
    case 'compact':
      return '刚换过气';
    case 'persona-changed':
      return '人格变了';
    case 'manual-changed':
      return '手册变了';
    case 'index-changed':
      return '索引变了';
    case 'window-slide':
      return '窗口往前滑了';
    case 'trimmed':
      return '裁掉了旧材料';
    case 'turn-fold':
      return '旧回合折叠了';
    default:
      return code;
  }
}

// —— A 聚焦 ——

@Component
export struct FocusPanel {
  @StorageProp('isDark') isDark: boolean = false;
  @StorageProp('themeId') themeId: string = '';
  @Prop sessionId: string = '';
  @State info: FocusInfo | null = null;
  @State err: string = '';
  @State goalText: string = '';
  @State editingGoal: boolean = false;
  @State newConstraint: string = '';
  @State newNote: string = '';
  private engine: EngineApi = getEngine();
  onClose: () => void = () => {};

  get p(): Palette {
    return paletteFor(this.isDark, this.themeId);
  }

  aboutToAppear(): void {
    this.load();
  }

  async load(): Promise<void> {
    try {
      this.info = await this.engine.focusState(this.sessionId);
      this.err = '';
    } catch (e) {
      this.err = focusErrorText(e as Error);
    }
  }

  async pin(r: FocusPinRequest): Promise<void> {
    try {
      this.info = await this.engine.focusPin(this.sessionId, r);
      this.err = '';
    } catch (e) {
      this.err = focusErrorText(e as Error);
    }
  }

  async unpin(pinId: string): Promise<void> {
    try {
      this.info = await this.engine.focusUnpin(this.sessionId, pinId);
      this.err = '';
    } catch (e) {
      this.err = focusErrorText(e as Error);
    }
  }

  @Builder
  title(t: string) {
    Text(t)
      .fontSize(14)
      .fontWeight(FontWeight.Bold)
      .fontColor(this.p.textPrimary)
      .margin({ top: 6 })
  }

  @Builder
  link(t: string, linkId: string, action: () => void) {
    Text(t)
      .fontSize(13)
      .fontColor(this.p.accentPrimary)
      .padding({ top: 2, bottom: 2 })
      .onClick(action)
      .id(linkId)
  }

  build() {
    Column({ space: 8 }) {
      Row({ space: 8 }) {
        Text('聚焦 · 目标和约束')
          .fontSize(17)
          .fontWeight(FontWeight.Bold)
          .fontColor(this.p.textPrimary)
          .layoutWeight(1)
        Text('关闭')
          .fontSize(14)
          .fontColor(this.p.textSecondary)
          .onClick(() => {
            this.onClose();
          })
          .id('focus_close')
      }
      .width('100%')
      Text('这一段放在每一步上下文的最前面，帮它记住在做什么、有什么不能碰。置顶的不会被挤掉。')
        .fontSize(12)
        .fontColor(this.p.textMuted)
      if (this.err.length > 0) {
        Text(this.err)
          .fontSize(12)
          .fontColor(this.p.err)
          .id('focus_error')
      }
      Scroll() {
        Column({ space: 6 }) {
          if (this.info === null) {
            Text('读取中…')
              .fontSize(12)
              .fontColor(this.p.textMuted)
          } else {
            this.title('目标')
            Row({ space: 6 }) {
              Text((this.info as FocusInfo).goal?.text ?? '还没有目标')
                .fontSize(14)
                .fontColor(this.p.textPrimary)
                .layoutWeight(1)
              if ((this.info as FocusInfo).goal !== undefined) {
                Text(focusSourceLabel((this.info as FocusInfo).goal?.source ?? '') +
                  ((this.info as FocusInfo).goal?.pinned === true ? ' · 已置顶' : ''))
                  .fontSize(11)
                  .fontColor((this.info as FocusInfo).goal?.pinned === true ? this.p.ok : this.p.textMuted)
              }
            }
            .width('100%')
            .id('focus_goal')
            Row({ space: 16 }) {
              if ((this.info as FocusInfo).goal !== undefined && (this.info as FocusInfo).goal?.pinned !== true) {
                this.link('置顶当前目标', 'focus_goal_pin', () => {
                  const r: FocusPinRequest = { kind: FocusPinWhat.Goal };
                  this.pin(r);
                })
              }
              if ((this.info as FocusInfo).goal?.pinned === true) {
                this.link('取消置顶', 'focus_goal_unpin', () => {
                  this.unpin((this.info as FocusInfo).goal?.pinId ?? 'goal');
                })
              }
              this.link(this.editingGoal ? '不改了' : '改写目标', 'focus_goal_edit', () => {
                this.editingGoal = !this.editingGoal;
                this.goalText = (this.info as FocusInfo).goal?.text ?? '';
              })
            }
            if (this.editingGoal) {
              TextInput({ text: this.goalText, placeholder: '目标（160 字以内）' })
                .maxLength(160)
                .onChange((v: string) => {
                  this.goalText = v;
                })
              this.link('改写并置顶', 'focus_goal_save', () => {
                const t = this.goalText.trim();
                if (t.length === 0) {
                  return;
                }
                this.editingGoal = false;
                const r: FocusPinRequest = { kind: FocusPinWhat.Goal, text: t };
                this.pin(r);
              })
            }
            if ((this.info as FocusInfo).currentStep !== undefined) {
              Text(`当前步：${(this.info as FocusInfo).currentStep?.title ?? ''} · ${focusStepLabel((this.info as FocusInfo).currentStep?.status ?? '')}` +
                `（${(this.info as FocusInfo).currentStep?.completed ?? 0}/${(this.info as FocusInfo).currentStep?.total ?? 0}）`)
                .fontSize(12)
                .fontColor(this.p.textSecondary)
            }

            this.title('约束')
            if ((this.info as FocusInfo).constraints.length === 0) {
              Text('还没有约束。')
                .fontSize(12)
                .fontColor(this.p.textMuted)
            }
            ForEach((this.info as FocusInfo).constraints, (c: FocusConstraintItem, i: number) => {
              Row({ space: 6 }) {
                Column({ space: 2 }) {
                  Text(c.text)
                    .fontSize(13)
                    .fontColor(this.p.textPrimary)
                    .maxLines(3)
                  Text(focusSourceLabel(c.source) + (c.reference !== undefined ? ` · 出处 ${c.reference}` : ''))
                    .fontSize(11)
                    .fontColor(this.p.textMuted)
                }
                .alignItems(HorizontalAlign.Start)
                .layoutWeight(1)
                Toggle({ type: ToggleType.Switch, isOn: c.pinned })
                  .selectedColor(this.p.accentPrimary)
                  .onChange((on: boolean) => {
                    if (on) {
                      const r: FocusPinRequest = { kind: FocusPinWhat.Constraint, id: c.pinId };
                      this.pin(r);
                    } else {
                      this.unpin(c.pinId);
                    }
                  })
                  .id(`focus_constraint_${i}`)
              }
              .width('100%')
            }, (c: FocusConstraintItem) => `${c.pinId}|${c.pinned}`)
            Row({ space: 6 }) {
              TextInput({ text: this.newConstraint, placeholder: '新增一条约束' })
                .maxLength(140)
                .layoutWeight(1)
                .onChange((v: string) => {
                  this.newConstraint = v;
                })
                .id('focus_constraint_new')
              this.link('加上', 'focus_constraint_add', () => {
                const t = this.newConstraint.trim();
                if (t.length === 0) {
                  return;
                }
                this.newConstraint = '';
                const r: FocusPinRequest = { kind: FocusPinWhat.Constraint, text: t };
                this.pin(r);
              })
            }
            .width('100%')

            if ((this.info as FocusInfo).activeFiles.length > 0) {
              this.title('活跃文件')
              ForEach((this.info as FocusInfo).activeFiles, (f: FocusFileItem, i: number) => {
                Row({ space: 6 }) {
                  Text(f.path)
                    .fontSize(13)
                    .fontColor(this.p.textPrimary)
                    .maxLines(1)
                    .textOverflow({ overflow: TextOverflow.Ellipsis })
                    .layoutWeight(1)
                  Text(f.op === 'write' ? '改过' : '读过')
                    .fontSize(11)
                    .fontColor(f.op === 'write' ? this.p.warn : this.p.textMuted)
                  Toggle({ type: ToggleType.Switch, isOn: f.pinned })
                    .selectedColor(this.p.accentPrimary)
                    .onChange((on: boolean) => {
                      if (on) {
                        const r: FocusPinRequest = { kind: FocusPinWhat.File, path: f.path };
                        this.pin(r);
                      } else {
                        this.unpin(f.pinId);
                      }
                    })
                    .id(`focus_file_${i}`)
                }
                .width('100%')
              }, (f: FocusFileItem) => `${f.pinId}|${f.pinned}`)
            }

            this.title(`便签（已用 ${(this.info as FocusInfo).notes.length} / 8）`)
            ForEach((this.info as FocusInfo).notes, (n: FocusNoteItem, i: number) => {
              Row({ space: 6 }) {
                Text(n.text)
                  .fontSize(13)
                  .fontColor(this.p.textPrimary)
                  .layoutWeight(1)
                Text('删除')
                  .fontSize(13)
                  .fontColor(this.p.err)
                  .onClick(() => {
                    this.unpin(n.pinId);
                  })
                  .id(`focus_note_del_${i}`)
              }
              .width('100%')
              .id(`focus_note_${i}`)
            }, (n: FocusNoteItem) => n.pinId)
            if ((this.info as FocusInfo).notes.length < 8) {
              Row({ space: 6 }) {
                TextInput({ text: this.newNote, placeholder: '加一条便签（200 字以内）' })
                  .maxLength(200)
                  .layoutWeight(1)
                  .onChange((v: string) => {
                    this.newNote = v;
                  })
                  .id('focus_note_new')
                this.link('加上', 'focus_note_add', () => {
                  const t = this.newNote.trim();
                  if (t.length === 0) {
                    return;
                  }
                  this.newNote = '';
                  const r: FocusPinRequest = { kind: FocusPinWhat.Note, text: t };
                  this.pin(r);
                })
              }
              .width('100%')
            }
            Text(((this.info as FocusInfo).renderTokens > 0 ? `下一步这一段约 ${(this.info as FocusInfo).renderTokens} token。` :
              '下一步不放这一段（内容都是空的）。') + ((this.info as FocusInfo).truncated ? '有没置顶的项因为预算被挤掉了。' : ''))
              .fontSize(12)
              .fontColor(this.p.textSecondary)
              .margin({ top: 6 })
            Text('改动从下一步起生效，正在跑的回合不受影响。')
              .fontSize(11)
              .fontColor(this.p.textMuted)
          }
        }
        .alignItems(HorizontalAlign.Start)
        .width('100%')
      }
      .layoutWeight(1)
      .width('100%')
      .align(Alignment.Top)
    }
    .width('100%')
    .height('100%')
    .padding(16)
    .backgroundColor(this.p.surface0)
    .id('focus_sheet')
  }
}

// —— D 编译清单 ——

@Component
export struct CompilePanel {
  @StorageProp('isDark') isDark: boolean = false;
  @StorageProp('themeId') themeId: string = '';
  @Prop sessionId: string = '';
  @State list: CompileStep[] = [];
  @State loaded: boolean = false;
  @State err: string = '';
  private engine: EngineApi = getEngine();
  onClose: () => void = () => {};

  get p(): Palette {
    return paletteFor(this.isDark, this.themeId);
  }

  colors(): string[] {
    return [this.p.accentSecondary, this.p.info, this.p.ok, this.p.accentPrimary, this.p.warn];
  }

  aboutToAppear(): void {
    this.load();
  }

  async load(): Promise<void> {
    try {
      this.list = await this.engine.compileManifests(this.sessionId, 20);
    } catch (e) {
      this.err = describeError(e as Error);
    }
    this.loaded = true;
  }

  turnLabel(m: CompileStep, i: number): string {
    // 回合换了（anchorSeq 和上一条不同）才写一行回合头
    const prev = i > 0 ? this.list[i - 1] : undefined;
    if (prev !== undefined && m.anchorSeq !== undefined && prev.anchorSeq === m.anchorSeq) {
      return '';
    }
    return m.anchorSeq !== undefined ? `回合 · 从第 ${m.anchorSeq} 帧起` : '回合';
  }

  extra(m: CompileStep): string {
    const parts: string[] = [`缓存读 ${compactNum(m.cacheReadTokens)} · 写 ${compactNum(m.cacheWriteTokens)}`];
    if (m.trimmedRounds > 0 || m.trimmedMaterials > 0) {
      parts.push(`裁掉 ${m.trimmedRounds} 轮、${m.trimmedMaterials} 份材料`);
    }
    if (m.stepMaskedResults > 0) {
      parts.push(`遮蔽 ${m.stepMaskedResults} 条，省 ${compactNum(m.stepMaskSavedTokens)}`);
    }
    return parts.join(' · ');
  }

  @Builder
  stepRow(m: CompileStep) {
    Column({ space: 4 }) {
      Row({ space: 6 }) {
        Text(`第 ${m.step} 步`)
          .fontSize(12)
          .fontWeight(FontWeight.Medium)
          .fontColor(this.p.textPrimary)
        Text(`${m.model} · ${compactNum(m.total)} / ${compactNum(m.budget)}`)
          .fontSize(11)
          .fontFamily('monospace')
          .fontColor(this.p.textSecondary)
          .layoutWeight(1)
        Text(m.prefixStable ? `前缀稳定 ${Math.round(m.prefixMatchRatio * 100)}%` :
          `前缀断开：${m.breakReason !== undefined ? breakText(m.breakReason) : '原因不明'}`)
          .fontSize(11)
          .fontColor(m.prefixStable ? this.p.ok : this.p.warn)
          .id(m.prefixStable ? `compile_ok_${m.manifestId}` : `compile_break_${m.manifestId}`)
      }
      .width('100%')
      Row() {
        ForEach(compileFractions(segmentsOf(m), m.budget), (f: number, i: number) => {
          Column()
            .width(`${f * 100}%`)
            .height(6)
            .backgroundColor(this.colors()[i])
        }, (f: number, i: number) => `${i}|${f}`)
      }
      .width('100%')
      .height(6)
      .borderRadius(3)
      .clip(true)
      .backgroundColor(this.p.surface2)
      Text(this.extra(m))
        .fontSize(11)
        .fontColor(this.p.textMuted)
    }
    .alignItems(HorizontalAlign.Start)
    .width('100%')
    .id(`compile_step_${m.manifestId}`)
  }

  build() {
    Column({ space: 8 }) {
      Row({ space: 8 }) {
        Text('这一步的上下文怎么拼的')
          .fontSize(17)
          .fontWeight(FontWeight.Bold)
          .fontColor(this.p.textPrimary)
          .layoutWeight(1)
        Text('关闭')
          .fontSize(14)
          .fontColor(this.p.textSecondary)
          .onClick(() => {
            this.onClose();
          })
          .id('compile_close')
      }
      .width('100%')
      Row({ space: 8 }) {
        ForEach(SEGMENT_NAMES, (n: string, i: number) => {
          Row({ space: 3 }) {
            Column().width(8).height(8).borderRadius(2).backgroundColor(this.colors()[i])
            Text(n)
              .fontSize(11)
              .fontColor(this.p.textSecondary)
          }
        }, (n: string) => n)
      }
      if (this.err.length > 0) {
        Text(this.err)
          .fontSize(12)
          .fontColor(this.p.err)
      }
      Scroll() {
        Column({ space: 8 }) {
          if (this.loaded && this.list.length === 0) {
            Text('这个会话还没有编译清单（说过话才有）。')
              .fontSize(12)
              .fontColor(this.p.textMuted)
          }
          ForEach(this.list, (m: CompileStep, i: number) => {
            if (this.turnLabel(m, i).length > 0) {
              Text(this.turnLabel(m, i))
                .fontSize(12)
                .fontColor(this.p.textPrimary)
                .margin({ top: 6 })
            }
            this.stepRow(m)
          }, (m: CompileStep) => m.manifestId)
        }
        .alignItems(HorizontalAlign.Start)
        .width('100%')
      }
      .layoutWeight(1)
      .width('100%')
      .align(Alignment.Top)
    }
    .width('100%')
    .height('100%')
    .padding(16)
    .backgroundColor(this.p.surface0)
    .id('compile_card')
  }
}

// —— B 盲区 ——

@Component
export struct BlindspotsView {
  @StorageProp('isDark') isDark: boolean = false;
  @StorageProp('themeId') themeId: string = '';
  @Prop ledgerName: string = '';
  @State summary: BlindspotSummary | null = null;
  @State note: string = '';
  @State teachTopic: string = '';
  @State teachText: string = '';
  private engine: EngineApi = getEngine();

  get p(): Palette {
    return paletteFor(this.isDark, this.themeId);
  }

  aboutToAppear(): void {
    this.reload();
  }

  async reload(): Promise<void> {
    this.summary = await this.engine.blindspots(50);
  }

  /** teach 非空时先写一条账本 fact（写入者用最近的会话），拿门牌再解盲。 */
  async resolve(topic: string, teach: string): Promise<void> {
    try {
      let ptr: string | undefined = undefined;
      const t = teach.trim();
      if (t.length > 0) {
        const sessions = await this.engine.listSessions();
        let writer = '';
        let newest = -1;
        for (const s of sessions) {
          if (s.updatedAt > newest) {
            newest = s.updatedAt;
            writer = s.id;
          }
        }
        if (writer.length === 0) {
          writer = (await this.engine.createSession()).id;
        }
        const draft: LedgerDraftInput = { entryType: 'fact', text: t, sessionId: writer };
        const row = await this.engine.ledgerAppend(draft);
        ptr = `墨:${row.rowId}`;
      }
      const r = await this.engine.resolveBlindspot(topic, ptr);
      this.note = r === null ? '这个话题已经不在列表里了' : (ptr !== undefined ? `记下了，以后问到「${topic}」就能找到` : '已标为解决');
    } catch (e) {
      this.note = describeError(e as Error);
    }
    this.teachTopic = '';
    await this.reload();
  }

  @Builder
  item(b: BlindspotItem, i: number) {
    Column({ space: 4 }) {
      Row({ space: 6 }) {
        Text(b.topic)
          .fontSize(14)
          .fontWeight(FontWeight.Medium)
          .fontColor(this.p.textPrimary)
          .layoutWeight(1)
        Text(b.status === 'open' ? '没解决' : '已解决')
          .fontSize(12)
          .fontColor(b.status === 'open' ? this.p.warn : this.p.ok)
      }
      .width('100%')
      Text(`问到 ${b.abstainCount} 次 · 最近 ${b.lastAbstainAt.replace('T', ' ').substring(0, 16)}`)
        .fontSize(11)
        .fontColor(this.p.textMuted)
      if (b.lastReason.length > 0) {
        Text(b.lastReason)
          .fontSize(12)
          .fontColor(this.p.textSecondary)
      }
      ForEach(b.samples, (s: string) => {
        Text(`「${s}」`)
          .fontSize(11)
          .fontColor(this.p.textMuted)
      }, (s: string, k: number) => `${k}`)
      if (b.status === 'open') {
        Row({ space: 16 }) {
          Text('补一条记忆')
            .fontSize(13)
            .fontColor(this.p.accentPrimary)
            .onClick(() => {
              this.teachTopic = b.topic;
              this.teachText = `关于「${b.topic}」：`;
            })
            .id(`blindspot_teach_${i}`)
          Text('已经说过了')
            .fontSize(13)
            .fontColor(this.p.textSecondary)
            .onClick(() => {
              this.resolve(b.topic, '');
            })
            .id(`blindspot_resolve_${i}`)
        }
        if (this.teachTopic === b.topic) {
          Column({ space: 6 }) {
            Text(`写进${this.ledgerName}（事实），这个话题就标为解决，以后检索能找到它。`)
              .fontSize(12)
              .fontColor(this.p.textMuted)
            TextArea({ text: this.teachText })
              .onChange((v: string) => {
                this.teachText = v;
              })
              .id('blindspot_note')
            Row({ space: 12 }) {
              Text('算了')
                .fontSize(13)
                .fontColor(this.p.textSecondary)
                .onClick(() => {
                  this.teachTopic = '';
                })
              Text('写入并解决')
                .fontSize(13)
                .fontColor(this.p.accentPrimary)
                .onClick(() => {
                  this.resolve(b.topic, this.teachText);
                })
                .id('blindspot_save')
            }
          }
          .alignItems(HorizontalAlign.Start)
          .width('100%')
        }
      } else if (b.resolvedAt !== undefined) {
        Text(`解决于 ${(b.resolvedAt ?? '').replace('T', ' ').substring(0, 16)}` + (b.resolvedByPtr !== undefined ? ` · 来自 ${b.resolvedByPtr}` : ''))
          .fontSize(11)
          .fontColor(this.p.textMuted)
      }
    }
    .alignItems(HorizontalAlign.Start)
    .width('100%')
    .padding(12)
    .backgroundColor(this.p.surface1)
    .borderRadius(this.p.cardRadius)
    .border({ width: { left: 3 }, color: b.status === 'open' ? this.p.warn : this.p.ok })
    .id(`blindspot_${i}`)
  }

  build() {
    Scroll() {
      Column({ space: 10 }) {
        Text('检索时拿不准、找不到的话题。告诉它一次（补一条记忆），以后再问到就能答上。')
          .fontSize(12)
          .fontColor(this.p.textMuted)
        Text('刷新')
          .fontSize(13)
          .fontColor(this.p.accentPrimary)
          .onClick(() => {
            this.reload();
          })
        if (this.summary !== null) {
          Text(`还没解决 ${(this.summary as BlindspotSummary).openCount} 个 · 已解决 ${(this.summary as BlindspotSummary).resolvedCount} 个 · 共 ${(this.summary as BlindspotSummary).totalCount} 个`)
            .fontSize(14)
            .fontColor(this.p.textPrimary)
            .id('blindspots_counts')
          if ((this.summary as BlindspotSummary).items.length === 0) {
            Text('目前没有拿不准的话题。')
              .fontSize(12)
              .fontColor(this.p.textMuted)
          }
          ForEach((this.summary as BlindspotSummary).items, (b: BlindspotItem, i: number) => {
            this.item(b, i)
          }, (b: BlindspotItem) => `${b.topic}|${b.status}|${b.abstainCount}`)
        }
        if (this.note.length > 0) {
          Text(this.note)
            .fontSize(12)
            .fontColor(this.p.textSecondary)
        }
      }
      .alignItems(HorizontalAlign.Start)
      .padding(16)
      .width('100%')
    }
    .width('100%')
    .height('100%')
    .align(Alignment.Top)
    .id('blindspots_page')
  }
}

// —— E 远程定时同步 ——

@Component
export struct RemoteSyncInterval {
  @StorageProp('isDark') isDark: boolean = false;
  @StorageProp('themeId') themeId: string = '';
  @State current: number = -1;
  @State custom: string = '';
  @State note: string = '';
  private engine: EngineApi = getEngine();

  get p(): Palette {
    return paletteFor(this.isDark, this.themeId);
  }

  aboutToAppear(): void {
    this.engine.remoteSyncInterval().then((s: number) => {
      this.current = s;
    });
  }

  async set(secs: number): Promise<void> {
    try {
      await this.engine.setRemoteSyncInterval(secs);
      this.current = secs;
      this.custom = '';
      this.note = `定时同步：${syncLabel(secs)}`;
    } catch (e) {
      this.note = describeError(e as Error);
    }
  }

  @Builder
  preset(secs: number, label: string) {
    Text(label)
      .fontSize(13)
      .padding({ left: 10, right: 10, top: 4, bottom: 4 })
      .borderRadius(12)
      .fontColor(this.current === secs ? this.p.onAccent : this.p.textPrimary)
      .backgroundColor(this.current === secs ? this.p.accentPrimary : this.p.surface2)
      .onClick(() => {
        this.set(secs);
      })
      .id(`remote_sync_${secs}`)
  }

  build() {
    Column({ space: 6 }) {
      Text('定时同步')
        .fontSize(14)
        .fontWeight(FontWeight.Medium)
        .fontColor(this.p.textPrimary)
      Text(this.current >= 0 ? `现在：${syncLabel(this.current)}` : '读取中…')
        .fontSize(12)
        .fontColor(this.p.textSecondary)
      Row({ space: 8 }) {
        this.preset(0, '关')
        this.preset(30, '30 秒')
        this.preset(60, '1 分钟')
        this.preset(300, '5 分钟')
      }
      Row({ space: 8 }) {
        TextInput({ text: this.custom, placeholder: '自定义（秒，0 或 10～3600）' })
          .type(InputType.Number)
          .layoutWeight(1)
          .onChange((v: string) => {
            this.custom = v;
          })
          .id('remote_sync_custom')
        Text('用这个间隔')
          .fontSize(13)
          .fontColor(parseSyncSecs(this.custom) >= 0 ? this.p.accentPrimary : this.p.textMuted)
          .onClick(() => {
            const s = parseSyncSecs(this.custom);
            if (s >= 0) {
              this.set(s);
            }
          })
          .id('remote_sync_save')
      }
      .width('100%')
      if (this.note.length > 0) {
        Text(this.note)
          .fontSize(12)
          .fontColor(this.p.textSecondary)
      }
      Text('连着电脑时，每隔这么久补拉一次电脑那边的新消息；关掉就只在连上、切会话时同步。已连着时马上按新间隔重新计时。')
        .fontSize(11)
        .fontColor(this.p.textMuted)
    }
    .alignItems(HorizontalAlign.Start)
    .width('100%')
    .id('remote_sync')
  }
}
