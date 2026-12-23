import path from 'node:path';
import { startResearch } from '../src/memory/genesis-scheduler.mjs';
import { createResearch } from '../src/memory/genesis-research.mjs';
const [, , flag, dir] = process.argv;
if (flag !== '--data-dir' || !dir || !path.isAbsolute(dir) || process.platform !== 'win32') {
  throw new Error('Windows: node tools/genesis-research.mjs --data-dir <absolute data directory>');
}
const state = createResearch(dir).state();
if (!state.enabled || state.mode !== 'independent') throw new Error('请先在观测台授权独立研究模式');
const stop = startResearch(dir, { independent:true });
process.once('SIGINT', stop);
process.once('SIGTERM', stop);
console.log('独立研究进程已启动。仅在接通电源时处理已确认的课题，Ctrl+C 停止。');
