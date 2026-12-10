// 主题商店加固（2.6.0 审计）：外置资源必须声明 sha256；Windows 保留设备名；写接口默认拒绝；?fresh=1 限流。

import test from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import crypto from 'node:crypto';
import { EventEmitter } from 'node:events';
import { handleThemeStoreApi, extractZipSafely } from '../src/web/theme-store-http.mjs';

function mockReq({ method = 'GET', url = '/', body = null } = {}) {
  const req = new EventEmitter();
  req.method = method;
  req.url = url;
  req.headers = { host: '127.0.0.1:7310', 'content-type': 'application/json' };
  req.socket = { remoteAddress: '127.0.0.1' };
  req.destroy = () => {};
  process.nextTick(() => {
    if (body !== null && body !== undefined) req.emit('data', Buffer.from(JSON.stringify(body), 'utf8'));
    req.emit('end');
  });
  return req;
}

function mockRes() {
  return {
    statusCode: 0,
    headers: {},
    bodyText: '',
    writableEnded: false,
    headersSent: false,
    writeHead(code, headers) { this.statusCode = code; this.headers = { ...(headers || {}) }; this.headersSent = true; },
    end(chunk) { if (chunk !== undefined) this.bodyText += Buffer.isBuffer(chunk) ? chunk.toString('utf8') : String(chunk); this.writableEnded = true; },
    json() { return this.bodyText ? JSON.parse(this.bodyText) : null; },
  };
}

function fetchResponse(bodyObj) {
  const buf = Buffer.from(JSON.stringify(bodyObj), 'utf8');
  return {
    status: 200,
    headers: { get: () => null },
    async arrayBuffer() { return buf.buffer.slice(buf.byteOffset, buf.byteOffset + buf.byteLength); },
  };
}
async function call(opts, deps) {
  const req = mockReq(opts);
  const res = mockRes();
  const url = new URL(opts.url || '/', 'http://127.0.0.1:7310');
  await handleThemeStoreApi(req, res, url, deps);
  return { status: res.statusCode, body: res.json() };
}

function manifest(id, externalAssets) {
  return {
    schema: 'agentsoul.theme/v1',
    id,
    name: 'Hardening ' + id,
    colorScheme: 'dark',
    tokens: {
      surface: { canvas: '#060918', card: '#0B1024' },
      text: { primary: '#F3F5FF', secondary: '#B8C3E6' },
      accent: { primary: '#F6C86E' },
    },
    externalAssets,
  };
}

test('外置资源没有声明 sha256（或格式不对）时拒绝下载，连网都不发', async () => {
  const tmp = fs.mkdtempSync(path.join(os.tmpdir(), 'as-store-sha-'));
  try {
    const themeId = 'sha-required-theme';
    const dir = path.join(tmp, 'themes', themeId);
    fs.mkdirSync(dir, { recursive: true });
    fs.writeFileSync(path.join(dir, 'manifest.json'), JSON.stringify(manifest(themeId, {
      noSha: { filename: 'a.zip', url: 'https://github.com/cyanwell/dsh-agent-soul/releases/download/v2.6.0/a.zip' },
      badSha: { filename: 'b.zip', url: 'https://github.com/cyanwell/dsh-agent-soul/releases/download/v2.6.0/b.zip', sha256: 'sha256:' + 'a'.repeat(64) },
    })));
    let fetches = 0;
    const deps = {
      dataDir: tmp,
      wallpapersRoot: path.join(tmp, 'wallpapers'),
      auth: { ok: () => true },
      fetchFn: async () => { fetches += 1; throw new Error('不该联网'); },
    };
    for (const assetKey of ['noSha', 'badSha']) {
      const r = await call({ method: 'POST', url: '/api/themes/store/external-asset', body: { themeId, assetKey } }, deps);
      assert.equal(r.status, 400, assetKey);
      assert.equal(r.body.code, 'SHA256_REQUIRED', assetKey);
    }
    // 清单没 url、请求体自己带 downloadUrl 也一样：没有哈希就不下
    const r2 = await call({
      method: 'POST',
      url: '/api/themes/store/external-asset',
      body: { themeId, assetKey: 'noSha', downloadUrl: 'https://github.com/someone/else/releases/download/x/evil.zip' },
    }, deps);
    assert.equal(r2.body.code, 'SHA256_REQUIRED');
    assert.equal(fetches, 0);
  } finally {
    fs.rmSync(tmp, { recursive: true, force: true });
  }
});

