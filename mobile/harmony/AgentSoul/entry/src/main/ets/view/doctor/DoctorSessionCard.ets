// 设置 → 体检 →「会话回看」卡（G09，契约 §1.17 F sessionDiagnose）：回看一个会话，找绕圈、空转、重复、重影。
// 只读，不写任何东西；结果是「值得看一眼的段落」，不是判决。默认看最近更新的会话，可以换会话、按类型筛。
// 点某条发现，把它的范围门牌（ptr）交给外面（onOpenPtr），由体检页用 EchoOpenSheet 打开原文。
// 引擎代数（engineGeneration）变了就重取会话列表、回到「最近的会话」重看一遍。
import {
  DiagFindingInfo,
  DiagType,
  EngineApi,
  EngineError,
  SessionItem,
  describeError
} from '../../engine/EngineApi';
import { getEngine } from '../../engine/EngineHolder';
import { sessionTitle } from '../../common/SessionTitles';
import { Palette, paletteFor } from '../../common/Theme';

/** 一次最多看这么多条。 */
const FINDINGS_LIMIT: number = 30;
/** 会话选择最多列这么多个（按最近更新）。 */
const SESSIONS_SHOWN: number = 8;
/** 类型筛选：0 = 全部，其余同 DiagType 的值。 */
const KIND_FILTERS: number[] = [0, 1, 2, 3, 4];

/** 类型筛选值 → DiagType；0 是 null（全部）。 */
function kindOf(k: number): DiagType | null {
  if (k === 1) {
    return DiagType.Spin;
  }
  if (k === 2) {
    return DiagType.Empty;
  }
  if (k === 3) {
    return DiagType.Repeat;
  }
  if (k === 4) {
    return DiagType.Dup;
  }
  return null;
}

/** 会话诊断类型的中文（绕圈 / 空转 / 重复 / 重影）。 */
export function diagKindLabel(k: DiagType): string {
  if (k === DiagType.Spin) {
    return '绕圈';
  }
  if (k === DiagType.Empty) {
    return '空转';
  }
  if (k === DiagType.Repeat) {
    return '重复';
  }
  return '重影';
}

function filterLabel(k: number): string {
  const t = kindOf(k);
  return t === null ? '全部' : diagKindLabel(t);
}

function seqRange(f: DiagFindingInfo): string {
  return f.fromSeq === f.toSeq ? `第 ${f.fromSeq} 帧` : `第 ${f.fromSeq}–${f.toSeq} 帧`;
}

/** 每条发现的补充说明：涉及几次、样本、重影还在不在发生。 */
function findingDetail(f: DiagFindingInfo): string {
  const parts: string[] = [];
  if (f.kind === DiagType.Dup) {
    parts.push(`多写了 ${f.count} 帧`);
  } else {
    parts.push(`涉及 ${f.count} 条`);
  }
  if (f.sample !== undefined && f.sample.length > 0) {
    parts.push(`样本：${f.sample}`);
  }
  if (f.alive === true) {
    parts.push('最近 30 分钟内还在发生');
  } else if (f.alive === false) {
    parts.push('最近 30 分钟没再发生');
  }
  return parts.join(' · ');
}

@Component
export struct DoctorSessionCard {
  @StorageProp('isDark') isDark: boolean = false;
  @StorageProp('themeId') themeId: string = '';
  /** EngineHolder.ENGINE_GENERATION_KEY：引擎代数，变了就重取。 */
  @StorageProp('engineGeneration') @Watch('onGeneration') generation: number = 0;
  /** 点了某条发现：交出它的范围门牌。 */
  onOpenPtr: (ptr: string) => void = () => {};
  @State sessions: SessionItem[] = [];
  /** 看哪个会话；空串 = 最近更新的那个。 */
  @State sessionId: string = '';
  /** 类型筛选（KIND_FILTERS）。 */
  @State kind: number = 0;
  @State findings: DiagFindingInfo[] = [];
  @State loaded: boolean = false;
  @State loading: boolean = false;
  @State error: string = '';
  /** 没有会话可看时的说明。 */
  @State empty: string = '';
  private engine: EngineApi = getEngine();
  /** 只认最后一次发出的回看（换筛选时前一次可能还没回来）。 */
  private ticket: number = 0;

