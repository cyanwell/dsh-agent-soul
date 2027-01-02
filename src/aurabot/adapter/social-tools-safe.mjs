import fs from 'node:fs';
import path from 'node:path';
import { randomUUID } from 'node:crypto';

const LEDGER_NAME = 'ledger.jsonl';
const MAX_RESPONSE_BYTES = 256 * 1024;
const MAX_LEDGER_LIMIT = 20;

function safeFileName(value) {
  const name = String(value || '');
  return name && name === path.basename(name) && !name.includes('/') && !name.includes('\\') && !name.includes('..') ? name : '';
}

function readU24LE(b, o) { return b[o] | (b[o + 1] << 8) | (b[o + 2] << 16); }

function parseGif(buffer) {
  if (buffer.length < 13 || !/^GIF8[79]a$/.test(buffer.toString('ascii', 0, 6))) return null;
  const width = buffer.readUInt16LE(6), height = buffer.readUInt16LE(8);
  let offset = 13;
  if (buffer[10] & 0x80) offset += 3 * (1 << ((buffer[10] & 7) + 1));
  let frames = 0, duration = 0;
  while (offset < buffer.length) {
    const marker = buffer[offset++];
    if (marker === 0x3b) break;
    if (marker === 0x21) {
      if (offset >= buffer.length) break;
      const label = buffer[offset++];
      if (label === 0xf9) {
        if (offset >= buffer.length) break;
        const size = buffer[offset++];
        if (size !== 4 || offset + size > buffer.length) break;
        duration += buffer.readUInt16LE(offset + 1) * 10;
        offset += size;
        if (buffer[offset] === 0) offset++;
        frames++;
      } else {
        while (offset < buffer.length) { const n = buffer[offset++]; if (!n) break; offset += n; }
      }
    } else if (marker === 0x2c) {
      if (offset + 9 > buffer.length) break;
      const packed = buffer[offset + 8]; offset += 9;
      if (packed & 0x80) offset += 3 * (1 << ((packed & 7) + 1));
      if (offset >= buffer.length) break;
      offset++; // LZW minimum code size
      while (offset < buffer.length) { const n = buffer[offset++]; if (!n) break; offset += n; }
    } else break;
  }
  return { format: 'gif', width, height, gifFrames: frames, gifDurationMs: duration };
}

function parseImage(buffer) {
  const b = Buffer.isBuffer(buffer) ? buffer : Buffer.from(buffer);
  if (b.length >= 24 && b.subarray(0, 8).equals(Buffer.from([137,80,78,71,13,10,26,10])) && b.toString('ascii', 12, 16) === 'IHDR') {
    return { format: 'png', width: b.readUInt32BE(16), height: b.readUInt32BE(20), gifFrames: 0, gifDurationMs: 0 };
  }
  const gif = parseGif(b); if (gif) return gif;
  if (b.length >= 12 && b.toString('ascii', 0, 4) === 'RIFF' && b.toString('ascii', 8, 12) === 'WEBP') {
    let offset = 12;
    while (offset + 8 <= b.length) {
      const type = b.toString('ascii', offset, offset + 4), size = b.readUInt32LE(offset + 4), p = offset + 8;
      if (p + size > b.length) break;
      if (type === 'VP8X' && size >= 10) return { format: 'webp', width: 1 + readU24LE(b, p + 4), height: 1 + readU24LE(b, p + 7), gifFrames: 0, gifDurationMs: 0 };
      if (type === 'VP8 ' && size >= 10 && b[p + 3] === 0x9d && b[p + 4] === 0x01 && b[p + 5] === 0x2a) return { format: 'webp', width: b.readUInt16LE(p + 6) & 0x3fff, height: b.readUInt16LE(p + 8) & 0x3fff, gifFrames: 0, gifDurationMs: 0 };
      if (type === 'VP8L' && size >= 5 && b[p] === 0x2f) return { format: 'webp', width: 1 + (((b[p + 2] & 0x3f) << 8) | b[p + 1]), height: 1 + (((b[p + 4] & 0x0f) << 10) | (b[p + 3] << 2) | ((b[p + 2] & 0xc0) >> 6)), gifFrames: 0, gifDurationMs: 0 };
      offset = p + size + (size & 1);
    }
  }
  if (b.length >= 4 && b[0] === 0xff && b[1] === 0xd8) {
    let p = 2;
    while (p + 4 <= b.length) {
      if (b[p++] !== 0xff) continue;
      let marker = b[p++]; while (marker === 0xff) marker = b[p++];
      if (marker === 0xd9 || marker === 0xda) break;
      if ([0xd8,0x01,0xd0,0xd1,0xd2,0xd3,0xd4,0xd5,0xd6,0xd7].includes(marker)) continue;
      if (p + 2 > b.length) break;
      const len = b.readUInt16BE(p);
      if (len < 2 || p + len > b.length) break;
      if ([0xc0,0xc1,0xc2,0xc3,0xc5,0xc6,0xc7,0xc9,0xca,0xcb,0xcd,0xce,0xcf].includes(marker) && len >= 7) return { format: 'jpeg', width: b.readUInt16BE(p + 5), height: b.readUInt16BE(p + 3), gifFrames: 0, gifDurationMs: 0 };
      p += len;
    }
  }
  throw new Error('Unsupported or invalid image data');
}

