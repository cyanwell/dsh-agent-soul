// Shared release-payload policy: the ONE definition of what ships in app/<version>/.
//
// ★ 为什么从「黑名单」改成「白名单」（2026-12-02 审阅）：
//   旧做法是把 src/tools/sql/seed/bin 整个拷进载荷，再用 isDevelopmentResidualName 挡掉已知的残留。
//   黑名单只能挡「想到过的」东西 —— 1.2.5 的发布包里因此带了 159 个 *-selftest.mjs、40 个 fixtures、
//   作者本机用的启动/发布/验收脚本（start-soul.cmd / release.mjs / publish-release.ps1 / verify-*.mjs），
//   以及 18 个 _tmp-*.mjs，其中写着作者的 QQ 号、群号、本机目录与私有仓库提交号。
//   白名单反过来：**没被点名的就不进包**，新加的测试/探针/截图默认留在仓库里。
//
// ★ 规则：
//   ① src / sql / seed / bin：运行时本体，整树打包（仍排除开发残留与 _*.md 笔记、_*.png 截图）。
//   ② tools/：只带两类 ——
//      · USER_CLI_TOOLS：文档 / 报错提示里点名让使用者自己跑的命令行工具；
//      · 从 ① 和 USER_CLI_TOOLS 出发的**依赖闭包**里落在 tools/ 的文件
//        （静态 import、动态 import('...')、new URL('...', import.meta.url)、
//         以及 path.join(ROOT, 'tools', 'x.mjs') 这种按名字拉起子进程的写法）。
//   ③ *-selftest.mjs / *.test.mjs / tools/fixtures/ 永不进包 —— 即使有地方按名字引用了它们
//      （例如砚台面板显示「自检命令」）：引用方必须自己处理「发布包里没有」这一情况。
//
// ★ release.mjs（复制）与 verify-payload.mjs（校验）都只调用 listPayloadFiles() ——
//   复制器和校验器共用同一个判断，否则两边永远对不上（1.2.2 的「缺失 58」就是这么来的）。
import fs from 'node:fs';
import path from 'node:path';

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

/** 运行时本体：整树打包的目录。 */
export const PAYLOAD_TREES = Object.freeze(['src', 'sql', 'seed', 'bin']);

/**
 * Aurabot（QQ 机器人）是可选扩展：core 只在它存在且启用时动态加载 src/aurabot/adapter/mount.mjs。
 * make-dist 据此额外产出「核心包（不含它）」与「Aurabot 扩展包（只含它）」。
 */
export const AURABOT_PREFIX = 'src/aurabot/';
export function isAurabotFile(rel) { return String(rel).replace(/\\/g, '/').startsWith(AURABOT_PREFIX); }

/**
 * 使用者要自己跑的命令行工具（README / 报错里的 howToFix / 迁移说明点名的）。
 * ★ 加一个工具进包 = 在这里加一行；没加就不会出现在用户机器上。
 */
export const USER_CLI_TOOLS = Object.freeze([
  'db-sync.mjs',                 // 建 / 增量同步 v4 会话索引（/api/search 依赖它建的 meta.sqlite）
  'rebuild-index.mjs',
  'soul-sync.mjs',               // 显式同步 DSH 会话
  'stop-agentsoul.mjs',
  'echo-index-import.mjs',       // ECHO 派生索引导入（store.mjs 的 howToFix 点名）
  'echo-embed.mjs',
  'echo-vectorize.mjs',
  'echo-vector-build.mjs',
  'echo-window-vectorize.mjs',   // 窗口向量（mcp-tools 的 why 点名）
  'echo-vectorize-production.mjs',
  'echo-integrity-refresh.mjs',
  'echo-live-sync.mjs',
  'echo-v4-sync.mjs',
  'agy-sync.mjs',
  'build-echo-graph.mjs',
  'build-ledger-db.mjs',
  'mo-ledger-import.mjs',        // v3 账本迁移
  'mo-import.mjs',
  'migrate-all.mjs',             // v3 → v4 迁移
]);

const CODE_EXT = /\.(mjs|cjs|js)$/i;
const SPEC_PATTERNS = [
  /\b(?:import|export)\s+(?:[^'"`;]*?\s+from\s+)?['"]([^'"\n]+)['"]/g,
  /\bimport\s*\(\s*['"]([^'"\n]+)['"]\s*\)/g,
  /new\s+URL\(\s*['"]([^'"\n]+)['"]\s*,\s*import\.meta\.url\s*\)/g,
];
// path.join(ROOT, 'tools', 'echo-live-sync.mjs') —— 按名字拉起子进程的脚本，静态 import 看不到。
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

/** 从一个源文件里取出它引用的本仓库文件（相对路径解析后、且确实存在的）。 */
export function referencedFiles(devRoot, rel) {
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
      if (!spec.startsWith('.')) continue;          // node: / 包名 / 绝对 URL 不归我们管
      const target = path.resolve(dir, spec.split('?')[0]);
      const r = toPosix(path.relative(devRoot, target));
      if (r.startsWith('..') || path.isAbsolute(r)) continue;
      if (fs.existsSync(target) && fs.statSync(target).isFile()) found.add(r);
    }
  }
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
export function listPayloadFiles(devRoot) {
  const files = new Set();
  for (const top of PAYLOAD_TREES) for (const rel of walkTree(devRoot, top, [])) files.add(rel);
  const queue = [...files].filter((r) => CODE_EXT.test(r));
  for (const name of USER_CLI_TOOLS) {
    const rel = 'tools/' + name;
    if (fs.existsSync(path.join(devRoot, rel))) { files.add(rel); queue.push(rel); }
  }
  const seen = new Set(queue);
  while (queue.length) {
    const cur = queue.shift();
    for (const dep of referencedFiles(devRoot, cur)) {
      const base = path.basename(dep);
      if (isDevelopmentResidualName(base) || isPayloadNote(dep) || isTestArtifact(dep)) continue;
      const top = dep.split('/')[0];
      if (top !== 'tools' && !PAYLOAD_TREES.includes(top)) continue;   // 闭包只往载荷目录里收
      files.add(dep);
      if (CODE_EXT.test(dep) && !seen.has(dep)) { seen.add(dep); queue.push(dep); }
    }
  }
  return [...files].sort();
}
