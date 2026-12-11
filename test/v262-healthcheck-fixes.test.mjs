import test from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { execFileSync } from 'node:child_process';
import { fileURLToPath, pathToFileURL } from 'node:url';

import { DEFAULTS, loadConfig } from '../src/config.mjs';
import { PersonaLayer, TIER } from '../src/persona/layer.mjs';
import {
  DEFAULT_LOG_MAX_BYTES,
  rotateLogIfNeeded,
  appendWithRotate,
} from '../src/util/fs-watch.mjs';
import { installLoopStallProbe } from '../src/util/core-guard.mjs';

const HERE = path.dirname(fileURLToPath(import.meta.url));
const REPO_ROOT = path.resolve(HERE, '..');

function makeTempDir(prefix) {
  return fs.mkdtempSync(path.join(os.tmpdir(), prefix));
}

function runNodeInline(code, env) {
  return execFileSync(process.execPath, ['--input-type=module', '-e', code], {
    cwd: REPO_ROOT,
    env: { ...process.env, ...env },
    encoding: 'utf8',
    timeout: 20_000,
  });
}

test('缺陷1：config.json 中 persona.files=[] 时，soul_persona 经 personaFilesOf 正常加载非 0 文件', () => {
  const root = makeTempDir('as-hc-persona-');
  try {
    const appDir = path.join(root, 'app');
    const soulDir = path.join(root, 'soul');
    const homeDir = path.join(root, 'home');
    const dataDir = path.join(appDir, 'data');
    fs.mkdirSync(appDir, { recursive: true });
    fs.mkdirSync(soulDir, { recursive: true });
    fs.mkdirSync(homeDir, { recursive: true });
    fs.mkdirSync(dataDir, { recursive: true });

    const selfPath = path.join(root, 'SELF.md');
    fs.writeFileSync(selfPath, '# SELF_MARKER\nCore identity body.\n', 'utf8');
    fs.writeFileSync(path.join(soulDir, 'AGENTS.md'), '# WORKSPACE_AGENTS_MARKER\nWorkspace rules.\n', 'utf8');
    fs.writeFileSync(path.join(homeDir, 'AGENTS.md'), '# GLOBAL_AGENTS_MARKER\nGlobal rules.\n', 'utf8');

    fs.writeFileSync(
      path.join(appDir, 'config.json'),
      JSON.stringify({
        dataDir,
        workspace: appDir,
        persona: { files: [] },
      }, null, 2),
      'utf8',
    );

    const mcpToolsUrl = pathToFileURL(path.join(REPO_ROOT, 'src/adapters/mcp-tools.mjs')).href;
    const stdout = runNodeInline(
      `
      import { callTool, closeStore } from ${JSON.stringify(mcpToolsUrl)};
      const out = await callTool('soul_persona', {});
      closeStore();
      console.log(JSON.stringify({ out }));
      `,
      {
        AGENT_SOUL_HOME: appDir,
        AGENT_SOUL_SELF_MD: selfPath,
        AGENT_SOUL_SOUL_ROOT: soulDir,
        AGENT_SOUL_DSH_HOME: homeDir,
        AGENT_SOUL_DEV_PATHS_FILE: path.join(root, 'nonexistent-dev-paths.json'),
      },
    );

    const parsed = JSON.parse(stdout.trim().split('\n').pop());
    const text = parsed.out;
    assert.match(text, /已装 3 个文件/, `应加载 3 个自动发现的人格文件，实际输出:\n${text}`);
    assert.match(text, /预算 100000B/, `默认预算应为 100000B，实际输出:\n${text}`);
    assert.ok(text.includes('SELF_MARKER'), '应包含 SELF.md 内容');
    assert.ok(text.includes('WORKSPACE_AGENTS_MARKER'), '应包含工作区 AGENTS.md 内容');
    assert.ok(text.includes('GLOBAL_AGENTS_MARKER'), '应包含全局 AGENTS.md 内容');
    assert.ok(!text.includes('裁掉:'), '不应误裁剪人格文件');
  } finally {
    fs.rmSync(root, { recursive: true, force: true });
  }
});

