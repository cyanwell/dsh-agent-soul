// benchmarks/v4/cn-ecosystem/ts-resolve-hook.mjs
// Minimal Node 22 ESM resolve hook allowing zero-modification direct import of
// TypeScript sources that use ESM '.js' relative specifiers under <BENCH_ROOT>/cn-plugins.

import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath, pathToFileURL } from 'node:url';

export async function resolve(specifier, context, nextResolve) {
  try {
    return await nextResolve(specifier, context);
  } catch (err) {
    if (
      specifier.endsWith('.js')
      && context.parentURL
      && context.parentURL.startsWith('file:')
      && (specifier.startsWith('./') || specifier.startsWith('../'))
    ) {
      const parentDir = path.dirname(fileURLToPath(context.parentURL));
      const tsCandidate = path.resolve(parentDir, specifier.slice(0, -3) + '.ts');
      if (fs.existsSync(tsCandidate)) {
        return nextResolve(pathToFileURL(tsCandidate).href, context);
      }
    }
    throw err;
  }
}
