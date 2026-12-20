// Shared release-payload policy: the ONE definition of what ships in app/<version>/.
//
// ★ 白名单策略（2026-12-02）：
//   ① src / sql / seed / bin：运行时本体，整树打包（保留完整 Aurabot Native 与随包 Rust 内核，排除开发残留与 _*.md / _*.png）。
//   ② tools/：只带两类 ——
//      · USER_CLI_TOOLS：文档 / 报错提示里点名让使用者自己跑的命令行工具；
//      · 从 ① 和 USER_CLI_TOOLS 出发的依赖闭包里落在 tools/ 的文件
//        （静态 import、动态 import('...')、new URL('...', import.meta.url)、
//         以及 path.join(ROOT, 'tools', 'x.mjs') 按名字拉起子进程的脚本）。
//   ③ *-selftest.mjs / *.test.mjs / tools/fixtures/ 永不进包。
//
// ★ release.mjs（复制）与 verify-payload.mjs（校验）共用 listPayloadFiles()。
import fs from 'node:fs';
import path from 'node:path';
import { execFileSync } from 'node:child_process';

/**
 * 不进 git、但必须随包走的构建产物（随包 Rust 内核 bin/agent-soul-kernel.exe）。
 * 其余文件必须是 git 跟踪的 —— 开发目录里没提交的本地杂项（草稿、实验脚本、导出的日志）不进包。
 */
export const BUILD_ARTIFACTS = Object.freeze(['bin/agent-soul-kernel.exe']);

/** git 可执行文件：PATH 里的 git，或常见安装位置（与 .githooks/privacy-guard.mjs 同一套找法）。 */
function resolveGitBin() {
  const cands = [
    process.env.GIT_BIN,
    'git',
    path.join(process.env.ProgramFiles || 'C:\\Program Files', 'Git', 'cmd', 'git.exe'),
    path.join(process.env.LOCALAPPDATA || '', 'Programs', 'Git', 'cmd', 'git.exe'),
  ].filter(Boolean);
  for (const c of cands) {
    if (c === 'git') { try { execFileSync('git', ['--version'], { stdio: 'ignore', windowsHide: true }); return 'git'; } catch {} }
    else if (fs.existsSync(c)) return c;
  }
  return 'git';
}

/**
 * git 跟踪的文件集合（fail-closed：拿不到清单就抛错，不静默退回整树遍历）。
 */
export function gitTrackedSet(devRoot) {
  let out;
  try {
    out = execFileSync(resolveGitBin(), ['ls-files', '-z'], { cwd: devRoot, encoding: 'utf8', stdio: ['ignore', 'pipe', 'pipe'], maxBuffer: 64 * 1024 * 1024, windowsHide: true });
  } catch (e) {
    const why = String((e && (e.stderr || e.message)) || e).split(/\r?\n/).filter(Boolean)[0] || 'unknown';
    throw Object.assign(new Error('拿不到 git 跟踪清单（' + why.slice(0, 160) + '）—— 载荷只收 git 跟踪的文件，拿不到清单就不打包'), { code: 'GIT_UNAVAILABLE' });
  }
  const set = new Set(out.split('\0').filter(Boolean));
  if (!set.size) throw Object.assign(new Error('git 跟踪清单是空的：' + devRoot + ' 不是本仓库的根？'), { code: 'GIT_EMPTY' });
  return set;
}

/** 成员判断：Windows 上不区分大小写（防仅改大小写重命名时被漏掉）。 */
export function trackedMatcher(set, platform = process.platform) {
  if (platform !== 'win32') return (rel) => set.has(rel);
  const lower = new Set([...set].map((x) => x.toLowerCase()));
  return (rel) => set.has(rel) || lower.has(String(rel).toLowerCase());
}

export function isDevelopmentResidualName(name) {
  return (
    /\.bak.*$/i.test(name) ||
    /^_?tmp[-_.].*$/i.test(name) ||
    /^_(bloomtest|t3d)\.html$/i.test(name) ||
    /\.log$/i.test(name) ||
    /^config\.json$/i.test(name) ||
    /^token\.txt$/i.test(name)
  );
}

/** 工作笔记与开发截图（下划线开头的 .md / .png / .jpg）不是载荷。 */
export function isPayloadNote(rel) {
  return /(^|[\\/])_[^\\/]*\.(md|png|jpe?g)$/i.test(rel);
}

/** 测试与夹具永不进包。 */
export function isTestArtifact(rel) {
  const norm = String(rel).replace(/\\/g, '/');
  return /-selftest\.mjs$/i.test(norm) || /\.test\.mjs$/i.test(norm) || /(^|\/)tools\/fixtures\//i.test(norm);
}

