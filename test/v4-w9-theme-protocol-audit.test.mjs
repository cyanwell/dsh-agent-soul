// Wave 9-A (R1 Hardened): .soultheme v1.1 Open Visual Protocol, 3-Redline Audit Engine,
// Transactional Install, Asset Graph Closure, Structure Parsers & 20-Theme Migration Tests
import test from 'node:test';
import assert from 'node:assert/strict';
import crypto from 'node:crypto';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import zlib from 'node:zlib';
import { execFileSync } from 'node:child_process';
import { fileURLToPath } from 'node:url';
import { Readable } from 'node:stream';

import {
  THEME_SCHEMA_V11,
  SOULTHEME_SCHEMA_V1,
  SOULTHEME_SCHEMA_V11,
  THEME_SNAPSHOT_SCHEMA,
  BUILTIN_FLAGSHIP_IDS,
  MAX_EXTERNAL_ASSET_BYTES,
  parseJsonRejectDuplicateKeys,
  computeCanonicalPackageDigest,
  sanitizeThemeSvg,
  validateBinaryAssetMagic,
  validateFontAsset,
  validateExternalAsset,
  auditThemeManifest,
  auditSoulthemePackage,
} from '../src/web/theme-audit.mjs';
import {
  validateThemeManifest,
  handleThemesApi,
  buildThemeSnapshot,
  listThemes,
  readThemeState,
} from '../src/web/themes.mjs';
import { handleThemeStoreApi } from '../src/web/theme-store-http.mjs';
import { handleGithubCollabApi } from '../src/web/github-collab-http.mjs';

const HERE = path.dirname(fileURLToPath(import.meta.url));
const REPO_ROOT = path.resolve(HERE, '..');

// ── Real Structurally Valid Minimal Binary Fixtures (P1-15) ─────────────────

const PNG_1X1_BUF = Buffer.from(
  'iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNk+M9QDwADhgGAWjR9awAAAABJRU5ErkJggg==',
  'base64',
);

// Real encoder-produced minimal 2x2 JPEG (ffmpeg mjpeg: complete DQT + DHT + SOF0 + SOS + entropy pixels + EOI, pixel-decode verified)
const REAL_JPEG_2X2_BUF = Buffer.from(
  '/9j/4AAQSkZJRgABAgAAAQABAAD//gAPTGF2YzYzLjEuMTAyAP/bAEMACAQEBAQEBQUFBQUFBgYGBgYGBgYGBgYGBgcHBwgICAcHBwYGBwcICAgICQkJCAgICAkJCgoKDAwLCw4ODhERFP/EAEsAAQEAAAAAAAAAAAAAAAAAAAAFAQEAAAAAAAAAAAAAAAAAAAAHEAEAAAAAAAAAAAAAAAAAAAAAEQEAAAAAAAAAAAAAAAAAAAAA/8AAEQgAAgACAwEiAAIRAAMRAP/aAAwDAQACEQMRAD8AkgEMfv/Z',
  'base64',
);

// Real encoder-produced minimal 2x2 and 4x4 lossless VP8L WebP (ffmpeg libwebp -lossless 1, pixel-decode verified)
const REAL_WEBP_VP8L_2X2_BUF = Buffer.from(
  'UklGRh4AAABXRUJQVlA4TBEAAAAvAUAAAAdQwEY0vP+BiOh/AAA=',
  'base64',
);
const REAL_WEBP_VP8L_4X4_BUF = Buffer.from(
  'UklGRh4AAABXRUJQVlA4TBEAAAAvA8AAAAdQwII3ov+BiOh/AAA=',
  'base64',
);

function buildMinimalValidWebp(width = 2, height = 2) {
  return (width > 2 || height > 2) ? Buffer.from(REAL_WEBP_VP8L_4X4_BUF) : Buffer.from(REAL_WEBP_VP8L_2X2_BUF);
}

// Negative fixture: degenerate all-zero VP8L payload (MUST be rejected by P1-15)
function buildDegenerateZeroVp8lWebp(width = 4, height = 4) {
  const payload = Buffer.alloc(10, 0);
  payload[0] = 0x2f;
  const bits = ((width - 1) & 0x3fff) | (((height - 1) & 0x3fff) << 14);
  payload.writeUInt32LE(bits >>> 0, 1);
  const riffSize = 4 + 8 + payload.length;
  const header = Buffer.alloc(20);
  header.write('RIFF', 0, 'ascii');
  header.writeUInt32LE(riffSize, 4);
  header.write('WEBP', 8, 'ascii');
  header.write('VP8L', 12, 'ascii');
  header.writeUInt32LE(payload.length, 16);
  return Buffer.concat([header, payload]);
}

// Negative fixture: bare SOF0+SOS+EOI JPEG missing DQT/DHT (MUST be rejected by P1-15)
function buildMinimalValidJpeg(width = 1, height = 1, { omitSos = false, omitEoi = false, emptyEntropy = false } = {}) {
  const sof = Buffer.alloc(13);
  sof[0] = 0xff; sof[1] = 0xc0; // SOF0
  sof.writeUInt16BE(11, 2);
  sof[4] = 8; // precision
  sof.writeUInt16BE(height, 5);
  sof.writeUInt16BE(width, 7);
  sof[9] = 1; sof[10] = 1; sof[11] = 0x11; sof[12] = 0;

  const sosHeader = Buffer.from([
    0xff, 0xda, // SOS
    0x00, 0x08, // length = 8 (6 + 2 * 1 component)
    0x01,       // 1 component
    0x01, 0x00, // component id=1, table=0
    0x00, 0x3f, 0x00, // spectral selection
  ]);
  const entropy = emptyEntropy ? Buffer.alloc(0) : Buffer.from([0x3f, 0x00]);
  const sos = Buffer.concat([sosHeader, entropy]);

  const parts = [Buffer.from([0xff, 0xd8]), sof];
  if (!omitSos) parts.push(sos);
  if (!omitEoi) parts.push(Buffer.from([0xff, 0xd9]));
  return Buffer.concat(parts);
}

function sfntChecksum(buf, isHead = false) {
  let sum = 0;
  const paddedLen = (buf.length + 3) & ~3;
  for (let i = 0; i < paddedLen; i += 4) {
    if (isHead && i === 8) continue;
    const b0 = i < buf.length ? buf[i] : 0;
    const b1 = i + 1 < buf.length ? buf[i + 1] : 0;
    const b2 = i + 2 < buf.length ? buf[i + 2] : 0;
    const b3 = i + 3 < buf.length ? buf[i + 3] : 0;
    sum = (sum + (((b0 << 24) | (b1 << 16) | (b2 << 8) | b3) >>> 0)) >>> 0;
  }
  return sum;
}

// Structurally valid minimal SFNT TTF/OTF (Offset Table + Table Directory with real uint32 checksums + head/hhea/maxp/hmtx/loca/name/cmap)
function buildMinimalValidSfnt(kind = 'ttf', {
  unitsPerEm = 1000,
  omitHead = false,
  duplicateTag = false,
  badMaxpVersion = false,
  otfMaxpV1 = false,
  shortLoca = false,
  shortHmtx = false,
  corruptChecksum = false,
  zeroOutlines = false,
} = {}) {
  const isOtf = kind === 'otf';
  const numGlyphs = 2;
  const numberOfHMetrics = 2;

  const headData = Buffer.alloc(54, 0);
  headData.writeUInt32BE(0x00010000, 0); // major.minor
  headData.writeUInt32BE(0x5f0f3cf5, 12); // SFNT magicNumber
  headData.writeUInt16BE(unitsPerEm, 18); // unitsPerEm
  headData.writeInt16BE(0, 50); // indexToLocFormat = 0 (short offsets, 2 bytes per glyph + 1)

  const hheaData = Buffer.alloc(36, 0);
  hheaData.writeUInt32BE(0x00010000, 0);
  hheaData.writeUInt16BE(numberOfHMetrics, 34);

  const maxpData = Buffer.alloc(isOtf && !otfMaxpV1 ? 6 : 32, 0);
  if (badMaxpVersion) {
    maxpData.writeUInt32BE(0xdeadbeef, 0);
  } else if (isOtf && otfMaxpV1) {
    maxpData.writeUInt32BE(0x00010000, 0);
  } else {
    maxpData.writeUInt32BE(isOtf ? 0x00005000 : 0x00010000, 0);
  }
  maxpData.writeUInt16BE(numGlyphs, 4);

  const hmtxData = Buffer.alloc(shortHmtx ? 2 : numberOfHMetrics * 4, 0);
  const locaData = Buffer.alloc(shortLoca ? 2 : (numGlyphs + 1) * 2, 0);
  const outlineFill = zeroOutlines ? 0 : 1;

  const tableSpecs = [
    ...(omitHead ? [] : [['head', headData]]),
    ['hhea', hheaData],
    ['maxp', maxpData],
    ['hmtx', hmtxData],
    ['name', Buffer.alloc(12, 0)],
    ['cmap', Buffer.alloc(12, 0)],
    ...(isOtf
      ? [['CFF ', Buffer.alloc(16, outlineFill)]]
      : [['glyf', Buffer.alloc(16, outlineFill)], ['loca', locaData]]),
    ...(duplicateTag ? [['name', Buffer.alloc(12, 1)]] : []),
  ].sort((a, b) => a[0].localeCompare(b[0]));

  const numTables = tableSpecs.length;
  const offsetTable = Buffer.alloc(12);
  if (isOtf) {
    offsetTable.write('OTTO', 0, 'ascii');
  } else if (kind === 'ttf-true') {
    offsetTable.write('true', 0, 'ascii');
  } else {
    offsetTable.writeUInt32BE(0x00010000, 0);
  }
  offsetTable.writeUInt16BE(numTables, 4);

  const dirBuf = Buffer.alloc(numTables * 16);
  let curOffset = 12 + dirBuf.length;
  const bodyChunks = [];
  for (let i = 0; i < numTables; i++) {
    const [tag, data] = tableSpecs[i];
    const padLen = (4 - (data.length % 4)) % 4;
    let csum = sfntChecksum(data, tag === 'head');
    if (corruptChecksum && tag === 'head') csum = (csum ^ 0x12345678) >>> 0;
    dirBuf.write(tag, i * 16, 4, 'ascii');
    dirBuf.writeUInt32BE(csum, i * 16 + 4);
    dirBuf.writeUInt32BE(curOffset, i * 16 + 8);
    dirBuf.writeUInt32BE(data.length, i * 16 + 12);
    bodyChunks.push(data);
    if (padLen) bodyChunks.push(Buffer.alloc(padLen, 0));
    curOffset += data.length + padLen;
  }
  return Buffer.concat([offsetTable, dirBuf, ...bodyChunks]);
}

function makePngChunk(type, data) {
  const lenBuf = Buffer.alloc(4);
  lenBuf.writeUInt32BE(data.length, 0);
  const typeBuf = Buffer.from(type, 'ascii');
  const crcBuf = Buffer.alloc(4);
  const crcVal = typeof zlib.crc32 === 'function' ? (zlib.crc32(Buffer.concat([typeBuf, data])) >>> 0) : 0;
  crcBuf.writeUInt32BE(crcVal, 0);
  return Buffer.concat([lenBuf, typeBuf, data, crcBuf]);
}

function buildCustomPng({ width = 1, height = 1, rawScanlines = null, corruptIdat = false } = {}) {
  const sig = Buffer.from([0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a]);
  const ihdr = Buffer.alloc(13, 0);
  ihdr.writeUInt32BE(width, 0);
  ihdr.writeUInt32BE(height, 4);
  ihdr[8] = 8; // bitDepth
  ihdr[9] = 2; // RGB
  const idatPayload = corruptIdat
    ? Buffer.from([0x78, 0x9c, 0xff, 0xff, 0xde, 0xad, 0xbe, 0xef])
    : zlib.deflateSync(rawScanlines || Buffer.from([0x00, 0xff, 0x00, 0x80]));
  return Buffer.concat([sig, makePngChunk('IHDR', ihdr), makePngChunk('IDAT', idatPayload), makePngChunk('IEND', Buffer.alloc(0))]);
}

function buildVp8xWebp({ includeFrame = true, width = 4, height = 4 } = {}) {
  const vp8xPayload = Buffer.alloc(10, 0);
  vp8xPayload[4] = (width - 1) & 0xff;
  vp8xPayload[5] = ((width - 1) >> 8) & 0xff;
  vp8xPayload[6] = ((width - 1) >> 16) & 0xff;
  vp8xPayload[7] = (height - 1) & 0xff;
  vp8xPayload[8] = ((height - 1) >> 8) & 0xff;
  vp8xPayload[9] = ((height - 1) >> 16) & 0xff;

  const vp8xChunk = Buffer.concat([Buffer.from('VP8X', 'ascii'), Buffer.from([10, 0, 0, 0]), vp8xPayload]);
  const chunks = [vp8xChunk];
  if (includeFrame) {
    // Embed real libwebp VP8L chunk (with 1-byte RIFF even padding)
    chunks.push(REAL_WEBP_VP8L_4X4_BUF.subarray(12));
  }
  const body = Buffer.concat(chunks);
  const header = Buffer.alloc(12);
  header.write('RIFF', 0, 'ascii');
  header.writeUInt32LE(4 + body.length, 4);
  header.write('WEBP', 8, 'ascii');
  return Buffer.concat([header, body]);
}

// Structurally valid WOFF2 container header (48 bytes + compressed payload)
function buildMinimalValidWoff2({ totalSfntSize = 2048, compressedBytes = 32, declaredLen = null } = {}) {
  const payload = Buffer.alloc(compressedBytes, 0x2a);
  const totalLen = declaredLen ?? (48 + compressedBytes);
  const header = Buffer.alloc(48, 0);
  header.write('wOF2', 0, 'ascii');
  header.writeUInt32BE(0x00010000, 4); // TrueType flavor
  header.writeUInt32BE(totalLen, 8);   // length
  header.writeUInt16BE(6, 12);         // numTables
  header.writeUInt16BE(0, 14);         // reserved
  header.writeUInt32BE(totalSfntSize, 16);
  header.writeUInt32BE(compressedBytes, 20);
  return Buffer.concat([header, payload]);
}

const WEBP_VALID_BUF = REAL_WEBP_VP8L_2X2_BUF;
const JPEG_VALID_BUF = REAL_JPEG_2X2_BUF;
const WOFF2_VALID_BUF = buildMinimalValidWoff2();
const TTF_SFNT_VALID_BUF = buildMinimalValidSfnt('ttf');
const TTF_TRUE_VALID_BUF = buildMinimalValidSfnt('ttf-true');
const OTF_VALID_BUF = buildMinimalValidSfnt('otf');
const CLEAN_SVG = '<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24"><path d="M4 12 L20 12" stroke="currentColor" stroke-width="2"/></svg>';
const CLEAN_SVG_DATA_URI = 'data:image/svg+xml;base64,' + Buffer.from(CLEAN_SVG, 'utf8').toString('base64');
const LICENSE_TXT_BUF = Buffer.from('SIL Open Font License 1.1\nCopyright Test Foundry\n', 'utf8');

function sha256Hex(buf) {
  return crypto.createHash('sha256').update(buf).digest('hex');
}

