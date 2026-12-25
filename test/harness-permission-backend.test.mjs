import { describe, it } from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';

import {
  PERMISSION_MODES,
  DEFAULT_PERMISSION_MODE,
  normalizePermissionMode,
  classifyToolAction,
  evaluateToolPermission,
  requestApprovalViaQuestionStore,
  interpretNativeApprovalAnswer,
} from '../src/harness/permission-policy.mjs';
import { createQuestionStore } from '../src/tools/ask.mjs';
import { ToolRegistry } from '../src/tools/registry.mjs';
import { SessionStore } from '../src/session/store.mjs';
import { createHarnessRuntime } from '../src/harness/session-runtime.mjs';
import {
  defaultAntigravityRoots,
  listAntigravityConversations,
} from '../src/migrate/antigravity.mjs';

function makeTmpDir(prefix) {
  return fs.mkdtempSync(path.join(os.tmpdir(), prefix));
}

function cleanupDir(dir) {
  try {
    fs.rmSync(dir, { recursive: true, force: true });
  } catch { /* ignore */ }
}

describe('统一会话权限策略 (permission-policy)', () => {
  it('支持四档标准模式与常见别名归一化', () => {
    assert.deepEqual([...PERMISSION_MODES], ['default', 'accept-edits', 'auto', 'plan']);
    assert.equal(DEFAULT_PERMISSION_MODE, 'default');
    assert.equal(normalizePermissionMode('accept_edits'), 'accept-edits');
    assert.equal(normalizePermissionMode('read-only'), 'plan');
    assert.equal(normalizePermissionMode('yolo'), 'auto');
    assert.equal(normalizePermissionMode('confirm'), 'default');
    assert.equal(normalizePermissionMode('invalid', 'default'), 'default');
  });

  it('按四档准确判定 read / edit / execute 工具权限及本会话同类许可', () => {
    assert.equal(classifyToolAction('read_file'), 'read');
    assert.equal(classifyToolAction('write_file'), 'edit');
    assert.equal(classifyToolAction('run_shell'), 'execute');

    // 只读工具全档位放行
    for (const mode of PERMISSION_MODES) {
      assert.equal(evaluateToolPermission(mode, 'read_file').action, 'allow');
    }

    // plan 模式一律拒绝写与执行
    assert.equal(evaluateToolPermission('plan', 'write_file').action, 'deny');
    assert.equal(evaluateToolPermission('plan', 'run_shell').action, 'deny');

    // default 模式写与执行均需审批；授出同类许可后放行
    assert.equal(evaluateToolPermission('default', 'write_file').action, 'ask');
    assert.equal(evaluateToolPermission('default', 'run_shell').action, 'ask');
    const grants = new Set(['edit']);
    assert.equal(evaluateToolPermission('default', 'write_file', grants).action, 'allow');
    assert.equal(evaluateToolPermission('default', 'run_shell', grants).action, 'ask');

    // accept-edits 自动放行写，执行仍需审批
    assert.equal(evaluateToolPermission('accept-edits', 'write_file').action, 'allow');
    assert.equal(evaluateToolPermission('accept-edits', 'run_shell').action, 'ask');

    // auto 模式写与执行均自动放行
    assert.equal(evaluateToolPermission('auto', 'write_file').action, 'allow');
    assert.equal(evaluateToolPermission('auto', 'run_shell').action, 'allow');
  });

  it('中英文审批回复归一化准确', () => {
    assert.equal(interpretNativeApprovalAnswer('允许一次'), 'allow_once');
    assert.equal(interpretNativeApprovalAnswer('Allow'), 'allow_once');
    assert.equal(interpretNativeApprovalAnswer('本会话允许同类'), 'allow_session');
    assert.equal(interpretNativeApprovalAnswer('always allow'), 'allow_session');
    assert.equal(interpretNativeApprovalAnswer('拒绝'), 'deny');
    assert.equal(interpretNativeApprovalAnswer(''), 'deny');
  });

  it('QuestionStore 审批闭环支持回答放行与中止撤回', async () => {
    const dir = makeTmpDir('soul-qstore-');
    try {
      const qstore = createQuestionStore({ file: path.join(dir, 'questions.json') });
      const events = [];
      const p1 = requestApprovalViaQuestionStore({
        questionStore: qstore,
        sessionId: 'sess-approval-1',
        title: '允许执行命令 echo ok？',
        options: ['允许一次', '本会话允许同类', '拒绝'],
        onEvent: (e) => events.push(e),
      });

      const pending = qstore.digestAll().open;
      assert.equal(pending.length, 1);
      assert.equal(pending[0].stage, 'approval-pending');
      assert.equal(events.some((e) => e.kind === 'approval_request'), true);

      qstore.answer(pending[0].id, '允许一次', 'user');
      const r1 = await p1;
      assert.equal(r1.ok, true);
      assert.equal(r1.decision, 'answered');
      assert.equal(r1.answer, '允许一次');
      assert.equal(events.some((e) => e.kind === 'approval_resolved'), true);

      // AbortSignal 自动撤回待答卡片
      const ac = new AbortController();
      const p2 = requestApprovalViaQuestionStore({
        questionStore: qstore,
        sessionId: 'sess-approval-2',
        title: '将被中止的审批',
        signal: ac.signal,
      });
      assert.equal(qstore.digestAll().open.length, 1);
      ac.abort();
      const r2 = await p2;
      assert.equal(r2.ok, false);
      assert.equal(r2.decision, 'cancelled');
      assert.equal(qstore.digestAll().open.length, 0);
    } finally {
      cleanupDir(dir);
    }
  });
});