/** 运行时本体：整树打包的目录（完整单包，含 contracts/ 共享契约、src/aurabot/、bin/agent-soul-kernel.exe、顶层官方 themes/ 社区主题库与 gsv.cpp/ 本地语音工具链；wallpapers/p3r-4k 由 make-dist.mjs 仅放唯一一份于安装根目录供桌面端直读，避免 app/<ver>/ 重复 15+ MB）。 */
export const PAYLOAD_TREES = Object.freeze(['src', 'contracts', 'sql', 'seed', 'bin', 'themes', 'gsv.cpp']);

/** Curated P3R source artwork. These files ship even before their first git commit. */
export const P3R_WALLPAPER_FILES = Object.freeze(
  ['style1', 'style2'].flatMap((style) =>
    ['claude', 'deepseek', 'gemini', 'glm', 'gpt', 'grok', 'kimi', 'minimax', 'qwen']
      .map((cast) => `wallpapers/p3r-4k/${style}/${cast}_${style === 'style1' ? 's1' : 's2'}.jpg`),
  ),
);

/** Optional flagship curated wallpapers (shipped automatically whenever present on disk). */
export const OPTIONAL_CURATED_WALLPAPER_FILES = Object.freeze([
  'wallpapers/p3r-4k/style2/endfield_p3r.jpg',
]);

/** Optional v22 root artwork copied into STAGE/assets/v22/ whenever present on disk (even before first git commit). */
export const OPTIONAL_V22_ASSET_FILES = Object.freeze([
  'endfield-p3r.jpg',
]);

/**
 * 使用者要自己跑的命令行工具（文档 / howToFix / 迁移说明点名的）。
 */
export const USER_CLI_TOOLS = Object.freeze([
  'echo-review-replay.mjs',
  'db-sync.mjs',
  'soul-sync.mjs',
  'echo-index-import.mjs',
  'echo-embed.mjs',
  'echo-window-vectorize.mjs',
  'echo-vectorize-production.mjs',
  'echo-live-sync.mjs',
  'echo-v4-sync.mjs',
  'agy-sync.mjs',
  'build-echo-graph.mjs',
  'mo-ledger-import.mjs',
  'mo-import.mjs',
  'migrate-all.mjs',
]);