function makeTmpDir(prefix) {
  return fs.mkdtempSync(path.join(os.tmpdir(), prefix));
}

function makeMockReq(method, url, body = null, rawText = null) {
  const payload = rawText !== null
    ? [Buffer.from(rawText, 'utf8')]
    : (body != null ? [Buffer.from(JSON.stringify(body), 'utf8')] : []);
  const r = Readable.from(payload);
  r.method = method;
  r.url = url;
  r.headers = { 'content-type': 'application/json' };
  r.socket = { remoteAddress: '127.0.0.1' };
  r.destroy = () => {};
  return r;
}

function makeMockRes() {
  return {
    status: 0,
    statusCode: 0,
    headers: {},
    body: null,
    writableEnded: false,
    headersSent: false,
    writeHead(s, h) {
      this.status = s;
      this.statusCode = s;
      Object.assign(this.headers, h || {});
      this.headersSent = true;
    },
    end(b) {
      this.body = b;
      this.writableEnded = true;
    },
    json() {
      return this.body ? JSON.parse(Buffer.isBuffer(this.body) ? this.body.toString('utf8') : String(this.body)) : null;
    },
  };
}

function makeValidV11Manifest(id = 'aurora-v11-demo', overrides = {}) {
  const base = {
    schema: THEME_SCHEMA_V11,
    id,
    name: '极光协议示例 · Aurora v1.1',
    shortLabel: '极光v11',
    subtitle: '开放视觉协议 v1.1 完整扩展测试主题',
    author: 'Community Author',
    license: 'MIT',
    version: '1.1.0',
    colorScheme: 'dark',
    tokens: {
      surface: {
        void: '#050812',
        canvas: '#080D1B',
        card: '#10182E',
        elevated: '#182442',
        input: '#0A1021',
        code: '#070C18',
      },
      text: {
        primary: '#F3F7FF',
        secondary: '#B8C7E8',
        muted: '#8DA2CC',
        code: '#E6F0FF',
      },
      accent: {
        primary: '#5CE1E6',
        secondary: '#9E8CFF',
      },
      border: {
        subtle: 'rgba(100, 140, 210, 0.28)',
        default: '#334873',
      },
    },
    surface: {
      style: 'chamfer',
      radiusPx: 12,
      glassBlurPx: 18,
      borderWidthPx: 1.5,
      chamferPx: 8,
      chamferCorners: [0, 8, 0, 8],
      doubleRimInsetPx: 2,
      noiseAmount: 0.03,
      floatingIsland: true,
    },
    backdrop: {
      mode: 'image',
      image: 'media/bg.webp',
      opacity: 0.4,
    },
    motion: {
      defaultMode: 'full',
      sheen: true,
      aurora: false,
    },
    typography: {
      displayFont: 'Inter Display',
      bodyFont: 'system-ui',
      monoFont: 'JetBrains Mono',
      scale: 1.05,
      localFontHints: [
        {
          role: 'display',
          envVar: 'AGENT_SOUL_DISPLAY_FONT',
          fallbackStack: ['Serif', 'system-ui'],
          licenseNotice: 'Optional user-supplied display font; not bundled in this package.',
          commercialAllowed: false,
        },
      ],
      embeddedFonts: [
        {
          id: 'open-display',
          role: 'display',
          source: 'assets/fonts/display.ttf',
          format: 'ttf',
          weight: 600,
          style: 'normal',
          sha256: sha256Hex(TTF_SFNT_VALID_BUF),
          license: 'OFL-1.1',
          licenseFile: 'assets/licenses/display.txt',
          licenseNotice: 'Distributed under SIL Open Font License 1.1',
          commercialAllowed: true,
          redistributionAllowed: true,
        },
      ],
    },
    iconOverrides: {
      Galaxy: 'assets/icons/galaxy.svg',
      Sparkles: CLEAN_SVG_DATA_URI,
    },
    sceneSlots: {
      home: {
        image: 'assets/scenes/home.webp',
        fit: 'safe-cover',
        focalPoint: [0.5, 0.25],
        negativeSpaceFill: '#080D1B',
        opacity: 0.9,
      },
      profile: {
        asset: 'assets/scenes/profile.png',
        fit: 'contain',
        focalPoint: { x: 0.5, y: 0.3 },
        anchor: { x: 0.72, y: 0.5 },
        protectedRect: { x: 0.2, y: 0.05, width: 0.5, height: 0.4 },
        fill: { mode: 'solid', color: '#10182E' },
      },
      preview: {
        image: 'assets/scenes/home.webp',
        fit: 'cover',
        focalPoint: [0.5, 0.5],
        negativeSpaceFill: '#080D1B',
      },
      avatarBackdrop: {
        image: 'assets/scenes/profile.png',
        fit: 'contain',
        focalPoint: [0.5, 0.4],
        negativeSpaceFill: '#050812',
      },
    },
  };
  return { ...base, ...overrides };
}

function makeValidV11Assets() {
  return {
    'media/bg.webp': 'data:image/webp;base64,' + WEBP_VALID_BUF.toString('base64'),
    'assets/fonts/display.ttf': 'data:font/ttf;base64,' + TTF_SFNT_VALID_BUF.toString('base64'),
    'assets/licenses/display.txt': 'data:text/plain;base64,' + LICENSE_TXT_BUF.toString('base64'),
    'assets/icons/galaxy.svg': CLEAN_SVG_DATA_URI,
    'assets/scenes/home.webp': 'data:image/webp;base64,' + WEBP_VALID_BUF.toString('base64'),
    'assets/scenes/profile.png': 'data:image/png;base64,' + PNG_1X1_BUF.toString('base64'),
  };
}

test('1. .soultheme v1.1 round-trip, canonical sceneSlots (P1-20), package download (P1-01/09) & deterministic ThemeSnapshot (P1-16/17)', async () => {
  const dataDir = makeTmpDir('as-w9-roundtrip-');
  try {
    const manifest = makeValidV11Manifest('aurora-v11-rt');
    const assets = makeValidV11Assets();

    // Canonical digest is key-order independent
    const reorderedManifest = Object.fromEntries(Object.entries(manifest).reverse());
    const d1 = computeCanonicalPackageDigest({ manifest, assets });
    const d2 = computeCanonicalPackageDigest({ manifest: reorderedManifest, assets });
    assert.equal(d1, d2);
    assert.match(d1, /^[0-9a-f]{64}$/);

    // P1-20: Unified canonical sceneSlots output ({ asset, fit, focalPoint: {x,y}, anchor: {x,y}, protectedRegion, fill })
    const validated = validateThemeManifest(manifest);
    assert.equal(validated.ok, true, (validated.errors || []).join('; '));
    assert.equal(validated.manifest.schema, THEME_SCHEMA_V11);
    assert.equal(validated.manifest.backdrop.image, 'media/bg.webp');
    assert.equal(validated.manifest.sceneSlots.home.asset, 'assets/scenes/home.webp');
    assert.deepEqual(validated.manifest.sceneSlots.home.focalPoint, { x: 0.5, y: 0.25 });
    assert.deepEqual(validated.manifest.sceneSlots.home.anchor, { x: 0.5, y: 0.5 });
    assert.deepEqual(validated.manifest.sceneSlots.home.fill, { mode: 'solid', color: '#080D1B' });
    assert.equal(validated.manifest.sceneSlots.home.image, undefined);
    assert.equal(validated.manifest.sceneSlots.home.negativeSpaceFill, undefined);
    assert.deepEqual(validated.manifest.sceneSlots.profile.protectedRegion, { x: 0.2, y: 0.05, width: 0.5, height: 0.4 });
    assert.ok(validated.manifest.sceneSlots.themePreview, 'legacy preview slot normalizes to themePreview');
    assert.equal(validated.manifest.sceneSlots.preview, undefined);

    // P1-01 & P1-09: POST /api/themes/package returns full package + accurate downloadUrl, no host filePath on v1.1
    const rPkg = makeMockRes();
    await handleThemesApi(
      makeMockReq('POST', '/api/themes/package', { manifest, assets, protocol: '1.1' }),
      rPkg,
      '/api/themes/package',
      { dataDir },
    );
    assert.equal(rPkg.status, 200, JSON.stringify(rPkg.json()));
    const pkgMeta = rPkg.json();
    assert.equal(pkgMeta.ok, true);
    assert.equal(pkgMeta.protocolVersion, '1.1');
    assert.equal(pkgMeta.filePath, undefined, 'v1.1 package response must not leak host filePath');
    assert.ok(pkgMeta.package && pkgMeta.package.schema === SOULTHEME_SCHEMA_V11);
    assert.equal(pkgMeta.package.sha256, pkgMeta.sha256);
    assert.match(pkgMeta.downloadUrl, /^\/api\/themes\/package\/aurora-v11-rt-[0-9a-f]{12}$/);

    // Downloading the exact generated artifact returns byte-accurate package matching sha256
    const rDl = makeMockRes();
    await handleThemesApi(makeMockReq('GET', pkgMeta.downloadUrl), rDl, pkgMeta.downloadUrl, { dataDir });
    assert.equal(rDl.status, 200);
    const downloadedPkg = rDl.json();
    assert.equal(downloadedPkg.sha256, pkgMeta.sha256);
    assert.equal(auditSoulthemePackage(downloadedPkg, { profile: 'community' }).ok, true);

    // Import v1.1 package & activate
    const rImp = makeMockRes();
    await handleThemesApi(
      makeMockReq('POST', '/api/themes/import', { ...downloadedPkg, activate: true }),
      rImp,
      '/api/themes/import',
      { dataDir },
    );
    assert.equal(rImp.status, 200, JSON.stringify(rImp.json()));
    const impJson = rImp.json();
    assert.equal(impJson.snapshot.schema, THEME_SNAPSHOT_SCHEMA);
    assert.equal(impJson.snapshot.activeThemeId, 'aurora-v11-rt');
    assert.match(impJson.snapshot.manifestDigest, /^[0-9a-f]{64}$/);
    assert.match(impJson.snapshot.assetDigest, /^[0-9a-f]{64}$/);
    assert.match(impJson.snapshot.digest, /^[0-9a-f]{64}$/);
    const revAfterFirstImport = impJson.snapshot.revision;

    // P1-07: Non-assets/ declared relative path (media/bg.webp) is accessible via /api/themes/asset
    const rBg = makeMockRes();
    await handleThemesApi(
      makeMockReq('GET', '/api/themes/asset/aurora-v11-rt/media/bg.webp'),
      rBg,
      '/api/themes/asset/aurora-v11-rt/media/bg.webp',
      { dataDir },
    );
    assert.equal(rBg.status, 200);
    assert.equal(rBg.headers['Content-Type'], 'image/webp');

    // P1-17: Updating same active theme ID WITHOUT activate:true still increments revision & changes assetDigest
    const updatedSvg = '<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24"><circle cx="12" cy="12" r="8" fill="currentColor"/></svg>';
    const updatedAssets = {
      ...downloadedPkg.assets,
      'assets/icons/galaxy.svg': 'data:image/svg+xml;base64,' + Buffer.from(updatedSvg, 'utf8').toString('base64'),
    };
    const updatedPkg = {
      ...downloadedPkg,
      assets: updatedAssets,
      sha256: computeCanonicalPackageDigest({ manifest: downloadedPkg.manifest, assets: updatedAssets }),
    };
    const rImp2 = makeMockRes();
    await handleThemesApi(makeMockReq('POST', '/api/themes/import', updatedPkg), rImp2, '/api/themes/import', { dataDir });
    assert.equal(rImp2.status, 200, JSON.stringify(rImp2.json()));
    assert.equal(rImp2.json().snapshot.revision, revAfterFirstImport + 1);
    assert.notEqual(rImp2.json().snapshot.assetDigest, impJson.snapshot.assetDigest);
    assert.notEqual(rImp2.json().snapshot.digest, impJson.snapshot.digest);

    // P1-17: expectedRevision conflict returns 409 Conflict
    const rConflict = makeMockRes();
    await handleThemesApi(
      makeMockReq('POST', '/api/themes/active', {
        activeThemeId: 'abyssal-biolume',
        expectedRevision: revAfterFirstImport, // stale revision!
      }),
      rConflict,
      '/api/themes/active',
      { dataDir },
    );
    assert.equal(rConflict.status, 409);
    assert.equal(rConflict.json().code, 'THEME_REVISION_CONFLICT');
    assert.equal(rConflict.json().currentRevision, revAfterFirstImport + 1);

    // Runtime endpoint returns consistent snapshot digest
    const snapA = buildThemeSnapshot({ dataDir });
    const snapB = listThemes({ dataDir }).snapshot;
    assert.equal(snapA.digest, snapB.digest);
    const rRt = makeMockRes();
    await handleThemesApi(makeMockReq('GET', '/api/themes/runtime/aurora-v11-rt'), rRt, '/api/themes/runtime/aurora-v11-rt', { dataDir });
    assert.equal(rRt.status, 200);
    assert.equal(rRt.json().snapshot.digest, snapA.digest);
  } finally {
    fs.rmSync(dataDir, { recursive: true, force: true });
  }
});

test('2. P0-02 Transactional same-ID import rolls back cleanly on mid-commit failure without corrupting previous version', async () => {
  const dataDir = makeTmpDir('as-w9-tx-rollback-');
  try {
    const manifestV1 = makeValidV11Manifest('tx-rollback-demo', { name: 'Original Safe Version' });
    const assetsV1 = makeValidV11Assets();
    const pkgV1 = {
      schema: SOULTHEME_SCHEMA_V11,
      manifest: manifestV1,
      assets: assetsV1,
      sha256: computeCanonicalPackageDigest({ manifest: manifestV1, assets: assetsV1 }),
    };

    const r1 = makeMockRes();
    await handleThemesApi(makeMockReq('POST', '/api/themes/import', { ...pkgV1, activate: true }), r1, '/api/themes/import', { dataDir });
    assert.equal(r1.status, 200);
    const revBefore = readThemeState(dataDir).revision;

    // Prepare v2 update with different name and different icon SVG
    const manifestV2 = makeValidV11Manifest('tx-rollback-demo', { name: 'New Broken Commit Version' });
    const newSvg = '<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24"><rect x="2" y="2" width="20" height="20"/></svg>';
    const assetsV2 = {
      ...assetsV1,
      'assets/icons/galaxy.svg': 'data:image/svg+xml;base64,' + Buffer.from(newSvg, 'utf8').toString('base64'),
    };
    const pkgV2 = {
      schema: SOULTHEME_SCHEMA_V11,
      manifest: manifestV2,
      assets: assetsV2,
      sha256: computeCanonicalPackageDigest({ manifest: manifestV2, assets: assetsV2 }),
    };

    // Simulate failure right after backup, before atomic commit rename
    const rFail = makeMockRes();
    await handleThemesApi(
      makeMockReq('POST', '/api/themes/import', pkgV2),
      rFail,
      '/api/themes/import',
      {
        dataDir,
        installHooks: {
          beforeCommit() {
            throw new Error('Simulated ENOSPC mid-transaction failure');
          },
        },
      },
    );
    assert.equal(rFail.status, 500);
    assert.equal(rFail.json().code, 'THEME_INSTALL_TRANSACTION_FAILED');

    // Previous version manifest & assets must be 100% intact, revision unchanged, no temp leftovers
    const themeDir = path.join(dataDir, 'themes', 'tx-rollback-demo');
    const diskManifest = JSON.parse(fs.readFileSync(path.join(themeDir, 'manifest.json'), 'utf8'));
    assert.equal(diskManifest.name, 'Original Safe Version');
    const diskIcon = fs.readFileSync(path.join(themeDir, 'assets', 'icons', 'galaxy.svg'), 'utf8');
    assert.ok(diskIcon.includes('<path'), 'Old icon SVG must remain intact after rollback');
    assert.ok(!diskIcon.includes('<rect'), 'New icon SVG must not leak after rollback');
    assert.equal(readThemeState(dataDir).revision, revBefore, 'Revision must not advance on failed transaction');

    const rootEntries = fs.readdirSync(path.join(dataDir, 'themes'));
    assert.equal(rootEntries.some((n) => n.startsWith('.stage-') || n.startsWith('.backup-')), false);
  } finally {
    fs.rmSync(dataDir, { recursive: true, force: true });
  }
});

