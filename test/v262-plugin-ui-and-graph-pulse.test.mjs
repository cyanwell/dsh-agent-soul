import test from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import http from 'node:http';
import os from 'node:os';
import path from 'node:path';
import { createHash } from 'node:crypto';

import { PluginHost } from '../src/kernel/plugin-host.mjs';
import { createBuiltinPluginDescriptors, createFirstClassRepoPluginDescriptors } from '../src/plugins/index.mjs';
import { createDshHarnessPlugin } from '../src/plugins/dsh-harness-plugin.mjs';
import { createPeerWatchdogPlugin } from '../src/plugins/peer-watchdog-plugin.mjs';
import { createServer } from '../src/web/server.mjs';
import { SessionStore } from '../src/session/store.mjs';
import { openMetaStore, buildSearchText } from '../src/db/index.mjs';
import { ensureGraphSchema } from '../src/db/echo-graph.mjs';
import {
  extractTopicTerms,
  isRuntimeInjectionText,
  isShortGreetingOrNoise,
  createEchoGraphHmmTracker,
} from '../src/db/echo-graph-hmm.mjs';
import { createHmmActiveDispatcher } from '../src/organs/hmm-active-dispatcher.mjs';
import { classifyEchoWordContent } from '../src/db/echo-content-class.mjs';
import { buildCoEntityEdges } from '../src/db/echo-graph-builder.mjs';

const sha256 = (s) => createHash('sha256').update(String(s), 'utf8').digest('hex');

function pickFreePort() {
  return new Promise((resolve, reject) => {
    const s = http.createServer();
    s.listen(0, '127.0.0.1', () => {
      const p = s.address().port;
      s.close(() => resolve(p));
    });
    s.on('error', reject);
  });
}

function httpReq(port, method, reqPath, { body = null, headers = {} } = {}) {
  return new Promise((resolve, reject) => {
    const payload = body === null ? null : Buffer.from(JSON.stringify(body), 'utf8');
    const reqHeaders = { Host: `127.0.0.1:${port}`, ...headers };
    if (payload) {
      reqHeaders['Content-Type'] = 'application/json; charset=utf-8';
      reqHeaders['Content-Length'] = payload.length;
    }
    const req = http.request({
      hostname: '127.0.0.1',
      port,
      path: reqPath,
      method,
      headers: reqHeaders,
      timeout: 6000,
    }, (res) => {
      const chunks = [];
      res.on('data', (c) => chunks.push(c));
      res.on('end', () => {
        const text = Buffer.concat(chunks).toString('utf8');
        let json = null;
        try { json = JSON.parse(text); } catch {}
        resolve({ status: res.statusCode, headers: res.headers, text, json });
      });
    });
    req.on('error', reject);
    req.on('timeout', () => { try { req.destroy(); } catch {} reject(new Error('timeout ' + reqPath)); });
    if (payload) req.write(payload);
    req.end();
  });
}

// ════════════════════════════════════════════════════════════════════════════
// 任务 1：插件 UI 自动发现 + 内置声明补全 + 同源 HTML 自动鉴权注入
// ════════════════════════════════════════════════════════════════════════════

