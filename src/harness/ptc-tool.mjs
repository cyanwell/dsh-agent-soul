/**
 * AgentSoul v3.2.0 — On-Demand PTC Dual Tools (`soul_ptc_exec` & `soul_ptc_catalog`)
 *
 * Zero global hijacking:
 * - Single-step native tool calls stay direct in the main loop (zero overhead).
 * - Multi-step fan-out, parallel data aggregation, loops, and heavy filtering opt-in via:
 *   1. `soul_ptc_catalog` — fetches compact TypeScript signatures for only the needed tools on demand
 *      (never bloats every turn's System Prompt with 50+ full `.d.ts` interfaces).
 *   2. `soul_ptc_exec` — runs TS/JS in a dual-isolated Worker+VM sandbox with `Promise.all`,
 *      live `checkpoint()` streaming, graceful `abortRun()`, five circuit breakers, and 100% guard inheritance.
 */

import { readonlyEnabled } from '../security/write-manifest.mjs';
import {
  PTC_HARD_DENY_TOOLS,
  DEFAULT_COMPUTE_MS,
  DEFAULT_WALL_MS,
  DEFAULT_MAX_TOOL_CALLS,
  HARD_MAX_TOOL_CALLS,
  runPtcScript,
} from './ptc-runtime.mjs';

export const PTC_TOOL_NAMES = Object.freeze([
  'soul_ptc_exec',
  'soul_ptc_catalog',
]);

/** ~120 字极简按需 PTC 触发指引（仅在会话开启 PTC 时静态放入 Slot ②，保护 99% 前缀缓存）。 */
export const PTC_ON_DEMAND_MANUAL_NOTE =
  '===== 按需代码编排（PTC） =====\n'
  + '单步工具调用请直接调用原生工具，不要绕路。'
  + '仅当需要批量循环、多源并发检索（Promise.all）或大量中间结果过滤聚合时，'
  + '先用 soul_ptc_catalog 按关键词查目标工具签名，再用 soul_ptc_exec 一次编排跑完并可用 checkpoint() 上报阶段进度、abortRun() 提前收敛。';

function safeIdent(name) {
  return /^[A-Za-z_$][A-Za-z0-9_$]*$/.test(name) ? name : JSON.stringify(name);
}

function schemaToTsType(schema, depth = 0) {
  if (!schema || typeof schema !== 'object' || depth > 4) return 'any';
  if (Array.isArray(schema.enum) && schema.enum.length) {
    return schema.enum.slice(0, 12).map((v) => JSON.stringify(v)).join(' | ');
  }
  const t = schema.type;
  if (Array.isArray(t)) {
    return t.map((x) => schemaToTsType({ ...schema, type: x }, depth + 1)).join(' | ');
  }
  if (t === 'string') return 'string';
  if (t === 'number' || t === 'integer') return 'number';
  if (t === 'boolean') return 'boolean';
  if (t === 'null') return 'null';
  if (t === 'array') {
    const itemTs = schema.items ? schemaToTsType(schema.items, depth + 1) : 'any';
    return itemTs.includes(' ') || itemTs.includes('|') ? `Array<${itemTs}>` : `${itemTs}[]`;
  }
  if (t === 'object' || schema.properties) {
    const props = schema.properties && typeof schema.properties === 'object' ? schema.properties : null;
    if (!props || !Object.keys(props).length) return 'Record<string, any>';
    const reqSet = new Set(Array.isArray(schema.required) ? schema.required : []);
    const fields = [];
    for (const [k, v] of Object.entries(props).slice(0, 20)) {
      const opt = reqSet.has(k) ? '' : '?';
      fields.push(`${safeIdent(k)}${opt}: ${schemaToTsType(v, depth + 1)}`);
    }
    return `{ ${fields.join('; ')} }`;
  }
  return 'any';
}

/**
 * Generate compact on-demand TypeScript declarations from visible tool specs.
 */