test('3. P1-04/05/06/08: Strict envelope dispatch, duplicate JSON key rejection, strict Base64, asset graph closure & forced server-side audit', async () => {
  const dataDir = makeTmpDir('as-w9-strict-');
  try {
    // P1-05: Duplicate JSON keys rejected at parser & HTTP boundary
    assert.throws(
      () => parseJsonRejectDuplicateKeys('{"a": 1, "b": {"x": 1, "x": 2}}'),
      (err) => err && err.code === 'JSON_DUPLICATE_KEY',
    );
    const rDup = makeMockRes();
    await handleThemesApi(
      makeMockReq('POST', '/api/themes/import', null, '{"schema":"agentsoul.theme/v1.1","id":"dup-one","id":"dup-two"}'),
      rDup,
      '/api/themes/import',
      { dataDir },
    );
    assert.equal(rDup.status, 400);
    assert.equal(rDup.json().code, 'JSON_DUPLICATE_KEY');

    // P1-04: Unsupported schema rejected with UNSUPPORTED_THEME_SCHEMA
    const rUnsup = makeMockRes();
    await handleThemesApi(
      makeMockReq('POST', '/api/themes/import', { schema: 'agentsoul.soultheme/v9', manifest: makeValidV11Manifest('unsup-1') }),
      rUnsup,
      '/api/themes/import',
      { dataDir },
    );
    assert.equal(rUnsup.status, 400);
    assert.equal(rUnsup.json().code, 'UNSUPPORTED_THEME_SCHEMA');

    // P1-04: v1 package missing sha256 or wrapping v1.1 manifest rejected
    const rV1NoSha = makeMockRes();
    await handleThemesApi(
      makeMockReq('POST', '/api/themes/import', { schema: SOULTHEME_SCHEMA_V1, manifest: makeValidV11Manifest('v1-nosha', { schema: 'agentsoul.theme/v1' }) }),
      rV1NoSha,
      '/api/themes/import',
      { dataDir },
    );
    assert.equal(rV1NoSha.status, 400);
    assert.equal(rV1NoSha.json().code, 'SOULTHEME_CHECKSUM_REQUIRED');

    const rPairBad = makeMockRes();
    await handleThemesApi(
      makeMockReq('POST', '/api/themes/import', {
        schema: SOULTHEME_SCHEMA_V1,
        manifest: makeValidV11Manifest('v1-wrap-v11'),
        assets: {},
        sha256: 'a'.repeat(64),
      }),
      rPairBad,
      '/api/themes/import',
      { dataDir },
    );
    assert.equal(rPairBad.status, 400);
    assert.equal(rPairBad.json().code, 'SCHEMA_PAIR_MISMATCH');

    // P1-05: Non-canonical base64 with whitespace rejected in v1.1 package
    const mfB64 = makeValidV11Manifest('bad-b64-ws');
    const assetsBadB64 = {
      ...makeValidV11Assets(),
      'assets/scenes/profile.png': 'data:image/png;base64, ' + PNG_1X1_BUF.toString('base64') + '\n',
    };
    const pkgBadB64 = {
      schema: SOULTHEME_SCHEMA_V11,
      manifest: mfB64,
      assets: assetsBadB64,
      sha256: computeCanonicalPackageDigest({ manifest: mfB64, assets: assetsBadB64 }),
    };
    const auditBadB64 = auditSoulthemePackage(pkgBadB64, { profile: 'community' });
    assert.equal(auditBadB64.ok, false);
    assert.ok(auditBadB64.blockingIssues.some((i) => i.code === 'R2_ASSET_DECODE_FAILED'));

    // P1-06: Asset graph closure checks missing backdrop.image AND rejects unreferenced dangling assets
    const mfClosure = makeValidV11Manifest('closure-check');
    const assetsMissingBg = makeValidV11Assets();
    delete assetsMissingBg['media/bg.webp'];
    assetsMissingBg['assets/unused-dangling.png'] = 'data:image/png;base64,' + PNG_1X1_BUF.toString('base64');
    const pkgClosure = {
      schema: SOULTHEME_SCHEMA_V11,
      manifest: mfClosure,
      assets: assetsMissingBg,
      sha256: computeCanonicalPackageDigest({ manifest: mfClosure, assets: assetsMissingBg }),
    };
    const auditClosure = auditSoulthemePackage(pkgClosure, { profile: 'community' });
    assert.equal(auditClosure.ok, false);
    assert.ok(auditClosure.blockingIssues.some((i) => i.code === 'R2_ASSET_REF_MISSING' && i.actual === 'media/bg.webp'));
    assert.ok(auditClosure.blockingIssues.some((i) => i.code === 'R2_UNREFERENCED_ASSET'));

    // P1-08: Server enforces audit even when caller omits requireAuditPass (or passes false)
    const badBorderMf = makeValidV11Manifest('server-enforce-border');
    badBorderMf.tokens.border.default = '#090F20'; // < 1.65:1
    const badAssets = makeValidV11Assets();
    const badPkg = {
      schema: SOULTHEME_SCHEMA_V11,
      manifest: badBorderMf,
      assets: badAssets,
      sha256: computeCanonicalPackageDigest({ manifest: badBorderMf, assets: badAssets }),
    };
    const rForcedImp = makeMockRes();
    await handleThemesApi(
      makeMockReq('POST', '/api/themes/import', { ...badPkg, requireAuditPass: false }),
      rForcedImp,
      '/api/themes/import',
      { dataDir },
    );
    assert.equal(rForcedImp.status, 400);
    assert.equal(rForcedImp.json().code, 'THEME_AUDIT_FAILED');

    // P1-08: /api/themes/package blocks and writes ZERO files when audit fails
    const rForcedPkg = makeMockRes();
    await handleThemesApi(
      makeMockReq('POST', '/api/themes/package', { manifest: badBorderMf, assets: badAssets, protocol: '1.1' }),
      rForcedPkg,
      '/api/themes/package',
      { dataDir },
    );
    assert.equal(rForcedPkg.status, 400);
    assert.equal(rForcedPkg.json().code, 'THEME_AUDIT_FAILED');
    assert.equal(fs.existsSync(path.join(dataDir, 'themes', '_internal', 'exports')), false);

    // P1-08: GET /api/themes/runtime/:id refuses broken on-disk theme with 422 instead of ok:true
    const brokenDir = path.join(dataDir, 'themes', 'broken-runtime-theme');
    fs.mkdirSync(brokenDir, { recursive: true });
    fs.writeFileSync(path.join(brokenDir, 'manifest.json'), JSON.stringify(badBorderMf, null, 2), 'utf8');
    const rBrokenRt = makeMockRes();
    await handleThemesApi(makeMockReq('GET', '/api/themes/runtime/broken-runtime-theme'), rBrokenRt, '/api/themes/runtime/broken-runtime-theme', { dataDir });
    assert.equal(rBrokenRt.status, 422);
    assert.equal(rBrokenRt.json().ok, false);
    assert.equal(rBrokenRt.json().code, 'THEME_RUNTIME_AUDIT_FAILED');

    // P1-06: Exporting a theme whose declared file is missing on disk returns 400 ASSET_REF_MISSING (never continues)
    const rMissingExp = makeMockRes();
    await handleThemesApi(
      makeMockReq('GET', '/api/themes/export/broken-runtime-theme?format=soultheme&protocol=1.1'),
      rMissingExp,
      '/api/themes/export/broken-runtime-theme',
      { dataDir },
    );
    assert.equal(rMissingExp.status, 400);
    assert.equal(rMissingExp.json().code, 'ASSET_REF_MISSING');
  } finally {
    fs.rmSync(dataDir, { recursive: true, force: true });
  }
});

test('4. P1-11 Strict single-root closed-tree SVG parser & role-based static subset', () => {
  const clean = sanitizeThemeSvg(CLEAN_SVG, { role: 'icon' });
  assert.equal(clean.ok, true);
  assert.equal(clean.violations.length, 0);
  assert.ok(clean.sanitizedSvg.includes('<path'));

  const vectors = [
    ['script', '<svg xmlns="http://www.w3.org/2000/svg"><script>alert(1)</script><rect width="10" height="10"/></svg>', 'SVG_SCRIPT_FORBIDDEN'],
    ['foreignObject', '<svg xmlns="http://www.w3.org/2000/svg"><foreignObject width="10" height="10"><div>xss</div></foreignObject></svg>', 'SVG_FOREIGN_OBJECT_FORBIDDEN'],
    ['onload', '<svg xmlns="http://www.w3.org/2000/svg" onload="alert(1)"><circle cx="5" cy="5" r="4"/></svg>', 'SVG_EVENT_HANDLER_FORBIDDEN'],
    ['javascript URI', '<svg xmlns="http://www.w3.org/2000/svg"><a href="&#106;avascript:alert(1)"><rect width="4" height="4"/></a></svg>', 'SVG_JAVASCRIPT_URI'],
    ['data:text/html', '<svg xmlns="http://www.w3.org/2000/svg"><a href="data:text/html,<script>1</script>"><rect width="4" height="4"/></a></svg>', 'SVG_DATA_HTML_URI'],
    ['SSRF image', '<svg xmlns="http://www.w3.org/2000/svg"><image href="https://attacker.example/leak.png" width="10" height="10"/></svg>', 'SVG_EXTERNAL_URL_FORBIDDEN'],
    ['SSRF use', '<svg xmlns="http://www.w3.org/2000/svg"><use xlink:href="http://169.254.169.254/latest/meta-data#x"/></svg>', 'SVG_EXTERNAL_URL_FORBIDDEN'],
    ['CSS @import', '<svg xmlns="http://www.w3.org/2000/svg"><style>@import url("https://attacker.example/x.css");</style><rect width="4" height="4"/></svg>', 'SVG_CSS_INJECTION_FORBIDDEN'],
    ['CSS expression', '<svg xmlns="http://www.w3.org/2000/svg"><rect style="width:expression(alert(1))" width="4" height="4"/></svg>', 'SVG_CSS_INJECTION_FORBIDDEN'],
    ['unclosed tag', '<svg xmlns="http://www.w3.org/2000/svg"><g><rect width="4" height="4"/></svg>', 'SVG_UNMATCHED_CLOSING_TAG'],
    ['multiple roots', '<svg xmlns="http://www.w3.org/2000/svg"/><svg xmlns="http://www.w3.org/2000/svg"/>', 'SVG_MULTIPLE_ROOTS'],
    ['duplicate attr', '<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" viewBox="0 0 16 16"/>', 'SVG_DUPLICATE_ATTRIBUTE'],
    ['missing xmlns', '<svg viewBox="0 0 24 24"><rect width="4" height="4"/></svg>', 'SVG_XMLNS_REQUIRED'],
    ['icon forbids gradient', '<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24"><defs><linearGradient id="g"/></defs></svg>', 'SVG_UNSUPPORTED_ELEMENT'],
  ];

  for (const [label, svg, expectedCode] of vectors) {
    const res = sanitizeThemeSvg(svg, { role: 'icon' });
    assert.equal(res.ok, false, `${label} must be rejected`);
    assert.ok(
      res.violations.some((v) => v.code === expectedCode),
      `${label} expected code ${expectedCode}, got ${JSON.stringify(res.violations)}`,
    );
  }

  // Oversized SVG > 64 KiB rejected
  const hugeSvg = '<svg xmlns="http://www.w3.org/2000/svg"><path d="' + 'M0 0 '.repeat(15000) + '"/></svg>';
  const hugeRes = sanitizeThemeSvg(hugeSvg, { role: 'icon' });
  assert.equal(hugeRes.ok, false);
  assert.ok(hugeRes.violations.some((v) => v.code === 'SVG_OVERSIZED'));
});

