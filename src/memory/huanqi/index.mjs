// src/memory/huanqi/index.mjs —— AgentSoul v3.0 换气（HuanQi × ECHO 统一神经虚拟内存）域统一入口
// ============================================================================
// 将分散在 src/agent/context-manager.mjs、src/agent/runtime-tail.mjs 与 src/organs/huanqi*.mjs
// 的换气与上下文虚拟内存能力收敛至单一权威域，同时完整保留原有路径向后兼容。

export * from './step-masker.mjs';
export * from './working-set.mjs';
export * from './focus-state.mjs';
export * from './compile-manifest.mjs';
export * from './context-compiler.mjs';
export * from './origin-ledger.mjs';
export * from './open-questions-watch.mjs';
export * from './open-questions-defer.mjs';
export * from './open-questions-pursuit.mjs';
export * from './open-questions-ledger.mjs';
export * from './lineage-epoch-guard.mjs';
export {
  SIX_SLOT_ORDER,
  CHECKPOINT_CONTEXT_TAG,
  CHECKPOINT_CONTEXT_END_TAG,
  CONSERVATION_ANCHORS_HEADER,
  isCheckpointContextMessage,
  isHuanqiFidelityGateEnabled,
  applyHuanqiCompactionFidelityGate,
  DEFAULT_CONTEXT_MANAGER_OPTS,
  prepareHarnessContext,
  projectTurnFoldFrames,
  compactNativeSession,
  compactNativeSessionAsync,
  canonicalizeTools,
  computePrefixFingerprint,
  analyzePrefixCacheStability,
} from '../../agent/context-manager.mjs';
export {
  buildRuntimeTail,
  attachRuntimeTail,
  cutRuntimeTail,
  hasRuntimeTailResidue,
} from '../../agent/runtime-tail.mjs';
export {
  HuanqiDetector,
  STALL,
  createAmphibiousHuanqiIntervener,
  handleHarnessCompactApi,
} from '../../organs/huanqi.mjs';
