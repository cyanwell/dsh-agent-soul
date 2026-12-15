// 会话正文检索（F02，FFI 17 searchSessions；照安卓 chat/SessionSearch.kt 和 ChatScreen 的 SessionDrawer）：
// 会话列表的搜索框输入 2 个字起，标题匹配下面再列「正文里提到的」。输入停 400ms 再查，换了关键字就丢掉上一次的结果；
// 删掉的会话内核本来就搜不到。每条命中：会话标题、归档徽章、时间、命中片段（检索词标出来）、第几帧 · 帧类型；点了打开那个会话并滚到这一帧。
// 标题、ID 的匹配在对话页的会话列表里做，这里只管正文。
import { EchoHitItem, describeError } from '../../engine/EngineApi';
import { getEngine } from '../../engine/EngineHolder';
import { HighlightPart, echoTime, highlightParts, hitKindLabel } from '../../common/chat/EchoText';
import { Palette, paletteFor } from '../../common/Theme';

/** 输入几个字起查正文。中文两个字就是一个词，所以 2 个字就查。 */
export const BODY_MIN_CHARS: number = 2;
/** 输入停下多久再查（毫秒）。 */
const BODY_DEBOUNCE_MS: number = 400;
/** 一次最多取几条。 */
const BODY_LIMIT: number = 30;

@Component
export struct SessionBodySearch {
  @StorageProp('isDark') isDark: boolean = false;
  @StorageProp('themeId') themeId: string = '';
  /** 检索词（对话页去掉首尾空白后传进来）。 */
  @Prop @Watch('onQuery') query: string = '';
  /** 会话 id → 显示的标题（本机改过名的用本机的）；找不到给空串，这时用引擎给的标题。 */
  titleOf: (sessionId: string) => string = (sessionId: string): string => '';
  /** 点了一条命中：会话 id、命中的帧号（没有是 -1）。 */
  onOpenHit: (sessionId: string, seq: number) => void = (sessionId: string, seq: number) => {};

  @State searching: boolean = false;
  @State hits: EchoHitItem[] = [];
  @State error: string = '';
  private timer: number = -1;
  /** 每查一次加一：晚回来的旧结果不用。 */
  private reqSeq: number = 0;

  get p(): Palette {
    return paletteFor(this.isDark, this.themeId);
  }

  aboutToAppear(): void {
    this.onQuery();
  }

  aboutToDisappear(): void {
    this.reqSeq += 1;
    this.stopTimer();
  }

  stopTimer(): void {
    if (this.timer >= 0) {
      clearTimeout(this.timer);
      this.timer = -1;
    }
  }

  onQuery(): void {
    this.reqSeq += 1;
    this.stopTimer();
    this.hits = [];
    this.error = '';
    const q = this.query.trim();
    if (q.length < BODY_MIN_CHARS) {
      this.searching = false;
      return;
    }
    this.searching = true;
    const mine = this.reqSeq;
    this.timer = setTimeout(() => {
      this.timer = -1;
      this.run(q, mine);
    }, BODY_DEBOUNCE_MS);
  }

  async run(q: string, mine: number): Promise<void> {
    try {
      const r = await getEngine().searchSessions(q, BODY_LIMIT);
      if (mine !== this.reqSeq) {
        return;
      }
      this.hits = r.hits.filter((h: EchoHitItem) => h.sessionId !== undefined && (h.sessionId as string).length > 0);
    } catch (e) {
      if (mine !== this.reqSeq) {
        return;
      }
      this.error = `正文检索没成功：${describeError(e as Error)}`;
    }
    this.searching = false;
  }

  hitTitle(h: EchoHitItem): string {
    const sid = h.sessionId ?? '';
    const local = this.titleOf(sid);
    if (local.length > 0) {
      return local;
    }
    const t = h.sessionTitle ?? '';
    if (t.length > 0) {
      return t;
    }
    return `会话 ${sid.substring(Math.max(0, sid.length - 10))}`;
  }

  hitFoot(h: EchoHitItem): string {
    const parts: string[] = [];
    if (h.seq !== undefined) {
      parts.push(`第 ${h.seq} 帧`);
    }
    parts.push(hitKindLabel(h.kind));
    return parts.join(' · ');
  }

  headText(): string {
    if (this.searching) {
      return '正文里提到的 · 检索中…';
    }
    if (this.error.length > 0) {
      return '正文里提到的';
    }
    return `正文里提到的（${this.hits.length} 条）`;
  }

  @Builder
  hitRow(h: EchoHitItem, i: number) {
    Column({ space: 2 }) {
      Row({ space: 6 }) {
        Text(this.hitTitle(h))
          .fontSize(14)
          .fontWeight(FontWeight.Bold)
          .fontColor(this.p.textPrimary)
          .maxLines(1)
          .textOverflow({ overflow: TextOverflow.Ellipsis })
          .layoutWeight(1)
        if (h.archived) {
          Text('归档')
            .fontSize(10)
            .fontColor(this.p.warn)
            .padding({ left: 5, right: 5, top: 1, bottom: 1 })
            .borderRadius(4)
            .border({ width: 1, color: this.p.warn })
        }
        Text(echoTime(h.t))
          .fontSize(11)
          .fontFamily('monospace')
          .fontColor(this.p.textMuted)
      }
      .width('100%')
      Text() {
        ForEach(highlightParts(h.snippet.replace(/\n/g, ' '), this.query), (pt: HighlightPart) => {
          Span(pt.text)
            .fontColor(pt.on ? this.p.accentPrimary : this.p.textSecondary)
            .fontWeight(pt.on ? FontWeight.Bold : FontWeight.Normal)
        }, (pt: HighlightPart, k: number) => `${k}`)
      }
      .fontSize(12)
      .maxLines(3)
      .textOverflow({ overflow: TextOverflow.Ellipsis })
      .width('100%')
      Text(this.hitFoot(h))
        .fontSize(11)
        .fontFamily('monospace')
        .fontColor(this.p.textMuted)
    }
    .alignItems(HorizontalAlign.Start)
    .width('100%')
    .padding({ left: 10, right: 10, top: 6, bottom: 6 })
    .backgroundColor(this.p.surface1)
    .borderRadius(10)
    .onClick(() => {
      this.onOpenHit(h.sessionId ?? '', h.seq !== undefined ? h.seq : -1);
    })
    .id(`drawer_hit_${i}`)
  }

  build() {
    Column({ space: 6 }) {
      Column({ space: 2 }) {
        Text(this.headText())
          .fontSize(12)
          .fontColor(this.p.accentPrimary)
        if (this.error.length > 0) {
          Text(this.error)
            .fontSize(12)
            .fontColor(this.p.err)
            .width('100%')
            .id('drawer_body_error')
        }
        if (!this.searching && this.error.length === 0 && this.hits.length === 0) {
          Text('正文里也没找到。')
            .fontSize(12)
            .fontColor(this.p.textMuted)
        }
      }
      .alignItems(HorizontalAlign.Start)
      .width('100%')
      .padding({ left: 6, top: 6 })
      .id('drawer_body_header')
      ForEach(this.hits, (h: EchoHitItem, i: number) => {
        this.hitRow(h, i)
      }, (h: EchoHitItem, i: number) => `${this.query}|${i}|${h.ptr}`)
    }
    .width('100%')
  }
}
