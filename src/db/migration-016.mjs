// src/db/migration-016.mjs —— AS-4.6.4: leading-column covering index on echo_word_windows
// Eliminates catastrophic full-table scans on large meta.sqlite DBs when querying
// echo_word_windows by model_key without a leading echo_source_id.

export const MODEL_ONLY_WINDOW_INDEX_NAME = 'idx_echo_word_windows_model_only';

export const MODEL_ONLY_WINDOW_INDEX_SQL =
  'CREATE INDEX IF NOT EXISTS idx_echo_word_windows_model_only ON echo_word_windows(model_key, echo_source_id, word_ord);';

export const MIGRATION_016_SQL = [
  '-- v16 (AS-4.6.4): leading-column covering index on echo_word_windows(model_key, echo_source_id, word_ord).',
  '-- Created idempotently in after(db) only when echo_word_windows exists so offline tools can reuse the same helper.',
  'SELECT 1;',
].join('\n');

/**
 * Idempotently ensure idx_echo_word_windows_model_only exists on echo_word_windows.
 * Safe to invoke from schema migration v16 as well as offline maintenance tools.
 */
export function ensureModelOnlyWindowIndex(db) {
  if (!db || typeof db.prepare !== 'function') {
    return {
      tableExists: false,
      alreadyExisted: false,
      created: false,
      indexName: MODEL_ONLY_WINDOW_INDEX_NAME,
    };
  }
  const tbl = db
    .prepare("SELECT name FROM sqlite_master WHERE type = 'table' AND name = 'echo_word_windows'")
    .get();
  if (!tbl) {
    return {
      tableExists: false,
      alreadyExisted: false,
      created: false,
      indexName: MODEL_ONLY_WINDOW_INDEX_NAME,
    };
  }
  const existing = db
    .prepare("SELECT name FROM sqlite_master WHERE type = 'index' AND name = ?")
    .get(MODEL_ONLY_WINDOW_INDEX_NAME);
  if (existing) {
    return {
      tableExists: true,
      alreadyExisted: true,
      created: false,
      indexName: MODEL_ONLY_WINDOW_INDEX_NAME,
    };
  }
  db.exec(MODEL_ONLY_WINDOW_INDEX_SQL);
  return {
    tableExists: true,
    alreadyExisted: false,
    created: true,
    indexName: MODEL_ONLY_WINDOW_INDEX_NAME,
  };
}
