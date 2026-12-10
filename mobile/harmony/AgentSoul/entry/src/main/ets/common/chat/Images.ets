// 贴图（G06）的平台部分：系统图库选图、读成 ImageBytes、解码缩略图。规则（张数、大小、格式）由 EngineApi.checkImages 和引擎判。
// - 选图用 PhotoViewPicker（不用申请相册权限，返回的 uri 带临时读权限）；
// - 认不出的格式（比如相机拍的 HEIF）或单张超过 4MB：解码后缩到长边 2048 以内、转成 JPEG 再试，压不到 4MB 以内就不要；
// - 缩略图按需解码，历史帧的缩略图记在一个小缓存里，翻列表时不重复取原图。
import fs from '@ohos.file.fs';
import image from '@ohos.multimedia.image';
import photoAccessHelper from '@ohos.file.photoAccessHelper';
import { ImageBytes, MAX_IMAGE_BYTES, imageFromBuffer, sniffImageType } from '../../engine/EngineApi';

/** 原文件超过这么大就不读（防止把几十 MB 的图整个读进内存）。 */
const MAX_SOURCE_BYTES: number = 40 * 1024 * 1024;
/** 转 JPEG 时的长边上限和质量。 */
const MAX_EDGE: number = 2048;
const JPEG_QUALITY: number = 85;

/** 一张选好、还没发出去的图：原始字节 + 缩略图（解不出缩略图时是 null，只显示「图片」两个字）。 */
export class PendingPic {
  key: string;
  img: ImageBytes;
  thumb: image.PixelMap | null;

  constructor(key: string, img: ImageBytes, thumb: image.PixelMap | null) {
    this.key = key;
    this.img = img;
    this.thumb = thumb;
  }
}

/** 打开系统图库选图，最多 max 张；用户取消返回空列表。 */
export async function pickImageUris(max: number): Promise<string[]> {
  const opts = new photoAccessHelper.PhotoSelectOptions();
  opts.MIMEType = photoAccessHelper.PhotoViewMIMETypes.IMAGE_TYPE;
  opts.maxSelectNumber = Math.max(1, Math.floor(max));
  const picker = new photoAccessHelper.PhotoViewPicker();
  const res: photoAccessHelper.PhotoSelectResult = await picker.select(opts);
  return res.photoUris.slice(0, max);
}

/** Uint8Array 拷成一个独立的 ArrayBuffer（交给解码器）。 */
export function bufferOf(bytes: Uint8Array): ArrayBuffer {
  const out = new ArrayBuffer(bytes.length);
  new Uint8Array(out).set(bytes);
  return out;
}

/** 读一张选好的图。读不出、太大又压不下来返回 null（调用方数一下告诉用户）。 */
export async function readPickedImage(uri: string): Promise<ImageBytes | null> {
  let buf: ArrayBuffer | null = null;
  try {
    const file = await fs.open(uri, fs.OpenMode.READ_ONLY);
    try {
      const st = await fs.stat(file.fd);
      if (st.size > 0 && st.size <= MAX_SOURCE_BYTES) {
        const b = new ArrayBuffer(st.size);
        const n = await fs.read(file.fd, b);
        if (n === st.size) {
          buf = b;
        }
      }
    } finally {
      await fs.close(file);
    }
  } catch (e) {
    console.warn(`AgentSoul 读图出错：${(e as Error).message}`);
    return null;
  }
  if (buf === null) {
    return null;
  }
  const bytes = new Uint8Array(buf);
  const kind = sniffImageType(bytes);
  if (kind.length > 0 && bytes.length <= MAX_IMAGE_BYTES) {
    return imageFromBuffer(buf, kind);
  }
  // 认不出（比如 HEIF）或超过 4MB：转成 JPEG
  return toJpeg(buf);
}

/** 解码后缩到长边 MAX_EDGE 以内、转 JPEG；还超 4MB 就再缩，三次不行放弃。 */
async function toJpeg(buf: ArrayBuffer): Promise<ImageBytes | null> {
  let src: image.ImageSource | null = null;
  try {
    src = image.createImageSource(buf);
    if (src === undefined || src === null) {
      return null;
    }
    const info: image.ImageInfo = await src.getImageInfo();
    const w = info.size.width;
    const h = info.size.height;
    if (w <= 0 || h <= 0) {
      return null;
    }
    let edge = MAX_EDGE;
    for (let attempt = 0; attempt < 3; attempt++) {
      const scale = Math.min(1, edge / Math.max(w, h));
      const opts: image.DecodingOptions = {
        desiredSize: { width: Math.max(1, Math.round(w * scale)), height: Math.max(1, Math.round(h * scale)) }
      };
      const pm: image.PixelMap = await src.createPixelMap(opts);
      const packer: image.ImagePacker = image.createImagePacker();
      let out: ArrayBuffer | null = null;
      try {
        const pack: image.PackingOption = { format: 'image/jpeg', quality: JPEG_QUALITY };
        out = await packer.packing(pm, pack);
      } finally {
        packer.release();
        pm.release();
      }
      if (out !== null && out.byteLength > 0 && out.byteLength <= MAX_IMAGE_BYTES) {
        return imageFromBuffer(out, 'image/jpeg');
      }
      edge = Math.floor(edge * 0.7);
    }
    return null;
  } catch (e) {
    console.warn(`AgentSoul 转 JPEG 出错：${(e as Error).message}`);
    return null;
  } finally {
    if (src !== null && src !== undefined) {
      src.release();
    }
  }
}

/** 解一张缩小的图：长边不超过 edge。解不出返回 null。 */
export async function decodeImage(img: ImageBytes, edge: number): Promise<image.PixelMap | null> {
  let src: image.ImageSource | null = null;
  try {
    src = image.createImageSource(bufferOf(img.bytes));
    if (src === undefined || src === null) {
      return null;
    }
    const info: image.ImageInfo = await src.getImageInfo();
    const w = info.size.width;
    const h = info.size.height;
    if (w <= 0 || h <= 0) {
      return null;
    }
    const scale = Math.min(1, edge / Math.max(w, h));
    const opts: image.DecodingOptions = {
      desiredSize: { width: Math.max(1, Math.round(w * scale)), height: Math.max(1, Math.round(h * scale)) }
    };
    const pm: image.PixelMap = await src.createPixelMap(opts);
    return pm;
  } catch (e) {
    console.warn(`AgentSoul 解图出错：${(e as Error).message}`);
    return null;
  } finally {
    if (src !== null && src !== undefined) {
      src.release();
    }
  }
}

// —— 历史帧缩略图的小缓存 ——

const THUMB_CACHE_MAX: number = 48;
const thumbCache: Map<string, image.PixelMap> = new Map<string, image.PixelMap>();
/** 放进缓存的先后（先进先出）。 */
const thumbOrder: string[] = [];

export function thumbKey(sessionId: string, seq: number, index: number): string {
  return `${sessionId}#${seq}#${index}`;
}

export function cachedThumb(key: string): image.PixelMap | undefined {
  return thumbCache.get(key);
}

/** 记一张缩略图；超了上限按先进先出丢最早的（不主动 release：可能还在显示，交给回收）。 */
export function putThumb(key: string, pm: image.PixelMap): void {
  if (!thumbCache.has(key)) {
    thumbOrder.push(key);
  }
  thumbCache.set(key, pm);
  while (thumbOrder.length > THUMB_CACHE_MAX) {
    const old = thumbOrder.shift();
    if (old !== undefined) {
      thumbCache.delete(old);
    }
  }
}