test('缺陷2：人格层默认预算统一抬升至 100000B，可完整容纳 ~85KB 四份人格不误裁', () => {
  assert.equal(DEFAULTS.persona.budget, 100000, 'DEFAULTS.persona.budget 应为 100000');

  const releaseCfg = JSON.parse(
    fs.readFileSync(path.join(REPO_ROOT, 'config.release.json'), 'utf8'),
  );
  assert.equal(releaseCfg.persona.budget, 100000, 'config.release.json persona.budget 应为 100000');

  const layer = new PersonaLayer();
  assert.equal(layer.budget, 100000, 'PersonaLayer 默认构造函数预算应为 100000');

  const dir = makeTempDir('as-hc-budget-');
  try {
    const cfgPath = path.join(dir, 'config.json');
    fs.writeFileSync(cfgPath, JSON.stringify({ persona: { files: [] } }), 'utf8');
    const loadedCfg = loadConfig(cfgPath);
    assert.equal(loadedCfg.persona.budget, 100000, 'loadConfig 未覆盖 budget 时应默认 100000');

    // 构造 4 份总计 ~85KB（超过旧 80KB 阈值，低于新 100KB 阈值）的人格文件
    const specs = [
      { file: 'charter.md', tier: TIER.CORE, name: '我是谁', size: 12_000 },
      { file: 'SELF.md', tier: TIER.CORE, name: 'SELF', size: 12_000 },
      { file: 'AGENTS-global.md', tier: TIER.WORK, name: 'AGENTS(全局)', size: 42_000 },
      { file: 'AGENTS-ws.md', tier: TIER.WORK, name: 'AGENTS(工作区)', size: 19_000 },
    ];
    for (const s of specs) {
      fs.writeFileSync(path.join(dir, s.file), 'A'.repeat(s.size), 'utf8');
    }

    const r = layer.load(
      specs.map((s) => ({ path: path.join(dir, s.file), tier: s.tier, name: s.name })),
      { root: dir },
    );
    const out = layer.render();
    assert.equal(r.loaded, 4);
    assert.equal(out.budget, 100000);
    assert.ok(out.used > 80000 && out.used <= 100000, `总字节应在 80KB..100KB 间，实际 ${out.used}`);
    assert.deepEqual(out.dropped, [], '85KB 四份人格在 100KB 预算下不应裁掉任何文件');
  } finally {
    fs.rmSync(dir, { recursive: true, force: true });
  }
});

test('缺陷3a：appendWithRotate / rotateLogIfNeeded 超阈值滚动 .1、覆盖旧 .1 且不静默吞错', () => {
  assert.equal(DEFAULT_LOG_MAX_BYTES, 2 * 1024 * 1024, '默认日志轮转上限应为 2 MB');

  const dir = makeTempDir('as-hc-rotate-');
  try {
    const logPath = path.join(dir, 'fs-slow.log');
    const backupPath = logPath + '.1';

    // 写入两条未超 500B 阈值的记录
    const r1 = appendWithRotate(logPath, 'L1:' + 'x'.repeat(200) + '\n', { maxBytes: 500 });
    assert.equal(r1.ok, true);
    assert.equal(r1.rotated, false);
    assert.equal(fs.existsSync(backupPath), false);

    const r2 = appendWithRotate(logPath, 'L2:' + 'y'.repeat(200) + '\n', { maxBytes: 500 });
    assert.equal(r2.ok, true);
    assert.equal(r2.rotated, false);

    // 第三条使总大小 > 500B → 触发第一次滚动（L1+L2 进入 .1，新文件只含 L3）
    const r3 = appendWithRotate(logPath, 'L3:' + 'z'.repeat(200) + '\n', { maxBytes: 500 });
    assert.equal(r3.ok, true);
    assert.equal(r3.rotated, true);
    assert.equal(fs.existsSync(backupPath), true);
    const bak1 = fs.readFileSync(backupPath, 'utf8');
    const cur1 = fs.readFileSync(logPath, 'utf8');
    assert.ok(bak1.includes('L1:') && bak1.includes('L2:'), '.1 应保留滚动前的旧内容');
    assert.ok(cur1.includes('L3:') && !cur1.includes('L1:'), '新日志应只包含滚动后新写入的内容');

    // 再写两条触发第二次滚动 → 覆盖旧 .1，不产生 .2
    appendWithRotate(logPath, 'L4:' + 'w'.repeat(200) + '\n', { maxBytes: 500 });
    const r5 = appendWithRotate(logPath, 'L5:' + 'q'.repeat(200) + '\n', { maxBytes: 500 });
    assert.equal(r5.ok, true);
    assert.equal(r5.rotated, true);
    const bak2 = fs.readFileSync(backupPath, 'utf8');
    const cur2 = fs.readFileSync(logPath, 'utf8');
    assert.ok(bak2.includes('L3:') && bak2.includes('L4:') && !bak2.includes('L1:'), '旧 .1 应被覆盖');
    assert.ok(cur2.includes('L5:') && !cur2.includes('L3:'));
    assert.equal(fs.existsSync(logPath + '.2'), false, '最多保留 2 份（.log 与 .log.1），不得生成 .2');

    // 轮转失败路径：绝不静默丢错，也不抛异常阻塞调用方
    const errors = [];
    const rotFail = rotateLogIfNeeded(logPath, {
      maxBytes: 10,
      _renameSync: () => {
        const err = new Error('simulated EBUSY');
        err.code = 'EBUSY';
        throw err;
      },
      onError: (err, stage) => errors.push({ stage, code: err.code, msg: err.message }),
    });
    assert.equal(rotFail.rotated, false);
    assert.equal(rotFail.error?.code, 'EBUSY');
    assert.equal(errors.length, 1);
    assert.equal(errors[0].stage, 'rotate');
  } finally {
    fs.rmSync(dir, { recursive: true, force: true });
  }
});