test('1. 插件 UI 自动发现：顶层 ui / panelUrl / 路由自动探测 / aurabot 映射 / 内置与一等插件 UI 完整性', async () => {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'as-v262-plugin-ui-'));
  try {
    const userPluginsDir = path.join(dir, 'plugins');
    fs.mkdirSync(userPluginsDir, { recursive: true });

    // 插件 A：顶层 ui 声明（无 meta.ui）
    const pA = path.join(userPluginsDir, 'top-ui-demo');
    fs.mkdirSync(pA, { recursive: true });
    fs.writeFileSync(path.join(pA, 'plugin.json'), JSON.stringify({
      id: 'top-ui-demo',
      name: '顶层 UI 插件',
      version: '1.0.0',
      main: 'index.mjs',
      ui: { webUrl: '/api/p/top-ui-demo/dashboard', navLabel: '顶层面板' },
    }), 'utf8');
    fs.writeFileSync(path.join(pA, 'index.mjs'), 'export async function activate() {}\n', 'utf8');

    // 插件 B：无任何 ui 声明，仅注册 GET /api/p/route-inferred/ui → 应自动探测并标 inferred: true
    const pB = path.join(userPluginsDir, 'route-inferred');
    fs.mkdirSync(pB, { recursive: true });
    fs.writeFileSync(path.join(pB, 'plugin.json'), JSON.stringify({
      id: 'route-inferred',
      name: '路由推断插件',
      version: '1.0.0',
      main: 'index.mjs',
    }), 'utf8');
    fs.writeFileSync(path.join(pB, 'index.mjs'), [
      'export async function activate(ctx) {',
      '  ctx.registerRoute("GET", "/api/p/route-inferred/ui", (_req, res) => {',
      '    res.writeHead(200, { "Content-Type": "text/html; charset=utf-8" });',
      '    res.end("<html><head><title>Inferred</title></head><body>ok</body></html>");',
      '  });',
      '}',
    ].join('\n'), 'utf8');

    // 插件 C：id 含 aurabot 且显式声明 panelUrl → 自动附带 nativePanel='aurabot' 且绝不覆盖显式 webUrl
    const pC = path.join(userPluginsDir, 'dsh-aurabot-qq');
    fs.mkdirSync(pC, { recursive: true });
    fs.writeFileSync(path.join(pC, 'plugin.json'), JSON.stringify({
      id: 'dsh-aurabot-qq',
      name: '社区 AuraBot QQ',
      version: '1.0.0',
      main: 'index.mjs',
      panelUrl: '/api/p/dsh-aurabot-qq/custom-ui',
    }), 'utf8');
    fs.writeFileSync(path.join(pC, 'index.mjs'), 'export async function activate() {}\n', 'utf8');

    const builtinDescs = [
      ...createBuiltinPluginDescriptors({
        dshHarnessPlugin: createDshHarnessPlugin({}),
        peerWatchdogPlugin: createPeerWatchdogPlugin({ dataDir: dir, autoStartTimer: false }),
      }),
      ...createFirstClassRepoPluginDescriptors({ userPluginsDir }),
    ];

    const host = new PluginHost({
      dataDir: dir,
      userPluginsDir,
      builtinPlugins: builtinDescs,
    });
    await host.startAll();
    try {
      const vA = host.getPluginView('top-ui-demo');
      assert.ok(vA && vA.ui);
      assert.equal(vA.ui.webUrl, '/api/p/top-ui-demo/dashboard');
      assert.equal(vA.ui.navLabel, '顶层面板');
      assert.equal(vA.ui.inferred, false);

      const vB = host.getPluginView('route-inferred');
      assert.ok(vB && vB.ui);
      assert.equal(vB.ui.webUrl, '/api/p/route-inferred/ui');
      assert.equal(vB.ui.inferred, true);
      assert.equal(vB.counts.routes, 1);

      const vC = host.getPluginView('dsh-aurabot-qq');
      assert.ok(vC && vC.ui);
      assert.equal(vC.ui.nativePanel, 'aurabot');
      assert.equal(vC.ui.webUrl, '/api/p/dsh-aurabot-qq/custom-ui', 'aurabot 自动映射绝不能覆盖插件显式声明的 webUrl');

      // 验证内置 & 一等插件 UI 声明全部补齐
      const vSwarm = host.getPluginView('soul-swarm');
      assert.equal(vSwarm?.ui?.nativePanel, 'team');
      assert.equal(vSwarm?.ui?.webUrl, '/committee');
      assert.equal(vSwarm?.ui?.navLabel, '智能体编队');

      const vIntent = host.getPluginView('always-on-intent');
      assert.equal(vIntent?.ui?.nativePanel, 'always-on-intent');
      assert.equal(vIntent?.ui?.webUrl, '/api/p/always-on-intent/ui');

      const vDsh = host.getPluginView('dsh-external-harness');
      assert.equal(vDsh?.ui?.nativePanel, 'dualcore');

      const vWatchdog = host.getPluginView('peer-watchdog');
      assert.equal(vWatchdog?.ui?.nativePanel, 'dualcore');

      const vTelemetry = host.getPluginView('soul-echo-telemetry');
      assert.equal(vTelemetry?.ui?.nativePanel, 'echo');
      assert.equal(vTelemetry?.ui?.webUrl, '/echo');
    } finally {
      await host.disposeAll();
    }
  } finally {
    fs.rmSync(dir, { recursive: true, force: true });
  }
});

