// 从仓库的 src/llm/providers.mjs 生成手机端内嵌的预设表（DESIGN.md §2.11：预设表用工具生成后嵌进程序，配防漂移测试）。
//
// 用法（在仓库根或任意目录）：node mobile/tools/gen-presets.mjs
//
// - 输出 mobile/crates/soul-llm/assets/presets.json，UTF-8、无 BOM、LF。
//   （目录不叫 data/：仓库根的 .gitignore 会忽略所有叫 data 的目录。）
// - sourceSha256 是源文件按 LF 换行算出来的 sha256（Windows 签出可能是 CRLF，先统一）。
//   soul-llm 的防漂移测试会重算这个值：仓库的 providers.mjs 一改，测试就失败，提醒重新生成。
// - 别名表 PRESET_ALIAS 没有导出：从源码里摘出来，再用 resolveProviderPreset 逐条核对。

import fs from 'node:fs';
import path from 'node:path';
import crypto from 'node:crypto';
import { fileURLToPath, pathToFileURL } from 'node:url';

const here = path.dirname(fileURLToPath(import.meta.url));
const repo = path.resolve(here, '..', '..');
const srcFile = path.join(repo, 'src', 'llm', 'providers.mjs');
const outFile = path.join(repo, 'mobile', 'crates', 'soul-llm', 'assets', 'presets.json');

const mod = await import(pathToFileURL(srcFile).href);
const normalized = fs.readFileSync(srcFile, 'utf8').replace(/\r\n/g, '\n');
const sha = crypto.createHash('sha256').update(normalized, 'utf8').digest('hex');

const block = /const PRESET_ALIAS = new Map\(\[([\s\S]*?)\]\);/.exec(normalized);
if (!block) throw new Error('源码里找不到 PRESET_ALIAS');
const aliases = {};
for (const m of block[1].matchAll(/\[\s*'([^']+)'\s*,\s*'([^']+)'\s*\]/g)) {
  const [, alias, target] = m;
  const hit = mod.resolveProviderPreset(alias);
  if (!hit || hit.id !== target) throw new Error(`别名 ${alias} → ${target} 核对不上`);
  aliases[alias] = target;
}

const out = {
  source: 'src/llm/providers.mjs',
  sourceSha256: sha,
  generator: 'mobile/tools/gen-presets.mjs',
  protocols: [...mod.PROTOCOLS],
  reasoningEffortLevels: [...mod.REASONING_EFFORT_LEVELS],
  defaultBase: { ...mod.DEFAULT_BASE },
  aliases,
  presets: mod.PROVIDER_PRESETS.map((p) => ({
    id: p.id,
    name: p.name,
    protocol: p.protocol,
    baseUrl: p.baseUrl,
    models: p.models.map((m) => ({ ...m })),
  })),
};

fs.mkdirSync(path.dirname(outFile), { recursive: true });
fs.writeFileSync(outFile, JSON.stringify(out, null, 2) + '\n', 'utf8');
console.log(`已生成 ${out.presets.length} 个预设、${Object.keys(aliases).length} 个别名 → ${path.relative(repo, outFile)}（源文件 sha256=${sha.slice(0, 12)}…）`);
