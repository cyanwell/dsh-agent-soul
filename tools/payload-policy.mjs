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
import { execFileSync } from 'node:child_process';

/**
 * 不进 git、但必须随包走的构建产物（cargo build 之后拷进 bin/ 的 Rust 内核）。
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
 * git 跟踪的文件集合。
 * ★ 第二轮复核修：拿不到（不是 git 仓库 / 找不到 git / 仓库因 dubious ownership 读不了）时**抛错**。
 *   以前返回 null、静默退回「整树遍历」—— 没提交的草稿、实验脚本照样进包，而三个调用方（release / verify / make-dist）
 *   都不会报。
 * ★ Windows（core.ignorecase=true）上只改了大小写的重命名，git status 是干净的，但索引里还是旧的大小写：
 *   成员判断按不区分大小写比（见 isTracked），不然这个文件会被静默剔出载荷。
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

/** 成员判断：Windows 上不区分大小写（见 gitTrackedSet 的注释）。 */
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
// ★ 2026-12-02 复核：rebuild-index / stop-agentsoul / echo-vectorize / echo-vector-build / build-ledger-db
//   不在这里 —— 它们的默认路径是作者本机路径（1.2.6 清理后成了 <RepoRoot> 之类占位符）、不收参数或没有文档，
//   用户机器上跑不起来；运行时也没有任何代码引用它们。
export const USER_CLI_TOOLS = Object.freeze([
  'db-sync.mjs',                 // 建 / 增量同步 v4 会话索引（core 也会自动跑它，见 src/organs/index-autosync.mjs）
  'soul-sync.mjs',               // 显式同步 DSH 会话
  'echo-index-import.mjs',       // ECHO 派生索引导入（store.mjs 的 howToFix 点名）
  'echo-embed.mjs',
  'echo-window-vectorize.mjs',   // 窗口向量（mcp-tools 的 why 点名；core 也按名字拉起）
  'echo-vectorize-production.mjs',
  // ★ 第二轮复核：echo-integrity-refresh.mjs 移出 —— 它把根目录固定为 app/<版本>，库与输出都写到 app/<版本>/data，
  //   在安装版里找不到真正的库（实测 exit 2）；README 与界面也没有让使用者跑它。与上面移出的 5 个同一标准。
  'echo-live-sync.mjs',
  // echo-live.mjs 用 path.join(path.dirname(scriptPath), 'echo-v4-sync.mjs') 拼路径拉起它 ——
  // 这种写法闭包扫描看不到，所以必须留在这张表里（test/payload-policy.test.mjs 的必含清单也核对它）。
  'echo-v4-sync.mjs',
  'agy-sync.mjs',
  'build-echo-graph.mjs',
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

/** 只看 import / export-from / import() / new URL(…, import.meta.url) 这类**模块引用**（不含按名字拉起的子进程脚本）。 */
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
      if (!spec.startsWith('.')) continue;          // node: / 包名 / 绝对 URL 不归我们管
      const target = path.resolve(dir, spec.split('?')[0]);
      const r = toPosix(path.relative(devRoot, target));
      if (r.startsWith('..') || path.isAbsolute(r)) continue;
      if (fs.existsSync(target) && fs.statSync(target).isFile()) found.add(r);
    }
  }
  return [...found];
}

/** 从一个源文件里取出它引用的本仓库文件（相对路径解析后、且确实存在的）。 */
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
  const allowed = (rel) => !isTracked || isTracked(rel) || BUILD_ARTIFACTS.includes(rel);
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
      if (top !== 'tools' && !PAYLOAD_TREES.includes(top)) continue;   // 闭包只往载荷目录里收
      if (!allowed(dep)) continue;                                      // 没进 git 的不收（构建产物除外）
      files.add(dep);
      if (CODE_EXT.test(dep) && !seen.has(dep)) { seen.add(dep); queue.push(dep); }
    }
  }
  return [...files].sort();
}