test('2. 同源插件 HTML 自动鉴权注入：本机回环 GET /api/p/*/ui 自动注入 __SOUL_TOKEN，非 HTML/跨站绝不注入', async () => {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'as-v262-html-inject-'));
  let srv = null;
  let host = null;
  try {
    const store = new SessionStore(dir);
    host = new PluginHost({ dataDir: dir });
    host.registerBuiltin({
      id: 'panel-auth-demo',
      name: '面板鉴权测试插件',
      version: '1.0.0',
      activate(ctx) {
        ctx.registerRoute('GET', '/api/p/panel-auth-demo/ui', (_req, res) => {
          const html = '<!doctype html><html><head><title>Demo</title></head><body><h1>Hello</h1></body></html>';
          res.writeHead(200, {
            'Content-Type': 'text/html; charset=utf-8',
            'Content-Length': Buffer.byteLength(html),
          });
          res.end(html);
        });
        ctx.registerRoute('GET', '/api/p/panel-auth-demo/already', (_req, res) => {
          const html = '<html><head><script>window.__SOUL_TOKEN="preset";</script></head><body>ok</body></html>';
          res.setHeader('Content-Type', 'text/html; charset=utf-8');
          res.end(html);
        });
        ctx.registerRoute('GET', '/api/p/panel-auth-demo/data', () => ({ ok: true, htmlLike: '<head></head>' }));
        ctx.registerRoute('GET', '/api/p/panel-auth-demo/plain', (_req, res) => {
          res.writeHead(200, { 'Content-Type': 'text/plain; charset=utf-8' });
          res.end('<head>plain</head>');
        });
        ctx.registerRoute('POST', '/api/p/panel-auth-demo/save', (req) => ({
          ok: true,
          saved: req.body || {},
        }));
      },
    });
    await host.startAll();

    const port = await pickFreePort();
    srv = createServer({
      store,
      config: { host: '127.0.0.1', port, dataDir: dir, quiet: true },
      pluginHost: host,
    });
    await new Promise((resolve) => srv.listen(port, '127.0.0.1', resolve));

    // 2a. 回环 GET /api/p/panel-auth-demo/ui → 200 且自动注入 window.__SOUL_TOKEN
    const rHtml = await httpReq(port, 'GET', '/api/p/panel-auth-demo/ui');
    assert.equal(rHtml.status, 200);
    const mTok = /window\.__SOUL_TOKEN="([^"]+)"/.exec(rHtml.text);
    assert.ok(mTok && mTok[1].length >= 8, 'HTML 响应必须自动注入有效的 window.__SOUL_TOKEN');
    const injectedToken = mTok[1];

    // 2b. 使用注入的 token 发起插件写操作 POST → 200；不带 token → 401
    const rWriteNoTok = await httpReq(port, 'POST', '/api/p/panel-auth-demo/save', { body: { v: 1 } });
    assert.equal(rWriteNoTok.status, 401, '未带 token 的插件写路由必须 401');

    const rWriteOk = await httpReq(port, 'POST', '/api/p/panel-auth-demo/save', {
      body: { v: 42 },
      headers: { 'X-Soul-Token': injectedToken },
    });
    assert.equal(rWriteOk.status, 200);
    assert.equal(rWriteOk.json?.ok, true);
    assert.equal(rWriteOk.json?.saved?.v, 42);

    // 2c. 幂等：已有 window.__SOUL_TOKEN 时不重复注入
    const rAlready = await httpReq(port, 'GET', '/api/p/panel-auth-demo/already');
    assert.equal(rAlready.status, 200);
    assert.equal((rAlready.text.match(/window\.__SOUL_TOKEN=/g) || []).length, 1);

    // 2d. 非 HTML（JSON / text/plain）绝不注入
    const rJson = await httpReq(port, 'GET', '/api/p/panel-auth-demo/data');
    assert.equal(rJson.status, 200);
    assert.equal(rJson.text.includes('__SOUL_TOKEN'), false, 'JSON 响应绝不可注入 token');

    const rPlain = await httpReq(port, 'GET', '/api/p/panel-auth-demo/plain');
    assert.equal(rPlain.status, 200);
    assert.equal(rPlain.text.includes('__SOUL_TOKEN'), false, 'text/plain 响应绝不可注入 token');

    // 2e. 跨站请求头（Sec-Fetch-Site: cross-site 或外部 Origin）绝不注入
    const rCrossSite = await httpReq(port, 'GET', '/api/p/panel-auth-demo/ui', {
      headers: { 'Sec-Fetch-Site': 'cross-site' },
    });
    assert.equal(rCrossSite.status, 200);
    assert.equal(rCrossSite.text.includes('__SOUL_TOKEN'), false, 'cross-site 请求绝不可注入 token');

    const rEvilOrigin = await httpReq(port, 'GET', '/api/p/panel-auth-demo/ui', {
      headers: { Origin: 'https://evil.example' },
    });
    assert.equal(rEvilOrigin.status, 200);
    assert.equal(rEvilOrigin.text.includes('__SOUL_TOKEN'), false, '外部 Origin 请求绝不可注入 token');
  } finally {
    if (srv) await new Promise((r) => srv.close(r));
    if (host) await host.disposeAll();
    fs.rmSync(dir, { recursive: true, force: true });
  }
});

