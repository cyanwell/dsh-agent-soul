/**
 * AgentSoul v4 既视感 3.0 插件入口
 *
 * 能力清单：
 *   - 共享服务：dejavu、dejavuContinuity（供宿主 AgentLoop 及其他插件消费）
 *   - HTTP 路由：/api/p/dejavu/*（标准插件命名空间）、/api/dejavu/*（薄壳兼容别名）、/dejavu（Web 面板）
 *   - MCP 工具：dejavu_recall、dejavu_status、dejavu_cards、dejavu_continuity_status、dejavu_continuity_preview
 *   - 受管后台：向量引擎预热 + G7 异步提炼工人（卸载或热重载时 100% 释放定时器）
 */

import path from 'node:path';
import { fileURLToPath } from 'node:url';
import {
  loadPluginConfig,
  resolveMetaDbPath,
  resolveGraphDbPath,
  resolveDejaVuDbPath,
  resolveModelDir,
} from './lib/config.mjs';
import { openSqlite } from './lib/db.mjs';
import { ensureDejaVuSchema, listCards } from './lib/store.mjs';
import { createDejaVuEngine, computeThreshold } from './lib/engine.mjs';
import { createDejaVuWorker } from './lib/worker.mjs';
import { createDejaVuContinuity } from './lib/continuity.mjs';
import { createDejaVuHttpHandler } from './lib/http.mjs';

const HERE = path.dirname(fileURLToPath(import.meta.url));

export const meta = {
  id: 'dejavu',
  name: '既视感 3.0（认识卡召回 + 新会话记忆初始化）',
  version: '3.1.0',
  description: 'AgentSoul v4 记忆激活与新会话连续性插件',
  license: 'MIT',
  ui: {
    nativePanel: 'dejavu',
    webUrl: '/api/p/dejavu/ui',
    navLabel: '既视感',
  },
};

