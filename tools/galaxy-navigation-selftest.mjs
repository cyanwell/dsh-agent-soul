// tools/galaxy-navigation-selftest.mjs —— AgentSoul v4 1.5.0 星系与灵境双舞台导航契约自检
import assert from 'node:assert/strict';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { execFileSync } from 'node:child_process';
import { fileURLToPath } from 'node:url';

const HERE = path.dirname(fileURLToPath(import.meta.url));
const WEB = path.resolve(HERE, '..', 'src', 'web');

const galaxyHtml = fs.readFileSync(path.join(WEB, 'galaxy.html'), 'utf8');
const live2dJs = fs.readFileSync(path.join(WEB, 'shared', 'live2d-stage.js'), 'utf8');
const apiJs = fs.readFileSync(path.join(WEB, 'shared', 'api.js'), 'utf8');
const manifest = JSON.parse(fs.readFileSync(path.join(WEB, 'avatars', 'default', 'manifest.json'), 'utf8'));

let assertionCount = 0;
function check(cond, msg) {
  assert.ok(cond, msg);
  assertionCount += 1;
}

// 1. 六维星系画布 + 灵境 Live2D 双舞台容器与一镜到底切换控件
check(galaxyHtml.includes('id="galaxy-canvas"'), 'galaxy.html 必须包含星系主画布 #galaxy-canvas');
check(galaxyHtml.includes('live2d-stage.js'), 'galaxy.html 必须加载共享 Live2D 舞台引擎');
for (const dim of ['echo', 'vital', 'capability', 'archive', 'ops', 'events']) {
  check(galaxyHtml.includes(dim), 'galaxy.html 必须包含六维分区键：' + dim);
}

// 2. 9 态全动 Live2D 资产与交互热点
for (const pose of ['base', 'eyesClosed', 'mouthOpen', 'alert', 'happy', 'think', 'focus', 'butterfly', 'sleepy']) {
  check(typeof manifest.layers?.[pose] === 'string', 'default manifest 必须声明图层：' + pose);
  check(fs.existsSync(path.join(WEB, 'avatars', 'default', manifest.layers[pose])), '立绘文件必须存在：' + pose);
}
check(live2dJs.includes('headpat') || live2dJs.includes('shy'), 'live2d-stage.js 必须支持摸头害羞交互');
check(live2dJs.includes('triggerFederationButterfly'), 'live2d-stage.js 必须支持联邦蝶讯动画');

// 3. P1 严格区分「已连接控制通道」与「仅检测到本机安装」
check(galaxyHtml.includes('renderHarnessStatusBadge') || galaxyHtml.includes('未连控制通道'), 'galaxy.html 必须严格区分已连接与仅本机已安装');

// 4. 关键只读数据接口与安全转义
check(galaxyHtml.includes('/api/status') && galaxyHtml.includes('/api/overview'), 'galaxy.html 必须接入 /api/status 与 /api/overview');
check(galaxyHtml.includes('escapeHtml'), 'galaxy.html 必须使用 escapeHtml 防御 XSS');
check(apiJs.includes('export function formatTime'), 'shared/api.js 必须导出 formatTime');

// 5. 内联 <script type="module"> 零 SyntaxError 校验
const scripts = [...galaxyHtml.matchAll(/<script\s+type="module">([\s\S]*?)<\/script>/g)];
check(scripts.length >= 1, 'galaxy.html 必须包含至少一个 type="module" 脚本块');
const tmpDir = fs.mkdtempSync(path.join(os.tmpdir(), 'galaxy-nav-check-'));
try {
  for (let i = 0; i < scripts.length; i++) {
    const f = path.join(tmpDir, `galaxy-mod-${i}.mjs`);
    fs.writeFileSync(f, scripts[i][1], 'utf8');
    execFileSync(process.execPath, ['--check', f], { stdio: 'pipe' });
    assertionCount += 1;
  }
} finally {
  fs.rmSync(tmpDir, { recursive: true, force: true });
}

console.log(`PASS galaxy-navigation-selftest (${assertionCount} assertions verified)`);
