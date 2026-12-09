import test from 'node:test';
import assert from 'node:assert/strict';
import { Host } from '../src/hpa/host.mjs';
import { ERROR_CODES } from '../src/hpa/contract.mjs';

test('HPA hot-reload: 原地 reload 与版本升级替换工具', async () => {
  const host = new Host();
  let v1Deactivated = false;

  host.register({
    id: 'demo-hot',
    name: 'Demo Hot',
    version: '1.0.0',
    capabilities: ['tool'],
    activate(ctx) {
      ctx.registerTool({ name: 'demo.ping', description: 'v1', handler: async () => ({ v: 1 }) });
    },
    deactivate() {
      v1Deactivated = true;
    },
  });

  const act1 = await host.activate('demo-hot');
  assert.equal(act1.ok, true);
  assert.deepEqual((await host.invokeTool('demo.ping')).value, { v: 1 });

  // 原地 reload（不传新描述符）
  const rel1 = await host.reload('demo-hot');
  assert.equal(rel1.ok, true);
  assert.equal(v1Deactivated, true);
  assert.deepEqual((await host.invokeTool('demo.ping')).value, { v: 1 });

  // 升级到 v2.0.0
  const rel2 = await host.reload('demo-hot', {
    id: 'demo-hot',
    name: 'Demo Hot',
    version: '2.0.0',
    capabilities: ['tool'],
    activate(ctx) {
      ctx.registerTool({ name: 'demo.pong', description: 'v2', handler: async () => ({ v: 2 }) });
    },
  });
  assert.equal(rel2.ok, true);
  assert.equal(rel2.version, '2.0.0');

  // 旧工具已清理，新工具可用
  const oldCall = await host.invokeTool('demo.ping');
  assert.equal(oldCall.ok, false);
  assert.equal(oldCall.code, ERROR_CODES.TOOL_NOT_FOUND);
  assert.deepEqual((await host.invokeTool('demo.pong')).value, { v: 2 });
});

test('HPA hot-reload: 新版本激活失败时自动回滚到旧版本', async () => {
  const host = new Host();

  host.register({
    id: 'demo-rollback',
    name: 'Demo Rollback',
    version: '1.0.0',
    capabilities: ['tool'],
    activate(ctx) {
      ctx.registerTool({ name: 'demo.safe', description: 'safe', handler: async () => 'ok' });
    },
  });
  await host.activate('demo-rollback');

  const rel = await host.reload('demo-rollback', {
    id: 'demo-rollback',
    name: 'Demo Rollback',
    version: '2.0.0',
    activate() {
      throw new Error('boom in v2');
    },
  });

  assert.equal(rel.ok, false);
  assert.equal(rel.rolledBack, true);

  // 旧版本已自动恢复
  const call = await host.invokeTool('demo.safe');
  assert.equal(call.ok, true);
  assert.equal(call.value, 'ok');
});

test('HPA store hooks: 未注册返回 SERVICE_UNAVAILABLE，注册后完整支持 install/upgrade/uninstall', async () => {
  const host = new Host();
  const missing = await host.installPlugin({ pkg: 'demo-store' });
  assert.equal(missing.ok, false);
  assert.equal(missing.code, ERROR_CODES.SERVICE_UNAVAILABLE);

  const uninstalled = [];
  host.registerStoreProvider({
    async verify(spec) {
      return spec && spec.blocked ? { ok: false, code: 'E_BLOCKED', message: 'blocked' } : { ok: true };
    },
    async install() {
      return {
        descriptor: {
          id: 'demo-store',
          name: 'Store Plugin',
          version: '1.0.0',
          capabilities: ['tool'],
          activate(ctx) {
            ctx.registerTool({ name: 'store.hello', description: 'hi', handler: async () => 'v1' });
          },
        },
      };
    },
    async upgrade(id) {
      return {
        descriptor: {
          id,
          name: 'Store Plugin',
          version: '1.1.0',
          capabilities: ['tool'],
          activate(ctx) {
            ctx.registerTool({ name: 'store.hello', description: 'hi', handler: async () => 'v1.1' });
          },
        },
      };
    },
    async uninstall(id) {
      uninstalled.push(id);
      return { ok: true };
    },
  });

  const blocked = await host.installPlugin({ blocked: true });
  assert.equal(blocked.ok, false);
  assert.equal(blocked.code, 'E_BLOCKED');

  const inst = await host.installPlugin({ pkg: 'demo-store' });
  assert.equal(inst.ok, true);
  assert.equal((await host.invokeTool('store.hello')).value, 'v1');

  const upg = await host.upgradePlugin('demo-store', { version: '1.1.0' });
  assert.equal(upg.ok, true);
  assert.equal((await host.invokeTool('store.hello')).value, 'v1.1');

  const uninst = await host.uninstallPlugin('demo-store');
  assert.equal(uninst.ok, true);
  assert.deepEqual(uninstalled, ['demo-store']);
  assert.equal(host.registry.get('demo-store'), null);
});
