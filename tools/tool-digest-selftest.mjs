// 统一工具摘要协议与全量存量工具注册自检脚本（Design §§8, 10.1, 10.3）
// 运行：node tools/tool-digest-selftest.mjs

import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { ToolRegistry } from '../src/tools/registry.mjs';
import { registerBuiltins } from '../src/tools/builtin.mjs';
import { registerCoderTools } from '../src/harness/coder-tools.mjs';
import { registerJobTools } from '../src/tools/jobs.mjs';
import { registerTodoTools } from '../src/tools/todo.mjs';
import { registerAskTools } from '../src/tools/ask.mjs';
import { registerDelegateTools } from '../src/tools/delegate.mjs';
import { registerWebTools } from '../src/tools/web.mjs';
import { registerToolLogReadTool } from '../src/tools/tool-log-read.mjs';
import { registerSoulToolsBridge } from '../src/harness/soul-tools-bridge.mjs';
import { TOOL_DIGEST_CONTRACT_ERROR, resolveBuiltinToolDigest, validateDigestSpec } from '../src/tools/digest-protocol.mjs';

let pass = 0;
let fail = 0;
const check = (name, ok, detail = '') => {
  if (ok) {
    pass++;
    console.log(`  ✓ ${name}${detail ? '  ' + detail : ''}`);
  } else {
    fail++;
    console.error(`  ✗ ${name}${detail ? '  ' + detail : ''}`);
  }
};

const tmpDir = fs.mkdtempSync(path.join(os.tmpdir(), 'as-digest-selftest-'));
try {
  console.log('\n① 全量生产工具一步到位注册强校验');
  const reg = new ToolRegistry();
  registerBuiltins(reg, { workspace: tmpDir, notify: async () => ({ delivered: true }) });
  registerCoderTools(reg, { workspace: tmpDir });
  registerJobTools(reg, { workspace: tmpDir });
  registerTodoTools(reg, { dataDir: tmpDir });
  registerAskTools(reg, { dataDir: tmpDir });
  registerDelegateTools(reg, { store: {}, loop: {}, config: { workspace: tmpDir } });
  registerWebTools(reg, {});
  registerToolLogReadTool(reg);
  const mockHarnessRuntime = {
    spawnSubtask: async () => ({ ok: true }),
    listSubtasks: () => [],
    steer: () => ({ ok: true }),
    abort: () => ({ ok: true }),
  };
  const bridge = registerSoulToolsBridge(reg, { harnessRuntime: mockHarnessRuntime });

  check('全部生产工具成功注册且通过 digest 强校验', reg.tools.size >= 60, `共 ${reg.tools.size} 个工具`);
  check('42+ 个灵魂 MCP 工具全部注册', bridge.registeredSoulTools.length >= 42, `${bridge.registeredSoulTools.length} 个`);
  check('4 个原生编排工具全部注册', bridge.registeredHarnessTools.length === 4, `${bridge.registeredHarnessTools.length}/4`);
  check('tool_log_read 回读正文不可重复折叠', reg.tools.get('tool_log_read')?.digest?.foldPolicy === 'never');
  check('ask_user 声明 foldPolicy=never', reg.tools.get('ask_user')?.digest?.foldPolicy === 'never');
  check('job_start 声明 foldPolicy=lifecycle', reg.tools.get('job_start')?.digest?.foldPolicy === 'lifecycle');
  check('todo_write 声明 supersedeKey=todo', reg.tools.get('todo_write')?.digest?.supersedeKey === 'todo');

  console.log('\n② 内建插件工具 digest 声明表核验（soul-swarm / agent-committee / dejavu）');
  const pluginChecks = [
    ['swarm_create', 'lifecycle'],
    ['swarm_add', 'lifecycle'],
    ['swarm_status', 'turn-end'],
    ['swarm_read', 'turn-end'],
    ['committee_convene', 'lifecycle'],
    ['committee_plan_dag', 'lifecycle'],
    ['dag_dispatch_node', 'lifecycle'],
    ['committee_status', 'turn-end'],
    ['dejavu_recall', 'turn-end'],
    ['dejavu_status', 'turn-end'],
  ];
  for (const [toolName, expectedPolicy] of pluginChecks) {
    const spec = validateDigestSpec(toolName, resolveBuiltinToolDigest(toolName));
    check(`${toolName} 契约合法`, spec.foldPolicy === expectedPolicy, `kind=${spec.kind}, foldPolicy=${spec.foldPolicy}`);
  }

  console.log('\n③ 违规注册硬拦截与单调哨兵守卫');
  reg.register({ name:'default_digest',handler:()=> 'x' });
  check('省略 digest 时注册兼容的 auto 摘要契约',reg.tools.get('default_digest')?.digest?.kind==='auto');
  let rejectedMissing = false;
  try { reg.register({ name:'illegal_digest',digest:{kind:'invalid-type',foldPolicy:'invalid'},handler: () => 'x' }); }
  catch (e) { rejectedMissing = e && e.code === TOOL_DIGEST_CONTRACT_ERROR; }
  check('无效 digest 声明抛出 TOOL_DIGEST_CONTRACT_ERROR', rejectedMissing);

  const guardHit = await reg.execute('write_file', {
    path: 'a.txt',
    content: '[FOLDED_ARG: 5,000 chars / 100 lines | ref=tool:202612p1:s1#call=c1:args.content]',
  });
  check('单调哨兵守卫拦截 [FOLDED_ARG:] 误写', guardHit.ok === false && guardHit.denied === true);

  bridge.dispose();
  console.log(`\n自检汇总：${pass} 通过 / ${fail} 失败`);
  if (fail > 0) process.exitCode = 1;
} finally {
  fs.rmSync(tmpDir, { recursive: true, force: true });
}