// ════════════════════════════════════════════════════════════════════════════
// 任务 2：ECHO 图脉冲线索 4 层止噪根治 + 构图治本
// ════════════════════════════════════════════════════════════════════════════

test('3. 输入净化与切词修复：消灭个代/为什/者米碎片 + 识别注入与短寒暄 + 构图注入分类与度数上限', () => {
  const terms = extractTopicTerms('这个代码为什么或者米家设备连不上怎么办');
  assert.equal(terms.includes('个代'), false, '绝不可切出错位碎片 个代');
  assert.equal(terms.includes('为什'), false, '绝不可切出错位碎片 为什');
  assert.equal(terms.includes('者米'), false, '绝不可切出错位碎片 者米');
  assert.ok(terms.includes('米家'), '实词 米家 应被正确保留');

  const filtered = extractTopicTerms('帮我看一下这个代码文件的配置日志报错测试问题和硅胶发泡', { filterGeneric: true });
  for (const gw of ['代码', '文件', '配置', '日志', '报错', '测试', '问题']) {
    assert.equal(filtered.includes(gw), false, `生产大库泛词 ${gw} 必须被过滤`);
  }
  assert.ok(filtered.includes('硅胶') && filtered.includes('发泡'), '真实专有实词应保留');

  assert.equal(isRuntimeInjectionText('MNEMON RUNTIME MEMORY SNAPSHOT: recent sessions...'), true);
  assert.equal(isRuntimeInjectionText('Current runtime context\nfoo'), true);
  assert.equal(isRuntimeInjectionText('<runtime_tail>hello</runtime_tail>'), true);
  assert.equal(isRuntimeInjectionText('background job completed'), true);
  assert.equal(isRuntimeInjectionText('帮我查一下硅胶发泡的辊压间隙'), false);

  assert.equal(isShortGreetingOrNoise('你好！'), true);
  assert.equal(isShortGreetingOrNoise('好的，谢谢'), true);
  assert.equal(isShortGreetingOrNoise('AgentSoul'), false, '含强工程实体不算短寒暄');
  assert.equal(isShortGreetingOrNoise('帮我查一下今天的硅胶实验记录'), false);

  // echo-content-class 新增前缀全部归入 injection
  for (const sample of [
    'MNEMON RUNTIME MEMORY SNAPSHOT\nabc',
    'background job #12 finished',
    '<runtime_tail>\nfoo\n</runtime_tail>',
    '[Plugin context] test',
    '[既视感] 命中 1 条',
    '===== ECHO 动态推理链 =====',
  ]) {
    assert.equal(classifyEchoWordContent({ text: sample, role: 'user' }), 'injection', '应识别为 injection: ' + sample);
  }
});

/**
 * 构建仿真生产大库（>= 260 文档）：
 *   - 220 条各色无关历史会话（含高频泛词：日志 / 文件 / 配置 / 报错 / 代码 / 接口）
 *   - 3 份跨会话同文克隆节点（相同 seq + 前 80 字）
 *   - 1 个高出度（>45 条边）MNEMON 超级噪音枢纽节点 + 漏标注入模板
 *   - 1 条当前会话自身的历史记录（验证绝不自推当前会话）
 *   - 2 组强相关专有话题链网：
 *       · 话题 X（session-xrd-ta5nb）：TaNbMoWC4 高熵碳化物 Rietveld FullProf 精修
 *       · 话题 Y（session-microrig-v4）：MicroRig v4 Rosco 绿幕 ECC 亚像素对齐
 */