describe('通用外部 TurnBackend 注册协议与会话权限透传', () => {
  it('注册外部后端、暴露模型并完整路由 runTurn / permissionMode / reasoningEffort 与注销', async () => {
    const dir = makeTmpDir('soul-turn-backend-');
    try {
      const store = new SessionStore(dir);
      const tools = new ToolRegistry();
      const qstore = createQuestionStore({ file: path.join(dir, 'questions.json') });
      const runtime = createHarnessRuntime({
        loop: {
          async turn() {
            throw new Error('should route to external backend instead of native loop');
          },
        },
        store,
        tools,
        questionStore: qstore,
        config: { harness: { defaultPermissionMode: 'accept-edits' } },
      });

      assert.equal(runtime.getDefaultPermissionMode(), 'accept-edits');

      let capturedCtx = null;
      const disposeBackend = runtime.registerTurnBackend({
        id: 'mock-acp-ext',
        name: 'Mock ACP Backend',
        providerId: 'acp:mock',
        protocol: 'acp',
        listModels: () => [
          {
            provider: 'acp:mock',
            providerName: 'Mock ACP',
            model: 'mock-reasoner-1',
            label: 'Mock Reasoner 1',
            supportsReasoning: true,
            reasoningEfforts: ['low', 'medium', 'high', 'xhigh'],
          },
        ],
        async runTurn(ctx) {
          capturedCtx = ctx;
          ctx.onEvent({ kind: 'text_delta', text: 'mock-acp-ok' });
          return { ok: true, text: 'mock-acp-ok', steps: 1 };
        },
      });

      const extModels = runtime.listExternalModels();
      assert.equal(extModels.length, 1);
      assert.equal(extModels[0].id, 'mock-reasoner-1');
      assert.equal(extModels[0].name, 'Mock Reasoner 1');
      assert.equal(extModels[0].supportsReasoning, true);
      assert.deepEqual(extModels[0].reasoningEfforts, ['low', 'medium', 'high', 'xhigh']);

      const sid = store.create(dir, null, { id: 'sess-ext-1' }).id;
      runtime.setSessionModelConfig(sid, {
        provider: 'acp:mock',
        model: 'mock-reasoner-1',
        reasoningEffort: 'xhigh',
        permissionMode: 'plan',
      });

      const cfg = runtime.getSessionModelConfig(sid);
      assert.equal(cfg.provider, 'acp:mock');
      assert.equal(cfg.model, 'mock-reasoner-1');
      // providers.mjs 已将 xhigh 纳入 6 档标准推理等级（CUSTOM_REASONING_EFFORT_LEVELS），全链路原样透传 xhigh
      assert.equal(cfg.reasoningEffort, 'xhigh');
      assert.equal(cfg.permissionMode, 'plan');

      const seen = [];
      const res = await runtime.runTurn(sid, '测试外部后端', {
        onEvent: (ev) => seen.push(ev),
      });

      assert.equal(res.ok, true);
      assert.equal(res.text, 'mock-acp-ok');
      assert.equal(capturedCtx.provider, 'acp:mock');
      assert.equal(capturedCtx.model, 'mock-reasoner-1');
      assert.equal(capturedCtx.reasoningEffort, 'xhigh');
      assert.equal(capturedCtx.permissionMode, 'plan');
      assert.equal(seen.some((e) => e.kind === 'text_delta' && e.text === 'mock-acp-ok'), true);

      // 注销后模型与后端全部清空
      disposeBackend();
      assert.equal(runtime.listExternalModels().length, 0);
      assert.equal(runtime.findTurnBackend('acp:mock'), null);
    } finally {
      cleanupDir(dir);
    }
  });
});

describe('Antigravity 迁移扫描双根目录支持', () => {
  it('defaultAntigravityRoots 包含桌面端与 CLI 双目录且 listAntigravityConversations 接受数组根', () => {
    const roots = defaultAntigravityRoots();
    assert.ok(Array.isArray(roots) && roots.length >= 2);
    const dir = makeTmpDir('soul-agy-scan-');
    try {
      const res = listAntigravityConversations([dir, path.join(dir, 'missing-dir')]);
      assert.ok(res && Array.isArray(res.conversations));
    } finally {
      cleanupDir(dir);
    }
  });
});
