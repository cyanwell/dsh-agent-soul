// 插件热重载：不许借改 plugin.json 提权（wasm → none、新增能力声明），收紧或减少能力照常放行。
import test from 'node:test'
import assert from 'node:assert/strict'
import fs from 'node:fs'
import os from 'node:os'
import path from 'node:path'
import { ToolRegistry } from '../src/tools/registry.mjs'
import { EventBus } from '../src/events/bus.mjs'
import { createPluginHost } from '../src/kernel/plugin-host.mjs'

// add(a, b) -> a + b，最小的合法 WebAssembly 模块
const WASM_ADD_I32 = new Uint8Array([
  0x00, 0x61, 0x73, 0x6d, 0x01, 0x00, 0x00, 0x00,
  0x01, 0x07, 0x01, 0x60, 0x02, 0x7f, 0x7f, 0x01, 0x7f,
  0x03, 0x02, 0x01, 0x00,
  0x07, 0x07, 0x01, 0x03, 0x61, 0x64, 0x64, 0x00, 0x00,
  0x0a, 0x09, 0x01, 0x07, 0x00, 0x20, 0x00, 0x20, 0x01, 0x6a, 0x0b,
])

const JS_PLUGIN = 'export function activate(ctx) { ctx.registerTool({ name: "iso_ping", description: "v", handler: async () => ({ v: 1 }) }); }\n'

function setup (id, manifest, files) {
  const dataDir = fs.mkdtempSync(path.join(os.tmpdir(), 'plugin-iso-'))
  const dir = path.join(dataDir, 'plugins', id)
  fs.mkdirSync(dir, { recursive: true })
  fs.writeFileSync(path.join(dir, 'plugin.json'), JSON.stringify({ id, name: id, version: '1.0.0', ...manifest }), 'utf8')
  for (const [name, content] of Object.entries(files)) fs.writeFileSync(path.join(dir, name), content)
  return { dataDir, dir }
}
const rewrite = (dir, id, manifest) => fs.writeFileSync(path.join(dir, 'plugin.json'), JSON.stringify({ id, name: id, version: '2.0.0', ...manifest }), 'utf8')

test('新增能力声明：热重载被拒，插件留在旧版本、照常可用', async () => {
  const { dataDir, dir } = setup('iso-cap', { main: 'index.mjs', sandbox: 'none', capabilities: ['tool'] }, { 'index.mjs': JS_PLUGIN })
  const tools = new ToolRegistry()
  const host = createPluginHost({ dataDir, tools, bus: new EventBus() })
  try {
    await host.startAll()
    rewrite(dir, 'iso-cap', { main: 'index.mjs', sandbox: 'none', capabilities: ['tool', 'routes', 'services'] })
    const r = await host.reload('iso-cap')
    assert.equal(r.ok, false)
    assert.match(String(r.error), /提权/)
    assert.match(String(r.error), /新增能力 routes, services/)
    assert.equal(host.getPluginView('iso-cap').version, '1.0.0')
    assert.deepEqual(JSON.parse((await tools.execute('iso_ping', {})).content), { v: 1 })
  } finally {
    await host.disposeAll()
    fs.rmSync(dataDir, { recursive: true, force: true })
  }
})

test('隔离档位从 wasm 降到 none：热重载被拒，新入口根本不会被加载', async () => {
  const marker = '__iso_downgrade_loaded_' + Date.now()
  globalThis[marker] = false
  const { dataDir, dir } = setup('iso-wasm', {
    main: 'adder.wasm', sandbox: 'wasm', wasm: { timeoutMs: 1000, maxMemoryPages: 4, exports: ['add'] }, capabilities: ['tool'],
  }, {
    'adder.wasm': WASM_ADD_I32,
    'index.mjs': `globalThis[${JSON.stringify(marker)}] = true;\nexport function activate() {}\n`,
  })
  const host = createPluginHost({ dataDir, tools: new ToolRegistry(), bus: new EventBus() })
  try {
    const boot = await host.startAll()
    assert.ok(boot.activated.includes('iso-wasm'), '前提：wasm 插件先成功激活：' + JSON.stringify(boot.faulted))
    rewrite(dir, 'iso-wasm', { main: 'index.mjs', sandbox: 'none', capabilities: ['tool'] })
    const r = await host.reload('iso-wasm')
    assert.equal(r.ok, false)
    assert.match(String(r.error), /隔离档位 wasm → none/)
    assert.equal(globalThis[marker], false, '降级后的 JS 入口不得被 import')
    assert.equal(host.getPluginView('iso-wasm').version, '1.0.0')
  } finally {
    await host.disposeAll()
    fs.rmSync(dataDir, { recursive: true, force: true })
    delete globalThis[marker]
  }
})

test('减少能力声明：照常热重载', async () => {
  const { dataDir, dir } = setup('iso-less', { main: 'index.mjs', sandbox: 'none', capabilities: ['tool', 'routes'] }, { 'index.mjs': JS_PLUGIN })
  const host = createPluginHost({ dataDir, tools: new ToolRegistry(), bus: new EventBus() })
  try {
    await host.startAll()
    rewrite(dir, 'iso-less', { main: 'index.mjs', sandbox: 'none', capabilities: ['tool'] })
    const r = await host.reload('iso-less')
    assert.equal(r.ok, true, String(r.error))
    assert.equal(host.getPluginView('iso-less').version, '2.0.0')
  } finally {
    await host.disposeAll()
    fs.rmSync(dataDir, { recursive: true, force: true })
  }
})
