'use strict';
// Node 上模拟 ArkTS 的 @ohos.util 里生成代码用到的两处：
//   new util.TextEncoder().encodeInto(str) -> Uint8Array（ArkTS 的签名，和 Web 的 encodeInto(src, dest) 不同）
//   util.TextDecoder.create('utf-8', { ignoreBOM: true }).decodeWithStream(u8) -> string
class TextEncoder {
  encodeInto(input) {
    return new Uint8Array(Buffer.from(String(input ?? ''), 'utf8'));
  }
  encode(input) {
    return this.encodeInto(input);
  }
}

class TextDecoder {
  static create(encoding, options) {
    const enc = String(encoding || 'utf-8').toLowerCase();
    if (enc !== 'utf-8' && enc !== 'utf8') throw new Error('shim 只支持 utf-8：' + encoding);
    return new TextDecoder(options);
  }
  constructor(options) {
    this.ignoreBOM = Boolean(options && options.ignoreBOM);
  }
  decodeWithStream(input) {
    const buf = Buffer.from(input.buffer, input.byteOffset, input.byteLength);
    let s = buf.toString('utf8');
    if (!this.ignoreBOM && s.charCodeAt(0) === 0xfeff) s = s.slice(1);
    return s;
  }
  decode(input) {
    return this.decodeWithStream(input);
  }
}

module.exports = { TextEncoder, TextDecoder };