const CODE_EXT = /\.(mjs|cjs|js)$/i;
const SPEC_PATTERNS = [
  /\b(?:import|export)\s+(?:[^'"`;]*?\s+from\s+)?['"]([^'"\n]+)['"]/g,
  /\bimport\s*\(\s*['"]([^'"\n]+)['"]\s*\)/g,
  /new\s+URL\(\s*['"]([^'"\n]+)['"]\s*,\s*import\.meta\.url\s*\)/g,
];
const TOOLS_BY_NAME = /['"]tools['"]\s*,\s*['"]([A-Za-z0-9_.-]+\.(?:mjs|cjs|js))['"]/g;

function toPosix(p) { return String(p).replace(/\\/g, '/'); }

function walkTree(devRoot, top, out) {
  const abs = path.join(devRoot, top);
  if (!fs.existsSync(abs)) return out;
  for (const e of fs.readdirSync(abs, { withFileTypes: true })) {
    const rel = top + '/' + e.name;
    if (isDevelopmentResidualName(e.name)) continue;
    if (e.isDirectory()) { if (e.name !== 'node_modules') walkTree(devRoot, rel, out); continue; }
    if (isPayloadNote(rel) || isTestArtifact(rel)) continue;
    out.push(rel);
  }
  return out;
}

/** 只看 import / export-from / import() / new URL(…, import.meta.url) 这类模块引用。 */
export function importedFiles(devRoot, rel) {
  const abs = path.join(devRoot, rel);
  let text = '';
  try { text = fs.readFileSync(abs, 'utf8'); } catch { return []; }
  const found = new Set();
  const dir = path.dirname(abs);
  for (const re of SPEC_PATTERNS) {
    re.lastIndex = 0;
    let m;
    while ((m = re.exec(text)) !== null) {
      const spec = m[1];
      if (!spec.startsWith('.')) continue;
      const target = path.resolve(dir, spec.split('?')[0]);
      const r = toPosix(path.relative(devRoot, target));
      if (r.startsWith('..') || path.isAbsolute(r)) continue;
      if (fs.existsSync(target) && fs.statSync(target).isFile()) found.add(r);
    }
  }
  return [...found];
}

/** 从一个源文件里取出它引用的本仓库文件（相对路径解析后且确实存在的）。 */
export function referencedFiles(devRoot, rel) {
  const abs = path.join(devRoot, rel);
  let text = '';
  try { text = fs.readFileSync(abs, 'utf8'); } catch { return []; }
  const found = new Set(importedFiles(devRoot, rel));
  TOOLS_BY_NAME.lastIndex = 0;
  let t;
  while ((t = TOOLS_BY_NAME.exec(text)) !== null) {
    const r = 'tools/' + t[1];
    if (fs.existsSync(path.join(devRoot, r))) found.add(r);
  }
  return [...found];
}

/**
 * 载荷清单（相对 devRoot 的 posix 路径，已排序）。release.mjs 复制它、verify-payload.mjs 校验它。
 * 不含 package.json / VERSION.txt —— 那两个由 release.mjs 单独写。
 */
export function listPayloadFiles(devRoot, { trackedOnly = true } = {}) {
  const isTracked = trackedOnly ? trackedMatcher(gitTrackedSet(devRoot)) : null;
  const allowed = (rel) =>
    !isTracked
    || isTracked(rel)
    || BUILD_ARTIFACTS.includes(rel)
    || P3R_WALLPAPER_FILES.includes(rel)
    || OPTIONAL_CURATED_WALLPAPER_FILES.includes(rel);
  const files = new Set();
  for (const top of PAYLOAD_TREES) for (const rel of walkTree(devRoot, top, [])) if (allowed(rel)) files.add(rel);
  const queue = [...files].filter((r) => CODE_EXT.test(r));
  for (const name of USER_CLI_TOOLS) {
    const rel = 'tools/' + name;
    if (fs.existsSync(path.join(devRoot, rel)) && allowed(rel)) { files.add(rel); queue.push(rel); }
  }
  const seen = new Set(queue);
  while (queue.length) {
    const cur = queue.shift();
    for (const dep of referencedFiles(devRoot, cur)) {
      const base = path.basename(dep);
      if (isDevelopmentResidualName(base) || isPayloadNote(dep) || isTestArtifact(dep)) continue;
      const top = dep.split('/')[0];
      if (top !== 'tools' && !PAYLOAD_TREES.includes(top)) continue;
      if (!allowed(dep)) continue;
      files.add(dep);
      if (CODE_EXT.test(dep) && !seen.has(dep)) { seen.add(dep); queue.push(dep); }
    }
  }
  return [...files].sort();
}

const SKIPPED_TRANSFORMERS_DIST_FILES = new Set([
  'transformers.js',
  'transformers.min.js',
  'transformers.web.js',
  'transformers.web.min.js',
  'transformers.node.min.mjs',
  'transformers.node.min.cjs',
]);

/**
 * 分发包 models/ 拷贝过滤规则（P0-2）：
 * 过滤掉纯死肉（@img/sharp*、@img/colour、sharp 原生包、@huggingface/transformers 非 Node/minified/WASM 冗余包、types/src、*.d.ts、*.map），
 * 严格保留 Node ESM/CJS 实际入口（transformers.node.mjs + transformers.node.cjs）以及 onnxruntime-node 的全部 DLL/.node 原生库。
 */
export function shouldSkipModelAsset(relPath, isDirectory = false) {
  const norm = toPosix(relPath).replace(/^\/+/, '');
  if (!norm) return false;

  // 0. ECHO-Qwen3-Elastic 按需下载的本地档位权重缓存目录与大权重文件不打入安装包
  //    （仅保留顶层公开清单 elastic_manifest.json / config / tokenizer / README）
  if (
    /^echo-qwen3-elastic\/tier-[^/]+(?:\/|$)/i.test(norm)
    || (!isDirectory && /^echo-qwen3-elastic\//i.test(norm) && (/\.(?:onnx|onnx_data|safetensors)$/i.test(norm) || /(?:^|\/)\.embedder-fingerprint-cache\.json$/i.test(norm)))
  ) {
    return true;
  }

  const nmMarker = 'node_modules/';
  const nmIdx = norm.indexOf(nmMarker);
  if (nmIdx < 0) return false;

  const sub = norm.slice(nmIdx + nmMarker.length);
  if (!sub) return false;

  // 1. 纯图像处理死肉依赖（@img/sharp*、@img/colour、sharp 本体，由文本专用 stub 替代）与 .bin
  if (
    sub === '@img' || sub.startsWith('@img/')
    || sub === 'sharp' || sub.startsWith('sharp/')
    || sub === '.bin' || sub.startsWith('.bin/')
  ) {
    return true;
  }

  // 2. @huggingface/transformers 的类型目录、源码目录与非 Node / minified / WASM 冗余打包体
  if (
    sub === '@huggingface/transformers/types' || sub.startsWith('@huggingface/transformers/types/')
    || sub === '@huggingface/transformers/src' || sub.startsWith('@huggingface/transformers/src/')
  ) {
    return true;
  }
  const tfDistPrefix = '@huggingface/transformers/dist/';
  if (sub.startsWith(tfDistPrefix)) {
    const fileName = sub.slice(tfDistPrefix.length);
    if (SKIPPED_TRANSFORMERS_DIST_FILES.has(fileName)) return true;
    if (/^ort-wasm/i.test(fileName)) return true;
  }

  // 3. 类型声明与 SourceMap
  if (!isDirectory && (/\.d\.(?:ts|cts|mts)$/i.test(sub) || /\.map$/i.test(sub))) {
    return true;
  }

  return false;
}

/**
 * 写入极简零依赖文本专用 sharp 兼容 stub（< 600 B）：
 * `@huggingface/transformers` 的 transformers.node.{mjs,cjs} 在模块顶层存在静态 `import/require("sharp")`
 * 且在加载期校验其为 truthy；文本向量/精排运行时永不调用图像解码，但需要 stub 保证模块顺利加载。
 */
export function writeTextOnlySharpStub(sharpDir) {
  fs.mkdirSync(sharpDir, { recursive: true });
  const pkgJson = JSON.stringify({
    name: 'sharp',
    version: '0.0.0-text-only-stub',
    main: './index.cjs',
    exports: {
      '.': {
        import: './index.mjs',
        require: './index.cjs',
        default: './index.cjs',
      },
    },
  }, null, 2) + '\n';
  const cjsCode = [
    "'use strict';",
    'function sharpStub() {',
    "  throw new Error('sharp image processing is omitted in text-only AgentSoul bundle');",
    '}',
    'sharpStub.default = sharpStub;',
    'module.exports = sharpStub;',
    '',
  ].join('\n');
  const mjsCode = [
    'export default function sharpStub() {',
    "  throw new Error('sharp image processing is omitted in text-only AgentSoul bundle');",
    '}',
    '',
  ].join('\n');
  fs.writeFileSync(path.join(sharpDir, 'package.json'), pkgJson, 'utf8');
  fs.writeFileSync(path.join(sharpDir, 'index.cjs'), cjsCode, 'utf8');
  fs.writeFileSync(path.join(sharpDir, 'index.mjs'), mjsCode, 'utf8');
}

function measureTreeBytes(dir) {
  let bytes = 0;
  let files = 0;
  for (const e of fs.readdirSync(dir, { withFileTypes: true })) {
    const abs = path.join(dir, e.name);
    if (e.isDirectory()) {
      const sub = measureTreeBytes(abs);
      bytes += sub.bytes;
      files += sub.files;
    } else if (e.isFile()) {
      bytes += fs.statSync(abs).size;
      files += 1;
    }
  }
  return { bytes, files };
}

/** 过滤拷贝 models/ 目录，自动跳过死肉依赖并按需注入极简 sharp stub。 */
export function copyModelTreeFiltered(fromDir, toDir) {
  let copied = 0;
  let skipped = 0;
  let savedBytes = 0;
  const transformersNodeModulesDirs = new Set();

  function visit(src, dst, rel = '') {
    fs.mkdirSync(dst, { recursive: true });
    for (const e of fs.readdirSync(src, { withFileTypes: true })) {
      const r = rel ? rel + '/' + e.name : e.name;
      const a = path.join(src, e.name);
      const b = path.join(dst, e.name);
      if (shouldSkipModelAsset(r, e.isDirectory())) {
        if (e.isDirectory()) {
          const stat = measureTreeBytes(a);
          skipped += stat.files;
          savedBytes += stat.bytes;
        } else if (e.isFile()) {
          skipped += 1;
          savedBytes += fs.statSync(a).size;
        }
        continue;
      }
      if (e.isDirectory()) {
        if (r.endsWith('node_modules/@huggingface/transformers')) {
          transformersNodeModulesDirs.add(path.dirname(path.dirname(b)));
        }
        visit(a, b, r);
      } else if (e.isFile()) {
        fs.copyFileSync(a, b);
        copied += 1;
      }
    }
  }

  visit(fromDir, toDir, '');
  for (const nmDir of transformersNodeModulesDirs) {
    writeTextOnlySharpStub(path.join(nmDir, 'sharp'));
    copied += 3;
  }
  return { copied, skipped, savedBytes };
}