function ledgerFile(dir) { return path.join(path.resolve(dir), LEDGER_NAME); }
function readLedger(dir) {
  try {
    const file = ledgerFile(dir);
    const stat = fs.lstatSync(file);
    if (!stat.isFile() || stat.isSymbolicLink()) return [];
    return fs.readFileSync(file, 'utf8').split(/\r?\n/).filter(Boolean).map((line) => JSON.parse(line));
  }
  catch (err) { if (err && err.code === 'ENOENT') return []; throw err; }
}

export function recordPaintingReceipt(paintingsDir, entry = {}) {
  const dir = path.resolve(String(paintingsDir || ''));
  const fileName = safeFileName(entry.fileName);
  if (!fileName) throw new Error('Invalid registered image file name');
  const fullPath = path.join(dir, fileName);
  const stat = fs.lstatSync(fullPath);
  if (!stat.isFile() || stat.isSymbolicLink()) throw new Error('Registered image is not a regular file');
  const image = parseImage(fs.readFileSync(fullPath));
  const batchId = `img_${new Date().toISOString().slice(0, 10).replaceAll('-', '')}_${randomUUID().replaceAll('-', '').slice(0, 6)}`;
  const record = {
    batchId, createdAt: new Date().toISOString(), fileName, format: image.format,
    width: image.width, height: image.height, bytes: stat.size,
    gifFrames: image.gifFrames, gifDurationMs: image.gifDurationMs,
    isAnimated: image.format === 'gif' && image.gifFrames > 1,
    mode: String(entry.mode || 'txt2img').slice(0, 40), usedSelfRef: Boolean(entry.usedSelfRef),
    refCount: Math.max(0, Number(entry.refCount) || 0), model: String(entry.model || '').slice(0, 120),
    deliveryState: String(entry.deliveryState || 'queued').slice(0, 40),
  };
  fs.mkdirSync(dir, { recursive: true });
  const file = ledgerFile(dir);
  try {
    const stat = fs.lstatSync(file);
    if (!stat.isFile() || stat.isSymbolicLink()) throw new Error('Invalid ledger file');
  } catch (err) { if (err?.code !== 'ENOENT') throw err; }
  fs.appendFileSync(file, JSON.stringify(record) + '\n', { encoding: 'utf8', flag: 'a' });
  return record;
}

export function queryPaintingLedger(paintingsDir, { limit = 10, batchId = '' } = {}) {
  const rows = readLedger(paintingsDir);
  const cap = Math.min(MAX_LEDGER_LIMIT, Math.max(0, Number(limit) || 0));
  const found = batchId ? rows.filter((row) => row.batchId === String(batchId)) : rows;
  return cap === 0 ? [] : found.slice(-cap).reverse();
}

export function inspectPaintingByBatch(paintingsDir, { batchId = '' } = {}) {
  const rows = readLedger(paintingsDir);
  const row = batchId ? rows.find((item) => item.batchId === String(batchId)) : rows.at(-1);
  if (!row) return { ok: false, error: 'painting receipt not found' };
  const fileName = safeFileName(row.fileName);
  if (!fileName) return { ok: false, error: 'invalid registered file name' };
  const fullPath = path.join(path.resolve(paintingsDir), fileName);
  try {
    const stat = fs.lstatSync(fullPath);
    if (!stat.isFile() || stat.isSymbolicLink()) return { ok: false, error: 'registered image is not a regular file' };
    const bytes = fs.readFileSync(fullPath), image = parseImage(bytes);
    return { ok: true, batchId: row.batchId, fileName, format: image.format, width: image.width, height: image.height, bytes: stat.size, gifFrames: image.gifFrames, gifDurationMs: image.gifDurationMs, isAnimated: image.format === 'gif' && image.gifFrames > 1 };
  } catch { return { ok: false, error: 'registered image unavailable or invalid' }; }
}

export function containsFoldedArgSentinel(text) {
  return /\[FOLDED_ARG(?:_(?:ARRAY|OBJECT))?\b/i.test(String(text || ''));
}

export {searchWeb as safeWebSearch} from './web-tools.mjs';