function buildLargeRealisticFixture(rootDir) {
  const metaDbPath = path.join(rootDir, 'meta.sqlite');
  const graphDbPath = path.join(rootDir, 'echo-graph.db');
  const sid = 'echo-large-sim-001';
  const baseTime = Date.parse('2026-11-01T08:00:00.000Z');

  const words = [];
  let ord = 0;
  const pushWord = (session, seq, text, contentClass = 'dialogue', tOffsetSec = ord * 10) => {
    words.push({
      wordOrd: ord++,
      session,
      seq,
      t: new Date(baseTime + tOffsetSec * 1000).toISOString(),
      text,
      contentClass,
    });
    return ord - 1;
  };

  // 1. 220 条含高频开发泛词的无关会话（模拟真实生产大库背景噪音）
  const topicsNoise = ['厨房菜谱整理', '周末出行攻略', '发票报销流程', '快递物流核对', '书架图书分类', '显示器色温调节'];
  for (let i = 0; i < 220; i++) {
    const sess = `session-bg-${String(i % 22).padStart(2, '0')}`;
    const nt = topicsNoise[i % topicsNoise.length];
    pushWord(
      sess,
      Math.floor(i / 22) + 1,
      `今天处理了${nt}相关的配置文件与日志报错，检查代码接口状态并更新了项目文档进度（批次 #${i}）。`
    );
  }

  // 2. 3 份跨会话同文克隆节点（相同 seq=77 + 前 80 字完全一致）
  const cloneBody = '排查系统启动时配置文件加载失败导致的接口日志报错，建议先核对默认服务状态并检查环境变量路径。';
  const clone0 = pushWord('session-clone-a', 77, cloneBody, 'dialogue', 5000);
  const clone1 = pushWord('session-clone-b', 77, cloneBody, 'dialogue', 5100);
  const clone2 = pushWord('session-clone-c', 77, cloneBody, 'dialogue', 5200);

  // 3. 高出度 MNEMON 漏标注入枢纽节点（伪装为 dialogue，但正文含 MNEMON RUNTIME MEMORY SNAPSHOT）
  const mnemonHub = pushWord(
    'session-mnemon-hub',
    1,
    'MNEMON RUNTIME MEMORY SNAPSHOT: 系统配置 日志报错 文件接口 汇总缓存状态与历史任务列表。',
    'dialogue',
    6000
  );

  // 4. 当前会话自身记录（验证即便高度匹配也绝不自推）
  const selfWord = pushWord(
    'session-live-current',
    1,
    '在当前会话中讨论 TaNbMoWC4 高熵碳化物 FullProf Rietveld 晶格常数精修参数与残差。',
    'dialogue',
    7000
  );

  // 5. 强专有话题 X：TaNbMoWC4 高熵碳化物 Rietveld FullProf 精修
  const x0 = pushWord(
    'session-xrd-ta5nb',
    1,
    '高熵碳化物 TaNbMoWC4 粉末衍射样品完成 Cu Kα 采集，准备导入 FullProf 进行 Rietveld 精修。',
    'dialogue',
    8000
  );
  const x1 = pushWord(
    'session-xrd-ta5nb',
    2,
    'TaNbMoWC4 属岩盐结构 Fm-3m 空间群，FullProf Rietveld 精修得到晶格常数 a=4.382 Å，残差曲线平滑无杂相峰。',
    'dialogue',
    8100
  );
  const x2 = pushWord(
    'session-xrd-ta5nb',
    3,
    '最终验证：TaNbMoWC4 精修 Bragg 峰位与实测红空心圆吻合良好，可直接出图投稿 PRB。',
    'dialogue',
    8200
  );

  // 6. 强专有话题 Y：MicroRig v4 绿幕对齐
  const y0 = pushWord(
    'session-microrig-v4',
    1,
    'AgentSoul Desktop 角色立绘采用 Rosco #00B140 绿幕底板生成 10 秒 Hub-and-Spoke 分镜视频。',
    'dialogue',
    9000
  );
  const y1 = pushWord(
    'session-microrig-v4',
    2,
    'MicroRig v4 流水线完成色度键去绿边 despill 与 ECC 亚像素对齐，打包为 CRC32 校验的 .microrig 过渡容器。',
    'dialogue',
    9100
  );

  // 另造 1 个会被偶发连到话题 X 的共享桥节点，测试 subgraphOverlap < 0.08 话题切换
  const sharedBridge = pushWord(
    'session-shared-misc',
    1,
    '记录一次通用归档验证脚本的输出摘要，供后续跨阶段校验使用。',
    'dialogue',
    9200
  );

  const meta = openMetaStore({ path: metaDbPath, mode: 'readwrite' });
  try {
    meta.migrate();
    const db = meta.db;
    const nowIso = '2026-12-05T00:00:00.000Z';
    db.prepare(
      'INSERT INTO echo_index_sources (echo_source_id,source_path,source_version,namespace,generation,state,cursor_seq,cursor_json,words_count,summaries_count,src_seq_count,source_sha256,source_bytes,built_at,imported_at,importer)' +
      ' VALUES (?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?)'
    ).run(sid, '/sim/large', 'v1', 'log', 1, 'committed', words.length, '{}', words.length, 0, 0, sha256('sim'), 4096, nowIso, nowIso, 'v262-test');

    const insWord = db.prepare(
      'INSERT INTO echo_words (echo_source_id,word_ord,src_line,t,session,ws,seq,turn,log,role,kind,len,truncated,text,content_hash,content_class)' +
      ' VALUES (?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?)'
    );
    const insFts = db.prepare(
      'INSERT INTO echo_words_fts (search_text,raw_text,echo_source_id,word_ord,session,seq) VALUES (?,?,?,?,?,?)'
    );
    for (const w of words) {
      const len = Array.from(w.text).length;
      insWord.run(sid, w.wordOrd, w.wordOrd + 1, w.t, w.session, 'sim', w.seq, w.seq, 'sim.jsonl', 'assistant', 'chat', len, 0, w.text, sha256(w.text + w.wordOrd), w.contentClass);
      insFts.run(buildSearchText(w.text).searchText, w.text, sid, w.wordOrd, w.session, w.seq);
    }
  } finally {
    meta.close();
  }

  const graph = openMetaStore({ path: graphDbPath, mode: 'readwrite' });
  try {
    ensureGraphSchema(graph.db);
    const insNode = graph.db.prepare('INSERT INTO gn (sid, node_id, kind, session, seq, t_ms, calls) VALUES (?,?,?,?,?,?,0)');
    for (const w of words) {
      insNode.run(sid, 'w:' + w.wordOrd, 'word', w.session, w.seq, Date.parse(w.t));
    }
    const insEdge = graph.db.prepare('INSERT INTO ge (sid, src, dst, kind, weight) VALUES (?,?,?,?,?)');

    // 给 MNEMON 枢纽挂 48 条出边（模拟高出度噪音枢纽）
    for (let i = 0; i < 48; i++) {
      insEdge.run(sid, 'w:' + mnemonHub, 'w:' + i, 'semantic_bridge', 0.92);
      insEdge.run(sid, 'w:' + i, 'w:' + mnemonHub, 'semantic_bridge', 0.92);
    }
    // 克隆节点之间互相连边
    insEdge.run(sid, 'w:' + clone0, 'w:' + clone1, 'semantic_bridge', 0.99);
    insEdge.run(sid, 'w:' + clone1, 'w:' + clone2, 'semantic_bridge', 0.99);
    insEdge.run(sid, 'w:' + clone2, 'w:' + clone0, 'semantic_bridge', 0.99);

    // 话题 X 链网
    insEdge.run(sid, 'w:' + x0, 'w:' + x1, 'adjacent', 1.0);
    insEdge.run(sid, 'w:' + x1, 'w:' + x2, 'adjacent', 1.0);
    insEdge.run(sid, 'w:' + x0, 'w:' + x2, 'same_block', 0.94);
    insEdge.run(sid, 'w:' + x1, 'w:' + x2, 'same_block', 0.96);
    insEdge.run(sid, 'w:' + x2, 'w:' + sharedBridge, 'co_entity', 0.50);

    // 话题 Y 链网（并在 Y 上故意只连 1 条微弱边到 sharedBridge，制造 subgraphOverlap > 0 但 < 0.08 的真实切话题场景）
    insEdge.run(sid, 'w:' + y0, 'w:' + y1, 'adjacent', 1.0);
    insEdge.run(sid, 'w:' + y0, 'w:' + y1, 'same_block', 0.95);
    insEdge.run(sid, 'w:' + y0, 'w:' + sharedBridge, 'co_entity', 0.42);
    // 给 y0 连多条同会话或独立边使 touchedForOverlap 足够大（确保 1 / touched < 0.08）
    for (let i = 100; i < 118; i++) {
      insEdge.run(sid, 'w:' + y0, 'w:' + i, 'adjacent', 0.35);
    }
  } finally {
    graph.close();
  }

  return { metaDbPath, graphDbPath, sid, selfWord, x0, x1, x2, y0, y1 };
}

