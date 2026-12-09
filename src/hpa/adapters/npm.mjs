/**
 * npm 包适配器（HPA §6.2 —— 第三方插件的主要来源）
 *
 * 认领的是"一个装了 HPA 插件的 npm 包目录"：
 *   { dir } 或 { packageJson } 或 { kind: 'npm' }
 *
 * 包的声明优先级：
 *   package.json 的 hpa 字段  →  agentsoul 字段  →  plugin 字段  →  裸 package.json 兜底
 *
 * ★ 第三方默认 `worker` 隔离：不受控的代码不进宿主进程（§8.2）。
 * ★ 有 `meta.entry` 才会真进沙箱；宿主没注入 sandboxFactory 时按 inline 执行并警告（同 host 的口径）。
 */

import fs from 'node:fs';
import path from 'node:path';
import { pathToFileURL } from 'node:url';
import { ERROR_CODES } from '../contract.mjs';

export const NPM_ADAPTER_ID = 'adapter-npm';

/** 包名 → 合法插件 id（@scope/name → scope-name） */
function slugify(raw) {
  const s = String(raw || 'npm-plugin')
    .toLowerCase()
    .replace(/[^a-z0-9_-]+/g, '-')
    .replace(/^-+|-+$/g, '');
  return /^[a-z0-9][a-z0-9_-]{0,63}$/.test(s) ? s : 'npm-plugin';
}

function readPackageJson(dir) {
  if (!dir) return null;
  try {
    return JSON.parse(fs.readFileSync(path.join(dir, 'package.json'), 'utf8'));
  } catch {
    return null;
  }
}

/** 从包里取声明（hpa > agentsoul > plugin > 空） */
function pickManifest(pkg) {
  if (!pkg || typeof pkg !== 'object') return { manifest: {}, from: null };
  for (const key of ['hpa', 'agentsoul', 'plugin']) {
    if (pkg[key] && typeof pkg[key] === 'object') return { manifest: pkg[key], from: key };
  }
  return { manifest: {}, from: null };
}

export function createNpmAdapter() {
  /** 只判断：像不像一个 npm 插件包（不读盘，避免 matches 有副作用） */
  const matches = (source) => {
    if (!source || typeof source !== 'object') return false;
    if (typeof source.apply === 'function' || typeof source.activate === 'function') return false;
    if (source.kind === 'npm') return true;
    if (source.packageJson && typeof source.packageJson === 'object') return true;
    return typeof source.dir === 'string' || typeof source.root === 'string';
  };

  /** 只转换 */
  const toSpc = (source, env = {}) => {
    const dir = source.dir || source.root || (env && env.dir) || null;
    const pkg = source.packageJson && typeof source.packageJson === 'object'
      ? source.packageJson
      : readPackageJson(dir);

    if (!pkg && !source.entry) {
      throw new Error('npm 适配器：既没 package.json 也没 entry，无法确定这个包是什么');
    }

    const { manifest, from } = pickManifest(pkg);
    const pkgName = String(pkg && pkg.name ? pkg.name : '');
    const id = slugify(manifest.id || pkgName);

    const entryRel = String(manifest.entry || (pkg && pkg.main) || 'index.mjs');
    const entryAbs = source.entry
      ? path.resolve(String(source.entry))
      : dir
        ? path.resolve(dir, entryRel)
        : null;

    return {
      id,
      name: String(manifest.name || pkgName || id),
      version: String(manifest.version || (pkg && pkg.version) || '0.0.0'),
      description: String(manifest.description || (pkg && pkg.description) || 'npm 包插件'),
      category: String(manifest.category || 'third-party'),

      ns: 'standard',
      spc: '1.0',
      // 第三方默认隔离；包自己声明了 inline 也照它写，但 verify 会警告
      isolation: String(manifest.isolation || 'worker'),
      enabled: true,

      capabilities: Array.isArray(manifest.capabilities) ? [...manifest.capabilities] : [],
      requires: Array.isArray(manifest.requires) ? [...manifest.requires] : [],
      optional: Array.isArray(manifest.optional) ? [...manifest.optional] : [],
      config: manifest.config && typeof manifest.config === 'object' ? manifest.config : null,

      meta: {
        upstream: 'npm',
        package: pkgName || null,
        packageVersion: (pkg && pkg.version) || null,
        manifestFrom: from,       // 声明来自哪个字段（null = 没有声明，全靠推断）
        dir,
        entry: entryAbs,           // 有它宿主才会真的进沙箱
        entryRel,
        hasManifest: Boolean(from),
      },

      // inline 档位下宿主会调这个：直接 import 包入口再转交 activate
      activate: async (ctx) => {
        if (!entryAbs) throw new Error(`npm 插件 ${id} 找不到入口文件`);
        const mod = await import(pathToFileURL(entryAbs).href);
        const plugin = mod.default || mod.plugin || mod;
        if (!plugin || typeof plugin.activate !== 'function') {
          throw new Error(`npm 插件 ${id} 的入口没有导出 activate()`);
        }
        return plugin.activate(ctx);
      },
      deactivate: undefined,
    };
  };

  /** 只校验：把"推断出来的"和"看起来不安全的"都说清楚 */
  const verify = (spc) => {
    const warnings = [];
    const meta = (spc && spc.meta) || {};

    if (!meta.hasManifest) {
      warnings.push({
        code: ERROR_CODES.ADAPTER_PARTIAL,
        level: 'warn',
        message: 'package.json 里没有 hpa / agentsoul / plugin 声明字段，id、能力、隔离级别全部靠推断',
      });
    }
    if (!meta.hasManifest || !Array.isArray(spc.capabilities) || spc.capabilities.length === 0) {
      warnings.push({
        code: ERROR_CODES.CAPABILITY_UNUSED,
        level: 'info',
        message: '没有声明 capabilities：装载后若注册了工具/路由会被判"声明失真"并降级',
      });
    }
    if (spc.isolation === 'inline') {
      warnings.push({
        code: ERROR_CODES.PLUGIN_ACTIVATE_FAILED,
        level: 'warn',
        message: '第三方包声明了 inline（同进程）：它崩溃会带走宿主，只在完全可信时使用',
      });
    }
    if (meta.entry && !fs.existsSync(meta.entry)) {
      warnings.push({
        code: ERROR_CODES.ADAPTER_NO_MATCH,
        level: 'warn',
        message: `入口文件不存在：${meta.entryRel}（包目录 ${meta.dir || '未知'}）`,
      });
    }

    return { ok: true, warnings };
  };

  return {
    id: NPM_ADAPTER_ID,
    name: 'npm 包适配器',
    version: '1.0.0',
    description: '把装了 HPA 插件的 npm 包（package.json + 入口）转换成 HPA 描述符',
    category: 'adapter',
    ns: 'standard',
    spc: '1.0',
    isolation: 'inline',
    enabled: true,
    capabilities: ['adapter'],
    requires: [],
    optional: [],
    config: null,
    meta: { upstream: 'npm' },
    activate() {},
    adapter: { matches, toSpc, verify },
    matches,
    toSpc,
    verify,
  };
}