test('5. P1-12/13/15: Real image & font structure validation (magic-ok but corrupt MUST fail), full public font license evidence & 1:1 role/envVar mapping', () => {
  // Valid real structures pass
  assert.equal(validateBinaryAssetMagic(PNG_1X1_BUF, '.png').ok, true);
  assert.equal(validateBinaryAssetMagic(WEBP_VALID_BUF, '.webp').ok, true);
  assert.equal(validateBinaryAssetMagic(JPEG_VALID_BUF, '.jpg').ok, true);

  // Magic-ok but structurally corrupt images MUST fail (P1-15)
  const truncatedWebp = Buffer.from('RIFF\x10\x00\x00\x00WEBPVP8 ', 'binary');
  assert.equal(validateBinaryAssetMagic(truncatedWebp, '.webp').ok, false);
  const corruptPng = Buffer.concat([Buffer.from([0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a]), Buffer.alloc(16, 0)]);
  assert.equal(validateBinaryAssetMagic(corruptPng, '.png').ok, false);
  const corruptJpeg = Buffer.from([0xff, 0xd8, 0xff, 0xe0, 0x00, 0x04, 0x00, 0x00]);
  assert.equal(validateBinaryAssetMagic(corruptJpeg, '.jpg').ok, false);

  const fullOpenMeta = {
    license: 'OFL-1.1',
    licenseFile: 'assets/licenses/display.txt',
    licenseNotice: 'SIL Open Font License 1.1',
    commercialAllowed: true,
    redistributionAllowed: true,
  };

  // Valid structurally sound TTF / OTF pass; WOFF2 explicitly rejected with R2_WOFF2_UNSUPPORTED_DECODE (P1-15)
  const woff2Reject = validateFontAsset(WOFF2_VALID_BUF, '.woff2', { ...fullOpenMeta, sha256: sha256Hex(WOFF2_VALID_BUF) }, 'community');
  assert.equal(woff2Reject.ok, false);
  assert.ok(woff2Reject.blockingIssues.some((i) => i.code === 'R2_WOFF2_UNSUPPORTED_DECODE'));
  assert.equal(validateFontAsset(TTF_SFNT_VALID_BUF, '.ttf', { ...fullOpenMeta, sha256: sha256Hex(TTF_SFNT_VALID_BUF) }, 'community').ok, true);
  assert.equal(validateFontAsset(TTF_TRUE_VALID_BUF, '.ttf', { ...fullOpenMeta, sha256: sha256Hex(TTF_TRUE_VALID_BUF) }, 'community').ok, true);
  assert.equal(validateFontAsset(OTF_VALID_BUF, '.otf', { ...fullOpenMeta, sha256: sha256Hex(OTF_VALID_BUF) }, 'community').ok, true);

  // Magic-ok but structurally corrupt fonts MUST fail (P1-15)
  const fakeShortTtf = Buffer.from([0x00, 0x01, 0x00, 0x00, 0x00, 0x01]);
  assert.equal(validateFontAsset(fakeShortTtf, '.ttf', fullOpenMeta, 'local').ok, false);
  const missingHeadTtf = buildMinimalValidSfnt('ttf', { omitHead: true });
  assert.equal(validateFontAsset(missingHeadTtf, '.ttf', fullOpenMeta, 'local').ok, false);
  const zeroUpmTtf = buildMinimalValidSfnt('ttf', { unitsPerEm: 0 });
  assert.equal(validateFontAsset(zeroUpmTtf, '.ttf', fullOpenMeta, 'local').ok, false);
  const bombWoff2 = buildMinimalValidWoff2({ totalSfntSize: 30 * 1024 * 1024 }); // > 24 MiB
  assert.equal(validateFontAsset(bombWoff2, '.woff2', fullOpenMeta, 'local').ok, false);

  // P1-12: Missing commercialAllowed=true / redistributionAllowed=true / licenseFile / licenseNotice blocked in community
  const missingBooleans = validateFontAsset(TTF_SFNT_VALID_BUF, '.ttf', { license: 'OFL-1.1', sha256: sha256Hex(TTF_SFNT_VALID_BUF) }, 'community');
  assert.equal(missingBooleans.ok, false);
  assert.ok(missingBooleans.blockingIssues.some((i) => i.code === 'R2_FONT_NON_COMMERCIAL_BLOCKED'));
  assert.ok(missingBooleans.blockingIssues.some((i) => i.code === 'R2_FONT_NO_REDISTRIBUTION_BLOCKED'));
  assert.ok(missingBooleans.blockingIssues.some((i) => i.code === 'R2_FONT_LICENSE_FILE_MISSING'));
  assert.ok(missingBooleans.blockingIssues.some((i) => i.code === 'R2_FONT_LICENSE_NOTICE_MISSING'));

  // Local profile still allows user-owned non-commercial TTF font with advisory
  const nonCommLocal = validateFontAsset(TTF_SFNT_VALID_BUF, '.ttf', { license: 'Personal-Only', commercialAllowed: false }, 'local');
  assert.equal(nonCommLocal.ok, true);
  assert.ok(nonCommLocal.advisories.some((a) => a.code === 'R2_FONT_LOCAL_ONLY_ADVISORY'));

  // P1-13: localFontHints role <-> envVar 1:1 mismatch blocked
  const mfRoleMismatch = makeValidV11Manifest('role-env-mismatch');
  mfRoleMismatch.typography.localFontHints = [{
    role: 'body',
    envVar: 'AGENT_SOUL_DISPLAY_FONT', // wrong for body!
    fallbackStack: ['system-ui'],
    licenseNotice: 'User owned body font.',
  }];
  const aMismatch = auditThemeManifest(mfRoleMismatch, { profile: 'local' });
  assert.equal(aMismatch.ok, false);
  assert.ok(aMismatch.blockingIssues.some((i) => i.code === 'R2_LOCAL_FONT_ROLE_ENVVAR_MISMATCH'));
  assert.equal(validateThemeManifest(mfRoleMismatch).ok, false);
});

test('6. P1-10/14/22: External asset allowlist & sizeBytes match, horizon-porcelain v1.1 export, PR/Store asset graph, R3 pending status', async () => {
  const dataDir = makeTmpDir('as-w9-p14-');
  try {
    // P1-10: validateExternalAsset blocks disallowed host & oversized sizeBytes
    const badHostExt = validateExternalAsset('pack', {
      filename: 'pack.zip',
      url: 'https://untrusted.attacker.invalid/pack.zip',
      sha256: 'a'.repeat(64),
      sizeBytes: 1024,
    }, { isV11: true, strictUrl: true });
    assert.equal(badHostExt.ok, false);
    assert.ok(badHostExt.blockingIssues.some((i) => i.code === 'R2_EXTERNAL_ASSET_URL_DISALLOWED'));

    const overExt = validateExternalAsset('huge', {
      filename: 'huge.zip',
      url: 'https://github.com/cyanwell/dsh-agent-soul/releases/download/v4.0/huge.zip',
      sha256: 'b'.repeat(64),
      sizeBytes: MAX_EXTERNAL_ASSET_BYTES + 1,
    }, { isV11: true, strictUrl: true });
    assert.equal(overExt.ok, false);
    assert.ok(overExt.blockingIssues.some((i) => i.code === 'R2_EXTERNAL_ASSET_SIZE_INVALID'));

    // P1-10: horizon-porcelain v1 -> v1.1 export cleanly migrates legacy externalAsset URL
    const rHz = makeMockRes();
    await handleThemesApi(
      makeMockReq('GET', '/api/themes/export/horizon-porcelain?format=soultheme&protocol=1.1'),
      rHz,
      '/api/themes/export/horizon-porcelain',
      { dataDir },
    );
    assert.equal(rHz.status, 200, JSON.stringify(rHz.json()));
    const hzPkg = rHz.json();
    assert.equal(hzPkg.schema, SOULTHEME_SCHEMA_V11);
    assert.ok(hzPkg.manifest.externalAssets.horizon3dWallpaper.url.startsWith('https://github.com/'));
    assert.equal(auditSoulthemePackage(hzPkg, { profile: 'community', allowBuiltinId: true }).ok, true);

    // P1-10: theme-store-http rejects downloaded external asset when actual bytes != declared sizeBytes
    const extThemeDir = path.join(dataDir, 'themes', 'ext-size-mismatch');
    fs.mkdirSync(extThemeDir, { recursive: true });
    const actualPayload = PNG_1X1_BUF;
    fs.writeFileSync(path.join(extThemeDir, 'manifest.json'), JSON.stringify({
      schema: 'agentsoul.theme/v1',
      id: 'ext-size-mismatch',
      name: 'Ext Size Mismatch',
      colorScheme: 'dark',
      tokens: {
        surface: { canvas: '#080D1B', card: '#10182E' },
        text: { primary: '#F3F7FF', secondary: '#B8C7E8' },
        accent: { primary: '#5CE1E6' },
        border: { default: '#334873' },
      },
      externalAssets: {
        hero: {
          filename: 'hero.png',
          url: 'https://github.com/cyanwell/dsh-agent-soul/releases/download/v4.0/hero.png',
          sha256: sha256Hex(actualPayload),
          sizeBytes: actualPayload.length + 100, // mismatched!
        },
      },
    }));
    const rSizeMis = makeMockRes();
    await handleThemeStoreApi(
      makeMockReq('POST', '/api/themes/store/external-asset', { themeId: 'ext-size-mismatch', assetKey: 'hero' }),
      rSizeMis,
      new URL('http://127.0.0.1:7310/api/themes/store/external-asset'),
      {
        dataDir,
        wallpapersRoot: path.join(dataDir, 'wallpapers'),
        auth: { ok: () => true },
        fetchFn: async () => ({
          status: 200,
          headers: { get: () => null },
          async arrayBuffer() { return actualPayload.buffer.slice(actualPayload.byteOffset, actualPayload.byteOffset + actualPayload.byteLength); },
        }),
      },
    );
    assert.equal(rSizeMis.status, 400);
    assert.equal(rSizeMis.json().code, 'EXTERNAL_ASSET_SIZE_MISMATCH');

    // P1-14: /api/themes/prepare-pr and /api/github/theme-pr accept full v1.1 manifest + assets graph
    const prManifest = makeValidV11Manifest('v11-community-pr-demo');
    const prAssets = makeValidV11Assets();
    const rPrepPr = makeMockRes();
    await handleThemesApi(
      makeMockReq('POST', '/api/themes/prepare-pr', { manifest: prManifest, assets: prAssets }),
      rPrepPr,
      '/api/themes/prepare-pr',
      { dataDir },
    );
    assert.equal(rPrepPr.status, 200, JSON.stringify(rPrepPr.json()));
    assert.ok(rPrepPr.json().files.includes('assets/icons/galaxy.svg'));
    assert.ok(rPrepPr.json().files.includes('assets/fonts/display.ttf'));
    assert.equal(rPrepPr.json().audit.ok, true);

    const rGhPr = makeMockRes();
    await handleGithubCollabApi(
      makeMockReq('POST', '/api/github/theme-pr', { manifest: prManifest, assets: prAssets, dryRun: true }),
      rGhPr,
      new URL('http://127.0.0.1:7310/api/github/theme-pr'),
      { dataDir, repoRoot: REPO_ROOT, auth: { ok: () => true } },
    );
    assert.equal(rGhPr.status, 200, JSON.stringify(rGhPr.json()));
    assert.equal(rGhPr.json().checks.audit.ok, true);
    assert.ok(rGhPr.json().files.includes('assets/fonts/display.ttf'));

    // P1-14 & P1-17: Store install fetches full v1.1 asset graph and increments revision
    const revBeforeStore = readThemeState(dataDir).revision;
    const storeMf = makeValidV11Manifest('v11-store-demo');
    const storeFiles = {
      'manifest.json': Buffer.from(JSON.stringify(storeMf), 'utf8'),
      'media/bg.webp': WEBP_VALID_BUF,
      'assets/fonts/display.ttf': TTF_SFNT_VALID_BUF,
      'assets/licenses/display.txt': LICENSE_TXT_BUF,
      'assets/icons/galaxy.svg': Buffer.from(CLEAN_SVG, 'utf8'),
      'assets/scenes/home.webp': WEBP_VALID_BUF,
      'assets/scenes/profile.png': PNG_1X1_BUF,
    };
    const rStoreInst = makeMockRes();
    await handleThemeStoreApi(
      makeMockReq('POST', '/api/themes/store/install', {
        id: 'v11-store-demo',
        manifestUrl: 'https://raw.githubusercontent.com/cyanwell/dsh-agent-soul/v4main/themes/v11-store-demo/manifest.json',
        activate: true,
      }),
      rStoreInst,
      new URL('http://127.0.0.1:7310/api/themes/store/install'),
      {
        dataDir,
        repoRoot: REPO_ROOT,
        auth: { ok: () => true },
        fetchFn: async (u) => {
          const prefix = 'https://raw.githubusercontent.com/cyanwell/dsh-agent-soul/v4main/themes/v11-store-demo/';
          const rel = String(u).slice(prefix.length).split('/').map(decodeURIComponent).join('/');
          const buf = storeFiles[rel];
          if (!buf) return { status: 404, headers: { get: () => null }, async arrayBuffer() { return new ArrayBuffer(0); } };
          return {
            status: 200,
            headers: { get: () => null },
            async arrayBuffer() { return buf.buffer.slice(buf.byteOffset, buf.byteOffset + buf.byteLength); },
          };
        },
      },
    );
    assert.equal(rStoreInst.status, 200, JSON.stringify(rStoreInst.json()));
    assert.ok(fs.existsSync(path.join(dataDir, 'themes', 'v11-store-demo', 'assets', 'fonts', 'display.ttf')));
    assert.equal(readThemeState(dataDir).revision, revBeforeStore + 1);

    // P1-22: Without renderEvidence, responsiveRender is explicitly 'pending' and overallStatus is 'static_pass_render_pending'
    const staticAudit = auditThemeManifest(prManifest, { profile: 'community' });
    assert.equal(staticAudit.ok, true);
    assert.equal(staticAudit.staticStatus, 'pass');
    assert.equal(staticAudit.webRenderStatus, 'pending');
    assert.equal(staticAudit.nativeRenderStatus, 'pending');
    assert.equal(staticAudit.overallStatus, 'static_pass_render_pending');
    assert.equal(staticAudit.redlines.responsiveStatic, 'pass');
    assert.equal(staticAudit.redlines.responsiveRender, 'pending');
    assert.equal(staticAudit.redlines.responsive, 'pending');
    assert.equal(staticAudit.summary.pending, 1);

    // With complete valid web + native renderEvidence, overallStatus becomes 'pass' and pending === 0
    const withRender = auditThemeManifest(prManifest, {
      profile: 'community',
      renderEvidence: [
        { platform: 'web', status: 'pass', viewport: { width: 1440, height: 900 }, metrics: { overflowCount: 0, minContrast: 7.2 } },
        { platform: 'native', status: 'pass', viewport: { width: 1280, height: 800 }, metrics: { clippedWidgets: 0, frameMs: 4.2 } },
      ],
    });
    assert.equal(withRender.overallStatus, 'pass');
    assert.equal(withRender.webRenderStatus, 'pass');
    assert.equal(withRender.nativeRenderStatus, 'pass');
    assert.equal(withRender.redlines.responsive, 'pass');
    assert.equal(withRender.summary.pending, 0);

    // Built-in flagship ID collision blocked
    const flagshipCollision = makeValidV11Manifest('abyssal-biolume');
    const rColl = auditThemeManifest(flagshipCollision, { profile: 'community', builtinIds: BUILTIN_FLAGSHIP_IDS });
    assert.equal(rColl.ok, false);
    assert.ok(rColl.blockingIssues.some((i) => i.code === 'R2_BUILTIN_ID_COLLISION'));
  } finally {
    fs.rmSync(dataDir, { recursive: true, force: true });
  }
});

test('7. All 20 registered themes pass 3-Redline community audit & CLI strict exit-code contract (P2-05)', () => {
  const reg = JSON.parse(fs.readFileSync(path.join(REPO_ROOT, 'themes', 'registry.json'), 'utf8'));
  assert.equal(reg.themes.length, 20);

  for (const item of reg.themes) {
    const mfPath = path.resolve(REPO_ROOT, item.path);
    const mf = parseJsonRejectDuplicateKeys(fs.readFileSync(mfPath, 'utf8'));
    const report = auditThemeManifest(mf, {
      profile: 'community',
      themeDir: path.dirname(mfPath),
      allowBuiltinId: true,
    });
    assert.equal(report.ok, true, `Theme ${item.id} failed community audit: ${JSON.stringify(report.blockingIssues)}`);
    assert.equal(report.blockingIssues.length, 0);
    assert.ok(report.metrics.borders.minBorderRatio >= 1.65);
    assert.ok(report.metrics.wcag.minRatio >= 4.5);
  }

  // CLI --profile community --all --json exits 0 with 20/20 pass
  const stdout = execFileSync(
    process.execPath,
    [path.join(REPO_ROOT, 'tools', 'audit-themes.mjs'), '--profile', 'community', '--all', '--json'],
    { cwd: REPO_ROOT, encoding: 'utf8' },
  );
  const cliReport = JSON.parse(stdout);
  assert.equal(cliReport.ok, true);
  assert.equal(cliReport.total, 20);
  assert.equal(cliReport.passed, 20);
  assert.equal(cliReport.failed, 0);
  assert.equal(cliReport.blockingIssuesCount, 0);

  // P2-05: Unknown CLI argument returns exit code 2
  let badArgCode = 0;
  try {
    execFileSync(
      process.execPath,
      [path.join(REPO_ROOT, 'tools', 'audit-themes.mjs'), '--nonexistent-flag'],
      { cwd: REPO_ROOT, encoding: 'utf8', stdio: 'pipe' },
    );
  } catch (err) {
    badArgCode = err.status;
  }
  assert.equal(badArgCode, 2, 'Unknown CLI flags must exit with code 2');

  // CLI rejects duplicate JSON key manifest with non-zero exit code
  const tmpDir = makeTmpDir('as-w9-cli-dup-');
  try {
    const dupPath = path.join(tmpDir, 'dup.json');
    fs.writeFileSync(dupPath, '{"schema":"agentsoul.theme/v1.1","id":"a","id":"b"}', 'utf8');
    let dupExit = 0;
    try {
      execFileSync(
        process.execPath,
        [path.join(REPO_ROOT, 'tools', 'audit-themes.mjs'), '--profile', 'community', dupPath, '--json'],
        { cwd: REPO_ROOT, encoding: 'utf8', stdio: 'pipe' },
      );
    } catch (err) {
      dupExit = err.status || 1;
      const errJson = JSON.parse(err.stdout || '{}');
      assert.equal(errJson.ok, false);
      assert.ok(errJson.results[0].blockingIssues.some((i) => i.code === 'R2_JSON_DUPLICATE_KEY'));
    }
    assert.notEqual(dupExit, 0);
  } finally {
    fs.rmSync(tmpDir, { recursive: true, force: true });
  }
});