test('缺陷3b：installFsWatch 真实写入 fs-slow.log 超阈值自动滚动 .1 且无探针自激', () => {
  const dir = makeTempDir('as-hc-fswatch-');
  try {
    const logPath = path.join(dir, 'fs-slow.log');
    const probeTarget = path.join(dir, 'payload.txt');
    fs.writeFileSync(logPath, 'OLD_SLOW_ENTRY_' + '0'.repeat(600) + '\n', 'utf8');
    fs.writeFileSync(probeTarget, 'hello-fs-watch\n', 'utf8');

    const fsWatchUrl = pathToFileURL(path.join(REPO_ROOT, 'src/util/fs-watch.mjs')).href;
    const stdout = runNodeInline(
      `
      import fs from 'node:fs';
      import { installFsWatch } from ${JSON.stringify(fsWatchUrl)};
      const res = installFsWatch({
        logFile: ${JSON.stringify(logPath)},
        thresholdMs: 0.0001,
        maxBytes: 512,
      });
      fs.readFileSync(${JSON.stringify(probeTarget)}, 'utf8');
      console.log(JSON.stringify(res));
      `,
      {},
    );

    const res = JSON.parse(stdout.trim().split('\n').pop());
    assert.equal(res.installed, true);
    assert.equal(res.maxBytes, 512);
    assert.equal(fs.existsSync(logPath + '.1'), true, 'fs-slow.log 应已滚动为 fs-slow.log.1');
    const bak = fs.readFileSync(logPath + '.1', 'utf8');
    const cur = fs.readFileSync(logPath, 'utf8');
    assert.ok(bak.includes('OLD_SLOW_ENTRY_'), '旧内容应完整保存在 .1');
    assert.ok(cur.includes('payload.txt'), '新 fs-slow.log 应记录业务读取');
    assert.ok(!cur.includes('fs-slow.log'), 'fs-slow.log 不得记录自身（零探针自激）');
  } finally {
    fs.rmSync(dir, { recursive: true, force: true });
  }
});

test('缺陷3c：installLoopStallProbe 真实写入 loop-stall.log 超阈值自动滚动 .1', async () => {
  const dir = makeTempDir('as-hc-stall-');
  let probe = null;
  try {
    const logPath = path.join(dir, 'loop-stall.log');
    fs.writeFileSync(logPath, 'OLD_STALL_ENTRY_' + '1'.repeat(600) + '\n', 'utf8');

    probe = installLoopStallProbe({
      logFile: logPath,
      thresholdMs: 25,
      sampleMs: 10,
      maxBytes: 512,
      phase: 'test-stall',
    });
    assert.equal(probe.maxBytes, 512);

    // 制造一次 ~70ms 同步阻塞，触发 loop-stall 探针写盘并滚动
    const end = Date.now() + 70;
    while (Date.now() < end) { /* busy wait */ }

    await new Promise((r) => setTimeout(r, 40));

    assert.equal(fs.existsSync(logPath + '.1'), true, 'loop-stall.log 应已滚动为 loop-stall.log.1');
    const bak = fs.readFileSync(logPath + '.1', 'utf8');
    const cur = fs.readFileSync(logPath, 'utf8').trim();
    assert.ok(bak.includes('OLD_STALL_ENTRY_'), '旧卡顿日志应保存在 .1');
    assert.ok(cur.length > 0, '滚动后的新 loop-stall.log 应写入新卡顿行');
    const rec = JSON.parse(cur.split('\n')[0]);
    assert.equal(rec.phase, 'test-stall');
    assert.ok(rec.stallMs > 25, `stallMs 应大于阈值 25，实际 ${rec.stallMs}`);
  } finally {
    if (probe && probe.timer) clearInterval(probe.timer);
    if (probe && probe.state && probe.state.gcObserver) {
      try { probe.state.gcObserver.disconnect(); } catch { /* ignore */ }
    }
    fs.rmSync(dir, { recursive: true, force: true });
  }
});
