// 对话页的图（G06）：历史帧里的缩略图（按需取原图、解小图、进缓存），点开看大图（取原图，长边缩到 2048 以内）。
import image from '@ohos.multimedia.image';
import { describeError } from '../../engine/EngineApi';
import { getEngine } from '../../engine/EngineHolder';
import { cachedThumb, decodeImage, putThumb, thumbKey } from '../../common/chat/Images';
import { Palette, paletteFor } from '../../common/Theme';

/** 缩略图边长（vp）和解码时的长边（px，按 2 倍屏算）。 */
export const THUMB_SIZE: number = 58;
const THUMB_EDGE: number = 116;
const VIEWER_EDGE: number = 2048;

/** 历史帧里的一张缩略图：第一次出现时取原图解小图，记进缓存；点一下看大图。 */
@Component
export struct FrameThumb {
  @StorageProp('isDark') isDark: boolean = false;
  @StorageProp('themeId') themeId: string = '';
  sessionId: string = '';
  seq: number = 0;
  index: number = 0;
  onOpen: () => void = () => {};
  /** 0 读取中 / 1 好了 / 2 读不出。PixelMap 不放进 @State，只用这个数字触发刷新。 */
  @State stage: number = 0;
  private pm: image.PixelMap | null = null;

  get p(): Palette {
    return paletteFor(this.isDark, this.themeId);
  }

  aboutToAppear(): void {
    this.load();
  }

  async load(): Promise<void> {
    const key = thumbKey(this.sessionId, this.seq, this.index);
    const hit = cachedThumb(key);
    if (hit !== undefined) {
      this.pm = hit;
      this.stage = 1;
      return;
    }
    try {
      const img = await getEngine().frameImage(this.sessionId, this.seq, this.index);
      const pm = await decodeImage(img, THUMB_EDGE);
      if (pm === null) {
        this.stage = 2;
        return;
      }
      putThumb(key, pm);
      this.pm = pm;
      this.stage = 1;
    } catch (e) {
      this.stage = 2;
    }
  }

  build() {
    Stack() {
      if (this.stage === 1 && this.pm !== null) {
        Image(this.pm as image.PixelMap)
          .objectFit(ImageFit.Cover)
          .width(THUMB_SIZE)
          .height(THUMB_SIZE)
      } else {
        Text(this.stage === 2 ? '读不出' : `图 ${this.index + 1}`)
          .fontSize(11)
          .fontColor(this.p.textMuted)
      }
    }
    .width(THUMB_SIZE)
    .height(THUMB_SIZE)
    .borderRadius(8)
    .clip(true)
    .backgroundColor(this.p.surface2)
    .border({ width: 1, color: this.p.hairline })
    .onClick(() => {
      this.onOpen();
    })
    .id(`frame_image_${this.seq}_${this.index}`)
  }
}

/** 输入框上方一张还没发出去的图：缩略图，右上角「×」删掉。thumb 只在创建时给一次（key 不变内容就不变）。 */
@Component
export struct PicThumb {
  @StorageProp('isDark') isDark: boolean = false;
  @StorageProp('themeId') themeId: string = '';
  thumb: image.PixelMap | null = null;
  onRemove: () => void = () => {};

  get p(): Palette {
    return paletteFor(this.isDark, this.themeId);
  }

  build() {
    Stack({ alignContent: Alignment.TopEnd }) {
      Stack() {
        if (this.thumb !== null) {
          Image(this.thumb as image.PixelMap)
            .objectFit(ImageFit.Cover)
            .width(THUMB_SIZE)
            .height(THUMB_SIZE)
        } else {
          Text('图片')
            .fontSize(11)
            .fontColor(this.p.textMuted)
        }
      }
      .width(THUMB_SIZE)
      .height(THUMB_SIZE)
      .borderRadius(8)
      .clip(true)
      .backgroundColor(this.p.surface2)
      .border({ width: 1, color: this.p.hairline })
      .margin({ top: 6, right: 6 })

      Text('×')
        .fontSize(14)
        .fontWeight(FontWeight.Bold)
        .fontColor('#FFFFFFFF')
        .textAlign(TextAlign.Center)
        .width(22)
        .height(22)
        .borderRadius(11)
        .backgroundColor(this.p.err)
        .onClick(() => {
          this.onRemove();
        })
        .id('chat_attachment_remove')
    }
    .width(THUMB_SIZE + 6)
    .height(THUMB_SIZE + 6)
    .id('chat_attachment')
  }
}