test('写接口没有鉴权依赖时默认拒绝', async () => {
  const tmp = fs.mkdtempSync(path.join(os.tmpdir(), 'as-store-auth-'));
  try {
    const r = await call(
      { method: 'POST', url: '/api/themes/store/uninstall', body: { themeId: 'anything' } },
      { dataDir: tmp, fetchFn: async () => { throw new Error('no'); } },
    );
    assert.ok(r.status === 401 || r.status === 403, '应拒绝，实际 ' + r.status);
  } finally {
    fs.rmSync(tmp, { recursive: true, force: true });
  }
});

test('ZIP 里的 Windows 保留设备名、以点或空格结尾的名字被拦下', () => {
  // 最小 ZIP：只有一个 stored 条目
  function zipOne(name, data = 'x') {
    const nameBuf = Buffer.from(name, 'utf8');
    const dataBuf = Buffer.from(data);
    const crc = (() => {
      let c, crcv = 0 ^ -1;
      for (let i = 0; i < dataBuf.length; i++) {
        c = (crcv ^ dataBuf[i]) & 0xff;
        for (let k = 0; k < 8; k++) c = c & 1 ? (c >>> 1) ^ 0xedb88320 : c >>> 1;
        crcv = (crcv >>> 8) ^ c;
      }
      return (crcv ^ -1) >>> 0;
    })();
    const local = Buffer.alloc(30);
    local.writeUInt32LE(0x04034b50, 0); local.writeUInt16LE(20, 4); local.writeUInt16LE(0, 6); local.writeUInt16LE(0, 8);
    local.writeUInt32LE(crc, 14); local.writeUInt32LE(dataBuf.length, 18); local.writeUInt32LE(dataBuf.length, 22);
    local.writeUInt16LE(nameBuf.length, 26); local.writeUInt16LE(0, 28);
    const central = Buffer.alloc(46);
    central.writeUInt32LE(0x02014b50, 0); central.writeUInt16LE(20, 4); central.writeUInt16LE(20, 6);
    central.writeUInt32LE(crc, 16); central.writeUInt32LE(dataBuf.length, 20); central.writeUInt32LE(dataBuf.length, 24);
    central.writeUInt16LE(nameBuf.length, 28); central.writeUInt32LE(0, 42);
    const localPart = Buffer.concat([local, nameBuf, dataBuf]);
    const centralPart = Buffer.concat([central, nameBuf]);
    const eocd = Buffer.alloc(22);
    eocd.writeUInt32LE(0x06054b50, 0); eocd.writeUInt16LE(1, 8); eocd.writeUInt16LE(1, 10);
    eocd.writeUInt32LE(centralPart.length, 12); eocd.writeUInt32LE(localPart.length, 16);
    return Buffer.concat([localPart, centralPart, eocd]);
  }
  const tmp = fs.mkdtempSync(path.join(os.tmpdir(), 'as-store-res-'));
  try {
    for (const bad of ['NUL', 'nul.png', 'COM1.png', 'lpt9.jpg', 'aux', 'dir/CON.webp', 'trailing.', 'trailing ']) {
      assert.throws(() => extractZipSafely(zipOne(bad), path.join(tmp, 'x-' + crypto.randomBytes(3).toString('hex'))),
        (err) => err && err.code === 'ZIP_SLIP_BLOCKED', bad);
    }
  } finally {
    fs.rmSync(tmp, { recursive: true, force: true });
  }
});

test('?fresh=1 强制回源限流：60 秒内同一个数据目录只回源一次', async () => {
  const tmp = fs.mkdtempSync(path.join(os.tmpdir(), 'as-store-fresh-'));
  try {
    let fetches = 0;
    const registry = { schema: 'agentsoul.theme-registry/v1', themes: [] };
    const deps = {
      dataDir: tmp,
      fetchFn: async () => {
        fetches += 1;
        return fetchResponse(registry);
      },
    };
    await call({ method: 'GET', url: '/api/themes/store?fresh=1' }, deps);
    await call({ method: 'GET', url: '/api/themes/store?fresh=1' }, deps);
    await call({ method: 'GET', url: '/api/themes/store?fresh=1' }, deps);
    assert.ok(fetches <= 1, '60 秒内反复 fresh=1 不该反复回源，实际 ' + fetches + ' 次');
    // 测试 / 运维可以显式放开
    await call({ method: 'GET', url: '/api/themes/store?fresh=1' }, { ...deps, forceFreshMinIntervalMs: 0 });
    assert.ok(fetches >= 1);
  } finally {
    fs.rmSync(tmp, { recursive: true, force: true });
  }
});
