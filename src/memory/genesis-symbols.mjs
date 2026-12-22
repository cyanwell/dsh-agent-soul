import { isGenericEnglishTechTerm } from '../db/echo-hybrid-search.mjs';

// Each experiment builds its own dictionary from the allowed corpus only.
const MAX_DEPTH = 8;
const MAX_MATCHES = 16;
const MAX_SYMBOLS = 4;
const skip = reason => ({ symbols: [], reason });

export function buildSymbolIndex(symbols) {
  if (!Array.isArray(symbols)) throw new TypeError('Expected a symbol array');
  const root = new Map();
  for (const symbol of symbols) {
    if (typeof symbol !== 'string' || symbol.length > 128 ||
        !/^(?:--)?[a-zA-Z][a-zA-Z0-9_.-]*$/.test(symbol)) continue;
    const keys = symbol.replace(/([a-z0-9])([A-Z])/g, '$1 $2')
      .replace(/([A-Z])([A-Z][a-z])/g, '$1 $2')
      .toLowerCase().split(/[_. -]+/).filter(Boolean);
    if (keys.length < 2 || keys.length > MAX_DEPTH) continue;
    let node = root;
    for (const key of keys) {
      if (!node.has(key)) node.set(key, new Map());
      node = node.get(key);
    }
    // null cannot collide with a word. Never break a tie by insertion order.
    const prior = node.get(null);
    node.set(null, prior === undefined || prior === symbol ? symbol : false);
  }

  function match(query) {
    if (typeof query !== 'string') throw new TypeError('Expected a query string');
    if (query.length > 4096) return skip('query_limit');
    const found = new Set();
    let hits = 0;
    // Match whole ASCII words separated by spaces, never across punctuation.
    for (const [span] of query.matchAll(/[A-Za-z0-9_-]+(?:\.[A-Za-z0-9_-]+)*(?:[ \t]+[A-Za-z0-9_-]+(?:\.[A-Za-z0-9_-]+)*)*/g)) {
      const words = span.toLowerCase().split(/[ \t]+/);
      for (let i = 0; i < words.length; i++) {
        let node = root;
        for (let j = i; j < words.length && j < i + MAX_DEPTH; j++) {
          node = node.get(words[j]);
          if (!node) break;
          const symbol = node.get(null);
          if (symbol === undefined) continue;
          if (!symbol) return skip('ambiguous');
          if (words.slice(i, j + 1).every(isGenericEnglishTechTerm)) return skip('generic');
          found.add(symbol);
          if (++hits > MAX_MATCHES || found.size > MAX_SYMBOLS) return skip('match_limit');
        }
      }
    }
    return { symbols: [...found], reason: null };
  }
  return { match };
}