test('8. R2 P0-02 & P0-03: Unified state+dir transaction rollback, THEME_ROLLBACK_FAILED preservation, reserved IDs & internal dir isolation', async () => {
  const dataDir = makeTmpDir('as-w9-r2-p0-');
  try {
    const manifestV1 = makeValidV11Manifest('tx-full-demo', { name: 'V1 Safe' });
    const assetsV1 = makeValidV11Assets();
    const pkgV1 = {
      schema: SOULTHEME_SCHEMA_V11,
      manifest: manifestV1,
      assets: assetsV1,
      sha256: computeCanonicalPackageDigest({ manifest: manifestV1, assets: assetsV1 }),
    };

    const rInit = makeMockRes();
    await handleThemesApi(makeMockReq('POST', '/api/themes/import', { ...pkgV1, activate: true }), rInit, '/api/themes/import', { dataDir });
    assert.equal(rInit.status, 200, JSON.stringify(rInit.json()));
    const revV1 = readThemeState(dataDir).revision;

    const manifestV2 = makeValidV11Manifest('tx-full-demo', { name: 'V2 Uncommitted' });
    const v2Svg = '<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24"><rect x="3" y="3" width="18" height="18"/></svg>';
    const assetsV2 = {
      ...assetsV1,
      'assets/icons/galaxy.svg': 'data:image/svg+xml;base64,' + Buffer.from(v2Svg, 'utf8').toString('base64'),
    };
    const pkgV2 = {
      schema: SOULTHEME_SCHEMA_V11,
      manifest: manifestV2,
      assets: assetsV2,
      sha256: computeCanonicalPackageDigest({ manifest: manifestV2, assets: assetsV2 }),
    };

    // P0-02 fault 1: state.json persistence fails -> directory rolls back cleanly to V1
    const rStateFail = makeMockRes();
    await handleThemesApi(makeMockReq('POST', '/api/themes/import', pkgV2), rStateFail, '/api/themes/import', {
      dataDir,
      installHooks: {
        beforeStateWrite() {
          throw new Error('Simulated EACCES writing state.json');
        },
      },
    });
    assert.equal(rStateFail.status, 500);
    assert.equal(rStateFail.json().code, 'THEME_INSTALL_TRANSACTION_FAILED');
    assert.equal(rStateFail.json().rolledBack, true);
    const afterStateFailMf = JSON.parse(fs.readFileSync(path.join(dataDir, 'themes', 'tx-full-demo', 'manifest.json'), 'utf8'));
    assert.equal(afterStateFailMf.name, 'V1 Safe');
    assert.equal(readThemeState(dataDir).revision, revV1);

    // P0-02 fault 2: exception right after directory swap, before state commit -> rolls back cleanly to V1
    const rPostSwapFail = makeMockRes();
    await handleThemesApi(makeMockReq('POST', '/api/themes/import', pkgV2), rPostSwapFail, '/api/themes/import', {
      dataDir,
      installHooks: {
        afterSwapBeforeState() {
          throw new Error('Simulated crash after swap before state commit');
        },
      },
    });
    assert.equal(rPostSwapFail.status, 500);
    assert.equal(rPostSwapFail.json().code, 'THEME_INSTALL_TRANSACTION_FAILED');
    const afterPostSwapMf = JSON.parse(fs.readFileSync(path.join(dataDir, 'themes', 'tx-full-demo', 'manifest.json'), 'utf8'));
    assert.equal(afterPostSwapMf.name, 'V1 Safe');
    assert.ok(fs.readFileSync(path.join(dataDir, 'themes', 'tx-full-demo', 'assets', 'icons', 'galaxy.svg'), 'utf8').includes('<path'));

    // P0-02 fault 3: backup restore itself fails -> MUST NOT swallow error or lie about rollback; returns THEME_ROLLBACK_FAILED & preserves backupDir!
    const rRollbackFail = makeMockRes();
    await handleThemesApi(makeMockReq('POST', '/api/themes/import', pkgV2), rRollbackFail, '/api/themes/import', {
      dataDir,
      installHooks: {
        beforeStateWrite() {
          throw new Error('Primary state write failure');
        },
        onRollback() {
          throw new Error('Simulated EBUSY during backup restore');
        },
      },
    });
    assert.equal(rRollbackFail.status, 500);
    assert.equal(rRollbackFail.json().code, 'THEME_ROLLBACK_FAILED');
    assert.equal(rRollbackFail.json().rollbackFailed, true);
    assert.equal(rRollbackFail.json().backupPreserved, true);
    const preservedBackups = fs.readdirSync(path.join(dataDir, 'themes')).filter((n) => n.startsWith('.backup-tx-full-demo-'));
    assert.ok(preservedBackups.length >= 1, 'backupDir must be preserved intact when rollback fails');

    // P0-03: Internal exports & pr-submissions live under _internal/ and are immune to reserved ID attacks
    const rPkgOk = makeMockRes();
    await handleThemesApi(makeMockReq('POST', '/api/themes/package', { manifest: manifestV1, assets: assetsV1, protocol: '1.1' }), rPkgOk, '/api/themes/package', { dataDir });
    assert.equal(rPkgOk.status, 200);
    const internalExports = path.join(dataDir, 'themes', '_internal', 'exports');
    assert.ok(fs.existsSync(internalExports));
    const exportFilesBefore = fs.readdirSync(internalExports);
    assert.ok(exportFilesBefore.length >= 1);

    const rPrOk = makeMockRes();
    await handleThemesApi(makeMockReq('POST', '/api/themes/prepare-pr', { manifest: manifestV1, assets: assetsV1 }), rPrOk, '/api/themes/prepare-pr', { dataDir });
    assert.equal(rPrOk.status, 200);
    const internalPrDir = path.join(dataDir, 'themes', '_internal', 'pr-submissions', 'tx-full-demo');
    assert.ok(fs.existsSync(path.join(internalPrDir, 'PR_TEMPLATE.md')));

    for (const reservedId of ['exports', 'pr-submissions', '_internal', 'backups', 'staging']) {
      // Import rejected
      const rResImp = makeMockRes();
      const resMf = makeValidV11Manifest(reservedId);
      const resPkg = {
        schema: SOULTHEME_SCHEMA_V11,
        manifest: resMf,
        assets: assetsV1,
        sha256: computeCanonicalPackageDigest({ manifest: resMf, assets: assetsV1 }),
      };
      await handleThemesApi(makeMockReq('POST', '/api/themes/import', resPkg), rResImp, '/api/themes/import', { dataDir });
      assert.equal(rResImp.status, 400);
      assert.equal(rResImp.json().code, 'RESERVED_THEME_ID');

      // Delete rejected
      const rResDel = makeMockRes();
      await handleThemesApi(makeMockReq('DELETE', `/api/themes/${reservedId}`), rResDel, `/api/themes/${reservedId}`, { dataDir });
      assert.equal(rResDel.status, 400);
      assert.equal(rResDel.json().code, reservedId.startsWith('_') ? undefined : 'RESERVED_THEME_ID');

      // Store install & uninstall rejected
      if (!reservedId.startsWith('_')) {
        const rStoreBad = makeMockRes();
        await handleThemeStoreApi(
          makeMockReq('POST', '/api/themes/store/uninstall', { id: reservedId }),
          rStoreBad,
          new URL('http://127.0.0.1:7310/api/themes/store/uninstall'),
          { dataDir, auth: { ok: () => true } },
        );
        assert.equal(rStoreBad.status, 400);
        assert.equal(rStoreBad.json().code, 'RESERVED_THEME_ID');
      }
    }

    // Internal directories remain 100% intact
    assert.deepEqual(fs.readdirSync(internalExports), exportFilesBefore);
    assert.ok(fs.existsSync(path.join(internalPrDir, 'PR_TEMPLATE.md')));

    // P0-03: Non-theme directory (missing manifest.json or mismatched id) MUST NOT be deleted
    const strayDir = path.join(dataDir, 'themes', 'stray-folder');
    fs.mkdirSync(strayDir, { recursive: true });
    fs.writeFileSync(path.join(strayDir, 'important.txt'), 'do not delete', 'utf8');
    const rDelStray = makeMockRes();
    await handleThemesApi(makeMockReq('DELETE', '/api/themes/stray-folder'), rDelStray, '/api/themes/stray-folder', { dataDir });
    assert.equal(rDelStray.status, 400);
    assert.equal(rDelStray.json().code, 'TARGET_NOT_VALID_THEME_DIR');
    assert.ok(fs.existsSync(path.join(strayDir, 'important.txt')));
  } finally {
    fs.rmSync(dataDir, { recursive: true, force: true });
  }
});

test('9. R2 P1-04/05/06/07: Strict envelope pairing, GitHub PR dup-key rejection, direct-manifest stage audit, multi-font shared file & extensionless LICENSE', async () => {
  const dataDir = makeTmpDir('as-w9-r2-p1a-');
  try {
    // P1-04: v1.1 package wrapping v1 manifest rejected in both auditSoulthemePackage & /api/themes/import
    const v1Mf = makeValidV11Manifest('v11-wrap-v1', { schema: 'agentsoul.theme/v1' });
    const badPairPkg = {
      schema: SOULTHEME_SCHEMA_V11,
      manifest: v1Mf,
      assets: {},
      sha256: computeCanonicalPackageDigest({ manifest: v1Mf, assets: {} }),
    };
    const pairAudit = auditSoulthemePackage(badPairPkg, { profile: 'community' });
    assert.equal(pairAudit.ok, false);
    assert.ok(pairAudit.blockingIssues.some((i) => i.code === 'R2_SCHEMA_PAIR_MISMATCH'));
    const rBadPair = makeMockRes();
    await handleThemesApi(makeMockReq('POST', '/api/themes/import', badPairPkg), rBadPair, '/api/themes/import', { dataDir });
    assert.equal(rBadPair.status, 400);
    assert.equal(rBadPair.json().code, 'SCHEMA_PAIR_MISMATCH');

    // P1-04: Empty/non-string schema or mixed envelope without schema -> 400 INVALID_THEME_ENVELOPE
    for (const badEnv of [
      { schema: '', manifest: makeValidV11Manifest('empty-schema') },
      { schema: 123, manifest: makeValidV11Manifest('num-schema') },
      { manifest: makeValidV11Manifest('mixed-v11-no-schema'), assets: makeValidV11Assets() },
      { manifest: makeValidV11Manifest('mixed-sha', { schema: 'agentsoul.theme/v1' }), sha256: 'a'.repeat(64) },
    ]) {
      const rEnv = makeMockRes();
      await handleThemesApi(makeMockReq('POST', '/api/themes/import', badEnv), rEnv, '/api/themes/import', { dataDir });
      assert.equal(rEnv.status, 400, JSON.stringify(badEnv));
      assert.equal(rEnv.json().code, 'INVALID_THEME_ENVELOPE');
    }

    // P1-05: GitHub theme-pr endpoint rejects duplicate JSON keys at first parse boundary
    const rGhDup = makeMockRes();
    await handleGithubCollabApi(
      makeMockReq('POST', '/api/github/theme-pr', null, '{"themeId":"a","themeId":"b","dryRun":true}'),
      rGhDup,
      new URL('http://127.0.0.1:7310/api/github/theme-pr'),
      { dataDir, repoRoot: REPO_ROOT, auth: { ok: () => true } },
    );
    assert.equal(rGhDup.status, 400);
    assert.equal(rGhDup.json().code, 'JSON_DUPLICATE_KEY');

    // P1-06: Direct-manifest import missing declared asset is blocked during staging dir audit with zero leftovers
    const directMissingMf = makeValidV11Manifest('direct-missing-asset');
    const rDirectMissing = makeMockRes();
    await handleThemesApi(makeMockReq('POST', '/api/themes/import', directMissingMf), rDirectMissing, '/api/themes/import', { dataDir });
    assert.equal(rDirectMissing.status, 400);
    assert.equal(rDirectMissing.json().code, 'THEME_AUDIT_FAILED');
    assert.ok(rDirectMissing.json().audit.blockingIssues.some((i) => i.code === 'R2_ASSET_REF_MISSING'));
    assert.equal(fs.existsSync(path.join(dataDir, 'themes', 'direct-missing-asset')), false);

    // P1-06: Two embeddedFonts sharing the same source file: second entry has wrong sha256 -> independently caught!
    const sharedFontMf = makeValidV11Manifest('shared-font-sha-check');
    sharedFontMf.typography.embeddedFonts = [
      {
        id: 'shared-display',
        role: 'display',
        source: 'assets/fonts/display.ttf',
        format: 'ttf',
        sha256: sha256Hex(TTF_SFNT_VALID_BUF),
        license: 'OFL-1.1',
        licenseFile: 'assets/licenses/display.txt',
        licenseNotice: 'OFL 1.1',
        commercialAllowed: true,
        redistributionAllowed: true,
      },
      {
        id: 'shared-body-bad-sha',
        role: 'body',
        source: 'assets/fonts/display.ttf',
        format: 'ttf',
        sha256: '0'.repeat(64), // wrong sha256 for second declaration!
        license: 'OFL-1.1',
        licenseFile: 'assets/licenses/display.txt',
        licenseNotice: 'OFL 1.1',
        commercialAllowed: true,
        redistributionAllowed: true,
      },
    ];
    const sharedAssets = makeValidV11Assets();
    const sharedPkg = {
      schema: SOULTHEME_SCHEMA_V11,
      manifest: sharedFontMf,
      assets: sharedAssets,
      sha256: computeCanonicalPackageDigest({ manifest: sharedFontMf, assets: sharedAssets }),
    };
    const sharedAudit = auditSoulthemePackage(sharedPkg, { profile: 'community' });
    assert.equal(sharedAudit.ok, false);
    assert.ok(sharedAudit.blockingIssues.some((i) => i.code === 'R2_FONT_SHA256_MISMATCH' && i.path.includes('/embeddedFonts/1')));

    // P1-07: Extensionless LICENSE file works end-to-end across manifest, package, import & HTTP /api/themes/asset
    const licMf = makeValidV11Manifest('extensionless-license-demo');
    licMf.typography.embeddedFonts[0].licenseFile = 'assets/fonts/LICENSE';
    const licAssets = makeValidV11Assets();
    delete licAssets['assets/licenses/display.txt'];
    licAssets['assets/fonts/LICENSE'] = 'data:text/plain;base64,' + LICENSE_TXT_BUF.toString('base64');
    const licPkg = {
      schema: SOULTHEME_SCHEMA_V11,
      manifest: licMf,
      assets: licAssets,
      sha256: computeCanonicalPackageDigest({ manifest: licMf, assets: licAssets }),
    };
    assert.equal(auditSoulthemePackage(licPkg, { profile: 'community' }).ok, true);
    const rLicImp = makeMockRes();
    await handleThemesApi(makeMockReq('POST', '/api/themes/import', licPkg), rLicImp, '/api/themes/import', { dataDir });
    assert.equal(rLicImp.status, 200, JSON.stringify(rLicImp.json()));

    const rLicGet = makeMockRes();
    await handleThemesApi(
      makeMockReq('GET', '/api/themes/asset/extensionless-license-demo/assets/fonts/LICENSE'),
      rLicGet,
      '/api/themes/asset/extensionless-license-demo/assets/fonts/LICENSE',
      { dataDir },
    );
    assert.equal(rLicGet.status, 200);
    assert.match(rLicGet.headers['Content-Type'], /^text\/plain/);
  } finally {
    fs.rmSync(dataDir, { recursive: true, force: true });
  }
});