test('4. 仿真大库 4 层止噪验收：4 句泛化排查 0 误推，2 句专有话题精准推送 + 不自推自身 + 话题切换卸载 + 阻尼自动清空', async () => {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'as-v262-large-hmm-'));
  try {
    const { metaDbPath, graphDbPath } = buildLargeRealisticFixture(dir);
    const meta = openMetaStore({ path: metaDbPath, mode: 'readonly' });
    const graph = openMetaStore({ path: graphDbPath, mode: 'readwrite' });
    try {
      const tracker = createEchoGraphHmmTracker();
      const dispatcher = createHmmActiveDispatcher({ tracker });
      const baseMs = Date.parse('2026-12-06T00:00:00.000Z');

      // 4a. 4 句泛化排查（高频泛词 + 克隆陷阱 + 高出度 MNEMON 枢纽）→ 严格 0 误推无关会话！
      const genericPrompts = [
        '帮我看一下这个配置文件为什么启动日志一直报错',
        '检查一下代码文件的接口数据和默认服务状态是不是异常',
        '继续排查项目日志里报错的问题原因和处理方案',
        '确认一下系统配置修改后运行结果有没有更新',
      ];
      for (let i = 0; i < genericPrompts.length; i++) {
        const res = await dispatcher.observeAndDeliver({
          sessionId: 'agy-generic-session',
          text: genericPrompts[i],
          metaDb: meta.db,
          graphDb: graph.db,
          nowMs: baseMs + i * 1000,
        });
        assert.equal(res.pushed, null, `泛化排查第 ${i + 1} 句绝不可误推无关会话，实际误推: ${JSON.stringify(res.pushed)}`);
        assert.equal(res.activeChain, null, `泛化排查第 ${i + 1} 句不应装载错误推理链`);
      }

      // 4b. 喂入强相关专有话题（sessionId 为 'agy-live-current'，库中存在 'session-live-current' 自身记录）
      //     → v4.2.9 双轨校准：单轮 3 强实体共振经 fast-track 精准命中 session-xrd-ta5nb 且绝不自推 session-live-current，
      //       第 2 轮进入 held 静默驻留（0 重复注入）！
      const p1 = await dispatcher.observeAndDeliver({
        sessionId: 'agy-live-current',
        text: '查一下之前高熵碳化物 TaNbMoWC4 用 FullProf 做 Rietveld 精修的数据',
        metaDb: meta.db,
        graphDb: graph.db,
        nowMs: baseMs + 10000,
      });
      assert.ok(p1.pushed, 'v4.2.9 轨 B fast-track：单轮强实体共振应精准推送');
      assert.equal(p1.pushed.triggerTrack, 'fast-track');
      assert.equal(p1.pushed.session, 'session-xrd-ta5nb', '必须命中真实目标会话而非当前会话或无关会话');
      assert.notEqual(p1.pushed.session, 'session-live-current', '绝不可自推当前会话自身');
      assert.ok(dispatcher.getLoadedChainBlock('agy-live-current').includes('TaNbMoWC4'));

      const p2 = await dispatcher.observeAndDeliver({
        sessionId: 'agy-live-current',
        text: 'TaNbMoWC4 岩盐结构 Fm-3m 的晶格常数和 Rietveld Bragg 峰位残差结论是什么',
        metaDb: meta.db,
        graphDb: graph.db,
        nowMs: baseMs + 11000,
      });
      assert.ok(['held', 'updated'].includes(p2.chainAction), '同话题第 2 轮应静默保持或里程碑更新: ' + p2.chainAction);
      assert.ok(dispatcher.getLoadedChainBlock('agy-live-current').includes('TaNbMoWC4'));

      // 4c. 话题切换：即便存在 1 个微弱共享桥节点（0 < subgraphOverlap < 0.08），仍须判定 topicShifted=true 并卸载旧链！
      const pShift = await dispatcher.observeAndDeliver({
        sessionId: 'agy-live-current',
        text: '换个话题，看一下 MicroRig v4 绿幕 Rosco 底板和 ECC 亚像素对齐流程',
        metaDb: meta.db,
        graphDb: graph.db,
        nowMs: baseMs + 12000,
      });
      assert.equal(pShift.topicShifted, true, 'subgraphOverlap < 0.08 必须触发 topicShifted=true，实际 overlap=' + pShift.subgraphOverlap);
      assert.equal(pShift.chainAction, 'unloaded');
      assert.equal(pShift.activeChain, null);
      assert.equal(dispatcher.getLoadedChainBlock('agy-live-current'), '', '话题切换后必须清空 loadedChainBlock');

      // 4d. 验证隐式采纳不因复述用户问句词而假阳性，且连续 3 轮无视触发软阻尼后自动卸载 activeChain + 清空 loadedChainBlock！
      const firstY = await dispatcher.observeAndDeliver({
        sessionId: 'sess-damp-unload',
        text: '看一下 MicroRig v4 绿幕 Rosco 底板的 10 秒分镜视频生成方案',
        metaDb: meta.db,
        graphDb: graph.db,
        nowMs: baseMs + 20000,
      });
      const loadedY = await dispatcher.observeAndDeliver({
        sessionId: 'sess-damp-unload',
        text: 'MicroRig v4 的色度键去绿边 despill 和 ECC 亚像素对齐怎么打包 .microrig',
        metaDb: meta.db,
        graphDb: graph.db,
        nowMs: baseMs + 21000,
      });
      assert.ok(firstY.chainAction === 'loaded' || loadedY.chainAction === 'loaded', '应在 1~2 轮内完成装载');
      assert.ok(dispatcher.getLoadedChainBlock('sess-damp-unload').length > 0);

      // 仅复述用户问句中的词（不含 snippet 独有新证据如 CRC32 / 容器 / 门牌），绝不可假阳性采纳！
      const ig1 = dispatcher.evaluateImplicitAdoption({ verifiedHumanAction: true,
        sessionId: 'sess-damp-unload',
        assistantText: '好的，我们稍后再一起看看这个打包方案的具体步骤。',
        graphDb: graph.db,
      });
      assert.equal(ig1.adopted, false);
      assert.equal(ig1.outcome, 'ignored');

      const ig2 = dispatcher.evaluateImplicitAdoption({ verifiedHumanAction: true,
        sessionId: 'sess-damp-unload',
        assistantText: '先把当前任务拆成三个阶段推进。',
        graphDb: graph.db,
      });
      assert.equal(ig2.outcome, 'ignored');

      const ig3 = dispatcher.evaluateImplicitAdoption({ verifiedHumanAction: true,
        sessionId: 'sess-damp-unload',
        assistantText: '现在开始检查目录结构和测试脚本。',
        graphDb: graph.db,
      });
      assert.equal(ig3.outcome, 'damped');
      assert.equal(ig3.damped, true);
      assert.equal(ig3.unloaded, true);
      assert.equal(tracker.getActiveChain('sess-damp-unload'), null, '触发软阻尼后必须自动卸载 session.activeChain');
      assert.equal(dispatcher.getLoadedChainBlock('sess-damp-unload'), '', '触发软阻尼后必须同步清空 win.loadedChainBlock');
    } finally {
      graph.close();
      meta.close();
    }
  } finally {
    fs.rmSync(dir, { recursive: true, force: true });
  }
});

