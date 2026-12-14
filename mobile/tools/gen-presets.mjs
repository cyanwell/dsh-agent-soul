// 从仓库的 src/llm/providers.mjs 生成手机端内嵌的预设表（DESIGN.md §2.11：预设表用工具生成后嵌进程序，配防漂移测试）。
//
// 用法（在仓库根或任意目录）：
//   node mobile/tools/gen-presets.mjs
//   node mobile/tools/gen-presets.mjs --also <另一份 providers.mjs>   （可以给多个 --also）
//
// - 输出 mobile/crates/soul-llm/assets/presets.json，UTF-8、无 BOM、LF。
//   （目录不叫 data/：仓库根的 .gitignore 会忽略所有叫 data 的目录。）
// - sourceSha256 是源文件按 LF 换行算出来的 sha256（Windows 签出可能是 CRLF，先统一）。
//   soul-llm 的防漂移测试会重算这个值：仓库的 providers.mjs 一改，测试就失败，提醒重新生成。
// - equivalentSourceSha256：另外几份 providers.mjs（例如 dev 和 v4main 两条线各一份）抽出来的预设数据
//   和本仓库这份**逐字节相同**时，记下它们的 sha256。防漂移测试认这些值，两条线的源文件只有函数代码不同时不会误报；
//   数据一有不同，这里直接报错，不会记。本仓库这份数据没变时，上次记下的等价值保留。
// - 别名表 PRESET_ALIAS 没有导出：从源码里摘出来，再用 resolveProviderPreset 逐条核对。

import fs from 'node:fs';
import path from 'node:path';
import crypto from 'node:crypto';
import { fileURLToPath, pathToFileURL } from 'node:url';

const here = path.dirname(fileURLToPath(import.meta.url));
const repo = path.resolve(here, '..', '..');
const srcFile = path.join(repo, 'src', 'llm', 'providers.mjs');
const outFile = path.join(repo, 'mobile', 'crates', 'soul-llm', 'assets', 'presets.json');

/** 从一份 providers.mjs 抽出预设数据和源文件 sha256。 */
async function extract(file) {
  const mod = await import(pathToFileURL(file).href);
  const normalized = fs.readFileSync(file, 'utf8').replace(/\r\n/g, '\n');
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
  const data = {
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
  return { sha, data };
}

const main = await extract(srcFile);
const dataJson = JSON.stringify(main.data);

// 上次记下的等价值：本仓库这份数据没变才保留
const equivalents = new Set();
if (fs.existsSync(outFile)) {
  try {
    const prev = JSON.parse(fs.readFileSync(outFile, 'utf8'));
    const { source, sourceSha256, equivalentSourceSha256, generator, ...prevData } = prev;
    if (JSON.stringify(prevData) === dataJson) {
      for (const s of equivalentSourceSha256 || []) equivalents.add(s);
      if (sourceSha256 && sourceSha256 !== main.sha) equivalents.add(sourceSha256);
    }
  } catch {
    // 旧文件坏了就不继承
  }
}

const alsoFiles = process.argv.flatMap((a, i, arr) => (a === '--also' && arr[i + 1] ? [arr[i + 1]] : []));
for (const f of alsoFiles) {
  const other = await extract(path.resolve(f));
  if (JSON.stringify(other.data) !== dataJson) {
    throw new Error(`--also 给的 providers.mjs（sha256=${other.sha.slice(0, 12)}…）抽出来的预设数据和本仓库的不同：不能记为等价，请先核对差异`);
  }
  equivalents.add(other.sha);
}
equivalents.delete(main.sha);

const out = {
  source: 'src/llm/providers.mjs',
  sourceSha256: main.sha,
  ...(equivalents.size ? { equivalentSourceSha256: [...equivalents].sort() } : {}),
  generator: 'mobile/tools/gen-presets.mjs',
  ...main.data,
};

fs.mkdirSync(path.dirname(outFile), { recursive: true });
fs.writeFileSync(outFile, JSON.stringify(out, null, 2) + '\n', 'utf8');
console.log(
  `已生成 ${out.presets.length} 个预设、${Object.keys(main.data.aliases).length} 个别名 → ${path.relative(repo, outFile)}`
    + `（源文件 sha256=${main.sha.slice(0, 12)}…，等价源 ${equivalents.size} 份）`,
);
