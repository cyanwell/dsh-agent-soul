/** Parse an integer with an explicit fallback and inclusive bounds. */
export function clampInt(raw, fallback, min, max) {
  const lower = Number(min);
  const upper = Number(max);
  if (!Number.isFinite(lower) || !Number.isFinite(upper) || lower > upper) {
    throw new RangeError('clampInt requires finite min <= max');
  }
  const missing = raw === null || raw === undefined || (typeof raw === 'string' && raw.trim() === '');
  const n = missing ? NaN : Number(raw);
  const safeFallback = Number.isFinite(Number(fallback)) ? Math.trunc(Number(fallback)) : lower;
  return Math.max(lower, Math.min(upper, Math.trunc(Number.isFinite(n) ? n : safeFallback)));
}
