// 网页形象资产：用户导入的 SVG 不能在同源页面里执行脚本。
import test from 'node:test'
import assert from 'node:assert/strict'
import fs from 'node:fs'
import os from 'node:os'
import path from 'node:path'
import { Readable } from 'node:stream'
import { handleAvatarsApi } from '../src/web/avatars.mjs'

const SVG = '<svg xmlns="http://www.w3.org/2000/svg"><script>/*TEST-ONLY*/</script><rect width="1" height="1"/></svg>'
const PNG_1X1 = 'iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNk+M9QDwADhgGAWjR9awAAAABJRU5ErkJggg=='

function req (method, url, body) {
  const r = Readable.from(body ? [Buffer.from(JSON.stringify(body))] : [])
  r.method = method
  r.url = url
  r.headers = { 'content-type': 'application/json' }
  return r
}
function res () {
  return {
    status: 0, headers: {}, body: null,
    writeHead (s, h) { this.status = s; Object.assign(this.headers, h || {}) },
    setHeader (k, v) { this.headers[k] = v },
    end (b) { this.body = b },
  }
}

async function importAndFetch (dataDir, id, dataUrl, file) {
  const r1 = res()
  await handleAvatarsApi(req('POST', '/api/avatars/import', { name: id, id, dataUrl }), r1, '/api/avatars/import', { dataDir })
  assert.equal(r1.status, 200, '导入应成功：' + String(r1.body))
  const url = '/api/avatars/asset/' + id + '/' + file
  const r2 = res()
  await handleAvatarsApi(req('GET', url), r2, url, { dataDir })
  return r2
}

test('导入的 SVG：禁嗅探、CSP sandbox、以附件返回', async () => {
  const dataDir = fs.mkdtempSync(path.join(os.tmpdir(), 'avatars-headers-'))
  try {
    const r = await importAndFetch(dataDir, 'test-svg', 'data:image/svg+xml;base64,' + Buffer.from(SVG).toString('base64'), 'base.svg')
    assert.equal(r.status, 200)
    assert.equal(r.headers['X-Content-Type-Options'], 'nosniff')
    assert.match(r.headers['Content-Security-Policy'], /\bsandbox\b/)
    assert.match(r.headers['Content-Disposition'], /^attachment/)
  } finally {
    fs.rmSync(dataDir, { recursive: true, force: true })
  }
})

test('PNG 资产：同样禁嗅探、加 sandbox，但不强制下载', async () => {
  const dataDir = fs.mkdtempSync(path.join(os.tmpdir(), 'avatars-headers-'))
  try {
    const r = await importAndFetch(dataDir, 'test-png', 'data:image/png;base64,' + PNG_1X1, 'base.png')
    assert.equal(r.status, 200)
    assert.equal(r.headers['X-Content-Type-Options'], 'nosniff')
    assert.match(r.headers['Content-Security-Policy'], /\bsandbox\b/)
    assert.equal(r.headers['Content-Disposition'], undefined)
  } finally {
    fs.rmSync(dataDir, { recursive: true, force: true })
  }
})
