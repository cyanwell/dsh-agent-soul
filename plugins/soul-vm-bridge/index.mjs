import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath, pathToFileURL } from 'node:url';

const __dirname = path.dirname(fileURLToPath(import.meta.url));

async function loadVmToolsModule() {
  const root = path.resolve(__dirname, '../..');
  const cands = [path.join(root, 'src/vm/tools.mjs')];
  try {
    const ver = fs.readFileSync(path.join(root, 'app/current.txt'), 'utf8').trim();
    if (ver && !/[\\/]|\.\./.test(ver)) {
      cands.push(path.join(root, 'app', ver, 'src/vm/tools.mjs'));
    }
  } catch { /* ignore */ }
  for (const c of cands) {
    if (fs.existsSync(c)) return import(pathToFileURL(c).href);
  }
  throw new Error('未找到 Soul VM 核心模块 src/vm/tools.mjs');
}

export default {
  id: 'soul-vm-bridge',
  name: 'Soul VM 操控桥接插件',
  version: '1.1.0',
  capabilities: ['tool'],
  async activate(ctx) {
    const { createSoulVmTools } = await loadVmToolsModule();
    const dataDir = (ctx && ctx.dataDir) || process.env.AGENT_SOUL_DATA || path.resolve(__dirname, '../../data');
    const tools = createSoulVmTools(dataDir);

    if (ctx && typeof ctx.registerTool === 'function') {
      for (const t of tools) {
        await ctx.registerTool(t);
      }
    }
  },
};