test('5. 构图治本：buildCoEntityEdges 无向合并前强制执行单节点 maxNodeDegree=12 封顶防超级枢纽', () => {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'as-v262-deg-cap-'));
  try {
    const metaDbPath = path.join(dir, 'meta.sqlite');
    const graphDbPath = path.join(dir, 'echo-graph.db');
    const sid = 'echo-deg-cap';
    const nowIso = '2026-12-06T00:00:00.000Z';

    const meta = openMetaStore({ path: metaDbPath, mode: 'readwrite' });
    try {
      meta.migrate();
      const db = meta.db;
      db.prepare(
        'INSERT INTO echo_index_sources (echo_source_id,source_path,source_version,namespace,generation,state,cursor_seq,cursor_json,words_count,summaries_count,src_seq_count,source_sha256,source_bytes,built_at,imported_at,importer)' +
        ' VALUES (?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?)'
      ).run(sid, '/sim/deg-cap', 'v1', 'log', 1, 'committed', 21, '{}', 21, 0, 0, sha256('deg-cap'), 1024, nowIso, nowIso, 'v262-test');
      const insWord = db.prepare(
        'INSERT INTO echo_words (echo_source_id,word_ord,src_line,t,session,ws,seq,turn,log,role,kind,len,truncated,text,content_hash,content_class)' +
        ' VALUES (?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?)'
      );
      // 造 1 个中心节点 + 20 个不同会话节点，全部共享 2 个相同强实体（如果只做单向 Top-K 而不做无向度数上限，中心节点出度会爆到 20！）
      const hubText = '排查 AlphaWidgetService 与 quantum_router_core 在不同会话中的调用链路异常。';
      insWord.run(sid, 0, 1, nowIso, 'sess-hub', 'ws', 1, 1, 'a.jsonl', 'assistant', 'chat', hubText.length, 0, hubText, sha256('hub'), 'dialogue');
      for (let i = 1; i <= 20; i++) {
        const t = `会话 ${i} 复现 AlphaWidgetService 和 quantum_router_core 的专属参数配置 #${i}。`;
        insWord.run(sid, i, i + 1, nowIso, `sess-leaf-${i}`, 'ws', i, i, 'a.jsonl', 'assistant', 'chat', t.length, 0, t, sha256('leaf' + i), 'dialogue');
      }
    } finally {
      meta.close();
    }

    const metaRo = openMetaStore({ path: metaDbPath, mode: 'readonly' });
    const graph = openMetaStore({ path: graphDbPath, mode: 'readwrite' });
    try {
      const res = buildCoEntityEdges(metaRo.db, graph.db, { coEntityMaxDf: 30, coEntityTopK: 4, maxNodeDegree: 12 });
      assert.equal(res.skipped, false);
      const maxDegRow = graph.db.prepare('SELECT src, COUNT(*) AS deg FROM ge GROUP BY src ORDER BY deg DESC LIMIT 1').get();
      assert.ok(maxDegRow && Number(maxDegRow.deg) <= 12, '任何节点的共现桥出度都必须 <= 12，实际 ' + (maxDegRow && maxDegRow.deg));
    } finally {
      graph.close();
      metaRo.close();
    }
  } finally {
    fs.rmSync(dir, { recursive: true, force: true });
  }
});