export function generateToolsDts(specs, { filter = '', names = null } = {}) {
  const list = Array.isArray(specs) ? specs : [];
  const nameSet = Array.isArray(names) && names.length
    ? new Set(names.map((n) => String(n || '').trim()).filter(Boolean))
    : null;
  const filterStr = String(filter || '').trim();
  let filterRe = null;
  if (filterStr) {
    try {
      filterRe = new RegExp(filterStr, 'i');
    } catch {
      filterRe = null;
    }
  }

  const matched = [];
  for (const spec of list) {
    const fn = (spec && spec.function) ? spec.function : spec;
    const name = String((fn && fn.name) || '').trim();
    if (!name || PTC_HARD_DENY_TOOLS.has(name)) continue;
    const desc = String((fn && fn.description) || '').replace(/\s+/g, ' ').trim();
    if (nameSet && !nameSet.has(name)) continue;
    if (filterStr) {
      const hay = `${name} ${desc}`;
      const ok = filterRe ? filterRe.test(hay) : hay.toLowerCase().includes(filterStr.toLowerCase());
      if (!ok) continue;
    }
    const params = (fn && fn.parameters) || { type: 'object', properties: {} };
    const argTs = schemaToTsType(params, 0);
    const hasReq = Array.isArray(params.required) && params.required.length > 0;
    const shortDesc = desc.length > 90 ? desc.slice(0, 90) + '…' : desc;
    matched.push({
      name,
      line: `  ${safeIdent(name)}(args${hasReq ? '' : '?'}: ${argTs}): Promise<any>;${shortDesc ? ` // ${shortDesc}` : ''}`,
    });
  }

  matched.sort((a, b) => a.name.localeCompare(b.name));
  const lines = [
    'declare const tools: {',
    ...matched.map((m) => m.line),
    '};',
    'declare function checkpoint(label: string, data?: any): boolean;',
    'declare function abortRun(reason?: string, partial?: any): never;',
    'declare class ToolCallError extends Error { code: string; toolName: string; details: any; }',
  ];

  return {
    count: matched.length,
    toolNames: matched.map((m) => m.name),
    dts: lines.join('\n'),
  };
}

/**
 * Register on-demand PTC tools (`soul_ptc_catalog` & `soul_ptc_exec`) into a ToolRegistry.
 * Idempotent: skips already-registered tools safely.
 */