test('10. R2 P1-08/10/17 & P2-06: Export/Active/Snapshot audit gating, v1.1 strict store external-asset, asset cache versioning & immutable package artifacts', async () => {
  const dataDir = makeTmpDir('as-w9-r2-p1b-');
  try {
    // Prepare a valid v1.1 theme, import & activate
    const mf = makeValidV11Manifest('cache-gate-demo');
    const assets = makeValidV11Assets();

    // P2-06: Packaging identical content twice reuses immutable artifact (packagedAt unchanged)
    const rPkg1 = makeMockRes();
    await handleThemesApi(makeMockReq('POST', '/api/themes/package', { manifest: mf, assets, protocol: '1.1' }), rPkg1, '/api/themes/package', { dataDir });
    assert.equal(rPkg1.status, 200, JSON.stringify(rPkg1.json()));
    const firstPackagedAt = rPkg1.json().package.packagedAt;
    await new Promise((r) => setTimeout(r, 15));
    const rPkg2 = makeMockRes();
    await handleThemesApi(makeMockReq('POST', '/api/themes/package', { manifest: mf, assets, protocol: '1.1' }), rPkg2, '/api/themes/package', { dataDir });
    assert.equal(rPkg2.status, 200);
    assert.equal(rPkg2.json().reusedImmutableArtifact, true);
    assert.equal(rPkg2.json().package.packagedAt, firstPackagedAt);

    // Import & check P1-17 versioned URL (?v=<assetVersion>) and ETag/Cache-Control headers
    const rImp = makeMockRes();
    await handleThemesApi(makeMockReq('POST', '/api/themes/import', { ...rPkg1.json().package, activate: true }), rImp, '/api/themes/import', { dataDir });
    assert.equal(rImp.status, 200, JSON.stringify(rImp.json()));
    const theme1 = rImp.json().theme;
    const ver1 = theme1.assetVersion;
    assert.match(ver1, /^[0-9a-f]{12}$/);
    assert.ok(theme1.assets.backdropUrl.includes(`?v=${ver1}`), 'v1.1 backdropUrl must include ?v=<assetVersion>');

    const rAssetNoV = makeMockRes();
    await handleThemesApi(makeMockReq('GET', '/api/themes/asset/cache-gate-demo/media/bg.webp'), rAssetNoV, '/api/themes/asset/cache-gate-demo/media/bg.webp', { dataDir });
    assert.equal(rAssetNoV.status, 200);
    assert.match(rAssetNoV.headers.ETag, /^"sha256-[0-9a-f]{24}"$/);
    assert.equal(rAssetNoV.headers['Cache-Control'], 'public, max-age=0, must-revalidate');

    // ETag conditional request returns 304
    const r304 = makeMockRes();
    const req304 = makeMockReq('GET', `/api/themes/asset/cache-gate-demo/media/bg.webp?v=${ver1}`);
    req304.headers['if-none-match'] = rAssetNoV.headers.ETag;
    await handleThemesApi(req304, r304, '/api/themes/asset/cache-gate-demo/media/bg.webp', { dataDir });
    assert.equal(r304.status, 304);
    assert.equal(r304.headers['Cache-Control'], 'public, max-age=31536000, immutable');

    // Replace same-ID asset -> assetVersion & ?v= URL change
    const altWebp = buildMinimalValidWebp(8, 8);
    const updatedAssets = { ...assets, 'media/bg.webp': 'data:image/webp;base64,' + altWebp.toString('base64') };
    const updatedPkg = {
      schema: SOULTHEME_SCHEMA_V11,
      manifest: mf,
      assets: updatedAssets,
      sha256: computeCanonicalPackageDigest({ manifest: mf, assets: updatedAssets }),
    };
    const rImp2 = makeMockRes();
    await handleThemesApi(makeMockReq('POST', '/api/themes/import', updatedPkg), rImp2, '/api/themes/import', { dataDir });
    assert.equal(rImp2.status, 200);
    assert.notEqual(rImp2.json().theme.assetVersion, ver1);
    assert.ok(rImp2.json().theme.assets.backdropUrl.includes(`?v=${rImp2.json().theme.assetVersion}`));

    // P1-08: Corrupt on-disk custom theme -> /export returns 422, /active returns 422, /api/themes snapshot marks auditOk:false and falls back safely
    const corruptDir = path.join(dataDir, 'themes', 'cache-gate-demo');
    const diskMf = JSON.parse(fs.readFileSync(path.join(corruptDir, 'manifest.json'), 'utf8'));
    diskMf.tokens.border.default = '#090F20'; // < 1.65:1 R1 violation
    fs.writeFileSync(path.join(corruptDir, 'manifest.json'), JSON.stringify(diskMf, null, 2), 'utf8');

    const rExpFail = makeMockRes();
    await handleThemesApi(
      makeMockReq('GET', '/api/themes/export/cache-gate-demo?format=soultheme&protocol=1.1'),
      rExpFail,
      '/api/themes/export/cache-gate-demo',
      { dataDir },
    );
    assert.equal(rExpFail.status, 422);
    assert.equal(rExpFail.json().code, 'THEME_EXPORT_AUDIT_FAILED');

    const rActFail = makeMockRes();
    await handleThemesApi(
      makeMockReq('POST', '/api/themes/active', { activeThemeId: 'cache-gate-demo' }),
      rActFail,
      '/api/themes/active',
      { dataDir },
    );
    assert.equal(rActFail.status, 422);
    assert.equal(rActFail.json().code, 'THEME_ACTIVE_AUDIT_FAILED');

    const listed = listThemes({ dataDir });
    assert.equal(listed.snapshot.auditOk, false);
    assert.equal(listed.snapshot.auditFallbackFrom, 'cache-gate-demo');
    assert.equal(listed.snapshot.activeThemeId, 'abyssal-biolume');

    // P1-10: Store external-asset enforces strict v1.1 validation (requireSizeBytes & strictUrl) when target manifest is v1.1
    const v11ExtDir = path.join(dataDir, 'themes', 'v11-ext-strict');
    fs.mkdirSync(v11ExtDir, { recursive: true });
    fs.writeFileSync(path.join(v11ExtDir, 'manifest.json'), JSON.stringify({
      schema: THEME_SCHEMA_V11,
      id: 'v11-ext-strict',
      name: 'V11 Strict External',
      colorScheme: 'dark',
      tokens: {
        surface: { canvas: '#080D1B', card: '#10182E' },
        text: { primary: '#F3F7FF', secondary: '#B8C7E8' },
        accent: { primary: '#5CE1E6' },
        border: { default: '#334873' },
      },
      externalAssets: {
        pack: {
          filename: 'pack.png',
          url: 'https://github.com/cyanwell/dsh-agent-soul/releases/download/v4.0/pack.png',
          sha256: sha256Hex(PNG_1X1_BUF),
          // missing sizeBytes -> MUST fail under v1.1 strict validation!
        },
      },
    }));
    const rV11Ext = makeMockRes();
    await handleThemeStoreApi(
      makeMockReq('POST', '/api/themes/store/external-asset', { themeId: 'v11-ext-strict', assetKey: 'pack' }),
      rV11Ext,
      new URL('http://127.0.0.1:7310/api/themes/store/external-asset'),
      { dataDir, wallpapersRoot: path.join(dataDir, 'wallpapers'), auth: { ok: () => true } },
    );
    assert.equal(rV11Ext.status, 400);
    assert.ok(['INVALID_THEME_MANIFEST', 'R2_EXTERNAL_ASSET_SIZE_INVALID'].includes(rV11Ext.json().code));
  } finally {
    fs.rmSync(dataDir, { recursive: true, force: true });
  }
});

test('11. R2 P1-11/15/22: SVG required viewBox, full decodable PNG/JPEG/WebP/SFNT & WOFF2 reject, strict 4-status render evidence', () => {
  // P1-11: Missing viewBox and missing width/height -> rejected with SVG_VIEWBOX_REQUIRED
  const noVb = sanitizeThemeSvg('<svg xmlns="http://www.w3.org/2000/svg"><path d="M0 0 L10 10"/></svg>', { role: 'icon' });
  assert.equal(noVb.ok, false);
  assert.ok(noVb.violations.some((v) => v.code === 'SVG_VIEWBOX_REQUIRED'));

  // Missing viewBox but positive numeric width & height -> derives viewBox="0 0 24 24"
  const derivedVb = sanitizeThemeSvg('<svg xmlns="http://www.w3.org/2000/svg" width="24" height="24"><circle cx="12" cy="12" r="8"/></svg>', { role: 'icon' });
  assert.equal(derivedVb.ok, true);
  assert.ok(derivedVb.sanitizedSvg.includes('viewBox="0 0 24 24"'));

  // P1-15: PNG corrupt IDAT zlib stream & invalid scanline filter byte MUST fail
  assert.equal(validateBinaryAssetMagic(buildCustomPng(), '.png').ok, true);
  assert.equal(validateBinaryAssetMagic(buildCustomPng({ corruptIdat: true }), '.png').ok, false);
  assert.equal(validateBinaryAssetMagic(buildCustomPng({ rawScanlines: Buffer.from([0x09, 0xff, 0x00, 0x80]) }), '.png').ok, false);

  // P1-15: JPEG missing SOS or missing EOI MUST fail
  assert.equal(validateBinaryAssetMagic(buildMinimalValidJpeg(4, 4, { omitSos: true }), '.jpg').ok, false);
  assert.equal(validateBinaryAssetMagic(buildMinimalValidJpeg(4, 4, { omitEoi: true }), '.jpg').ok, false);

  // P1-15: WebP VP8X-only without image frame chunk MUST fail; VP8X + VP8L frame passes
  assert.equal(validateBinaryAssetMagic(buildVp8xWebp({ includeFrame: false }), '.webp').ok, false);
  assert.equal(validateBinaryAssetMagic(buildVp8xWebp({ includeFrame: true }), '.webp').ok, true);

  // P1-15: SFNT duplicate table tag / bad maxp version / truncated loca / truncated hmtx MUST fail
  const openMeta = { license: 'OFL-1.1', licenseFile: 'assets/fonts/LICENSE', licenseNotice: 'OFL 1.1', commercialAllowed: true, redistributionAllowed: true };
  assert.equal(validateFontAsset(buildMinimalValidSfnt('ttf', { duplicateTag: true }), '.ttf', openMeta, 'local').ok, false);
  assert.equal(validateFontAsset(buildMinimalValidSfnt('ttf', { badMaxpVersion: true }), '.ttf', openMeta, 'local').ok, false);
  assert.equal(validateFontAsset(buildMinimalValidSfnt('ttf', { shortLoca: true }), '.ttf', openMeta, 'local').ok, false);
  assert.equal(validateFontAsset(buildMinimalValidSfnt('ttf', { shortHmtx: true }), '.ttf', openMeta, 'local').ok, false);

  // P1-15: WOFF2 explicitly rejected with R2_WOFF2_UNSUPPORTED_DECODE across local & community
  const woff2Local = validateFontAsset(WOFF2_VALID_BUF, '.woff2', openMeta, 'local');
  assert.equal(woff2Local.ok, false);
  assert.ok(woff2Local.blockingIssues.some((i) => i.code === 'R2_WOFF2_UNSUPPORTED_DECODE'));

  // P1-22: Empty / incomplete / single-platform renderEvidence NEVER produces overallStatus='pass'
  const mf = makeValidV11Manifest('render-evidence-strict');
  const emptyObjEv = auditThemeManifest(mf, { profile: 'community', renderEvidence: [{}] });
  assert.equal(emptyObjEv.staticStatus, 'pass');
  assert.equal(emptyObjEv.webRenderStatus, 'pending');
  assert.equal(emptyObjEv.nativeRenderStatus, 'pending');
  assert.equal(emptyObjEv.overallStatus, 'static_pass_render_pending');
  assert.ok(emptyObjEv.advisories.some((a) => a.code === 'R3_RENDER_EVIDENCE_INVALID'));

  const webOnlyEv = auditThemeManifest(mf, {
    profile: 'community',
    renderEvidence: [{ platform: 'web', status: 'pass', viewport: { width: 1280, height: 720 }, metrics: { clipped: 0 } }],
  });
  assert.equal(webOnlyEv.webRenderStatus, 'pass');
  assert.equal(webOnlyEv.nativeRenderStatus, 'pending');
  assert.equal(webOnlyEv.overallStatus, 'static_pass_render_pending');

  const failedEv = auditThemeManifest(mf, {
    profile: 'community',
    renderEvidence: [{ platform: 'native', status: 'fail', viewport: { width: 1280, height: 720 }, metrics: { clipped: 3 } }],
  });
  assert.equal(failedEv.ok, false);
  assert.equal(failedEv.nativeRenderStatus, 'fail');
  assert.equal(failedEv.overallStatus, 'fail');
});

