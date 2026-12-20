// The dimension describes the shape of a vector. Coordinates also depend on
// weights, tokenizer, prompt conventions, pooling, normalisation and truncation.
// Use only scalar identity fields over the worker boundary.
function obj(raw) {
  if (raw && typeof raw==='object') return raw;
  if (!raw) return {};
  try { return JSON.parse(raw) || {}; } catch { return {}; }
}
export function embeddingIdentity(source) {
  const fp = source?.fingerprint ?? source?.modelSpec ?? source ?? {};
  const token = obj(fp.tokenizerSpec ?? fp.tokenizer_spec);
  const prep = obj(fp.preprocessSpec ?? fp.preprocess_spec);
  const pool = obj(fp.poolingSpec ?? fp.pooling_spec);
  const norm = fp.normalized ?? fp.normalize;
  const known = {
    modelId:fp.modelId ?? fp.model_id ?? source?.modelId,
    modelRevision:fp.modelRevision ?? fp.revision ?? fp.model_revision,
    modelSha256:fp.modelSha256 ?? fp.model_sha256,
    tokenizerSha256:fp.tokenizerSha256 ?? token.sha256,
    configSha256:fp.configSha256 ?? token.configSha256,
    queryPrefix:fp.queryPrefix ?? prep.queryPrefix,
    documentPrefix:fp.documentPrefix ?? prep.documentPrefix,
    maxInputChars:fp.maxInputChars ?? prep.maxInputChars ?? fp.maxSeqLength ?? fp.max_seq_length,
    truncation:fp.truncation ?? prep.truncation,
    pooling:fp.pooling ?? pool.pooling,
    dtype:fp.dtype ?? pool.dtype,
    normalized:norm==null ? null : Boolean(norm),
    dimension:fp.dimension ?? source?.dimension,
  };
  return Object.fromEntries(Object.entries(known)
    .filter(([key,v])=>['string','number','boolean'].includes(typeof v)
      && (v!=='' || key.endsWith('Prefix')))
    .map(([key,v])=>[key,key.endsWith('Sha256')?String(v).toLowerCase():v]));
}

export function matchesRegisteredSpace(provider, space) {
  if (!space) return true;
  const actual=embeddingIdentity(provider);
  // Do not infer compatibility when the query encoder has supplied a
  // fingerprint but the index has lost the corresponding identity fields.
  return Object.entries(actual).every(([key,v])=>space[key]===v);
}

export function getFallbackProvider(map, model) {
  if (!map || !model) return null;
  const keys=[model.modelKey, model.modelId];
  if (model.allowDimensionLookup) keys.push(model.dimension,String(model.dimension));
  for (const key of keys) {
    if (key == null || key==='') continue;
    const result=map instanceof Map ? map.get(key) : Object.hasOwn(map,key) ? map[key] : null;
    if (result) return result;
  }
  return null;
}

// Tier names are for installation and coarse coverage only. Selection of an
// actual index must still verify the exact fingerprint.
export function tierForWindowModel(row) {
  const id=String(row?.modelId || row?.model_id || '').toLowerCase();
  if (id.includes('qwen3-elastic')) return 'echo-qwen3-elastic';
  if (id.includes('qwen3-embedding-0.6b') || id==='qwen3-0.6b') return 'qwen3-0.6b';
  if (id.includes('bge-small-zh')) return 'bge-small-zh';
  return null;
}