  get p(): Palette {
    return paletteFor(this.isDark, this.themeId);
  }

  aboutToAppear(): void {
    this.loadSessions();
    this.review();
  }

  onGeneration(): void {
    this.sessionId = '';
    this.loadSessions();
    this.review();
  }

  async loadSessions(): Promise<void> {
    try {
      const list = await this.engine.listSessions();
      list.sort((a: SessionItem, b: SessionItem) => b.updatedAt - a.updatedAt);
      this.sessions = list.slice(0, SESSIONS_SHOWN);
    } catch (e) {
      console.warn(`AgentSoul 取会话列表出错：${(e as Error).message}`);
    }
  }

  async review(): Promise<void> {
    this.ticket += 1;
    const mine = this.ticket;
    this.loading = true;
    this.error = '';
    this.empty = '';
    const sid: string | null = this.sessionId.length > 0 ? this.sessionId : null;
    try {
      const list = await this.engine.sessionDiagnose(sid, kindOf(this.kind), FINDINGS_LIMIT);
      if (mine !== this.ticket) {
        return;
      }
      this.findings = list;
      this.loaded = true;
    } catch (e) {
      if (mine !== this.ticket) {
        return;
      }
      this.findings = [];
      const err = e as Error;
      if (sid === null && err instanceof EngineError && err.code === 'NOT_FOUND') {
        this.empty = '还没有会话可以回看。';
        this.loaded = true;
      } else {
        this.error = describeError(err);
      }
    }
    this.loading = false;
  }

  pickSession(id: string): void {
    if (this.sessionId === id) {
      return;
    }
    this.sessionId = id;
    this.review();
  }

  pickKind(k: number): void {
    if (this.kind === k) {
      return;
    }
    this.kind = k;
    this.review();
  }

  /** 结果说的是哪个会话（按 id 找标题；找不到就用 id 尾巴）。 */
  sessionName(id: string): string {
    const s = this.sessions.find((x: SessionItem) => x.id === id);
    if (s !== undefined) {
      return sessionTitle(s);
    }
    return `会话 ${id.substring(Math.max(0, id.length - 10))}`;
  }

  emptyText(): string {
    const k = kindOf(this.kind);
    const what = k === null ? '绕圈、空转、重复、重影' : diagKindLabel(k);
    return `这个会话里没找到${what}。`;
  }

  /** 一个筛选小块。选中与否现取（@Builder 参数按值传）。 */
  @Builder
  kindChip(k: number) {
    Text(filterLabel(k))
      .fontSize(13)
      .fontColor(this.kind === k ? this.p.onAccent : this.p.textPrimary)
      .backgroundColor(this.kind === k ? this.p.accentPrimary : this.p.surface2)
      .borderRadius(12)
      .padding({ left: 10, right: 10, top: 4, bottom: 4 })
      .onClick(() => {
        this.pickKind(k);
      })
      .id(`diag_kind_${k}`)
  }

