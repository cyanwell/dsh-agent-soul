import test from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

const ROOT = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..');
const SRC_DIR = path.join(ROOT, 'src');
const TOOLS_DIR = path.join(ROOT, 'tools');

function walkJsFiles(dir) {
  const out = [];
  for (const entry of fs.readdirSync(dir, { withFileTypes: true })) {
    const full = path.join(dir, entry.name);
    if (entry.isDirectory()) out.push(...walkJsFiles(full));
    else if (/\.(?:mjs|cjs|js)$/.test(entry.name)) out.push(full);
  }
  return out;
}

const IMPORT_RE = /(?:import\s+(?:[\s\S]*?\s+from\s+)?|export\s+(?:[\s\S]*?\s+from\s+)?|import\s*\(\s*|require\s*\(\s*)['"]([^'"]+)['"]/g;

test('src/ has zero reverse imports into repo-root tools/', () => {
  const violations = [];
  for (const file of walkJsFiles(SRC_DIR)) {
    const content = fs.readFileSync(file, 'utf8');
    let match;
    while ((match = IMPORT_RE.exec(content)) !== null) {
      const spec = match[1];
      if (!spec.startsWith('.')) continue;
      const resolved = path.resolve(path.dirname(file), spec);
      if (resolved === TOOLS_DIR || resolved.startsWith(TOOLS_DIR + path.sep)) {
        violations.push(`${path.relative(ROOT, file)} -> ${spec}`);
      }
    }
  }
  assert.deepEqual(violations, [], `Found forbidden src/ -> tools/ imports:\n${violations.join('\n')}`);
});
