import assert from 'node:assert/strict'
import fs from 'node:fs'
import path from 'node:path'
import test from 'node:test'

const html = fs.readFileSync(new URL('../src/web/echo.html', import.meta.url), 'utf8')

test('echo UI renders API unconfigured state explicitly instead of undefined or zero checks', () => {
  assert.match(html, /\b(?:d|doc)\.unconfigured\s*===\s*true/)
  assert.match(html, /\b(?:d|doc)\.overall\s*===\s*['"]unconfigured['"]/)
  assert.match(html, /unconfigured\s*\?\s*['"][—未配置]/)
  assert.match(html, /(?:d|doc)\.why\s*\|\|\s*['"]未配置 ECHO_DOCTOR_PATH/)
  assert.ok(!html.includes('textContent = d.mode +'))
})
