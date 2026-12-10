// src/memory/ledger-service.mjs —— AgentSoul v3.0 《墨》账本与双时态废止链统一门面
// ============================================================================
// 收拢历史分散在 src/db/ledger-service.mjs（双时态旁路废止链）与 src/organs/ledger-service.mjs（运行时账本服务）
// 的两套入口，作为 v3.0 src/memory/ 域的唯一权威导出，同时保留旧路径 100% 向后兼容。

export * from '../db/ledger-service.mjs';
export {
  createLedgerService,
  SYSTEM_SEED_SESSION_ID,
} from '../organs/ledger-service.mjs';
