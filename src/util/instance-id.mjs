// src/util/instance-id.mjs —— 本机稳定实例 ID（记忆同步 agent-soul-memsync/v1 第 1 节）
// ============================================================================
// ★ 存放：<dataDir>/instance-id.json，内容 {"instanceId":"<32 位小写十六进制>","createdAt":"<ISO>"}。
// ★ 第一次用到时生成（随机 128 位），之后不再改；写法是「临时文件 + rename」的原子写，
//   并且用 'wx' 独占创建临时文件 —— 两个进程同时首启，后 rename 的那个会先读到已有文件就放弃。
// ★ 只读部署（AGENT_SOUL_READONLY）不生成：返回 null，由调用方决定怎么报。
// ★ 不进方舟、不进导出包：方舟只打包 mo_ledger / 宪章索引 / 图桥边 / 脱敏配置四样载荷，
//   从不拷 dataDir 下的文件（见 src/organs/soul-ark.mjs exportSoulArk 的 payloadFiles）。
//   否则还原到另一台机器上，就会冒充原来的实例。

import crypto from 'node:crypto';
import fs from 'node:fs';
import path from 'node:path';
import { readonlyEnabled } from '../security/write-manifest.mjs';

export const INSTANCE_ID_FILE = 'instance-id.json';
export const INSTANCE_ID_RE = /^[0-9a-f]{32}$/;

export function instanceIdPath(dataDir) {
  return path.join(String(dataDir || ''), INSTANCE_ID_FILE);
}

/** 只读：文件里有合法 ID 就返回，没有 / 坏了返回 null（绝不在这里写盘）。 */
export function readInstanceId(dataDir) {
  if (!dataDir) return null;
  try {
    const j = JSON.parse(fs.readFileSync(instanceIdPath(dataDir), 'utf8').replace(/^\ufeff/, ''));
    const id = j && typeof j.instanceId === 'string' ? j.instanceId : '';
    return INSTANCE_ID_RE.test(id) ? id : null;
  } catch {
    return null;
  }
}

/**
 * 取本机实例 ID；没有就生成一次。
 * @param {string} dataDir
 * @param {{ create?: boolean }} [opts] create=false 时只读不生成
 * @returns {string|null} 只读部署 / 没有 dataDir / 写不进去时为 null
 */
export function getInstanceId(dataDir, { create = true } = {}) {
  const existing = readInstanceId(dataDir);
  if (existing) return existing;
  if (!dataDir || !create || readonlyEnabled()) return null;
  const file = instanceIdPath(dataDir);
  // ★ 文件存在但内容坏了：不覆盖（那可能是别人正在写，或是需要人看一眼的损坏），只报 null。
  if (fs.existsSync(file)) return null;
  const id = crypto.randomBytes(16).toString('hex');
  const body = JSON.stringify({ instanceId: id, createdAt: new Date().toISOString() }, null, 2) + '\n';
  const tmp = file + '.tmp-' + process.pid + '-' + crypto.randomBytes(3).toString('hex');
  try {
    fs.mkdirSync(path.dirname(file), { recursive: true });
    fs.writeFileSync(tmp, body, { flag: 'wx', mode: 0o600 });
    // 再看一眼：并发首启时别人可能已经落盘了，以先落盘的为准
    const raced = readInstanceId(dataDir);
    if (raced) { try { fs.unlinkSync(tmp); } catch {} return raced; }
    fs.renameSync(tmp, file);
  } catch {
    try { fs.unlinkSync(tmp); } catch {}
    return readInstanceId(dataDir);
  }
  return readInstanceId(dataDir);
}