test('12. R3 P0-02/P2-07 & P1-06/07: Missing backupDir / post-rollback identity failure -> THEME_ROLLBACK_FAILED, cleanupWarning, legacy wrapper stage audit & standard v1 slot round-trip', async () => {
  const dataDir = makeTmpDir('as-w9-r3-tx-');
  try {
    const manifestV1 = makeValidV11Manifest('r3-tx-demo', { name: 'R3 V1 Original' });
    const assetsV1 = makeValidV11Assets();
    const pkgV1 = {
      schema: SOULTHEME_SCHEMA_V11,
      manifest: manifestV1,
      assets: assetsV1,
      sha256: computeCanonicalPackageDigest({ manifest: manifestV1, assets: assetsV1 }),
    };

    const rInit = makeMockRes();
    await handleThemesApi(makeMockReq('POST', '/api/themes/import', { ...pkgV1, activate: true }), rInit, '/api/themes/import', { dataDir });
    assert.equal(rInit.status, 200, JSON.stringify(rInit.json()));

    const manifestV2 = makeValidV11Manifest('r3-tx-demo', { name: 'R3 V2 Candidate' });
    const pkgV2 = {
      schema: SOULTHEME_SCHEMA_V11,
      manifest: manifestV2,
      assets: assetsV1,
      sha256: computeCanonicalPackageDigest({ manifest: manifestV2, assets: assetsV1 }),
    };

    // P0-02 fault A: movedToBackup succeeded, then backupDir vanishes before recovery -> MUST return THEME_ROLLBACK_FAILED, rolledBack:false, backupPreserved:false
    const rMissingBackup = makeMockRes();
    await handleThemesApi(makeMockReq('POST', '/api/themes/import', pkgV2), rMissingBackup, '/api/themes/import', {
      dataDir,
      installHooks: {
        afterSwapBeforeState({ backupDir }) {
          fs.rmSync(backupDir, { recursive: true, force: true });
          throw new Error('Simulated crash after backup vanished');
        },
      },
    });
    assert.equal(rMissingBackup.status, 500);
    assert.equal(rMissingBackup.json().code, 'THEME_ROLLBACK_FAILED');
    assert.equal(rMissingBackup.json().rolledBack, false);
    assert.equal(rMissingBackup.json().backupPreserved, false);

    // Re-seed clean V1 directory for fault B
    const rReseed = makeMockRes();
    await handleThemesApi(makeMockReq('POST', '/api/themes/import', pkgV1), rReseed, '/api/themes/import', { dataDir });
    assert.equal(rReseed.status, 200);

    // P0-02 fault B: backupDir restored, but restored manifest.id mismatches targetId -> MUST return THEME_ROLLBACK_FAILED & rolledBack:false
    const rBadIdentity = makeMockRes();
    await handleThemesApi(makeMockReq('POST', '/api/themes/import', pkgV2), rBadIdentity, '/api/themes/import', {
      dataDir,
      installHooks: {
        beforeStateWrite() {
          throw new Error('Trigger rollback for identity mismatch test');
        },
        onRollback({ backupDir }) {
          const mfPath = path.join(backupDir, 'manifest.json');
          const tampered = JSON.parse(fs.readFileSync(mfPath, 'utf8'));
          tampered.id = 'wrong-restored-id';
          fs.writeFileSync(mfPath, JSON.stringify(tampered), 'utf8');
        },
      },
    });
    assert.equal(rBadIdentity.status, 500);
    assert.equal(rBadIdentity.json().code, 'THEME_ROLLBACK_FAILED');
    assert.equal(rBadIdentity.json().rolledBack, false);

    // P2-07: Backup cleanup failure after successful commit surfaces cleanupWarning instead of silent drop
    // First fix manifest.id back cleanly via fresh theme id
    const manifestClean = makeValidV11Manifest('r3-cleanup-warn', { name: 'Cleanup Warn V1' });
    const pkgClean1 = {
      schema: SOULTHEME_SCHEMA_V11,
      manifest: manifestClean,
      assets: assetsV1,
      sha256: computeCanonicalPackageDigest({ manifest: manifestClean, assets: assetsV1 }),
    };
    const rC1 = makeMockRes();
    await handleThemesApi(makeMockReq('POST', '/api/themes/import', pkgClean1), rC1, '/api/themes/import', { dataDir });
    assert.equal(rC1.status, 200);

    const manifestClean2 = makeValidV11Manifest('r3-cleanup-warn', { name: 'Cleanup Warn V2' });
    const pkgClean2 = {
      schema: SOULTHEME_SCHEMA_V11,
      manifest: manifestClean2,
      assets: assetsV1,
      sha256: computeCanonicalPackageDigest({ manifest: manifestClean2, assets: assetsV1 }),
    };
    const rC2 = makeMockRes();
    await handleThemesApi(makeMockReq('POST', '/api/themes/import', pkgClean2), rC2, '/api/themes/import', {
      dataDir,
      installHooks: {
        onCleanupBackup() {
          throw new Error('Simulated EPERM cleaning backup');
        },
      },
    });
    assert.equal(rC2.status, 200);
    assert.match(String(rC2.json().cleanupWarning || ''), /EPERM/);

    // P1-06: Legacy v1 wrapper missing declared backdrop image is blocked in staging audit BEFORE commit & state unchanged
    const stateBeforeLegacy = readThemeState(dataDir);
    const rLegacyMissing = makeMockRes();
    await handleThemesApi(
      makeMockReq('POST', '/api/themes/import', {
        manifest: {
          schema: 'agentsoul.theme/v1',
          id: 'legacy-missing-img',
          name: 'Legacy Missing Image',
          colorScheme: 'dark',
          tokens: {
            surface: { canvas: '#080D1B', card: '#10182E' },
            text: { primary: '#F3F7FF', secondary: '#B8C7E8' },
            accent: { primary: '#5CE1E6' },
            border: { default: '#334873' },
          },
          backdrop: { mode: 'image', image: 'missing-bg.webp', opacity: 0.4 },
        },
        activate: true,
      }),
      rLegacyMissing,
      '/api/themes/import',
      { dataDir },
    );
    assert.equal(rLegacyMissing.status, 400);
    assert.equal(rLegacyMissing.json().code, 'THEME_AUDIT_FAILED');
    assert.ok(rLegacyMissing.json().audit.blockingIssues.some((i) => i.code === 'R2_ASSET_REF_MISSING'));
    assert.equal(fs.existsSync(path.join(dataDir, 'themes', 'legacy-missing-img')), false);
    assert.equal(readThemeState(dataDir).activeThemeId, stateBeforeLegacy.activeThemeId);

    // P1-07: Standard agentsoul.soultheme/v1 package with backdrop/preview slot keys exports -> audits -> re-imports 100% cleanly!
    const v1BaseMf = {
      schema: 'agentsoul.theme/v1',
      id: 'v1-slot-roundtrip',
      name: 'V1 Slot Roundtrip',
      colorScheme: 'dark',
      tokens: {
        surface: { canvas: '#080D1B', card: '#10182E' },
        text: { primary: '#F3F7FF', secondary: '#B8C7E8' },
        accent: { primary: '#5CE1E6' },
        border: { default: '#334873' },
      },
      backdrop: { mode: 'image', image: 'backdrop.webp', opacity: 0.4 },
      preview: 'preview.png',
    };
    const v1SlotAssets = {
      backdrop: 'data:image/webp;base64,' + WEBP_VALID_BUF.toString('base64'),
      preview: 'data:image/png;base64,' + PNG_1X1_BUF.toString('base64'),
    };
    const v1Pkg = {
      schema: SOULTHEME_SCHEMA_V1,
      packagedAt: new Date().toISOString(),
      manifest: v1BaseMf,
      assets: v1SlotAssets,
      sha256: computeCanonicalPackageDigest({ manifest: v1BaseMf, assets: v1SlotAssets }),
    };
    assert.equal(auditSoulthemePackage(v1Pkg, { profile: 'community' }).ok, true);

    const rV1Imp = makeMockRes();
    await handleThemesApi(makeMockReq('POST', '/api/themes/import', v1Pkg), rV1Imp, '/api/themes/import', { dataDir });
    assert.equal(rV1Imp.status, 200, JSON.stringify(rV1Imp.json()));
    assert.ok(fs.existsSync(path.join(dataDir, 'themes', 'v1-slot-roundtrip', 'backdrop.webp')));
    assert.ok(fs.existsSync(path.join(dataDir, 'themes', 'v1-slot-roundtrip', 'preview.png')));

    // Export back as standard v1 .soultheme and re-import again
    const rV1Exp = makeMockRes();
    await handleThemesApi(
      makeMockReq('GET', '/api/themes/export/v1-slot-roundtrip?format=soultheme&protocol=1.0'),
      rV1Exp,
      '/api/themes/export/v1-slot-roundtrip',
      { dataDir },
    );
    assert.equal(rV1Exp.status, 200, JSON.stringify(rV1Exp.json()));
    const exportedV1Pkg = rV1Exp.json();
    assert.equal(exportedV1Pkg.schema, SOULTHEME_SCHEMA_V1);
    assert.ok(exportedV1Pkg.assets.backdrop);
    assert.ok(exportedV1Pkg.assets.preview);
    const rV1Reimp = makeMockRes();
    await handleThemesApi(makeMockReq('POST', '/api/themes/import', exportedV1Pkg), rV1Reimp, '/api/themes/import', { dataDir });
    assert.equal(rV1Reimp.status, 200, JSON.stringify(rV1Reimp.json()));
  } finally {
    fs.rmSync(dataDir, { recursive: true, force: true });
  }
});

test('13. R3 P1-08/10/11/15/16/17: Catalog authoritative snapshots, overrides-only active gate, JSON export gate, Store ID/dup-key check, SVG strict px/decimal, SFNT checksum & OTF maxp, first-write 409', async () => {
  const dataDir = makeTmpDir('as-w9-r3-all-');
  try {
    // P1-17: Brand-new dataDir (no state.json) -> two concurrent clients both read revision=1, first write advances to 2, second gets 409!
    const initListing = listThemes({ dataDir });
    assert.equal(initListing.state.revision, 1);

    // P1-16: Every compliant catalog entry carries an authoritative snapshot & auditOk:true
    for (const entry of initListing.themes) {
      assert.equal(entry.auditOk, true);
      assert.ok(entry.snapshot && entry.snapshot.schema === THEME_SNAPSHOT_SCHEMA);
      assert.equal(entry.snapshot.activeThemeId, entry.id);
      assert.match(entry.snapshot.manifestDigest, /^[0-9a-f]{64}$/);
      assert.match(entry.snapshot.assetDigest, /^[0-9a-f]{64}$/);
      assert.match(entry.snapshot.digest, /^[0-9a-f]{64}$/);
    }

    const rClientA = makeMockRes();
    await handleThemesApi(
      makeMockReq('POST', '/api/themes/active', { activeThemeId: 'gemini-starcat', expectedRevision: 1 }),
      rClientA,
      '/api/themes/active',
      { dataDir },
    );
    assert.equal(rClientA.status, 200);
    assert.equal(rClientA.json().state.revision, 2, 'First write must advance revision from 1 to 2');

    const rClientB = makeMockRes();
    await handleThemesApi(
      makeMockReq('POST', '/api/themes/active', { activeThemeId: 'obsidian-prism', expectedRevision: 1 }),
      rClientB,
      '/api/themes/active',
      { dataDir },
    );
    assert.equal(rClientB.status, 409);
    assert.equal(rClientB.json().code, 'THEME_REVISION_CONFLICT');
    assert.equal(rClientB.json().currentRevision, 2);

    // P1-08: Corrupt active custom theme -> listThemes aligns state.activeThemeId to safe fallback, hides snapshot on bad entry, overrides-only active returns 422, plain JSON export returns 422
    const mf = makeValidV11Manifest('r3-corrupt-gate');
    const assets = makeValidV11Assets();
    const pkg = {
      schema: SOULTHEME_SCHEMA_V11,
      manifest: mf,
      assets,
      sha256: computeCanonicalPackageDigest({ manifest: mf, assets }),
    };
    const rImp = makeMockRes();
    await handleThemesApi(makeMockReq('POST', '/api/themes/import', { ...pkg, activate: true }), rImp, '/api/themes/import', { dataDir });
    assert.equal(rImp.status, 200);

    // Tamper on disk (break border contrast)
    const diskPath = path.join(dataDir, 'themes', 'r3-corrupt-gate', 'manifest.json');
    const diskMf = JSON.parse(fs.readFileSync(diskPath, 'utf8'));
    diskMf.tokens.border.default = '#090F20';
    fs.writeFileSync(diskPath, JSON.stringify(diskMf, null, 2), 'utf8');

    const afterCorrupt = listThemes({ dataDir });
    assert.equal(afterCorrupt.state.activeThemeId, 'abyssal-biolume', 'state.activeThemeId must match fallback snapshot');
    assert.equal(afterCorrupt.state.fallbackFrom, 'r3-corrupt-gate');
    assert.equal(afterCorrupt.snapshot.activeThemeId, 'abyssal-biolume');
    const badCatalogEntry = afterCorrupt.themes.find((t) => t.id === 'r3-corrupt-gate');
    assert.equal(badCatalogEntry.auditOk, false);
    assert.equal(badCatalogEntry.snapshot, undefined, 'Failing custom theme must not expose consumable snapshot');

    // Overrides-only POST /api/themes/active (without activeThemeId) MUST still audit active custom theme and return 422
    const rOvrOnly = makeMockRes();
    await handleThemesApi(
      makeMockReq('POST', '/api/themes/active', { overrides: { fontScale: 1.1 } }),
      rOvrOnly,
      '/api/themes/active',
      { dataDir },
    );
    assert.equal(rOvrOnly.status, 422);
    assert.equal(rOvrOnly.json().code, 'THEME_ACTIVE_AUDIT_FAILED');

    // Plain JSON GET /api/themes/export/:id (no format=soultheme) MUST also audit and return 422
    const rJsonExp = makeMockRes();
    await handleThemesApi(
      makeMockReq('GET', '/api/themes/export/r3-corrupt-gate'),
      rJsonExp,
      '/api/themes/export/r3-corrupt-gate',
      { dataDir },
    );
    assert.equal(rJsonExp.status, 422);
    assert.equal(rJsonExp.json().code, 'THEME_EXPORT_AUDIT_FAILED');

    // P1-10: Store external-asset rejects manifest.id !== themeId (THEME_ID_MISMATCH) and duplicate JSON keys (JSON_DUPLICATE_KEY)
    const misIdDir = path.join(dataDir, 'themes', 'store-dir-id');
    fs.mkdirSync(misIdDir, { recursive: true });
    fs.writeFileSync(path.join(misIdDir, 'manifest.json'), JSON.stringify({
      schema: THEME_SCHEMA_V11,
      id: 'different-manifest-id',
      name: 'Mismatched ID',
      colorScheme: 'dark',
      tokens: {
        surface: { canvas: '#080D1B', card: '#10182E' },
        text: { primary: '#F3F7FF', secondary: '#B8C7E8' },
        accent: { primary: '#5CE1E6' },
        border: { default: '#334873' },
      },
      externalAssets: {
        pack: {
          filename: 'pack.png',
          url: 'https://github.com/cyanwell/dsh-agent-soul/releases/download/v4.0/pack.png',
          sha256: sha256Hex(PNG_1X1_BUF),
          sizeBytes: PNG_1X1_BUF.length,
        },
      },
    }));
    const rMisId = makeMockRes();
    await handleThemeStoreApi(
      makeMockReq('POST', '/api/themes/store/external-asset', { themeId: 'store-dir-id', assetKey: 'pack' }),
      rMisId,
      new URL('http://127.0.0.1:7310/api/themes/store/external-asset'),
      { dataDir, wallpapersRoot: path.join(dataDir, 'wallpapers'), auth: { ok: () => true } },
    );
    assert.equal(rMisId.status, 400);
    assert.equal(rMisId.json().code, 'THEME_ID_MISMATCH');

    const dupDiskDir = path.join(dataDir, 'themes', 'store-dup-json');
    fs.mkdirSync(dupDiskDir, { recursive: true });
    fs.writeFileSync(path.join(dupDiskDir, 'manifest.json'), '{"schema":"agentsoul.theme/v1.1","id":"store-dup-json","id":"evil-id"}', 'utf8');
    const rDupDisk = makeMockRes();
    await handleThemeStoreApi(
      makeMockReq('POST', '/api/themes/store/external-asset', { themeId: 'store-dup-json', assetKey: 'pack' }),
      rDupDisk,
      new URL('http://127.0.0.1:7310/api/themes/store/external-asset'),
      { dataDir, wallpapersRoot: path.join(dataDir, 'wallpapers'), auth: { ok: () => true } },
    );
    assert.equal(rDupDisk.status, 400);
    assert.equal(rDupDisk.json().code, 'JSON_DUPLICATE_KEY');

    // P1-11: SVG width/height strict lexical grammar (accepts 24 / 24px, rejects 24PX / 2.4e1)
    assert.equal(sanitizeThemeSvg('<svg xmlns="http://www.w3.org/2000/svg" width="24px" height="24px"><circle cx="12" cy="12" r="8"/></svg>', { role: 'icon' }).ok, true);
    const upperPx = sanitizeThemeSvg('<svg xmlns="http://www.w3.org/2000/svg" width="24PX" height="24PX"><circle cx="12" cy="12" r="8"/></svg>', { role: 'icon' });
    assert.equal(upperPx.ok, false);
    assert.ok(upperPx.violations.some((v) => v.code === 'SVG_VIEWBOX_REQUIRED'));
    const sciNotation = sanitizeThemeSvg('<svg xmlns="http://www.w3.org/2000/svg" width="2.4e1" height="2.4e1"><circle cx="12" cy="12" r="8"/></svg>', { role: 'icon' });
    assert.equal(sciNotation.ok, false);
    assert.ok(sciNotation.violations.some((v) => v.code === 'SVG_VIEWBOX_REQUIRED'));

    // P1-15: OTF maxp=0x00010000 rejected, SFNT checksum mismatch rejected, all-zero outline table rejected, empty JPEG entropy rejected, WebP VP8L bad version rejected, binaryDecodeLevel reported
    const openMeta = { license: 'OFL-1.1', licenseFile: 'assets/fonts/LICENSE', licenseNotice: 'OFL 1.1', commercialAllowed: true, redistributionAllowed: true };
    assert.equal(validateFontAsset(buildMinimalValidSfnt('otf', { otfMaxpV1: true }), '.otf', openMeta, 'local').ok, false);
    assert.equal(validateFontAsset(buildMinimalValidSfnt('ttf', { corruptChecksum: true }), '.ttf', openMeta, 'local').ok, false);
    assert.equal(validateFontAsset(buildMinimalValidSfnt('ttf', { zeroOutlines: true }), '.ttf', openMeta, 'local').ok, false);
    assert.equal(validateBinaryAssetMagic(buildMinimalValidJpeg(4, 4, { emptyEntropy: true }), '.jpg').ok, false);

    // Bad VP8L version bits (bits 29..31 non-zero) must fail
    const badVp8l = Buffer.from(WEBP_VALID_BUF);
    badVp8l.writeUInt32LE((badVp8l.readUInt32LE(21) | (1 << 29)) >>> 0, 21);
    assert.equal(validateBinaryAssetMagic(badVp8l, '.webp').ok, false);

    // Verify explicit binaryDecodeLevel reporting
    assert.equal(validateBinaryAssetMagic(PNG_1X1_BUF, '.png').binaryDecodeLevel, 'full_pixel_decode');
    assert.equal(validateBinaryAssetMagic(JPEG_VALID_BUF, '.jpg').binaryDecodeLevel, 'stream_structure_verified');
    assert.equal(validateBinaryAssetMagic(WEBP_VALID_BUF, '.webp').binaryDecodeLevel, 'stream_structure_verified');
    assert.equal(validateFontAsset(TTF_SFNT_VALID_BUF, '.ttf', openMeta, 'local').binaryDecodeLevel, 'full_sfnt_checksum_verified');
    assert.equal(validateFontAsset(OTF_VALID_BUF, '.otf', openMeta, 'local').binaryDecodeLevel, 'full_sfnt_checksum_verified');

    const pkgAuditLevels = auditSoulthemePackage(pkg, { profile: 'community' });
    assert.equal(pkgAuditLevels.ok, true);
    assert.equal(pkgAuditLevels.metrics.binaryDecodeLevels['assets/scenes/profile.png'], 'full_pixel_decode');
    assert.equal(pkgAuditLevels.metrics.binaryDecodeLevels['assets/fonts/display.ttf'], 'full_sfnt_checksum_verified');
    assert.equal(pkgAuditLevels.metrics.binaryDecodeLevels['media/bg.webp'], 'stream_structure_verified');
  } finally {
    fs.rmSync(dataDir, { recursive: true, force: true });
  }
});