export function registerPtcTools(registry, { readonly = null, log = () => {} } = {}) {
  if (!registry || typeof registry.register !== 'function' || !registry.tools) {
    throw new Error('registerPtcTools 需要有效的 ToolRegistry 实例');
  }

  const logger = typeof log === 'function' ? log : () => {};
  const isReadonly = (ctx = {}) => {
    if (ctx && ctx.readonly === true) return true;
    if (typeof readonly === 'function') return Boolean(readonly()) || readonlyEnabled();
    return readonly === true || readonlyEnabled();
  };

  const unregisters = [];
  const registered = [];
  const skipped = [];

  if (registry.tools.has('soul_ptc_catalog')) {
    skipped.push('soul_ptc_catalog');
  } else {
    const unreg = registry.register({
      name: 'soul_ptc_catalog',
      description: '按需查询当前会话可见工具的精简 TypeScript 接口声明（供编写 soul_ptc_exec 脚本前按关键词或名称按需查表，零上下文浪费）。',
      parameters: {
        type: 'object',
        properties: {
          filter: { type: 'string', description: '可选：按工具名或描述的子串/正则筛选（如 "echo|read|grep"）' },
          names: {
            type: 'array',
            items: { type: 'string' },
            description: '可选：精确指定要查看签名的工具名列表',
          },
        },
      },
      digest: {
        kind: 'json',
        targetArgs: ['filter', 'names'],
        foldPolicy: 'turn-end',
      },
      handler: async (args = {}, ctx = {}) => {
        const a = (args && typeof args === 'object') ? args : {};
        const targetTools = (ctx && ctx.activeTools && typeof ctx.activeTools.specs === 'function')
          ? ctx.activeTools
          : registry;
        const specs = targetTools.specs();
        const cat = generateToolsDts(specs, {
          filter: a.filter || '',
          names: Array.isArray(a.names) ? a.names : null,
        });
        return {
          ok: true,
          count: cat.count,
          toolNames: cat.toolNames,
          dts: cat.dts,
        };
      },
    });
    unregisters.push(unreg);
    registered.push('soul_ptc_catalog');
  }

  if (registry.tools.has('soul_ptc_exec')) {
    skipped.push('soul_ptc_exec');
  } else {
    const unreg = registry.register({
      name: 'soul_ptc_exec',
      description: '在双层隔离沙箱（Worker Thread + node:vm）中执行按需 TypeScript/JavaScript 编排脚本：支持 Promise.all 并发调用 tools.<name>(args)、checkpoint(label, data) 实时进度上报、abortRun(reason, partial) 早停，100% 继承全部工具安全守卫与熔断保护。',
      parameters: {
        type: 'object',
        properties: {
          description: { type: 'string', description: '简述本次 PTC 编排脚本的目标（必填）' },
          code: { type: 'string', description: '要执行的 TypeScript 或 JavaScript 函数体（支持顶层 await 与 return，通过 tools.<name>(args) 调用工具）' },
          timeoutMs: { type: 'integer', description: '可选总墙钟超时毫秒数（默认 180000，上限 300000）' },
          computeMs: { type: 'integer', description: '可选纯 CPU 计算熔断毫秒数（默认 30000，防死循环）' },
          maxToolCalls: { type: 'integer', description: '可选最大子工具调用次数（默认 30，硬上限 100）' },
          maxOutputBytes: { type: 'integer', description: '可选最大输出字节预算（默认 65536）' },
          allowWrite: { type: 'boolean', description: '可选是否允许脚本调用写工具（默认 false；只读模式下恒禁止）' },
        },
        required: ['description', 'code'],
      },
      digest: {
        kind: 'json',
        targetArgs: ['description', 'allowWrite'],
        foldPolicy: 'turn-end',
      },
      timeoutMs: DEFAULT_WALL_MS + 10_000,
      handler: async (args = {}, ctx = {}) => {
        const a = (args && typeof args === 'object') ? args : {};
        const description = String(a.description || '').trim() || 'PTC 编排脚本';
        const code = String(a.code == null ? '' : a.code);
        const ro = isReadonly(ctx);
        const ptcCfg = (ctx && ctx.ptcConfig && typeof ctx.ptcConfig === 'object') ? ctx.ptcConfig : {};

        const cfgMaxCalls = Number(ptcCfg.maxToolCalls) > 0
          ? Math.min(HARD_MAX_TOOL_CALLS, Math.floor(Number(ptcCfg.maxToolCalls)))
          : DEFAULT_MAX_TOOL_CALLS;
        const reqMaxCalls = Number(a.maxToolCalls) > 0
          ? Math.min(HARD_MAX_TOOL_CALLS, Math.floor(Number(a.maxToolCalls)))
          : cfgMaxCalls;
        const effMaxCalls = Math.min(reqMaxCalls, ptcCfg.maxToolCalls ? cfgMaxCalls : HARD_MAX_TOOL_CALLS);

        // 单调收敛：若当前 Preset 显式将 ptc.allowWrite 设为 false，LLM 传 allowWrite: true 绝不可提权
        const presetAllowsWrite = Object.prototype.hasOwnProperty.call(ptcCfg, 'allowWrite')
          ? Boolean(ptcCfg.allowWrite)
          : true;
        const effAllowWrite = !ro && presetAllowsWrite && (
          typeof a.allowWrite === 'boolean'
            ? a.allowWrite
            : Boolean(ptcCfg.allowWrite)
        );

        const targetTools = (ctx && ctx.activeTools && typeof ctx.activeTools.execute === 'function')
          ? ctx.activeTools
          : registry;

        const emitFn = (ctx && typeof ctx.onEvent === 'function')
          ? ctx.onEvent
          : ((ctx && typeof ctx.emit === 'function') ? ctx.emit : null);

        const runRes = await runPtcScript({
          code,
          activeTools: targetTools,
          ctx,
          timeoutMs: a.timeoutMs ?? ptcCfg.wallMs ?? DEFAULT_WALL_MS,
          computeMs: a.computeMs ?? ptcCfg.computeMs ?? DEFAULT_COMPUTE_MS,
          maxToolCalls: effMaxCalls,
          maxParallel: ptcCfg.maxParallel,
          maxOutputBytes: a.maxOutputBytes ?? ptcCfg.maxOutputBytes,
          allowWrite: effAllowWrite,
          readonly: ro,
          signal: ctx && ctx.signal ? ctx.signal : null,
          onCheckpoint: (cp) => {
            if (emitFn) {
              try {
                emitFn({
                  kind: 'ptc_checkpoint',
                  type: 'ptc_checkpoint',
                  sessionId: (ctx && ctx.sessionId) || null,
                  turnId: (ctx && ctx.turnId) || null,
                  description,
                  checkpoint: cp,
                });
              } catch {}
            }
          },
        });

        return {
          ok: runRes.ok,
          status: runRes.status,
          description,
          ...(runRes.reason ? { reason: runRes.reason } : {}),
          ...(runRes.error ? { error: runRes.error } : {}),
          result: runRes.result,
          checkpoints: runRes.checkpoints,
          logs: runRes.logs,
          stats: runRes.stats,
          _ptcChildren: runRes._ptcChildren,
          ptcResumeReceipt: runRes.ptcResumeReceipt,
        };
      },
    });
    unregisters.push(unreg);
    registered.push('soul_ptc_exec');
  }

  if (registered.length) {
    logger('已注册按需 PTC 工具：' + registered.join('、'));
  }

  return {
    registered,
    skipped,
    dispose() {
      for (let i = unregisters.length - 1; i >= 0; i--) {
        try { unregisters[i](); } catch {}
      }
      unregisters.length = 0;
    },
  };
}

export default {
  PTC_TOOL_NAMES,
  PTC_ON_DEMAND_MANUAL_NOTE,
  generateToolsDts,
  registerPtcTools,
};