  build() {
    Column({ space: 8 }) {
      Text('会话回看')
        .fontSize(15)
        .fontWeight(FontWeight.Medium)
        .fontColor(this.p.textPrimary)
      Text('回看一个会话，找绕圈（同一个调用连着失败）、空转（连着几条没内容）、重复（同一大段反复出现）、重影（同一帧写了多次）。' +
        '找到的是值得看一眼的段落，不是判决；点一条打开原文。')
        .fontSize(12)
        .fontColor(this.p.textMuted)
      Scroll() {
        Row({ space: 6 }) {
          Text('最近的会话')
            .fontSize(13)
            .fontColor(this.sessionId.length === 0 ? this.p.onAccent : this.p.textPrimary)
            .backgroundColor(this.sessionId.length === 0 ? this.p.accentPrimary : this.p.surface2)
            .borderRadius(12)
            .padding({ left: 10, right: 10, top: 4, bottom: 4 })
            .onClick(() => {
              this.pickSession('');
            })
            .id('diag_session_latest')
          ForEach(this.sessions, (s: SessionItem, i: number) => {
            Text(sessionTitle(s))
              .fontSize(13)
              .maxLines(1)
              .textOverflow({ overflow: TextOverflow.Ellipsis })
              .constraintSize({ maxWidth: 160 })
              .fontColor(this.sessionId === s.id ? this.p.onAccent : this.p.textPrimary)
              .backgroundColor(this.sessionId === s.id ? this.p.accentPrimary : this.p.surface2)
              .borderRadius(12)
              .padding({ left: 10, right: 10, top: 4, bottom: 4 })
              .onClick(() => {
                this.pickSession(s.id);
              })
              .id(`diag_session_${i}`)
          }, (s: SessionItem) => s.id)
        }
      }
      .scrollable(ScrollDirection.Horizontal)
      .scrollBar(BarState.Off)
      .width('100%')
      .id('diag_sessions')
      Row({ space: 6 }) {
        ForEach(KIND_FILTERS, (k: number) => {
          this.kindChip(k)
        }, (k: number) => `kind${k}`)
      }
      .width('100%')
      .id('diag_kinds')
      if (this.loading) {
        Text('正在回看……')
          .fontSize(12)
          .fontColor(this.p.textSecondary)
      }
      if (this.error.length > 0) {
        Text(this.error)
          .fontSize(12)
          .fontColor(this.p.err)
          .id('diag_error')
      }
      if (this.empty.length > 0) {
        Text(this.empty)
          .fontSize(13)
          .fontColor(this.p.textSecondary)
          .id('diag_no_session')
      } else if (this.loaded && !this.loading && this.error.length === 0) {
        if (this.findings.length === 0) {
          Text(this.emptyText())
            .fontSize(13)
            .fontColor(this.p.ok)
            .id('diag_none')
        } else {
          Text(`在「${this.sessionName(this.findings[0].sessionId)}」里找到 ${this.findings.length} 处，按影响大小排：`)
            .fontSize(12)
            .fontColor(this.p.textSecondary)
            .id('diag_count')
          ForEach(this.findings, (f: DiagFindingInfo, i: number) => {
            Column({ space: 3 }) {
              Row({ space: 6 }) {
                Text(diagKindLabel(f.kind))
                  .fontSize(12)
                  .fontColor(f.kind === DiagType.Dup ? this.p.err : this.p.warn)
                  .padding({ left: 6, right: 6, top: 1, bottom: 1 })
                  .border({ width: 1, color: f.kind === DiagType.Dup ? this.p.err : this.p.warn, radius: 8 })
                Text(seqRange(f))
                  .fontSize(12)
                  .fontColor(this.p.textSecondary)
                  .layoutWeight(1)
                Text('看原文')
                  .fontSize(12)
                  .fontColor(this.p.accentPrimary)
              }
              .width('100%')
              Text(f.summary)
                .fontSize(13)
                .fontColor(this.p.textPrimary)
              Text(findingDetail(f))
                .fontSize(12)
                .fontColor(this.p.textSecondary)
              Text(f.ptr)
                .fontSize(11)
                .fontFamily('monospace')
                .fontColor(this.p.textMuted)
                .maxLines(1)
                .textOverflow({ overflow: TextOverflow.Ellipsis })
            }
            .alignItems(HorizontalAlign.Start)
            .width('100%')
            .padding(8)
            .backgroundColor(this.p.surface2)
            .borderRadius(8)
            .onClick(() => {
              this.onOpenPtr(f.ptr);
            })
            .id(`diag_finding_${i}`)
          }, (f: DiagFindingInfo, i: number) => `${i}|${f.ptr}|${f.kind}`)
        }
      }
    }
    .alignItems(HorizontalAlign.Start)
    .width('100%')
    .padding(12)
    .backgroundColor(this.p.surface1)
    .borderRadius(this.p.cardRadius)
    .id('doctor_sessions')
  }
}
