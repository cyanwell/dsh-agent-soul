import assert from 'node:assert/strict'
import { existsSync, readFileSync } from 'node:fs'
import test from 'node:test'
import { fileURLToPath } from 'node:url'
import { dirname, resolve } from 'node:path'

const root = resolve(dirname(fileURLToPath(import.meta.url)), '..')
const pkg = JSON.parse(readFileSync(resolve(root, 'package.json'), 'utf8'))
const readme = readFileSync(resolve(root, 'README.md'), 'utf8')
const changelog = readFileSync(resolve(root, 'CHANGELOG.md'), 'utf8')
const notesCandidates = [
  resolve(root, `release-notes-${pkg.version}.md`),
  resolve(root, 'docs', 'releases', `release-notes-${pkg.version}.md`),
]
const notesPath = notesCandidates.find((p) => existsSync(p))

test('package, README downloads and release notes use one version', () => {
  const version = pkg.version
  assert.match(version, /^\d+\.\d+\.\d+(?:-[0-9A-Za-z.-]+)?$/)
  assert.ok(notesPath, `missing release notes for ${version} in root or docs/releases/`)
  const notes = readFileSync(notesPath, 'utf8')
  assert.match(readme, /github\.com\/cyanwell\/dsh-agent-soul\/releases(?:\/latest)?/)
  assert.doesNotMatch(readme, /AgentSoul-Setup-1\.0\.107/)
  const escaped = version.replaceAll('.', '\\.').replaceAll('-', '\\-')
  const inReadmeOrChangelog = new RegExp(`^### ${escaped}\\s`, 'm').test(readme)
    || new RegExp(`^## \\[${escaped}\\]`, 'm').test(changelog)
    || new RegExp(`v${escaped}`, 'm').test(readme)
  assert.ok(inReadmeOrChangelog, `version ${version} not documented in README.md or CHANGELOG.md`)
  assert.match(notes, new RegExp(`^# AgentSoul v?${escaped}(?:\\s|$)`, 'm'))
})
