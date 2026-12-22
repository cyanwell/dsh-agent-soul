import { parentPort } from 'node:worker_threads';
import { runGenesisLab } from './genesis-lab.mjs';

if (parentPort) parentPort.postMessage(await runGenesisLab());