/** 看大图：盖在对话页上面。可以前后翻这一帧里的几张图。 */
@Component
export struct ImageViewer {
  @StorageProp('isDark') isDark: boolean = false;
  @StorageProp('themeId') themeId: string = '';
  sessionId: string = '';
  seq: number = 0;
  total: number = 1;
  onClose: () => void = () => {};
  @State index: number = 0;
  /** 0 读取中 / 1 好了 / 2 读不出。 */
  @State stage: number = 0;
  @State errorText: string = '';
  private pm: image.PixelMap | null = null;
  /** 每次换图加一，晚到的旧结果不用。 */
  private generation: number = 0;

  get p(): Palette {
    return paletteFor(this.isDark, this.themeId);
  }

  aboutToAppear(): void {
    this.load();
  }

  aboutToDisappear(): void {
    this.generation += 1;
    this.dropImage();
  }

  dropImage(): void {
    const old = this.pm;
    this.pm = null;
    if (old !== null) {
      old.release();
    }
  }

  async load(): Promise<void> {
    this.generation += 1;
    const gen = this.generation;
    this.stage = 0;
    this.errorText = '';
    try {
      const img = await getEngine().frameImage(this.sessionId, this.seq, this.index);
      const pm = await decodeImage(img, VIEWER_EDGE);
      if (gen !== this.generation) {
        if (pm !== null) {
          pm.release();
        }
        return;
      }
      if (pm === null) {
        this.errorText = '这张图解不出来';
        this.stage = 2;
        return;
      }
      const old = this.pm;
      this.pm = pm;
      this.stage = 1;
      if (old !== null) {
        old.release();
      }
    } catch (e) {
      if (gen === this.generation) {
        this.errorText = describeError(e as Error);
        this.stage = 2;
      }
    }
  }

  go(delta: number): void {
    const next = this.index + delta;
    if (next < 0 || next >= this.total) {
      return;
    }
    this.index = next;
    this.load();
  }

  build() {
    Column({ space: 8 }) {
      Row({ space: 8 }) {
        Text(this.total > 1 ? `第 ${this.index + 1} / ${this.total} 张` : `第 ${this.index + 1} 张`)
          .fontSize(15)
          .fontColor('#FFFFFFFF')
          .layoutWeight(1)
        if (this.total > 1) {
          Button('上一张')
            .fontSize(13)
            .height(32)
            .enabled(this.index > 0)
            .onClick(() => {
              this.go(-1);
            })
            .id('image_viewer_prev')
          Button('下一张')
            .fontSize(13)
            .height(32)
            .enabled(this.index + 1 < this.total)
            .onClick(() => {
              this.go(1);
            })
            .id('image_viewer_next')
        }
        Button('关闭')
          .fontSize(13)
          .height(32)
          .onClick(() => {
            this.onClose();
          })
          .id('image_viewer_close')
      }
      .width('100%')
      .padding({ left: 12, right: 12, top: 12 })

      Stack() {
        if (this.stage === 1 && this.pm !== null) {
          Image(this.pm as image.PixelMap)
            .objectFit(ImageFit.Contain)
            .width('100%')
            .height('100%')
        } else if (this.stage === 2) {
          Text(this.errorText)
            .fontSize(14)
            .fontColor('#FFFFFFFF')
        } else {
          Text('读取中……')
            .fontSize(14)
            .fontColor('#FFFFFFFF')
        }
      }
      .layoutWeight(1)
      .width('100%')
      .onClick(() => {
        this.onClose();
      })
    }
    .width('100%')
    .height('100%')
    .backgroundColor('#F0000000')
    .id('image_viewer')
  }
}