test('14. R4 P1-15/25 & P2-10/11: Real JPEG DQT/DHT cross-ref & VP8L strictness, no skipStructureCheck bypass, JSON ?inlineAssets=1 round-trip, Store cleanupWarning & strict raw ID equality', async () => {
  const dataDir = makeTmpDir('as-w9-r4-final-');
  try {
    // P1-15: Real encoder JPEG & VP8L WebP & real bundled theme WebP pass
    assert.equal(validateBinaryAssetMagic(REAL_JPEG_2X2_BUF, '.jpg').ok, true);
    assert.equal(validateBinaryAssetMagic(REAL_WEBP_VP8L_2X2_BUF, '.webp').ok, true);
    const realStarcatWebp = fs.readFileSync(path.join(REPO_ROOT, 'themes', 'gemini-starcat', 'backdrop.webp'));
    assert.equal(validateBinaryAssetMagic(realStarcatWebp, '.webp').ok, true);

    // P1-15 negative 1: Bare SOF0+SOS+EOI JPEG missing DQT/DHT MUST fail (even if caller passes skipStructureCheck:true!)
    const bareJpeg = buildMinimalValidJpeg(4, 4);
    assert.equal(validateBinaryAssetMagic(bareJpeg, '.jpg').ok, false);
    assert.equal(validateBinaryAssetMagic(bareJpeg, '.jpg', { skipStructureCheck: true }).ok, false);

    // P1-15 negative 2: Real JPEG with DQT Tq changed from 0 to 1 so SOF references undefined Tq=0 -> MUST fail
    const badQuantRefJpeg = Buffer.from(REAL_JPEG_2X2_BUF);
    const dqtIdx = badQuantRefJpeg.indexOf(Buffer.from([0xff, 0xdb]));
    assert.ok(dqtIdx >= 0);
    badQuantRefJpeg[dqtIdx + 4] = 0x01; // change Tq=0 -> Tq=1 while SOF still references Tq=0
    assert.equal(validateBinaryAssetMagic(badQuantRefJpeg, '.jpg').ok, false);

    // P1-15 negative 3: Real JPEG with DHT Tc/Th changed so SOS references undefined Huffman table -> MUST fail
    const badDhtRefJpeg = Buffer.from(REAL_JPEG_2X2_BUF);
    const dhtIdx = badDhtRefJpeg.indexOf(Buffer.from([0xff, 0xc4]));
    assert.ok(dhtIdx >= 0);
    badDhtRefJpeg[dhtIdx + 4] = 0x03; // change DC table id 0 -> 3
    assert.equal(validateBinaryAssetMagic(badDhtRefJpeg, '.jpg').ok, false);

    // P1-15 negative 4: Degenerate all-zero VP8L WebP MUST fail (even with skipStructureCheck:true!)
    const zeroVp8l = buildDegenerateZeroVp8lWebp(4, 4);
    assert.equal(validateBinaryAssetMagic(zeroVp8l, '.webp').ok, false);
    assert.equal(validateBinaryAssetMagic(zeroVp8l, '.webp', { skipStructureCheck: true }).ok, false);

    // P1-25: GET /api/themes/export/:id?inlineAssets=1 -> POST /api/themes/import 100% round-trip with preserved relative paths & SHA-256!
    const rtMf = makeValidV11Manifest('r4-inline-json-rt', {
      preview: 'assets/scenes/profile.png',
    });
    const rtAssets = makeValidV11Assets();
    const rtPkg = {
      schema: SOULTHEME_SCHEMA_V11,
      manifest: rtMf,
      assets: rtAssets,
      sha256: computeCanonicalPackageDigest({ manifest: rtMf, assets: rtAssets }),
    };
    const rSeed = makeMockRes();
    await handleThemesApi(makeMockReq('POST', '/api/themes/import', rtPkg), rSeed, '/api/themes/import', { dataDir });
    assert.equal(rSeed.status, 200, JSON.stringify(rSeed.json()));

    const origBgSha = sha256Hex(fs.readFileSync(path.join(dataDir, 'themes', 'r4-inline-json-rt', 'media', 'bg.webp')));
    const origPreviewSha = sha256Hex(fs.readFileSync(path.join(dataDir, 'themes', 'r4-inline-json-rt', 'assets', 'scenes', 'profile.png')));

    const rInlineExp = makeMockRes();
    await handleThemesApi(
      makeMockReq('GET', '/api/themes/export/r4-inline-json-rt?inlineAssets=1'),
      rInlineExp,
      '/api/themes/export/r4-inline-json-rt',
      { dataDir },
    );
    assert.equal(rInlineExp.status, 200, JSON.stringify(rInlineExp.json()));
    const exportedJson = rInlineExp.json();
    assert.ok(exportedJson.assets['media/bg.webp'], 'Exported JSON must preserve real relative backdrop key');
    assert.ok(exportedJson.assets['assets/scenes/profile.png'], 'Exported JSON must preserve real relative preview key');
    assert.equal(exportedJson.assets.backdrop, undefined, 'Must not collapse backdrop into bare slot key');
    assert.equal(exportedJson.assets.preview, undefined, 'Must not collapse preview into bare slot key');

    // Delete theme and re-import directly from the exported JSON without modification
    const rDel = makeMockRes();
    await handleThemesApi(makeMockReq('DELETE', '/api/themes/r4-inline-json-rt'), rDel, '/api/themes/r4-inline-json-rt', { dataDir });
    assert.equal(rDel.status, 200);

    const rReimp = makeMockRes();
    await handleThemesApi(makeMockReq('POST', '/api/themes/import', exportedJson), rReimp, '/api/themes/import', { dataDir });
    assert.equal(rReimp.status, 200, JSON.stringify(rReimp.json()));
    assert.equal(
      sha256Hex(fs.readFileSync(path.join(dataDir, 'themes', 'r4-inline-json-rt', 'media', 'bg.webp'))),
      origBgSha,
    );
    assert.equal(
      sha256Hex(fs.readFileSync(path.join(dataDir, 'themes', 'r4-inline-json-rt', 'assets', 'scenes', 'profile.png'))),
      origPreviewSha,
    );

    // P2-10: Store install surfaces cleanupWarning when backupDir removal throws
    const storeMf = makeValidV11Manifest('r4-store-cleanup');
    const storeFiles = {
      'manifest.json': Buffer.from(JSON.stringify(storeMf), 'utf8'),
      'media/bg.webp': REAL_WEBP_VP8L_2X2_BUF,
      'assets/fonts/display.ttf': TTF_SFNT_VALID_BUF,
      'assets/licenses/display.txt': LICENSE_TXT_BUF,
      'assets/icons/galaxy.svg': Buffer.from(CLEAN_SVG, 'utf8'),
      'assets/scenes/home.webp': REAL_WEBP_VP8L_2X2_BUF,
      'assets/scenes/profile.png': PNG_1X1_BUF,
    };
    const makeStoreFetcher = () => async (u) => {
      const prefix = 'https://raw.githubusercontent.com/cyanwell/dsh-agent-soul/v4main/themes/r4-store-cleanup/';
      const rel = String(u).slice(prefix.length).split('/').map(decodeURIComponent).join('/');
      const buf = storeFiles[rel];
      if (!buf) return { status: 404, headers: { get: () => null }, async arrayBuffer() { return new ArrayBuffer(0); } };
      return { status: 200, headers: { get: () => null }, async arrayBuffer() { return buf.buffer.slice(buf.byteOffset, buf.byteOffset + buf.byteLength); } };
    };
    const storeReqBody = {
      id: 'r4-store-cleanup',
      manifestUrl: 'https://raw.githubusercontent.com/cyanwell/dsh-agent-soul/v4main/themes/r4-store-cleanup/manifest.json',
    };
    const rSt1 = makeMockRes();
    await handleThemeStoreApi(
      makeMockReq('POST', '/api/themes/store/install', storeReqBody),
      rSt1,
      new URL('http://127.0.0.1:7310/api/themes/store/install'),
      { dataDir, repoRoot: REPO_ROOT, auth: { ok: () => true }, fetchFn: makeStoreFetcher() },
    );
    assert.equal(rSt1.status, 200, JSON.stringify(rSt1.json()));

    const rSt2 = makeMockRes();
    await handleThemeStoreApi(
      makeMockReq('POST', '/api/themes/store/install', storeReqBody),
      rSt2,
      new URL('http://127.0.0.1:7310/api/themes/store/install'),
      {
        dataDir,
        repoRoot: REPO_ROOT,
        auth: { ok: () => true },
        fetchFn: makeStoreFetcher(),
        installHooks: {
          onCleanupBackup() {
            throw new Error('Simulated EBUSY on store backup cleanup');
          },
        },
      },
    );
    assert.equal(rSt2.status, 200);
    assert.match(String(rSt2.json().cleanupWarning || ''), /EBUSY/);

    // P2-11: Store external-asset rejects manifest.id with leading/trailing whitespace (strict raw === equality, no trim)
    const spacedDir = path.join(dataDir, 'themes', 'spaced-id');
    fs.mkdirSync(spacedDir, { recursive: true });
    fs.writeFileSync(path.join(spacedDir, 'manifest.json'), JSON.stringify({
      schema: THEME_SCHEMA_V11,
      id: ' spaced-id ',
      name: 'Spaced ID',
      colorScheme: 'dark',
      tokens: {
        surface: { canvas: '#080D1B', card: '#10182E' },
        text: { primary: '#F3F7FF', secondary: '#B8C7E8' },
        accent: { primary: '#5CE1E6' },
        border: { default: '#334873' },
      },
      externalAssets: {
        pack: {
          filename: 'pack.png',
          url: 'https://github.com/cyanwell/dsh-agent-soul/releases/download/v4.0/pack.png',
          sha256: sha256Hex(PNG_1X1_BUF),
          sizeBytes: PNG_1X1_BUF.length,
        },
      },
    }));
    const rSpaced = makeMockRes();
    await handleThemeStoreApi(
      makeMockReq('POST', '/api/themes/store/external-asset', { themeId: 'spaced-id', assetKey: 'pack' }),
      rSpaced,
      new URL('http://127.0.0.1:7310/api/themes/store/external-asset'),
      { dataDir, wallpapersRoot: path.join(dataDir, 'wallpapers'), auth: { ok: () => true } },
    );
    assert.equal(rSpaced.status, 400);
    assert.equal(rSpaced.json().code, 'THEME_ID_MISMATCH');
  } finally {
    fs.rmSync(dataDir, { recursive: true, force: true });
  }
});
