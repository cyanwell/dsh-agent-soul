import assert from 'node:assert/strict'
import { readFileSync } from 'node:fs'
import test from 'node:test'
import { fileURLToPath } from 'node:url'
import { dirname, resolve } from 'node:path'

const root = resolve(dirname(fileURLToPath(import.meta.url)), '..')
const pkg = JSON.parse(readFileSync(resolve(root, 'package.json'), 'utf8'))
const readme = readFileSync(resolve(root, 'README.md'), 'utf8')
const notes = readFileSync(resolve(root, `release-notes-${pkg.version}.md`), 'utf8')

test('package, README downloads and release notes use one version', () => {
  const version = pkg.version
  assert.match(version, /^\d+\.\d+\.\d+$/)
  assert.match(readme, /github\.com\/cyanwell\/dsh-agent-soul\/releases(?:\/latest)?/)
  assert.doesNotMatch(readme, /AgentSoul-Setup-1\.0\.107/)
  assert.match(readme, new RegExp(`^### ${version.replaceAll('.', '\\.')}\\s`, 'm'))
  assert.match(notes, new RegExp(`^# AgentSoul v?${version.replaceAll('.', '\\.')}(?:\\s|$)`, 'm'))
})