export async function activate(ctx) {
  const isReadonly = Boolean(ctx.readonly || (ctx.meta && ctx.meta.readonly) || process.env.AGENT_SOUL_READONLY === '1');
  const hostConfig = ctx.config || {};
  const dataDir = ctx.dataDir || hostConfig.dataDir || '';
  const pluginDataDir = ctx.pluginDataDir || (dataDir ? path.join(dataDir, 'plugins', 'dejavu', 'data') : '');
  const pluginCfg = loadPluginConfig(pluginDataDir);

  const metaPath = resolveMetaDbPath(hostConfig, dataDir, pluginCfg);
  const graphDbPath = resolveGraphDbPath(hostConfig, metaPath, pluginCfg);
  const dbPath = resolveDejaVuDbPath({ pluginDataDir, graphDbPath, pluginCfg });
  const modelDir = resolveModelDir({ dataDir, hostConfig, pluginCfg });
  const uiHtmlPath = path.join(HERE, 'ui', 'dejavu.html');

  // 初始化表结构（幂等，若复用既有 echo-graph.db 完整保留存量认识卡；只读模式绝不建库/写库）
  if (!isReadonly) {
    try {
      const initDb = openSqlite(dbPath, { mode: 'readwrite' });
      try { ensureDejaVuSchema(initDb); } finally { try { initDb.close(); } catch {} }
    } catch (e) {
      ctx.log('初始化既视感数据库异常：' + String(e?.message || e), 'warn');
    }
  }

  const log = (msg, level = 'info') => {
    try { ctx.log(String(msg || ''), level); } catch {}
  };

  const sharedDejaVu = typeof ctx.getService === 'function' ? ctx.getService('__nativeDejaVu') : null;
  const engine = (sharedDejaVu && sharedDejaVu.engine) || createDejaVuEngine({
    dbPath,
    modelDir,
    extraNonHumanPrefixes: pluginCfg.extraNonHumanPrefixes,
    config: pluginCfg.engine,
    readonly: isReadonly,
    log,
  });

  const llm = typeof ctx.getService === 'function' ? ctx.getService('llm') : null;

  const worker = createDejaVuWorker({
    metaPath,
    dbPath,
    engine,
    llm,
    userLabel: pluginCfg.userLabel,
    assistantLabel: pluginCfg.assistantLabel,
    extraNonHumanPrefixes: pluginCfg.extraNonHumanPrefixes,
    idleMinutes: pluginCfg.worker.idleMinutes,
    intervalSec: pluginCfg.worker.intervalSec,
    maxEpisodesPerTick: pluginCfg.worker.maxEpisodesPerTick,
    firstDelayMs: pluginCfg.worker.firstDelayMs,
    config: pluginCfg.engine,
    scheduler: {
      setTimeout: (fn, ms) => ctx.setTimeout(fn, ms),
      clearTimeout: (h) => ctx.clearTimeout(h),
      setInterval: (fn, ms) => ctx.setInterval(fn, ms),
      clearInterval: (h) => ctx.clearInterval(h),
    },
    log,
  });

  const continuity = createDejaVuContinuity({
    metaPath,
    dbPath,
    graphDbPath,
    userLabel: pluginCfg.userLabel,
    assistantLabel: pluginCfg.assistantLabel,
    extraNonHumanPrefixes: pluginCfg.extraNonHumanPrefixes,
    log,
  });

  // 1. 注册共享服务（供宿主 AgentLoop 与其他插件按需消费）
  //    - dejavuContinuity：新会话记忆初始化，仅首次一次性注入并作为普通对话上下文留在历史中
  //      （不进 <runtime_tail>，不升格为常驻 system，触发压缩检查点或预算裁剪时与其他历史等同被正常压缩）
  ctx.registerService('dejavu', { engine, worker, continuity, dbPath, metaPath });
  ctx.registerService('dejavuContinuity', continuity);

  // Do not initialize an ONNX model for an empty card library. The model
  // process can also expire while idle, so a previous success is not a lease.
  let warmed = Boolean(sharedDejaVu?.engine);
  let warmInFlight = null;
  let retryAfter = 0;
  let disposed = false;
  const ready = () => typeof engine.status === 'function' ? engine.status()?.ready === true : warmed;
  const triggerWarmAsync = () => {
    if (disposed || warmInFlight || Date.now() < retryAfter || ready() || typeof engine.warm !== 'function') return;
    warmInFlight = Promise.resolve()
      .then(() => engine.warm({ ifUseful: true }))
      .then(result => {
        warmed = !result?.skipped;
        if (!warmed) retryAfter = Date.now() + 5000;
      })
      .catch(e => {
        retryAfter = Date.now() + 30000;
        log('[dejavu] 本地向量模型暂不可用，稍后重试：' + String(e?.message || e).slice(0,120),'warn');
      })
      .finally(() => { warmInFlight = null; });
  };

  // 1.5 注册 Harness <runtime_tail> 临时包尾提供者（适配上游 PR #39；老版本宿主无此方法时自动兼容跳过）
  //     触发认识卡主动推送时只进本次请求末尾的 <runtime_tail> 段，不落盘、不破坏前缀缓存
  if (typeof ctx.registerTailProvider === 'function') {
    ctx.registerTailProvider({
      id: 'dejavu-card',
      timeoutMs: 3000,
      handler: async ({ sessionId = '', latestUserText = '' } = {}) => {
        const text = String(latestUserText || '').trim();
        if (!text) return null;
        // 未预热完成时直接安全返回（异步触发后台预热），避免冷加载 ONNX 拖垮首轮对话
        if (!ready()) {
          if (!isReadonly) triggerWarmAsync();
          return null;
        }
        try {
          const r = await engine.recall({
            text,
            sessionId: String(sessionId || ''),
            dryRun: false,
          });
          if (!r || !r.hit || !r.hint) return null;
          return {
            id: 'dejavu-card',
            title: '既视感认识卡',
            text: String(r.hint),
          };
        } catch {
          return null;
        }
      },
    });
  }

  // 2. 注册 HTTP 路由（标准 /api/p/dejavu/* + 兼容 /api/dejavu/* + /dejavu UI）
  const httpHandler = createDejaVuHttpHandler({
    engine,
    worker,
    continuity,
    dbPath,
    dataDir,
    uiHtmlPath,
    readonly: isReadonly,
    log,
  });
  ctx.registerRoute('*', '/api/p/dejavu', httpHandler);
  ctx.registerRoute('*', '/api/p/dejavu/*', httpHandler);
  ctx.registerRoute('*', '/api/dejavu', httpHandler);
  ctx.registerRoute('*', '/api/dejavu/*', httpHandler);
  ctx.registerRoute('GET', '/dejavu', httpHandler);

  // 3. 注册只读 MCP 工具（对外暴露认识卡召回、状态与新会话初始化预览）
  ctx.registerMcpTool({
    name: 'dejavu_recall',
    description: '既视感 3.0：对输入发言执行 BGE-small-zh CLS 认识卡向量召回（支持 dryRun 沙盒测试）',
    readOnly: true,
    inputSchema: {
      type: 'object',
      properties: {
        text: { type: 'string', description: '待检测的用户发言或问题' },
        sessionId: { type: 'string', description: '可选会话 ID（dryRun=false 时用于同会话去重冷却）' },
        dryRun: { type: 'boolean', description: '是否沙盒干跑（默认 true，不触发冷却）' },
      },
      required: ['text'],
    },
    handler: async (args = {}) => await engine.recall({
      text: String(args.text || ''),
      sessionId: String(args.sessionId || ''),
      dryRun: args.dryRun !== false,
      skipCooldown: args.dryRun !== false,
    }),
  });

  ctx.registerMcpTool({
    name: 'dejavu_status',
    description: '既视感 3.0：查看向量引擎状态、异步提炼工人水位与认识卡统计',
    readOnly: true,
    inputSchema: { type: 'object', properties: {} },
    handler: async () => {
      const counts = { active: 0, archived: 0, seeds: 0, events: 0 };
      const db = openSqlite(dbPath, { mode: 'readwrite' });
      try {
        ensureDejaVuSchema(db);
        counts.active = Number(db.prepare("SELECT COUNT(*) n FROM belief_cards WHERE status='active'").get().n) || 0;
        counts.archived = Number(db.prepare("SELECT COUNT(*) n FROM belief_cards WHERE status='archived'").get().n) || 0;
        counts.seeds = Number(db.prepare('SELECT COUNT(*) n FROM topic_seeds').get().n) || 0;
        counts.events = Number(db.prepare('SELECT COUNT(*) n FROM belief_events').get().n) || 0;
      } finally { try { db.close(); } catch {} }
      return { ok: true, engine: engine.status(), worker: worker.view(), counts };
    },
  });

  ctx.registerMcpTool({
    name: 'dejavu_cards',
    description: '既视感 3.0：列出认识卡（支持按 status=active|archived 过滤）',
    readOnly: true,
    inputSchema: {
      type: 'object',
      properties: {
        status: { type: 'string', enum: ['active', 'archived'], description: '可选状态过滤' },
        limit: { type: 'number', description: '最多返回条数（默认 50）' },
      },
    },
    handler: async (args = {}) => {
      const lim = Math.max(1, Math.min(200, Number(args.limit) || 50));
      const db = openSqlite(dbPath, { mode: 'readwrite' });
      try {
        ensureDejaVuSchema(db);
        const cards = listCards(db, { status: args.status || null }).slice(0, lim).map((c) => ({
          ...c,
          threshold: computeThreshold(c.cardKind, c.confirmCount, engine.cfg),
        }));
        return { ok: true, count: cards.length, cards };
      } finally { try { db.close(); } catch {} }
    },
  });

  ctx.registerMcpTool({
    name: 'dejavu_continuity_status',
    description: '既视感 3.0：查看新会话记忆初始化当前装填态、最近主会话列表与消费审计日志',
    readOnly: true,
    inputSchema: { type: 'object', properties: {} },
    handler: async () => continuity.status(),
  });

  ctx.registerMcpTool({
    name: 'dejavu_continuity_preview',
    description: '既视感 3.0：所见即所得预览新会话记忆初始化文本（不修改装填态）',
    readOnly: true,
    inputSchema: {
      type: 'object',
      properties: {
        mode: { type: 'string', enum: ['latest_tail', 'cards', 'session'], description: '拉取模式' },
        sessionId: { type: 'string', description: 'session 模式下的目标主会话 ID' },
        cardIds: { type: 'array', items: { type: 'string' }, description: 'cards 模式下选中的认识卡 ID（最多 3 张）' },
        turns: { type: 'number', description: '热尾轮数（1~8，默认 4）' },
        maxChars: { type: 'number', description: '字符预算上限（800~4500，默认 2400）' },
        includeOverview: { type: 'boolean', description: '是否附带近期动态认识卡底图' },
      },
    },
    handler: async (args = {}) => continuity.preview(args || {}),
  });

  // 4. 后台预热与受管异步工人（只读模式绝不启动后台写库工人）
  if (!isReadonly) {
    ctx.setTimeout(() => {
      triggerWarmAsync();
    }, 1500);

    if (pluginCfg.worker.enabled !== false) {
      worker.start();
    }
  }

  ctx.onDispose(() => {
    disposed = true;
    worker.stop();
    if (!sharedDejaVu?.engine) engine.close?.();
    log('[dejavu] 已释放后台工人与定时器');
  });

  log(`既视感 3.0 插件已激活（路由 /api/p/dejavu/* + /api/dejavu/* + /dejavu，5 个 MCP 工具）`);
}

export async function deactivate() {}
