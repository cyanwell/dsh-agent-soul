// A read source is selected before the query, never because another source
// returned no matches. A retired JSONL must not become authoritative again.
import fs from 'node:fs';
import path from 'node:path';
import { resolveEchoDb } from '../db/meta-path.mjs';
import { createLedgerService } from './ledger-service.mjs';

export function ledgerFiles(config = {}) {
  const cfg = config || {};
  return [...new Set([cfg.ledger?.file, cfg.integrations?.ledgerFile,
    cfg.soul?.root && path.join(cfg.soul.root,'02-墨.jsonl'),
    cfg.dataDir && path.join(cfg.dataDir,'ledger.jsonl')]
    .filter(x => typeof x === 'string' && x.trim()).map(x => path.resolve(x)))];
}

// Do not mix a process-global service for another configured workspace into
// this request. Explicitly injected in-memory services are allowed in tests.
export function ledgerReadSource(config, opts = {}) {
  const cfg = config || {};
  if (cfg.ledger?.enabled === false) return {backend:'disabled', why:'账本已停用'};
  const dbPath = resolveEchoDb(cfg);
  const svc = opts.ledgerService ?? globalThis.__ledgerService;
  const compatible = svc && typeof svc.stats === 'function' &&
    (opts.ledgerService === svc || !dbPath || !svc.dbPath ||
      (svc.dbPath !== ':memory:' && path.resolve(svc.dbPath) === path.resolve(dbPath)));
  if (compatible) return {backend:'sqlite', service:svc, dbPath:svc.dbPath || dbPath};
  if (dbPath) {
    try {
      if (!fs.statSync(dbPath).isFile()) return {backend:'unavailable',blocked:true,why:'SQLite 路径不可读'};
      return {backend:'sqlite', dbPath};
    } catch (e) {
      if (e?.code !== 'ENOENT') return {backend:'unavailable',blocked:true, why:'SQLite 状态不可读'};
    }
  }
  const files = ledgerFiles(cfg);
  if (files.some(f => fs.existsSync(f + '.retired.json'))) {
    return {backend:'unavailable',blocked:true, why:'旧账本已退役或退役凭据待核，SQLite 不可用'};
  }
  const file = files.find(f => fs.existsSync(f)) || files[0] || null;
  return file ? {backend:'jsonl',file} : {backend:'unavailable',why:'未配置账本'};
}

export function openLedgerRead(config, opts = {}) {
  const src = ledgerReadSource(config, opts);
  if (src.backend === 'sqlite') src.retired = ledgerFiles(config).some(f => fs.existsSync(f + '.retired.json'));
  if (src.backend !== 'sqlite' || src.service) return src;
  const service = createLedgerService({dbPath:src.dbPath,readonly:true});
  return {...src,service,close:()=>service.close()};
}
