export const MIGRATION_014_SQL = [
  'CREATE TABLE IF NOT EXISTS echo_window_state (',
  '  echo_source_id TEXT NOT NULL,',
  '  model_key TEXT NOT NULL,',
  '  revision INTEGER NOT NULL DEFAULT 0 CHECK (revision >= 0),',
  '  rebuild_revision INTEGER NOT NULL DEFAULT 0 CHECK (rebuild_revision >= 0),',
  '  rebuilding INTEGER NOT NULL DEFAULT 0 CHECK (rebuilding IN (0, 1)),',
  '  PRIMARY KEY (echo_source_id, model_key)',
  ');',
  'INSERT INTO echo_window_state (echo_source_id,model_key,revision,rebuild_revision,rebuilding)',
  'SELECT DISTINCT echo_source_id,model_key,1,1,0 FROM echo_word_windows WHERE 1',
  'ON CONFLICT(echo_source_id,model_key) DO NOTHING;',
  'UPDATE echo_window_state SET revision=MAX(revision,1), rebuild_revision=MAX(rebuild_revision,1) WHERE EXISTS (SELECT 1 FROM echo_word_windows w WHERE w.echo_source_id=echo_window_state.echo_source_id AND w.model_key=echo_window_state.model_key);',
].join('\n');
