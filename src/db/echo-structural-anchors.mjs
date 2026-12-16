// src/db/echo-structural-anchors.mjs
// Generic, dataset-agnostic structural anchor extraction, BM25F multi-field scorer,
// same-document citation barrier, and orderless Beam+2-opt local path reconstructor.
// Zero DB dependencies, zero process.env dependencies, zero third-party packages.

const EN_STOPWORDS = new Set([
  'a', 'an', 'the', 'and', 'or', 'but', 'if', 'then', 'else', 'when', 'while',
  'for', 'with', 'without', 'from', 'into', 'onto', 'upon', 'over', 'under',
  'that', 'this', 'these', 'those', 'they', 'them', 'their', 'there', 'here',
  'is', 'are', 'was', 'were', 'be', 'been', 'being', 'have', 'has', 'had',
  'do', 'does', 'did', 'can', 'could', 'may', 'might', 'must', 'shall', 'should',
  'will', 'would', 'not', 'no', 'nor', 'only', 'also', 'more', 'most', 'less',
  'than', 'very', 'just', 'such', 'each', 'every', 'both', 'all', 'any', 'some',
  'of', 'in', 'on', 'at', 'to', 'by', 'as', 'up', 'out', 'off', 'about', 'above',
  'below', 'between', 'through', 'during', 'before', 'after', 'we', 'our', 'us',
  'you', 'your', 'it', 'its', 'which', 'what', 'who', 'whom', 'whose', 'where',
  'how', 'why', 'use', 'used', 'using', 'one', 'two', 'three', 'et', 'al',
]);

// Generic LaTeX operator / keyword vocabulary (strictly standard math typography)
const LATEX_OPERATOR_COMMANDS = new Set([
  '\\sum', '\\prod', '\\int', '\\oint', '\\lim', '\\sup', '\\inf', '\\max', '\\min',
  '\\arg', '\\argmax', '\\argmin', '\\log', '\\ln', '\\exp', '\\sin', '\\cos', '\\tan',
  '\\tanh', '\\sigmoid', '\\softmax', '\\frac', '\\dfrac', '\\tfrac', '\\sqrt',
  '\\equiv', '\\approx', '\\sim', '\\simeq', '\\cong', '\\propto', '\\neq', '\\ne',
  '\\leq', '\\le', '\\geq', '\\ge', '\\ll', '\\gg', '\\in', '\\notin', '\\subset',
  '\\subseteq', '\\supset', '\\supseteq', '\\cup', '\\cap', '\\setminus', '\\forall',
  '\\exists', '\\to', '\\rightarrow', '\\leftarrow', '\\leftrightarrow', '\\Rightarrow',
  '\\Leftarrow', '\\Leftrightarrow', '\\mapsto', '\\cdot', '\\times', '\\otimes',
  '\\oplus', '\\odot', '\\circ', '\\pm', '\\mp', '\\nabla', '\\partial', '\\mathbb',
  '\\mathcal', '\\mathbf', '\\hat', '\\tilde', '\\bar', '\\vec', '\\overline',
  '\\underline', '\\norm', '\\abs', '\\mathbb{E}', '\\mathbb{R}', '\\mathbb{N}',
]);

// Commands treated as operators in alpha-renaming (never renamed to V0, V1...)
const AST_FIXED_COMMANDS = new Set([
  '\\sum', '\\prod', '\\int', '\\oint', '\\lim', '\\sup', '\\inf', '\\max', '\\min',
  '\\arg', '\\argmax', '\\argmin', '\\log', '\\ln', '\\exp', '\\sin', '\\cos', '\\tan',
  '\\tanh', '\\frac', '\\sqrt', '\\equiv', '\\approx', '\\sim', '\\simeq', '\\cong',
  '\\propto', '\\ne', '\\le', '\\ge', '\\ll', '\\gg', '\\in', '\\notin', '\\subset',
  '\\subseteq', '\\supset', '\\supseteq', '\\cup', '\\cap', '\\setminus', '\\forall',
  '\\exists', '\\to', '\\leftarrow', '\\leftrightarrow', '\\Rightarrow', '\\Leftarrow',
  '\\Leftrightarrow', '\\mapsto', '\\cdot', '\\times', '\\otimes', '\\oplus', '\\odot',
  '\\circ', '\\pm', '\\mp', '\\nabla', '\\partial', '\\hat', '\\tilde', '\\bar',
  '\\vec', '\\overline', '\\underline', '\\mid', '\\parallel', '\\perp', '\\infty',
  '\\emptyset', '\\varnothing', '\\dots', '\\ldots', '\\cdots', '\\vdots', '\\ddots',
]);

// Style wrapper macros whose inner symbol carries identity
const STYLE_WRAPPER_MACROS = new Set([
  '\\mathbf', '\\mathcal', '\\mathbb', '\\mathit', '\\mathsf', '\\mathtt',
  '\\boldsymbol', '\\bm', '\\rm', '\\bf', '\\it',
]);

// Recognized bare LaTeX command names when appearing in plain queries without backslash
const BARE_LATEX_HINT_WORDS = new Set([
  'mathbf', 'mathcal', 'mathbb', 'mathrm', 'operatorname', 'frac', 'sqrt',
  'sum', 'prod', 'argmax', 'argmin', 'equiv', 'approx', 'cdot', 'times',
  'alpha', 'beta', 'gamma', 'delta', 'epsilon', 'theta', 'lambda', 'sigma',
  'omega', 'phi', 'psi', 'tau', 'eta', 'mu', 'nu', 'rho', 'pi', 'zeta',
]);

const KNOWN_NUMERIC_UNITS = new Set([
  '%', 'ms', 's', 'sec', 'min', 'hr', 'h', 'ns', 'us', 'µs',
  'b', 'kb', 'mb', 'gb', 'tb', 'kib', 'mib', 'gib',
  'k', 'm', 'g', 't', 'x', '×', 'tok', 'tokens', 'tok/s', 'qps', 'rps',
  'hz', 'khz', 'mhz', 'ghz', 'db', 'px', 'pt', 'em', 'rem', 'mm', 'cm', 'km',
  'w', 'mw', 'kw', 'v', 'mv', 'a', 'ma', 'usd', 'eur', 'cny',
]);

const CANONICAL_SECTION_RANKS = Object.freeze([
  { re: /^(?:abstract|summary)\b/i, rank: [0, 0, 0, 0] },
  { re: /^(?:introduction|overview|motivation)\b/i, rank: [1, 1, 0, 0] },
  { re: /^(?:background|preliminaries|notation)\b/i, rank: [1, 2, 0, 0] },
  { re: /^(?:related\s+work|literature\s+review|prior\s+work)\b/i, rank: [1, 2, 5, 0] },
  { re: /^(?:problem\s+(?:formulation|definition|statement|setup)|task\s+formulation)\b/i, rank: [1, 3, 0, 0] },
  { re: /^(?:method|methodology|approach|framework|architecture|model|algorithm|design|system)\b/i, rank: [1, 4, 0, 0] },
  { re: /^(?:experimental\s+setup|experiments|evaluation|empirical\s+study|benchmarks?)\b/i, rank: [1, 5, 0, 0] },
  { re: /^(?:results|main\s+results|analysis|ablation(?:\s+study)?|case\s+study)\b/i, rank: [1, 6, 0, 0] },
  { re: /^(?:discussion)\b/i, rank: [1, 7, 0, 0] },
  { re: /^(?:conclusion|conclusions|concluding\s+remarks|future\s+work)\b/i, rank: [1, 8, 0, 0] },
  { re: /^(?:limitations|ethics(?:\s+statement)?|broader\s+impact|impact\s+statement|societal\s+impact|reproducibility(?:\s+statement)?)\b/i, rank: [1, 8, 5, 0] },
  { re: /^(?:acknowledg(?:e)?ments?|funding)\b/i, rank: [1, 9, 0, 0] },
  { re: /^(?:references|bibliography)\b/i, rank: [2, 0, 0, 0] },
  { re: /^(?:appendix|appendices|supplementary(?:\s+material)?)\b/i, rank: [2, 1, 0, 0] },
]);

export const STRUCTURAL_FIELD_NAMES = Object.freeze([
  'heading',
  'body',
  'formulas_raw',
  'formulas_skeleton',
  'table_cells',
  'citations',
]);

export const DEFAULT_FIELD_WEIGHTS = Object.freeze({
  heading: 2.6,
  body: 1.0,
  formulas_raw: 3.4,
  formulas_skeleton: 0.55,
  table_cells: 2.8,
  citations: 3.2,
});

export const DEFAULT_FIELD_B = Object.freeze({
  heading: 0.35,
  body: 0.72,
  formulas_raw: 0.25,
  formulas_skeleton: 0.25,
  table_cells: 0.35,
  citations: 0.25,
});

// ---------------------------------------------------------------------------
// Generic Envelope & Text Normalization Helpers
// ---------------------------------------------------------------------------

/**
 * Strip optional sandbox document envelope (`[Paper: Title (id)]` or `[Doc: id]`).
 */
export function stripDocumentEnvelope(text) {
  return String(text ?? '')
    .replace(/^\[(?:Paper|Doc|Document):[^\n]+\]\r?\n+/i, '')
    .trim();
}

/**
 * Infer a generic document identifier from a visible envelope header if present.
 */
export function inferDocumentIdFromEnvelope(text) {
  const s = String(text ?? '').trim();
  const mPaper = /^\[Paper:\s*[^\n]+?\(([^)\n]+)\)\]/i.exec(s);
  if (mPaper) return mPaper[1].trim();
  const mDoc = /^\[(?:Doc|Document):\s*([^\]\n]+)\]/i.exec(s);
  if (mDoc) return mDoc[1].trim();
  return '';
}

function normalizeScopePart(value) {
  return String(value ?? '').trim().toLowerCase();
}

function normalizeCellToken(s) {
  return String(s ?? '')
    .normalize('NFKC')
    .replace(/\*\*/g, '')
    .replace(/`/g, '')
    .replace(/\s+/g, ' ')
    .trim();
}

function tokenizeGeneralText(text, { includeCjk = true, keepNumbers = true, dropStopwords = true } = {}) {
  const src = String(text ?? '').normalize('NFKC');
  if (!src) return [];
  const tokens = [];

  // Latin / alphanumeric / hyphenated / dotted identifiers
  const reLatin = /[A-Za-z0-9]+(?:[._/-][A-Za-z0-9]+)*/g;
  let m;
  while ((m = reLatin.exec(src)) !== null) {
    const raw = m[0].toLowerCase();
    if (!keepNumbers && /^\d+(?:\.\d+)?$/.test(raw)) continue;
    if (raw.length === 1 && !/\d/.test(raw)) continue;
    if (!dropStopwords || !EN_STOPWORDS.has(raw)) {
      tokens.push(raw);
    }
    // Also index sub-parts of hyphenated/slashed compounds for flexible recall
    if (/[-_/]/.test(raw)) {
      const parts = raw.split(/[-_/]+/).filter((p) => p.length >= 2 && (!dropStopwords || !EN_STOPWORDS.has(p)));
      for (const p of parts) tokens.push(p);
    }
  }

  // CJK characters & bigrams for bilingual/multilingual queries
  if (includeCjk) {
    const cjkRuns = src.match(/[\u4e00-\u9fff]{2,}/g) || [];
    for (const run of cjkRuns) {
      for (let i = 0; i + 1 < run.length; i += 1) {
        tokens.push(run.slice(i, i + 2));
      }
      if (run.length <= 6) tokens.push(run);
    }
  }

  return tokens;
}

// ---------------------------------------------------------------------------
// 1. Dual-Channel Formula Parser: parseFormulaDualChannel + extractFormulasFromMarkdown
// ---------------------------------------------------------------------------

function unwrapSingleArgMacro(str, macroName) {
  let out = str;
  const needle = `\\${macroName}`;
  let guard = 0;
  while (guard < 64) {
    guard += 1;
    const idx = out.indexOf(needle);
    if (idx === -1) break;
    let pos = idx + needle.length;
    // Ensure full command match (not a prefix of a longer macro)
    if (pos < out.length && /[A-Za-z]/.test(out[pos])) {
      // Advance past non-matching prefix by replacing temporarily? Use regex fallback below.
      break;
    }
    while (pos < out.length && /\s/.test(out[pos])) pos += 1;
    if (out[pos] !== '{') break;
    let depth = 0;
    let end = pos;
    for (; end < out.length; end += 1) {
      if (out[end] === '{') depth += 1;
      else if (out[end] === '}') {
        depth -= 1;
        if (depth === 0) break;
      }
    }
    if (depth !== 0) break;
    const inner = out.slice(pos + 1, end);
    out = out.slice(0, idx) + inner + out.slice(end + 1);
  }
  return out;
}

function tokenizeLatexStream(canonicalLatex) {
  const s = String(canonicalLatex ?? '');
  const tokens = [];
  let i = 0;
  while (i < s.length) {
    const ch = s[i];
    if (/\s/.test(ch)) {
      i += 1;
      continue;
    }
    if (ch === '\\') {
      let j = i + 1;
      if (j < s.length && /[A-Za-z]/.test(s[j])) {
        while (j < s.length && /[A-Za-z]/.test(s[j])) j += 1;
      } else if (j < s.length) {
        j += 1;
      }
      tokens.push({ type: 'cmd', value: s.slice(i, j) });
      i = j;
      continue;
    }
    if (/[0-9]/.test(ch)) {
      let j = i + 1;
      while (j < s.length && /[0-9.]/.test(s[j])) j += 1;
      tokens.push({ type: 'num', value: s.slice(i, j) });
      i = j;
      continue;
    }
    if (/[A-Za-z]/.test(ch)) {
      // Single letters in LaTeX math are usually separate variables unless a multi-letter word from unwrapped \text
      let j = i + 1;
      while (j < s.length && /[A-Za-z]/.test(s[j])) j += 1;
      const word = s.slice(i, j);
      tokens.push({ type: 'ident', value: word });
      i = j;
      continue;
    }
    if ('^_{}()[]'.includes(ch)) {
      tokens.push({ type: 'struct', value: ch });
      i += 1;
      continue;
    }
    if ('=<>+-*/,:;|!~'.includes(ch)) {
      tokens.push({ type: 'op', value: ch });
      i += 1;
      continue;
    }
    tokens.push({ type: 'other', value: ch });
    i += 1;
  }
  return tokens;
}

/**
 * Dual-channel LaTeX formula parser:
 *  - Channel 1 (`rawCanonical` + `rawTokens`): preserves variable names, subscripts/superscripts,
 *    operators, and numbers while normalizing whitespace and cosmetic LaTeX aliases.
 *  - Channel 2 (`astSkeleton`): extracts operator inventory, brace/sub/sup nesting depths,
 *    and deterministic alpha-renamed variable role skeleton (`V0`, `V1`, ...) for structural
 *    recall without ever overriding exact matches.
 */
export function parseFormulaDualChannel(latex) {
  let raw = String(latex ?? '').trim();
  // Strip outer delimiters if passed raw with delimiters
  if (raw.startsWith('$$') && raw.endsWith('$$') && raw.length >= 4) raw = raw.slice(2, -2).trim();
  else if (raw.startsWith('$') && raw.endsWith('$') && raw.length >= 2) raw = raw.slice(1, -1).trim();
  else if (raw.startsWith('\\[') && raw.endsWith('\\]') && raw.length >= 4) raw = raw.slice(2, -2).trim();
  else if (raw.startsWith('\\(') && raw.endsWith('\\)') && raw.length >= 4) raw = raw.slice(2, -2).trim();

  if (!raw) {
    return {
      raw: '',
      rawCanonical: '',
      rawTokens: [],
      astSkeleton: {
        signature: '',
        alphaPattern: '',
        operators: [],
        depths: { brace: 0, sub: 0, sup: 0 },
        tokens: [],
      },
    };
  }

  // Channel 1: canonicalization preserving exact variables, subscripts, superscripts, operators, numbers
  let canon = raw
    .replace(/\\(?:displaystyle|textstyle|scriptstyle|scriptscriptstyle|limits|nolimits)\b/g, '')
    .replace(/\\(?:left|right|bigl|bigr|Bigl|Bigr|biggl|biggr|Biggl|Biggr|big|Big|bigg|Bigg)\b/g, '')
    .replace(/\\,|\\;|\\:|\\!|\\quad|\\qquad/g, '')
    .replace(/\\dfrac\b/g, '\\frac')
    .replace(/\\tfrac\b/g, '\\frac')
    .replace(/\\leq\b/g, '\\le')
    .replace(/\\geq\b/g, '\\ge')
    .replace(/\\neq\b/g, '\\ne')
    .replace(/\\rightarrow\b/g, '\\to')
    .replace(/\\leftarrow\b/g, '\\gets')
    .replace(/\\varepsilon\b/g, '\\epsilon')
    .replace(/\\varphi\b/g, '\\phi')
    .replace(/\\varrho\b/g, '\\rho')
    .replace(/\\vartheta\b/g, '\\theta');

  canon = unwrapSingleArgMacro(canon, 'text');
  canon = unwrapSingleArgMacro(canon, 'mathrm');
  canon = unwrapSingleArgMacro(canon, 'operatorname');
  const rawCanonical = canon.replace(/\s+/g, '').trim();

  // Tokenize canonical formula preserving spacing cues from pre-compacted `canon`
  const stream = tokenizeLatexStream(canon);

  // Build exact raw tokens (including composite variable_subscript / variable^superscript atoms)
  const rawTokens = [];
  if (rawCanonical.length >= 2) {
    rawTokens.push(`f_exact:${rawCanonical}`);
    rawTokens.push(`f_exact_ci:${rawCanonical.toLowerCase()}`);
  }

  for (let i = 0; i < stream.length; i += 1) {
    const tk = stream[i];
    if (tk.type === 'cmd') {
      const cmdClean = tk.value.toLowerCase();
      rawTokens.push(`f_cmd:${cmdClean}`);
      rawTokens.push(cmdClean.slice(1)); // bare macro name (e.g. 'mathbf', 'mathcal', 'sum')
    } else if (tk.type === 'ident') {
      rawTokens.push(`f_var:${tk.value}`);
      if (tk.value.length >= 2) rawTokens.push(`f_var_ci:${tk.value.toLowerCase()}`);
      // Capture direct subscript/superscript compound e.g. t_q, x_i, y_i, a_1
      if (i + 2 < stream.length && (stream[i + 1].value === '_' || stream[i + 1].value === '^')) {
        const scriptOp = stream[i + 1].value;
        const nextTk = stream[i + 2];
        if (nextTk.type === 'ident' || nextTk.type === 'num') {
          rawTokens.push(`f_atom:${tk.value}${scriptOp}${nextTk.value}`);
          rawTokens.push(`f_atom_ci:${(tk.value + scriptOp + nextTk.value).toLowerCase()}`);
        } else if (nextTk.value === '{') {
          let subBuf = '';
          let k = i + 3;
          let d = 1;
          while (k < stream.length && d > 0 && subBuf.length < 24) {
            if (stream[k].value === '{') d += 1;
            else if (stream[k].value === '}') {
              d -= 1;
              if (d === 0) break;
            }
            subBuf += stream[k].value;
            k += 1;
          }
          if (subBuf) {
            rawTokens.push(`f_atom:${tk.value}${scriptOp}{${subBuf}}`);
          }
        }
      }
    } else if (tk.type === 'num') {
      rawTokens.push(`f_num:${tk.value}`);
    } else if (tk.type === 'op') {
      rawTokens.push(`f_op:${tk.value}`);
    }
  }

  // Channel 2: AST skeleton (operators, nesting depths, alpha-renamed variable role sequence)
  // Unwrap style wrappers (\mathcal, \mathbf, \mathbb, etc.) ONLY for skeleton canonicalization
  // so \mathcal{L}(\theta) and J(\phi) yield the exact same alpha-renamed skeleton.
  let skelCanon = canon;
  for (const wrapper of ['mathbf', 'mathcal', 'mathbb', 'mathit', 'mathsf', 'mathtt', 'boldsymbol', 'bm']) {
    skelCanon = unwrapSingleArgMacro(skelCanon, wrapper);
  }
  const skelStream = tokenizeLatexStream(skelCanon);

  const operatorSet = new Set();
  let braceDepth = 0;
  let maxBraceDepth = 0;
  let subDepth = 0;
  let maxSubDepth = 0;
  let supDepth = 0;
  let maxSupDepth = 0;
  const scriptStack = []; // tracks whether current brace belongs to '_', '^', or 'other'

  const varMap = new Map();
  let varCounter = 0;
  const alphaParts = [];

  const getAlphaVar = (sym) => {
    if (!varMap.has(sym)) {
      varMap.set(sym, `V${varCounter}`);
      varCounter += 1;
    }
    return varMap.get(sym);
  };

  for (let i = 0; i < skelStream.length; i += 1) {
    const tk = skelStream[i];
    const prev = i > 0 ? skelStream[i - 1] : null;

    if (tk.type === 'struct') {
      if (tk.value === '_') {
        operatorSet.add('_');
        const nextIsBrace = skelStream[i + 1]?.value === '{';
        if (!nextIsBrace) {
          maxSubDepth = Math.max(maxSubDepth, subDepth + 1);
        }
        alphaParts.push('_');
      } else if (tk.value === '^') {
        operatorSet.add('^');
        const nextIsBrace = skelStream[i + 1]?.value === '{';
        if (!nextIsBrace) {
          maxSupDepth = Math.max(maxSupDepth, supDepth + 1);
        }
        alphaParts.push('^');
      } else if (tk.value === '{') {
        braceDepth += 1;
        maxBraceDepth = Math.max(maxBraceDepth, braceDepth);
        if (prev?.value === '_') {
          subDepth += 1;
          maxSubDepth = Math.max(maxSubDepth, subDepth);
          scriptStack.push('_');
        } else if (prev?.value === '^') {
          supDepth += 1;
          maxSupDepth = Math.max(maxSupDepth, supDepth);
          scriptStack.push('^');
        } else {
          scriptStack.push('g');
        }
        alphaParts.push('{');
      } else if (tk.value === '}') {
        braceDepth = Math.max(0, braceDepth - 1);
        const popped = scriptStack.pop();
        if (popped === '_') subDepth = Math.max(0, subDepth - 1);
        else if (popped === '^') supDepth = Math.max(0, supDepth - 1);
        alphaParts.push('}');
      } else {
        alphaParts.push(tk.value);
      }
      continue;
    }

    if (tk.type === 'op') {
      operatorSet.add(tk.value);
      alphaParts.push(tk.value);
      continue;
    }

    if (tk.type === 'num') {
      alphaParts.push('NUM');
      continue;
    }

    if (tk.type === 'cmd') {
      const cmd = tk.value;
      if (STYLE_WRAPPER_MACROS.has(cmd)) {
        continue;
      }
      if (AST_FIXED_COMMANDS.has(cmd) || LATEX_OPERATOR_COMMANDS.has(cmd)) {
        operatorSet.add(cmd);
        alphaParts.push(cmd);
      } else {
        // Greek letters / symbol variables (e.g., \alpha, \theta, \ell) get alpha-renamed
        alphaParts.push(getAlphaVar(cmd));
      }
      continue;
    }

    if (tk.type === 'ident') {
      alphaParts.push(getAlphaVar(tk.value));
    }
  }

  const operators = Array.from(operatorSet).sort();
  const alphaPattern = alphaParts.join(' ');
  const depths = { brace: maxBraceDepth, sub: maxSubDepth, sup: maxSupDepth };
  const signature = `ops[${operators.join(',')}]|d(${depths.brace},${depths.sub},${depths.sup})|v(${varCounter})`;

  const skeletonTokens = [
    `f_skel_sig:${signature}`,
    `f_skel_alpha:${alphaPattern.replace(/\s+/g, '')}`,
  ];
  for (const op of operators) {
    skeletonTokens.push(`f_skel_op:${op}`);
  }
  if (depths.sub > 0) skeletonTokens.push(`f_skel_sub:${depths.sub}`);
  if (depths.sup > 0) skeletonTokens.push(`f_skel_sup:${depths.sup}`);
  if (depths.brace > 0) skeletonTokens.push(`f_skel_brace:${Math.min(depths.brace, 4)}`);
  // Emit skeleton bigrams over alphaParts for partial-expression structural recall
  const compactParts = alphaParts.filter((p) => p !== '{' && p !== '}');
  for (let i = 0; i + 1 < compactParts.length && i < 32; i += 1) {
    skeletonTokens.push(`f_skel_bi:${compactParts[i]}_${compactParts[i + 1]}`);
  }

  return {
    raw,
    rawCanonical,
    rawTokens,
    astSkeleton: {
      signature,
      alphaPattern,
      operators,
      depths,
      variableCount: varCounter,
      tokens: skeletonTokens,
    },
  };
}

/**
 * Generic formula extractor from Markdown/LaTeX/academic text.
 * Supports `$$...$$`, `\[...\]`, `$...$`, `\(...\)`, and standalone bare math expressions
 * (e.g. `a_i = ...`, `K = V`, `t_q > t_N`) without misclassifying prose or prices.
 */
export function extractFormulasFromMarkdown(text) {
  const src = String(text ?? '');
  if (!src) return [];

  const extracted = [];
  const seenCanon = new Set();

  function pushFormula(expr, kind) {
    const trimmed = String(expr ?? '').trim();
    if (!trimmed) return;
    const parsed = parseFormulaDualChannel(trimmed);
    if (!parsed.rawCanonical || parsed.rawCanonical.length < 2) return;
    if (seenCanon.has(parsed.rawCanonical)) return;
    seenCanon.add(parsed.rawCanonical);
    extracted.push({ ...parsed, kind });
  }

  // 1. Block math: $$...$$ and \[...\]
  const blockDollarRe = /\$\$([\s\S]*?)\$\$/g;
  const blockBracketRe = /\\\[([\s\S]*?)\\\]/g;
  let m;
  while ((m = blockDollarRe.exec(src)) !== null) pushFormula(m[1], 'block_dollar');
  while ((m = blockBracketRe.exec(src)) !== null) pushFormula(m[1], 'block_bracket');

  let residual = src.replace(blockDollarRe, ' ').replace(blockBracketRe, ' ');

  // 2. Inline math: $...$ and \(...\)
  const inlineDollarRe = /(?<!\$)\$(?!\$)([^$\n]{1,320}?)(?<!\$)\$(?!\$)/g;
  const inlineParenRe = /\\\(([^)\n]{1,320}?)\\\)/g;

  function isLikelyInlineMath(candidate) {
    const f = candidate.trim();
    if (!f) return false;
    // Reject currency values like "$100" or "$3.5 million"
    if (/^\d+(?:[.,]\d+)?(?:\s*(?:k|m|b|million|billion|usd|dollars?))?$/i.test(f)) return false;
    // Reject plain English prose accidentally between two $ signs
    const plainWords = (f.match(/\b[a-z]{4,}\b/g) || []).filter(
      (w) => !BARE_LATEX_HINT_WORDS.has(w) && !/^(?:text|left|right|true|false|max|min|log|exp|sin|cos|sim|arg|lim|sup|inf)$/.test(w),
    );
    if (plainWords.length >= 3) return false;
    return /[=+\-*/^_\\<>]|\\[A-Za-z]+/.test(f);
  }

  while ((m = inlineDollarRe.exec(residual)) !== null) {
    if (isLikelyInlineMath(m[1])) pushFormula(m[1], 'inline_dollar');
  }
  residual = residual.replace(inlineDollarRe, ' ');

  while ((m = inlineParenRe.exec(residual)) !== null) {
    if (isLikelyInlineMath(m[1])) pushFormula(m[1], 'inline_paren');
  }
  residual = residual.replace(inlineParenRe, ' ');

  // 3. Bare inline math expressions (outside URLs/markdown links/code flags)
  // Matches compact math assignments/relations like `a_i = b_i + 1`, `K = V`, `t_q > t_N`, `f(x) = ...`
  const bareMathRe = /(?:^|[\s(,;:])([A-Za-z](?:_[A-Za-z0-9{}]+|\^[A-Za-z0-9{}]+|\([A-Za-z0-9_,\s]{1,16}\))?\s*(?:=|<=|>=|<|>|≈|≡|≤|≥)\s*[A-Za-z0-9\\_{(][A-Za-z0-9\\_{}()[\]^_.]*(?:\s*(?:[+\-*/]|\\cdot|\\times)\s*[A-Za-z0-9\\_{(][A-Za-z0-9\\_{}()[\]^_.]*){0,6})(?=$|[\s.,;:)])/g;
  while ((m = bareMathRe.exec(residual)) !== null) {
    const expr = m[1].trim();
    // Skip URL query params or key=value prose like `mode=auto` where lhs is a long English word
    const lhs = expr.split(/[=<>≈≡≤≥]/)[0].trim();
    if (/^[a-z]{3,}$/.test(lhs)) continue;
    // Skip pure prose fragments
    const words = expr.match(/\b[a-z]{4,}\b/g) || [];
    if (words.length >= 2) continue;
    pushFormula(expr, 'bare_inline');
  }

  return extracted;
}

// ---------------------------------------------------------------------------
// 2. Markdown Table Row-Column Structural Key Extractor
// ---------------------------------------------------------------------------

function splitMarkdownTableRow(line) {
  let s = String(line ?? '').trim();
  if (!s.includes('|')) return null;
  if (s.startsWith('|')) s = s.slice(1);
  if (s.endsWith('|')) s = s.slice(0, -1);
  return s.split('|').map((c) => normalizeCellToken(c));
}

function isTableSeparatorLine(line) {
  const cells = splitMarkdownTableRow(line);
  if (!cells || cells.length < 2) return false;
  return cells.every((c) => /^:?-{2,}:?$/.test(c.replace(/\s+/g, '')));
}

function parseCellValueAndUnit(rawCell) {
  const clean = normalizeCellToken(rawCell);
  if (!clean || clean === '-' || clean === '--' || clean === '—' || clean === 'N/A') {
    return { cellValue: clean, unit: '' };
  }
  // Pattern: number + optional unit (e.g. "91.45%", "12.4 ms", "3.2x", "512K", "0.894")
  const mNumUnit = /^([+-]?\d+(?:,\d{3})*(?:\.\d+)?)\s*([%×xA-Za-zµ/]{1,8})?$/.exec(clean);
  if (mNumUnit) {
    const val = mNumUnit[1];
    const maybeUnit = (mNumUnit[2] || '').trim();
    if (maybeUnit && KNOWN_NUMERIC_UNITS.has(maybeUnit.toLowerCase())) {
      return { cellValue: val, unit: maybeUnit };
    }
    return { cellValue: clean, unit: '' };
  }
  // Pattern: value with plus-minus or parenthesized delta e.g. "78.4 (+2.1%)" -> keep primary value & unit if present
  const mPct = /([+-]?\d+(?:\.\d+)?)\s*%/.exec(clean);
  if (mPct) {
    return { cellValue: clean, unit: '%' };
  }
  return { cellValue: clean, unit: '' };
}

/**
 * Parse all Markdown tables in `text` into stable `(header, rowLabel, cellValue, unit, sourceId)`
 * structural keys so flattened text never loses row-column bindings.
 */
export function extractTableStructKeys(text, sourceId = '') {
  const src = String(text ?? '');
  if (!src || !src.includes('|')) return [];

  const normSource = normalizeScopePart(sourceId);
  const lines = src.split(/\r?\n/);
  const keys = [];
  let activeTableLabel = '';

  for (let i = 0; i < lines.length; i += 1) {
    const line = lines[i].trim();
    // Track nearest preceding table caption/label (generic "Table N" / "Tab. N")
    const capMatch = /\b(?:Table|Tab\.)\s+([A-Z]?\d+(?:\.\d+)?)\b/i.exec(line);
    if (capMatch && !line.startsWith('|')) {
      activeTableLabel = `Table ${capMatch[1]}`;
    }

    // Detect header + separator pair
    if (i + 1 < lines.length && line.includes('|') && isTableSeparatorLine(lines[i + 1])) {
      const headers = splitMarkdownTableRow(line);
      if (!headers || headers.length < 2) continue;

      // Also check line immediately after table for a bottom caption
      let rowEnd = i + 2;
      while (rowEnd < lines.length && lines[rowEnd].includes('|') && lines[rowEnd].trim().length > 0) {
        rowEnd += 1;
      }
      let tableLabel = activeTableLabel;
      if (!tableLabel && rowEnd < lines.length) {
        const afterCap = /\b(?:Table|Tab\.)\s+([A-Z]?\d+(?:\.\d+)?)\b/i.exec(lines[rowEnd]);
        if (afterCap) tableLabel = `Table ${afterCap[1]}`;
      }

      for (let r = i + 2; r < rowEnd; r += 1) {
        const rowCells = splitMarkdownTableRow(lines[r]);
        if (!rowCells || rowCells.length < 2) continue;
        if (isTableSeparatorLine(lines[r])) continue;

        const rowLabel = rowCells[0] || `row_${r - i - 1}`;
        for (let c = 1; c < Math.min(headers.length, rowCells.length); c += 1) {
          const header = headers[c] || `col_${c}`;
          const rawCell = rowCells[c];
          if (!rawCell) continue;
          const { cellValue, unit } = parseCellValueAndUnit(rawCell);
          const normH = header.toLowerCase();
          const normR = rowLabel.toLowerCase();
          const normV = cellValue.toLowerCase();
          const normU = unit.toLowerCase();
          const structKey = `${normSource}|${normH}|${normR}|${normV}${normU ? `|${normU}` : ''}`;

          keys.push({
            header,
            rowLabel,
            cellValue,
            unit,
            sourceId: normSource,
            tableLabel,
            structKey,
          });
        }
      }

      i = rowEnd - 1;
      activeTableLabel = '';
    }
  }

  return keys;
}

// ---------------------------------------------------------------------------
// 3. Same-Document Scoped Citation Barrier
// ---------------------------------------------------------------------------

/**
 * Check whether two citation entries or descriptors share a valid non-empty
 * `(sourceId, documentId)` scope. Dual-empty scopes NEVER match.
 */
export function isSameCitationScope(a, b) {
  if (!a || !b) return false;
  const sA = normalizeScopePart(a.sourceId);
  const sB = normalizeScopePart(b.sourceId);
  const dA = normalizeScopePart(a.documentId);
  const dB = normalizeScopePart(b.documentId);
  if (!sA || !sB || sA !== sB) return false;
  if (!dA || !dB || dA !== dB) return false;
  return true;
}

/**
 * Extract generic in-text citations (`[12]`, `[1, 2]`, `(Author et al., 2024)`,
 * `Sec. 3`, `Section 4.2`, `Table 1`, `Figure 2`, `Eq. (2)`, `Appendix A`) and
 * bibliography entries, bound strictly to `(sourceId, documentId, citationKey)`.
 */
export function extractScopedCitations(text, { sourceId = '', documentId = '' } = {}) {
  const rawText = String(text ?? '');
  if (!rawText) return [];

  const normSource = normalizeScopePart(sourceId);
  const inferredDoc = documentId ? String(documentId) : inferDocumentIdFromEnvelope(rawText);
  const normDoc = normalizeScopePart(inferredDoc);
  const body = stripDocumentEnvelope(rawText);

  const results = [];
  const seen = new Set();

  function addCitation(citationKey, raw, kind, role = 'in_text') {
    const normKey = String(citationKey).trim().toLowerCase();
    if (!normKey) return;
    const scopedKey = (normSource && normDoc)
      ? `${normSource}::${normDoc}::${normKey}`
      : (normDoc ? `::${normDoc}::${normKey}` : '');
    const dedup = `${scopedKey}|${normKey}|${role}`;
    if (seen.has(dedup)) return;
    seen.add(dedup);
    results.push({
      sourceId: normSource,
      documentId: normDoc,
      citationKey: normKey,
      scopedKey,
      raw: String(raw).trim(),
      kind,
      role,
    });
  }

  // A. Bibliography entries at line start: `[12] Author...`
  const lines = body.split(/\r?\n/);
  for (const line of lines) {
    const mBib = /^\s*\[(\d{1,4})\]\s+[A-Z]/.exec(line);
    if (mBib) {
      addCitation(`cite:num:${mBib[1]}`, `[${mBib[1]}]`, 'numeric_ref', 'bibliography');
    }
  }

  // B. Numeric bracket citations in text: [12], [1, 2, 5], [3-6]
  const bracketNumRe = /\[(\d{1,4}(?:\s*[-–,]\s*\d{1,4})*)\]/g;
  let m;
  while ((m = bracketNumRe.exec(body)) !== null) {
    const inner = m[1];
    const parts = inner.split(',').map((p) => p.trim()).filter(Boolean);
    for (const part of parts) {
      const rangeM = /^(\d{1,4})\s*[-–]\s*(\d{1,4})$/.exec(part);
      if (rangeM) {
        const lo = Number(rangeM[1]);
        const hi = Number(rangeM[2]);
        if (hi >= lo && hi - lo <= 12) {
          for (let n = lo; n <= hi; n += 1) {
            addCitation(`cite:num:${n}`, m[0], 'numeric_ref', 'in_text');
          }
        } else {
          addCitation(`cite:num:${lo}`, m[0], 'numeric_ref', 'in_text');
          addCitation(`cite:num:${hi}`, m[0], 'numeric_ref', 'in_text');
        }
      } else if (/^\d{1,4}$/.test(part)) {
        addCitation(`cite:num:${Number(part)}`, m[0], 'numeric_ref', 'in_text');
      }
    }
  }

  // C. Author-year citations: (Author et al., 2024), (Smith & Jones, 2023a), Author et al. (2024)
  const parenAuthorYearRe = /\(([A-Z][A-Za-z'-]{1,24}(?:\s+(?:et\s+al\.?|&|and\s+[A-Z][A-Za-z'-]{1,24}))?)\s*,\s*((?:19|20)\d{2}[a-z]?)(?:\s*;\s*([^)]{4,160}))?\)/g;
  while ((m = parenAuthorYearRe.exec(body)) !== null) {
    const surname = m[1].split(/\s+/)[0].replace(/[^A-Za-z'-]/g, '').toLowerCase();
    const year = m[2].toLowerCase();
    if (surname.length >= 2) {
      addCitation(`cite:auth:${surname}_${year}`, m[0], 'author_year', 'in_text');
    }
    // Parse semicolon-separated additional citations inside the same parentheses
    if (m[3]) {
      const extraRe = /([A-Z][A-Za-z'-]{1,24})(?:\s+(?:et\s+al\.?|&|and\s+[A-Z][A-Za-z'-]{1,24}))?\s*,\s*((?:19|20)\d{2}[a-z]?)/g;
      let em;
      while ((em = extraRe.exec(m[3])) !== null) {
        const s2 = em[1].replace(/[^A-Za-z'-]/g, '').toLowerCase();
        addCitation(`cite:auth:${s2}_${em[2].toLowerCase()}`, em[0], 'author_year', 'in_text');
      }
    }
  }

  const narrativeAuthorYearRe = /\b([A-Z][A-Za-z'-]{1,24})\s+(?:et\s+al\.?|and\s+[A-Z][A-Za-z'-]{1,24})\s*\(((?:19|20)\d{2}[a-z]?)\)/g;
  while ((m = narrativeAuthorYearRe.exec(body)) !== null) {
    const surname = m[1].replace(/[^A-Za-z'-]/g, '').toLowerCase();
    if (surname.length >= 2) {
      addCitation(`cite:auth:${surname}_${m[2].toLowerCase()}`, m[0], 'author_year', 'in_text');
    }
  }

  // D. Internal structural references: Section/Sec./§, Table/Tab., Figure/Fig., Eq./Equation, Appendix/App., Theorem/Lemma/Algorithm
  const structPatterns = [
    { re: /\b(?:Sections?|Secs?\.)\s+([A-Z]?\d+(?:\.\d+)*)\b|§\s*([A-Z]?\d+(?:\.\d+)*)\b/gi, prefix: 'ref:sec:', kind: 'section_ref' },
    { re: /\b(?:Tables?|Tabs?\.)\s+([A-Z]?\d+(?:\.\d+)*)\b/gi, prefix: 'ref:tab:', kind: 'table_ref' },
    { re: /\b(?:Figures?|Figs?\.)\s+([A-Z]?\d+(?:\.\d+)*)\b/gi, prefix: 'ref:fig:', kind: 'figure_ref' },
    { re: /\b(?:Equations?|Eqs?\.?)\s*\(?\s*([A-Z]?\d+(?:\.\d+)*)\s*\)?/gi, prefix: 'ref:eq:', kind: 'equation_ref' },
    { re: /\b(?:Appendix|Appendices|App\.)\s+([A-Z](?:\.\d+)*)\b/gi, prefix: 'ref:app:', kind: 'appendix_ref' },
    { re: /\b(?:Theorem|Thm\.)\s+([A-Z]?\d+(?:\.\d+)*)\b/gi, prefix: 'ref:thm:', kind: 'theorem_ref' },
    { re: /\b(?:Lemma|Proposition|Corollary)\s+([A-Z]?\d+(?:\.\d+)*)\b/gi, prefix: 'ref:lem:', kind: 'lemma_ref' },
    { re: /\b(?:Algorithm|Alg\.)\s+([A-Z]?\d+(?:\.\d+)*)\b/gi, prefix: 'ref:alg:', kind: 'algorithm_ref' },
  ];

  for (const pat of structPatterns) {
    pat.re.lastIndex = 0;
    while ((m = pat.re.exec(body)) !== null) {
      const num = (m[1] || m[2] || '').trim().toLowerCase();
      if (num) addCitation(`${pat.prefix}${num}`, m[0], pat.kind, 'in_text');
    }
  }

  return results;
}

// ---------------------------------------------------------------------------
// 4. Generic BM25F Multi-Field Structural Index
// ---------------------------------------------------------------------------

function extractHeadingLinesAndTokens(bodyText) {
  const lines = String(bodyText ?? '').split(/\r?\n/);
  const headingLines = [];
  const tokens = [];

  for (let i = 0; i < lines.length; i += 1) {
    const line = lines[i].trim();
    if (!line) continue;
    const isMdHeading = /^#{1,6}\s+/.test(line);
    if (isMdHeading) {
      const clean = line.replace(/^#{1,6}\s+/, '').trim();
      headingLines.push(clean);

      // Index full breadcrumb segments (e.g. "3 Method > 3.1 Formulation")
      const segments = clean.split('>').map((s) => s.trim()).filter(Boolean);
      for (const seg of segments) {
        const normSeg = seg.toLowerCase().replace(/\s+/g, ' ');
        tokens.push(`hdr_seg:${normSeg}`);
        for (const w of tokenizeGeneralText(seg, { dropStopwords: true })) {
          tokens.push(w);
        }
        // Index explicit section number tokens e.g. `hdr_sec:3.1`, `hdr_sec:3`, `hdr_app:a`
        const mNum = /^(\d+(?:\.\d+)*)\b/.exec(seg);
        if (mNum) {
          tokens.push(`hdr_sec:${mNum[1]}`);
          const topSec = mNum[1].split('.')[0];
          tokens.push(`hdr_sec_top:${topSec}`);
        }
        const mApp = /^(?:Appendix\s+)?([A-Z](?:\.\d+)*)\b/.exec(seg);
        if (mApp && !/^(?:Abstract|Table|Figure|Front|Introduction|Conclusion|References)$/i.test(seg.split(/\s+/)[0])) {
          tokens.push(`hdr_app:${mApp[1].toLowerCase()}`);
        }
        if (/\babstract\b/i.test(seg)) tokens.push('hdr_sec:abstract');
        if (/\bconclusion\b/i.test(seg)) tokens.push('hdr_sec:conclusion');
        if (/\breferences\b/i.test(seg)) tokens.push('hdr_sec:references');
      }
    }
  }

  return { headingLines, tokens };
}

function buildTableFieldTokens(tableKeys) {
  const tokens = [];
  for (const tk of tableKeys) {
    if (tk.tableLabel) {
      const normLbl = tk.tableLabel.toLowerCase().replace(/\s+/g, '_');
      tokens.push(`tbl_lbl:${normLbl}`);
    }
    const hToks = tokenizeGeneralText(tk.header, { dropStopwords: true });
    const rToks = tokenizeGeneralText(tk.rowLabel, { dropStopwords: true });
    const vToks = tokenizeGeneralText(tk.cellValue, { dropStopwords: false });

    tokens.push(`tbl_h:${tk.header.toLowerCase()}`);
    tokens.push(`tbl_r:${tk.rowLabel.toLowerCase()}`);
    tokens.push(`tbl_v:${tk.cellValue.toLowerCase()}`);
    if (tk.unit) tokens.push(`tbl_u:${tk.unit.toLowerCase()}`);
    tokens.push(`tbl_hr:${tk.header.toLowerCase()}__${tk.rowLabel.toLowerCase()}`);
    tokens.push(`tbl_hv:${tk.header.toLowerCase()}__${tk.cellValue.toLowerCase()}`);
    tokens.push(`tbl_rv:${tk.rowLabel.toLowerCase()}__${tk.cellValue.toLowerCase()}`);
    tokens.push(`tbl_key:${tk.structKey}`);

    for (const t of hToks) tokens.push(`th:${t}`);
    for (const t of rToks) tokens.push(`tr:${t}`);
    for (const t of vToks) tokens.push(`tv:${t}`);
  }
  return tokens;
}

function buildCitationFieldTokens(citations, { includeUnscopedFallback = false } = {}) {
  const tokens = [];
  for (const c of citations) {
    if (c.scopedKey) {
      tokens.push(`scite:${c.scopedKey}`);
    }
    if (includeUnscopedFallback || !c.scopedKey) {
      tokens.push(`ucite:${c.citationKey}`);
    }
  }
  return tokens;
}

/**
 * Split any arbitrary document `{ id, text, sourceId?, documentId? }` into six
 * independent structural fields: `heading`, `body`, `formulas_raw`, `formulas_skeleton`,
 * `table_cells`, `citations`.
 */
export function extractDocumentStructuralFields(doc) {
  const rawText = String(doc?.text ?? '');
  const sourceId = normalizeScopePart(doc?.sourceId || 'default');
  const documentId = normalizeScopePart(doc?.documentId || inferDocumentIdFromEnvelope(rawText));
  const bodyText = stripDocumentEnvelope(rawText);

  const { headingLines, tokens: headingTokens } = extractHeadingLinesAndTokens(bodyText);

  // Strip Markdown heading prefix markers for body tokens while retaining text
  const bodyTokens = tokenizeGeneralText(bodyText, { dropStopwords: true });

  const formulas = extractFormulasFromMarkdown(bodyText);
  const formulaRawTokens = [];
  const formulaSkelTokens = [];
  for (const f of formulas) {
    formulaRawTokens.push(...f.rawTokens);
    formulaSkelTokens.push(...f.astSkeleton.tokens);
  }
  // If a document has formulas, emit a generic structural presence marker (zero domain hardcoding)
  if (formulas.length > 0) {
    formulaRawTokens.push('f_has_formula');
  }

  const tableKeys = extractTableStructKeys(bodyText, sourceId);
  const tableTokens = buildTableFieldTokens(tableKeys);
  if (tableKeys.length > 0) {
    tableTokens.push('tbl_has_table');
  }

  const citations = extractScopedCitations(rawText, { sourceId, documentId });
  // Store strictly scoped citation tokens when sourceId & documentId exist (prevents cross-doc bleed!)
  const citationTokens = buildCitationFieldTokens(citations, { includeUnscopedFallback: false });

  return {
    id: doc?.id ?? '',
    sourceId,
    documentId,
    headingLines,
    formulas,
    tableKeys,
    citations,
    fields: {
      heading: headingTokens,
      body: bodyTokens,
      formulas_raw: formulaRawTokens,
      formulas_skeleton: formulaSkelTokens,
      table_cells: tableTokens,
      citations: citationTokens,
    },
  };
}

/**
 * Parse a query string into per-field query terms AND independent structural anchor groups
 * (e.g. multiple section headings, explicit citations, formulas, table labels) so multi-hop
 * and multi-modal queries can score across all fields without losing scarce anchors.
 */
function parseStructuralQuery(query, { sourceId = '', documentId = '', enforceScopeBarrier = true } = {}) {
  const qStr = String(query ?? '').trim();
  const normSource = normalizeScopePart(sourceId);
  const normDoc = normalizeScopePart(documentId);

  // Strip exact documentId string from lexical query tokens if it matches envelope ID,
  // so documentId acts as a scope barrier rather than flooding body BM25 with every chunk.
  let cleanQ = qStr;
  if (normDoc && normDoc.length >= 4) {
    const esc = normDoc.replace(/[.*+?^${}()|[\]\\]/g, '\\$&');
    cleanQ = cleanQ.replace(new RegExp(`\\b${esc}\\b`, 'gi'), ' ').replace(/\s+/g, ' ').trim();
  }

  const fieldTerms = {
    heading: [],
    body: [],
    formulas_raw: [],
    formulas_skeleton: [],
    table_cells: [],
    citations: [],
  };
  const anchorGroups = [];

  // 1. Body terms
  const bodyToks = tokenizeGeneralText(cleanQ, { dropStopwords: true });
  fieldTerms.body.push(...bodyToks);

  // 2. Formula terms (explicit delimited/bare formulas + bare LaTeX macro names in query)
  const qFormulas = extractFormulasFromMarkdown(cleanQ);
  for (const f of qFormulas) {
    fieldTerms.formulas_raw.push(...f.rawTokens);
    fieldTerms.formulas_skeleton.push(...f.astSkeleton.tokens);
    anchorGroups.push({
      kind: 'formula',
      field: 'formulas_raw',
      terms: f.rawTokens.slice(0, 12),
      fallbackField: 'formulas_skeleton',
      fallbackTerms: f.astSkeleton.tokens.slice(0, 8),
    });
  }

  // Detect bare LaTeX macro tokens or explicit formula/equation intent words in query
  const bareWords = cleanQ.toLowerCase().match(/\b[a-z][a-z0-9_]*\b/g) || [];
  for (const w of bareWords) {
    if (BARE_LATEX_HINT_WORDS.has(w)) {
      fieldTerms.formulas_raw.push(`f_cmd:\\${w}`);
      fieldTerms.formulas_raw.push(w);
    }
  }
  if (/\b(?:latex|formula|equation|expression|mathematical)\b/i.test(cleanQ) || qFormulas.length > 0) {
    fieldTerms.formulas_raw.push('f_has_formula');
  }

  // 3. Citations / internal structural references (strictly scoped when enforceScopeBarrier && scope present)
  const qCitations = extractScopedCitations(cleanQ, { sourceId: normSource, documentId: normDoc });
  for (const c of qCitations) {
    if (enforceScopeBarrier && normSource && normDoc) {
      fieldTerms.citations.push(`scite:${c.scopedKey}`);
      anchorGroups.push({ kind: 'citation', field: 'citations', terms: [`scite:${c.scopedKey}`] });
    } else if (!enforceScopeBarrier) {
      if (c.scopedKey) fieldTerms.citations.push(`scite:${c.scopedKey}`);
      fieldTerms.citations.push(`ucite:${c.citationKey}`);
    } else if (c.scopedKey) {
      fieldTerms.citations.push(`scite:${c.scopedKey}`);
      anchorGroups.push({ kind: 'citation', field: 'citations', terms: [`scite:${c.scopedKey}`] });
    }
    // Cross-project Table / Section / Appendix references into table_cells & heading hints
    if (c.kind === 'table_ref') {
      const num = c.citationKey.replace(/^ref:tab:/, '');
      fieldTerms.table_cells.push(`tbl_lbl:table_${num}`);
      fieldTerms.table_cells.push('tbl_has_table');
      anchorGroups.push({ kind: 'table', field: 'table_cells', terms: [`tbl_lbl:table_${num}`, 'tbl_has_table'] });
    }
    if (c.kind === 'section_ref') {
      const sec = c.citationKey.replace(/^ref:sec:/, '');
      fieldTerms.heading.push(`hdr_sec:${sec}`);
    }
    if (c.kind === 'appendix_ref') {
      const app = c.citationKey.replace(/^ref:app:/, '');
      fieldTerms.heading.push(`hdr_app:${app}`);
    }
  }

  // 4. Table-oriented query cues (numbers, percentages, row/col words)
  const numMatches = cleanQ.match(/(?<![A-Za-z0-9_])(?:\d+\.\d+%?|\d{2,}%)(?![A-Za-z0-9_])/g) || [];
  for (const nm of numMatches) {
    const cleanNum = nm.replace(/%$/, '').toLowerCase();
    fieldTerms.table_cells.push(`tbl_v:${cleanNum}`);
    fieldTerms.table_cells.push(`tv:${cleanNum}`);
    if (nm.endsWith('%')) fieldTerms.table_cells.push('tbl_u:%');
  }
  for (const bt of bodyToks) {
    fieldTerms.table_cells.push(`th:${bt}`);
    fieldTerms.table_cells.push(`tr:${bt}`);
  }

  // 5. Heading clues (breadcrumb segments, numbered section patterns, canonical section names)
  // Support both explicit breadcrumb `"3 Method > 3.1 Formulation"` and multiple sections in one query `"Abstract 6 Conclusion"`
  const headingSignals = [];
  if (cleanQ.includes('>')) {
    // Extract segments around '>'
    const breadcrumbMatches = cleanQ.match(/[A-Za-z0-9][A-Za-z0-9.:'&\s-]{1,80}(?:\s*>\s*[A-Za-z0-9][A-Za-z0-9.:'&\s-]{1,80})+/g) || [];
    for (const bc of breadcrumbMatches) {
      const segs = bc.split('>').map((s) => s.trim()).filter(Boolean);
      for (const seg of segs) {
        headingSignals.push(seg);
        const segWords = tokenizeGeneralText(seg, { dropStopwords: true });
        fieldTerms.heading.push(...segWords);
        const mNum = /^(\d+(?:\.\d+)*)\b/.exec(seg);
        if (mNum) {
          fieldTerms.heading.push(`hdr_sec:${mNum[1]}`);
          fieldTerms.heading.push(`hdr_sec_top:${mNum[1].split('.')[0]}`);
        }
      }
      anchorGroups.push({
        kind: 'heading',
        field: 'heading',
        terms: Array.from(new Set(segs.flatMap((seg) => {
          const out = tokenizeGeneralText(seg, { dropStopwords: true });
          const mNum = /^(\d+(?:\.\d+)*)\b/.exec(seg);
          if (mNum) out.push(`hdr_sec:${mNum[1]}`);
          return out;
        }))),
      });
    }
  }

  // Detect standalone numbered section headers in query (e.g. "1 Introduction", "4 A Unified View", "6 Conclusion", "3.2 Dataset")
  const numberedHdrRe = /(?:^|[\s"“'(,;])(\d+(?:\.\d+)*)\s+([A-Z][A-Za-z-]*(?:\s+[A-Za-z][A-Za-z-]*){0,4})/g;
  let hm;
  while ((hm = numberedHdrRe.exec(cleanQ)) !== null) {
    const secNum = hm[1];
    const titlePart = hm[2];
    // Skip if preceded immediately by "Section " / "Table " / "Figure " (already handled as citation/ref)
    const preSlice = cleanQ.slice(Math.max(0, hm.index - 12), hm.index);
    if (/\b(?:Section|Sec\.|Table|Tab\.|Figure|Fig\.|Eq\.|Equation)\s*$/i.test(preSlice)) continue;
    const hToks = [`hdr_sec:${secNum}`, `hdr_sec_top:${secNum.split('.')[0]}`, ...tokenizeGeneralText(titlePart, { dropStopwords: true })];
    fieldTerms.heading.push(...hToks);
    anchorGroups.push({ kind: 'heading', field: 'heading', terms: Array.from(new Set(hToks)) });
  }

  // Detect standalone canonical section anchor words like "Abstract", "Appendix A"
  if (/\bAbstract\b/.test(cleanQ)) {
    fieldTerms.heading.push('hdr_sec:abstract', 'abstract');
    anchorGroups.push({ kind: 'heading', field: 'heading', terms: ['hdr_sec:abstract', 'abstract'] });
  }
  const appHdrRe = /\bAppendix\s+([A-Z](?:\.\d+)*)\b/gi;
  while ((hm = appHdrRe.exec(cleanQ)) !== null) {
    const appTok = `hdr_app:${hm[1].toLowerCase()}`;
    fieldTerms.heading.push(appTok, 'appendix');
    anchorGroups.push({ kind: 'heading', field: 'heading', terms: [appTok] });
  }

  // Also project general body tokens into heading field (lower multiplicity)
  for (const bt of bodyToks) {
    fieldTerms.heading.push(bt);
  }

  // Deduplicate query terms per field while preserving order
  for (const f of STRUCTURAL_FIELD_NAMES) {
    fieldTerms[f] = Array.from(new Set(fieldTerms[f]));
  }

  return {
    cleanQuery: cleanQ,
    fieldTerms,
    anchorGroups,
    headingSignals,
    hasExplicitFormula: qFormulas.length > 0,
    hasExplicitCitation: qCitations.length > 0,
  };
}

/**
 * Create a pure in-memory generic BM25F structural index over arbitrary documents.
 * Each document `{ id, text, sourceId?, documentId? }` is split into:
 *   `heading`, `body`, `formulas_raw`, `formulas_skeleton`, `table_cells`, `citations`.
 */
export function createStructuralBm25fIndex(docs = [], opts = {}) {
  const k1 = Number.isFinite(opts.k1) ? opts.k1 : 1.2;
  const baseWeights = { ...DEFAULT_FIELD_WEIGHTS, ...(opts.fieldWeights || {}) };
  const baseB = { ...DEFAULT_FIELD_B, ...(opts.fieldB || {}) };

  const indexedDocs = [];
  const fieldDf = Object.fromEntries(STRUCTURAL_FIELD_NAMES.map((f) => [f, new Map()]));
  const fieldTotalLen = Object.fromEntries(STRUCTURAL_FIELD_NAMES.map((f) => [f, 0]));
  const fieldNonEmptyDocs = Object.fromEntries(STRUCTURAL_FIELD_NAMES.map((f) => [f, 0]));

  for (let idx = 0; idx < docs.length; idx += 1) {
    const rawDoc = docs[idx];
    const extracted = extractDocumentStructuralFields(rawDoc);
    const fieldTf = {};
    const fieldLen = {};

    for (const f of STRUCTURAL_FIELD_NAMES) {
      const toks = extracted.fields[f];
      fieldLen[f] = toks.length;
      fieldTotalLen[f] += toks.length;
      if (toks.length > 0) fieldNonEmptyDocs[f] += 1;

      const tf = new Map();
      for (const t of toks) {
        tf.set(t, (tf.get(t) || 0) + 1);
      }
      fieldTf[f] = tf;

      const dfMap = fieldDf[f];
      for (const t of tf.keys()) {
        dfMap.set(t, (dfMap.get(t) || 0) + 1);
      }
    }

    indexedDocs.push({
      id: extracted.id || `doc-${idx}`,
      sourceId: extracted.sourceId,
      documentId: extracted.documentId,
      headingLines: extracted.headingLines,
      formulaCount: extracted.formulas.length,
      tableKeyCount: extracted.tableKeys.length,
      citationCount: extracted.citations.length,
      fieldTf,
      fieldLen,
    });
  }

  const N = Math.max(1, indexedDocs.length);
  const avgdl = Object.fromEntries(
    STRUCTURAL_FIELD_NAMES.map((f) => [
      f,
      fieldNonEmptyDocs[f] > 0 ? fieldTotalLen[f] / fieldNonEmptyDocs[f] : 1,
    ]),
  );

  function idf(field, term) {
    const df = fieldDf[field].get(term) || 0;
    if (df === 0) return 0;
    return Math.log(1 + (N - df + 0.5) / (df + 0.5));
  }

  function bm25FieldScore(docEntry, field, terms, bVal) {
    if (!terms.length || docEntry.fieldLen[field] === 0) return { score: 0, matched: 0 };
    const tfMap = docEntry.fieldTf[field];
    const dl = docEntry.fieldLen[field];
    const avg = Math.max(1, avgdl[field]);
    let sum = 0;
    let matched = 0;
    for (const t of terms) {
      const tf = tfMap.get(t);
      if (!tf) continue;
      matched += 1;
      const termIdf = idf(field, t);
      const normTf = (tf * (k1 + 1)) / (tf + k1 * (1 - bVal + bVal * (dl / avg)));
      sum += termIdf * normTf;
    }
    return { score: sum, matched };
  }

  /**
   * Score all indexed documents against `query` using multi-field BM25F with
   * same-document citation barrier and optional multi-anchor coverage balancing.
   */
  function scoreQuery(query, queryOpts = {}) {
    const limit = Math.max(1, Number(queryOpts.limit ?? 10));
    const sourceId = normalizeScopePart(queryOpts.sourceId || '');
    const documentId = normalizeScopePart(queryOpts.documentId || '');
    const enforceScopeBarrier = queryOpts.enforceScopeBarrier !== false;
    const strictDocumentFilter = Boolean(queryOpts.strictDocumentFilter);
    const multiAnchor = queryOpts.multiAnchor !== false;
    const minScore = Number.isFinite(queryOpts.minScore) ? queryOpts.minScore : 1e-6;
    const weights = { ...baseWeights, ...(queryOpts.fieldWeights || {}) };

    const parsedQ = parseStructuralQuery(query, {
      sourceId,
      documentId,
      enforceScopeBarrier,
    });

    const scored = [];
    for (const docEntry of indexedDocs) {
      if (strictDocumentFilter && documentId && docEntry.documentId !== documentId) {
        continue;
      }
      if (strictDocumentFilter && sourceId && docEntry.sourceId !== sourceId) {
        continue;
      }

      const fieldScores = {};
      const fieldMatched = {};
      let total = 0;

      for (const f of STRUCTURAL_FIELD_NAMES) {
        const res = bm25FieldScore(docEntry, f, parsedQ.fieldTerms[f], baseB[f]);
        fieldScores[f] = res.score;
        fieldMatched[f] = res.matched;
      }

      // Enforce invariant: formulas_skeleton is auxiliary and NEVER overrides exact formula match.
      // Cap skeleton contribution so an exact formula hit strictly dominates a skeleton-only hit.
      const exactFormulaBonus = fieldScores.formulas_raw > 0 ? fieldScores.formulas_raw * weights.formulas_raw : 0;
      const skelCap = parsedQ.hasExplicitFormula ? Math.max(0.5, exactFormulaBonus * 0.35 + 1.2) : 2.5;
      const skeletonContrib = Math.min(skelCap, fieldScores.formulas_skeleton * weights.formulas_skeleton);

      total = fieldScores.heading * weights.heading
        + fieldScores.body * weights.body
        + exactFormulaBonus
        + skeletonContrib
        + fieldScores.table_cells * weights.table_cells
        + fieldScores.citations * weights.citations;

      // Cross-field synergy bonus when BOTH heading/body AND an explicit structural field
      // (citations, formulas_raw, or table_cells) match in the same document.
      let activeStructuralFields = 0;
      if (fieldMatched.heading > 0) activeStructuralFields += 1;
      if (fieldMatched.citations > 0) activeStructuralFields += 1;
      if (fieldMatched.formulas_raw > 0) activeStructuralFields += 1;
      if (fieldMatched.table_cells > 0) activeStructuralFields += 1;
      if (activeStructuralFields >= 2) {
        total *= 1 + 0.14 * (activeStructuralFields - 1);
      }

      // Same-document scope barrier penalty if query specifies a documentId but candidate is foreign
      if (enforceScopeBarrier && documentId && docEntry.documentId && docEntry.documentId !== documentId) {
        total *= 0.25;
      }

      if (total > minScore) {
        scored.push({
          id: docEntry.id,
          sourceId: docEntry.sourceId,
          documentId: docEntry.documentId,
          score: Number(total.toFixed(6)),
          fieldScores: Object.fromEntries(
            STRUCTURAL_FIELD_NAMES.map((f) => [f, Number(fieldScores[f].toFixed(6))]),
          ),
          fieldMatched,
          docEntry,
        });
      }
    }

    scored.sort((a, b) => b.score - a.score || String(a.id).localeCompare(String(b.id)));

    // Generic multi-anchor coverage rerank (submodular coverage across distinct structural
    // anchors in a single query, e.g. two section headings in a cross-section query)
    let finalList = scored;
    if (multiAnchor && parsedQ.anchorGroups.length >= 2 && scored.length > 1) {
      const selected = [];
      const selectedIds = new Set();

      // Step 1: Ensure top candidate for each distinct structural anchor group is surfaced
      for (const ag of parsedQ.anchorGroups) {
        if (!ag.terms.length) continue;
        let best = null;
        let bestAgScore = 0;
        for (const cand of scored) {
          if (selectedIds.has(cand.id)) continue;
          const rPrimary = bm25FieldScore(cand.docEntry, ag.field, ag.terms, baseB[ag.field]);
          let agScore = rPrimary.score;
          if (agScore <= 0 && ag.fallbackField && ag.fallbackTerms?.length) {
            agScore = bm25FieldScore(cand.docEntry, ag.fallbackField, ag.fallbackTerms, baseB[ag.fallbackField]).score * 0.4;
          }
          if (agScore > 0) {
            // Prioritize specificity to the scarce anchor group over generic body length
            const combined = agScore * 3.0 + cand.score * 0.20;
            if (combined > bestAgScore) {
              bestAgScore = combined;
              best = cand;
            }
          }
        }
        if (best) {
          selected.push({ ...best, anchorSelected: true });
          selectedIds.add(best.id);
        }
        if (selected.length >= limit) break;
      }

      // Step 2: Fill remaining slots by overall BM25F score
      for (const cand of scored) {
        if (selected.length >= limit) break;
        if (!selectedIds.has(cand.id)) {
          selected.push({ ...cand, anchorSelected: false });
          selectedIds.add(cand.id);
        }
      }
      finalList = selected;
    }

    return finalList.slice(0, limit).map(({ docEntry: _omit, ...rest }) => rest);
  }

  return {
    fieldNames: STRUCTURAL_FIELD_NAMES,
    scoreQuery,
    stats() {
      return {
        docCount: indexedDocs.length,
        avgdl: { ...avgdl },
        fieldNonEmptyDocs: { ...fieldNonEmptyDocs },
      };
    },
  };
}

// ---------------------------------------------------------------------------
// 5. Orderless Local Path Reconstructor: Kahn + Beam Search + 2-Opt
//    Strictly uses ONLY visible fragment text — NEVER reads chunkOrd or hidden IDs!
// ---------------------------------------------------------------------------

function parseSectionHierarchyFromText(bodyText) {
  const lines = String(bodyText ?? '').split(/\r?\n/).map((l) => l.trim()).filter(Boolean);
  const foundKeys = [];

  function parseSingleHeadingString(rawHeading) {
    const clean = String(rawHeading ?? '').replace(/^#{1,6}\s*/, '').trim();
    if (!clean) return null;

    // Handle arbitrary-depth breadcrumb headings like "3 Method > 3.3 Metric > Recall"
    const segments = clean.split('>').map((s) => s.trim()).filter(Boolean);
    const deepest = segments[segments.length - 1] || clean;
    const top = segments[0] || clean;
    const fullHeading = segments.map((s) => s.toLowerCase().replace(/\s+/g, ' ')).join(' > ');

    if (/^(?:abstract|summary)\b/i.test(deepest) || /^(?:abstract|summary)\b/i.test(top)) {
      return { key: [0, 0, 0, 0], explicit: true, sectionId: 'abstract', depth: 1, fullHeading, deepestTitle: deepest };
    }

    // Search from deepest segment up to root for the most specific explicit numeric section number!
    // If a child segment has no own number (e.g. "3.3 Metric > Recall"), subOffset=1 places it strictly
    // AFTER its parent section intro ("3.3 Metric", subOffset=0) and BEFORE "3.4".
    for (let s = segments.length - 1; s >= 0; s -= 1) {
      const seg = segments[s];
      const mNum = /^(\d+)(?:\.(\d+))?(?:\.(\d+))?\b/.exec(seg);
      if (mNum) {
        const n1 = Number(mNum[1]);
        const n2 = Number(mNum[2] || 0);
        const n3 = Number(mNum[3] || 0);
        const extraChildDepth = segments.length - 1 - s;
        // Encode extra unnumbered child depth in slot 3 when n3 == 0 so "3.3 > Sub" follows "3.3"
        const effectiveN3 = n3 > 0 ? n3 : (extraChildDepth > 0 ? extraChildDepth * 0.5 : 0);
        const secId = [mNum[1], mNum[2], mNum[3]].filter(Boolean).join('.');
        return {
          key: [1, n1, n2, effectiveN3],
          explicit: true,
          sectionId: secId,
          depth: segments.length,
          fullHeading,
          deepestTitle: deepest,
          hasUnnumberedChild: extraChildDepth > 0,
        };
      }
    }

    // Search from deepest segment up to root for explicit Appendix numbering ("Appendix A", "A.1", "B Prompts")
    for (let s = segments.length - 1; s >= 0; s -= 1) {
      const seg = segments[s];
      const mApp = /^(?:Appendix\s+)?([A-Z])(?:\.(\d+))?(?:\.(\d+))?(?:\s+|:|$)/.exec(seg);
      if (mApp && !/^(?:Front|Table|Figure|Abstract|Introduction|Related|Method|Experiments|Results|Discussion|Conclusion|References|Reproducibility|Ethics|Limitations|Broader|Acknowledgments?)\b/i.test(seg)) {
        const letterIdx = mApp[1].charCodeAt(0) - 64;
        const n2 = Number(mApp[2] || 0);
        const n3 = Number(mApp[3] || 0);
        const extraChildDepth = segments.length - 1 - s;
        const effectiveN3 = n3 > 0 ? n3 : (extraChildDepth > 0 ? extraChildDepth * 0.5 : 0);
        const appId = [mApp[1], mApp[2], mApp[3]].filter(Boolean).join('.').toLowerCase();
        return {
          key: [2, letterIdx, n2, effectiveN3],
          explicit: true,
          sectionId: `app:${appId}`,
          depth: segments.length,
          fullHeading,
          deepestTitle: deepest,
          hasUnnumberedChild: extraChildDepth > 0,
        };
      }
    }

    // Canonical unnumbered academic section titles (soft/medium structural order)
    for (let s = segments.length - 1; s >= 0; s -= 1) {
      for (const pat of CANONICAL_SECTION_RANKS) {
        if (pat.re.test(segments[s])) {
          return {
            key: [...pat.rank],
            explicit: false,
            sectionId: segments[s].toLowerCase().slice(0, 32),
            depth: segments.length,
            fullHeading,
            deepestTitle: deepest,
            hasUnnumberedChild: false,
          };
        }
      }
    }

    return null;
  }

  for (let i = 0; i < lines.length; i += 1) {
    const line = lines[i];
    if (/^#{1,6}\s+/.test(line)) {
      const parsed = parseSingleHeadingString(line);
      if (parsed) foundKeys.push({ ...parsed, lineIdx: i });
    } else if (i === 0 && line.length <= 120 && !/[.!?]$/.test(line)) {
      // Unmarked first-line heading fallback (e.g. plain text "2.1 Method" or "Introduction")
      const parsed = parseSingleHeadingString(line);
      if (parsed) foundKeys.push({ ...parsed, lineIdx: 0 });
    }
  }

  return foundKeys;
}

function compareRankTuples(a, b) {
  for (let i = 0; i < 4; i += 1) {
    if (a[i] !== b[i]) return a[i] - b[i];
  }
  return 0;
}

function extractBoundaryWindows(bodyText) {
  // Remove Markdown heading lines & table separator lines when computing prose boundary continuity
  const proseLines = String(bodyText ?? '')
    .split(/\r?\n/)
    .map((l) => l.trim())
    .filter((l) => l && !/^#{1,6}\s+/.test(l) && !isTableSeparatorLine(l));

  const prose = proseLines.join(' ').replace(/\s+/g, ' ').trim();
  if (!prose) {
    return { headTokens: [], tailTokens: [], headBigrams: new Set(), tailBigrams: new Set(), firstSentence: '', lastSentence: '' };
  }

  const sentences = prose.split(/(?<=[.!?。！？])\s+/).filter(Boolean);
  const firstSentence = sentences.slice(0, 2).join(' ');
  const lastSentence = sentences.slice(-2).join(' ');

  const headTokens = tokenizeGeneralText(firstSentence, { dropStopwords: true }).slice(0, 36);
  const tailTokens = tokenizeGeneralText(lastSentence, { dropStopwords: true }).slice(-36);

  const makeBigrams = (toks) => {
    const s = new Set();
    for (let i = 0; i + 1 < toks.length; i += 1) {
      s.add(`${toks[i]}_${toks[i + 1]}`);
    }
    return s;
  };

  return {
    headTokens,
    tailTokens,
    headBigrams: makeBigrams(headTokens),
    tailBigrams: makeBigrams(tailTokens),
    firstSentence,
    lastSentence,
  };
}

/**
 * Extract all purely text-visible ordering clues for a single fragment.
 */
function extractFragmentOrderClues(text) {
  const body = stripDocumentEnvelope(text);
  const headings = parseSectionHierarchyFromText(body);
  const primaryHeading = headings[0] || null;
  const lastHeading = headings[headings.length - 1] || null;

  // Extract defined numbered objects (Table N body, Figure N caption, Equation (N), Theorem N)
  const definedObjects = { table: [], figure: [], equation: [], theorem: [] };
  const hasMarkdownTable = /\|\s*:?-{2,}:?\s*\|/.test(body);
  const lines = body.split(/\r?\n/);

  for (const line of lines) {
    const trimmed = line.trim();
    const mTabCap = /^(?:\*{0,2})?(?:Table|Tab\.)\s+([A-Z]?)(\d+)(?:\.(\d+))?(?:\*{0,2})?\s*[:.—-]/i.exec(trimmed);
    if (mTabCap) {
      const ord = (mTabCap[1] ? (mTabCap[1].charCodeAt(0) - 64) * 1000 : 0) + Number(mTabCap[2]) * 10 + Number(mTabCap[3] || 0);
      definedObjects.table.push({ id: `${mTabCap[1]}${mTabCap[2]}${mTabCap[3] ? '.' + mTabCap[3] : ''}`.toLowerCase(), ord });
    }
    const mFigCap = /^(?:\*{0,2})?(?:Figure|Fig\.)\s+([A-Z]?)(\d+)(?:\.(\d+))?(?:\*{0,2})?\s*[:.—-]/i.exec(trimmed);
    if (mFigCap) {
      const ord = (mFigCap[1] ? (mFigCap[1].charCodeAt(0) - 64) * 1000 : 0) + Number(mFigCap[2]) * 10 + Number(mFigCap[3] || 0);
      definedObjects.figure.push({ id: `${mFigCap[1]}${mFigCap[2]}${mFigCap[3] ? '.' + mFigCap[3] : ''}`.toLowerCase(), ord });
    }
    const mEqTag = /\\tag\{(\d+)\}|^\s*\((\d{1,3})\)\s*$/.exec(trimmed);
    if (mEqTag) {
      const num = Number(mEqTag[1] || mEqTag[2]);
      definedObjects.equation.push({ id: String(num), ord: num });
    }
    const mThm = /^(?:\*{0,2})?(?:Theorem|Lemma|Proposition|Algorithm)\s+(\d+)(?:\.(\d+))?(?:\*{0,2})?\s*[:.]/i.exec(trimmed);
    if (mThm) {
      const ord = Number(mThm[1]) * 10 + Number(mThm[2] || 0);
      definedObjects.theorem.push({ id: `${mThm[1]}${mThm[2] ? '.' + mThm[2] : ''}`, ord });
    }
  }
  // If chunk contains a Markdown table and mentions "Table N" anywhere without caption colon, record weakest table def
  if (hasMarkdownTable && definedObjects.table.length === 0) {
    const mAnyTab = /\bTable\s+([A-Z]?)(\d+)(?:\.(\d+))?\b/i.exec(body);
    if (mAnyTab) {
      const ord = (mAnyTab[1] ? (mAnyTab[1].charCodeAt(0) - 64) * 1000 : 0) + Number(mAnyTab[2]) * 10 + Number(mAnyTab[3] || 0);
      definedObjects.table.push({ id: `${mAnyTab[1]}${mAnyTab[2]}${mAnyTab[3] ? '.' + mAnyTab[3] : ''}`.toLowerCase(), ord });
    }
  }

  // Extract explicit directional section / object references
  const backwardRefs = new Set(); // references to earlier sections/objects ("as shown in Section 2", "previously in Eq. (1)")
  const forwardRefs = new Set();  // references to later sections/objects ("we will discuss in Section 5", "deferred to Appendix A")
  const mentionedObjects = { table: new Set(), figure: new Set(), equation: new Set() };

  const backSecRe = /\b(?:as\s+(?:shown|discussed|described|defined|introduced|noted|presented|outlined)|previously|earlier|above|from|recall(?:\s+from)?|following)\s+(?:in\s+)?(?:Section|Sec\.|§)\s*([A-Z]?\d+(?:\.\d+)*)\b/gi;
  let m;
  while ((m = backSecRe.exec(body)) !== null) backwardRefs.add(m[1].toLowerCase());

  const fwdSecRe = /\b(?:will\s+(?:discuss|present|describe|show|detail|evaluate|analyze)|detailed|deferred|see|further\s+discussed|below|later)\s+(?:in\s+|to\s+)?(?:Section|Sec\.|Appendix|App\.)\s*([A-Z]?\d*(?:\.\d+)*)\b/gi;
  while ((m = fwdSecRe.exec(body)) !== null) {
    const ref = m[1].trim().toLowerCase();
    if (ref) forwardRefs.add(ref);
  }

  const tabMentionRe = /\b(?:Table|Tab\.)\s+([A-Z]?\d+(?:\.\d+)*)\b/gi;
  while ((m = tabMentionRe.exec(body)) !== null) mentionedObjects.table.add(m[1].toLowerCase());
  const figMentionRe = /\b(?:Figure|Fig\.)\s+([A-Z]?\d+(?:\.\d+)*)\b/gi;
  while ((m = figMentionRe.exec(body)) !== null) mentionedObjects.figure.add(m[1].toLowerCase());
  const eqMentionRe = /\b(?:Equation|Eq\.?)\s*\(?\s*(\d+)\s*\)?/gi;
  while ((m = eqMentionRe.exec(body)) !== null) mentionedObjects.equation.add(m[1]);

  // Extract defined terms & acronym introductions (`Full Technical Phrase (ACRONYM)` & `defined as` / `we introduce` / `denote`)
  const definedTerms = new Set();
  const usedAcronyms = new Set();

  // Acronym introduction: 2+ words followed by `(ACR)` where ACR has 2-7 uppercase letters/digits
  const acroDefRe = /\b([A-Za-z][A-Za-z-]+(?:\s+[A-Za-z][A-Za-z-]+){1,5})\s*\(([A-Z][A-Z0-9-]{1,7})\)/g;
  while ((m = acroDefRe.exec(body)) !== null) {
    const acr = m[2];
    if (!/^(?:USA|PDF|API|URL|SQL|CPU|GPU|RAM|FIG|TAB|SEC|EQ)$/.test(acr)) {
      definedTerms.add(`acr:${acr}`);
    }
  }
  const acroUseRe = /\b([A-Z][A-Z0-9-]{1,7})\b/g;
  while ((m = acroUseRe.exec(body)) !== null) {
    const acr = m[1];
    if (acr.length >= 2 && /[A-Z]{2}/.test(acr)) {
      usedAcronyms.add(`acr:${acr}`);
    }
  }

  // Explicit definition sentences: "we introduce/propose/define/present X", "X is defined as", "we denote X by/as"
  const defIntroRe = /\b(?:we\s+(?:introduce|propose|define|present|formulate|design)|denote\s+(?:by\s+)?)\s+(?:the\s+|a\s+|an\s+)?([A-Za-z][A-Za-z0-9_-]{2,28}(?:\s+[A-Za-z0-9_-]{2,24})?)/gi;
  while ((m = defIntroRe.exec(body)) !== null) {
    const phrase = m[1].trim().toLowerCase();
    const toks = tokenizeGeneralText(phrase, { dropStopwords: true });
    if (toks.length >= 1 && toks[0].length >= 4) {
      definedTerms.add(`term:${toks.slice(0, 2).join('_')}`);
    }
  }
  const defAsRe = /\b([A-Za-z][A-Za-z0-9_-]{3,28})\s+(?:is|are)\s+defined\s+as\b/gi;
  while ((m = defAsRe.exec(body)) !== null) {
    const t = m[1].toLowerCase();
    if (!EN_STOPWORDS.has(t)) definedTerms.add(`term:${t}`);
  }

  // Extract inline discourse position cues (introductory vs continuative vs roadmap/concluding vs table-dominant)
  const boundary = extractBoundaryWindows(body);
  const firstSent = boundary.firstSentence;
  let discoursePosition = 0; // -1 = intro/start, 0 = neutral/middle, +1 = late/roadmap/concluding/table-tail
  if (/^(?:In\s+this\s+section|We\s+first\b|First,|To\s+begin|Recent\s+(?:advances|progress|work)|Large\s+language\s+models|Long-term|Over\s+the\s+past)/i.test(firstSent)) {
    discoursePosition -= 0.75;
  }
  if (/^(?:Second,|Third,|Next,|Moreover,|Furthermore,|In\s+addition,|However,|Nevertheless,|Specifically,|Building\s+on|Following\s+this|As\s+shown\s+in|Based\s+on|To\s+address|Motivated\s+by)/i.test(firstSent)) {
    discoursePosition += 0.30;
  }
  if (/^(?:Finally,|In\s+summary,|Overall,|Taken\s+together,|In\s+conclusion,|To\s+summarize,|Ultimately,)/i.test(firstSent)) {
    discoursePosition += 0.85;
  }
  // Academic roadmap / contribution summary cue: citing multiple distinct later sections (e.g., "Section 3 ... Section 4 ... Section 5")
  // or explicit "in summary" / "our contributions" typically appears toward the END of an Introduction/Overview section.
  const secRefsInBody = new Set();
  const anySecRefRe = /\b(?:Section|Sec\.|§)\s*(\d+(?:\.\d+)?)\b/gi;
  while ((m = anySecRefRe.exec(body)) !== null) {
    const refMaj = Number(m[1].split('.')[0]);
    const ownMaj = primaryHeading && primaryHeading.key[0] === 1 ? primaryHeading.key[1] : 0;
    if (refMaj > ownMaj) secRefsInBody.add(m[1]);
  }
  if (secRefsInBody.size >= 2 || /\b(?:our\s+(?:main\s+)?contributions|in\s+summary,\s+we|the\s+rest\s+of\s+(?:this|the)\s+paper)\b/i.test(body)) {
    discoursePosition += 0.75;
  }
  // Table-heavy or code/prompt-example-heavy chunk tends to follow narrative introduction inside the same section
  const tableLineCount = lines.filter((l) => l.includes('|')).length;
  const isTableDominant = hasMarkdownTable && tableLineCount / Math.max(1, lines.length) >= 0.35;
  if (isTableDominant) discoursePosition += 0.45;

  // All content tokens for term re-occurrence check
  const allTokensSet = new Set(tokenizeGeneralText(body, { dropStopwords: true }));

  // Check if fragment begins with a numbered list item or step indicator (e.g. "Step 1", "(1)", "1)")
  const stepStartM = /^(?:Step\s+(\d+)|\((\d+)\)|(\d+)\))\b/i.exec(firstSent);
  const stepNumber = stepStartM ? Number(stepStartM[1] || stepStartM[2] || stepStartM[3]) : null;

  return {
    body,
    headings,
    primaryHeading,
    lastHeading,
    definedObjects,
    mentionedObjects,
    backwardRefs,
    forwardRefs,
    definedTerms,
    usedAcronyms,
    allTokensSet,
    boundary,
    discoursePosition,
    isTableDominant,
    stepNumber,
  };
}

/**
 * Check if adding directed edge `u -> v` to adjacency list creates a cycle (DFS reachability from v to u).
 */
function wouldCreateCycle(adj, u, v, n) {
  if (u === v) return true;
  const visited = new Uint8Array(n);
  const stack = [v];
  visited[v] = 1;
  while (stack.length > 0) {
    const curr = stack.pop();
    if (curr === u) return true;
    const nexts = adj[curr];
    for (let k = 0; k < nexts.length; k += 1) {
      const nxt = nexts[k];
      if (!visited[nxt]) {
        visited[nxt] = 1;
        stack.push(nxt);
      }
    }
  }
  return false;
}

/**
 * Purely text-driven local path reconstructor (ZERO hidden `chunkOrd` usage).
 * Combines:
 *   1. Section hierarchy & canonical academic structure clues
 *   2. Monotonic numbering of embedded tables/figures/equations/steps
 *   3. Explicit backward/forward section & object references
 *   4. First-mention term/acronym definition -> re-occurrence partial orders
 *   5. IDF-weighted tail-to-head lexical & bigram continuity similarity
 * Solves constrained minimum-cost path via acyclic Kahn topological constraints +
 * Beam Search (beamWidth = 8) + 2-opt / 1-opt feasible local exchange in O(B_w * n^2).
 */
export function reconstructOrderBeam2Opt(fragments, opts = {}) {
  const input = Array.isArray(fragments) ? fragments : [];
  const n = input.length;
  if (n === 0) {
    return {
      orderedIds: [],
      orderedFragments: [],
      totalCost: 0,
      violatedHardConstraints: 0,
      violatedSoftConstraints: 0,
      diagnostics: { hardEdgeCount: 0, softEdgeCount: 0, twoOptImprovements: 0 },
    };
  }
  if (n === 1) {
    const onlyId = input[0]?.id ?? input[0]?.ptr ?? '0';
    return {
      orderedIds: [onlyId],
      orderedFragments: [input[0]],
      totalCost: 0,
      violatedHardConstraints: 0,
      violatedSoftConstraints: 0,
      diagnostics: { hardEdgeCount: 0, softEdgeCount: 0, twoOptImprovements: 0 },
    };
  }

  const beamWidth = Math.max(1, Math.min(32, Number(opts.beamWidth ?? 8)));
  const max2OptPasses = Math.max(1, Number(opts.max2OptPasses ?? 24));
  const weights = {
    alpha: Number.isFinite(opts.alpha) ? opts.alpha : 1.0, // heading
    beta: Number.isFinite(opts.beta) ? opts.beta : 0.75,   // citation / object ref
    chi: Number.isFinite(opts.chi) ? opts.chi : 0.65,      // term first-mention
    delta: Number.isFinite(opts.delta) ? opts.delta : 0.9, // tail-to-head continuity
    lambdaSoft: Number.isFinite(opts.lambdaSoft) ? opts.lambdaSoft : 1.4, // soft precedence penalty
  };

  // Strictly extract ONLY visible id and text — NEVER inspect chunkOrd or any hidden field!
  const nodes = input.map((frag, idx) => {
    const id = frag?.id ?? frag?.ptr ?? String(idx);
    const text = String(frag?.text ?? '');
    return {
      idx,
      id,
      clues: extractFragmentOrderClues(text),
    };
  });

  // Compute corpus-local token IDF across fragments for boundary continuity weighting
  const tokDf = new Map();
  for (const nd of nodes) {
    for (const t of nd.clues.allTokensSet) {
      tokDf.set(t, (tokDf.get(t) || 0) + 1);
    }
  }
  const localIdf = (t) => Math.log(1 + (n + 1) / ((tokDf.get(t) || 0) + 1));

  // Count how many fragments define each acronym/term so only unambiguous first-definitions emit edges
  const termDefinerCount = new Map();
  for (const nd of nodes) {
    for (const dt of nd.clues.definedTerms) {
      termDefinerCount.set(dt, (termDefinerCount.get(dt) || 0) + 1);
    }
  }

  // Pairwise continuity similarity cont(i -> j) in [0, 1]
  const contSim = Array.from({ length: n }, () => new Float64Array(n));
  for (let i = 0; i < n; i += 1) {
    const tailToks = new Set(nodes[i].clues.boundary.tailTokens);
    const tailBi = nodes[i].clues.boundary.tailBigrams;
    let tailWeightSum = 0;
    for (const t of tailToks) tailWeightSum += localIdf(t);

    for (let j = 0; j < n; j += 1) {
      if (i === j) continue;
      const headToks = new Set(nodes[j].clues.boundary.headTokens);
      const headBi = nodes[j].clues.boundary.headBigrams;

      let interW = 0;
      let headWeightSum = 0;
      for (const t of headToks) {
        const w = localIdf(t);
        headWeightSum += w;
        if (tailToks.has(t)) interW += w;
      }
      const denom = Math.sqrt(Math.max(1e-6, tailWeightSum) * Math.max(1e-6, headWeightSum));
      const lexSim = denom > 0 ? Math.min(1, interW / denom) : 0;

      let biInter = 0;
      for (const bi of tailBi) {
        if (headBi.has(bi)) biInter += 1;
      }
      const biDenom = Math.max(1, Math.min(tailBi.size, headBi.size));
      const biSim = (tailBi.size > 0 && headBi.size > 0) ? Math.min(1, biInter / biDenom) : 0;

      // Also check full-body rare-word affinity when heading is absent (keeps topically related chunks together)
      let bodyInter = 0;
      let bodyW = 0;
      const setA = nodes[i].clues.allTokensSet;
      const setB = nodes[j].clues.allTokensSet;
      const smaller = setA.size <= setB.size ? setA : setB;
      const larger = setA.size <= setB.size ? setB : setA;
      for (const t of smaller) {
        const w = localIdf(t);
        bodyW += w;
        if (larger.has(t)) bodyInter += w;
      }
      const topicSim = bodyW > 0 ? Math.min(1, bodyInter / bodyW) : 0;

      contSim[i][j] = Math.min(1, 0.55 * lexSim + 0.25 * biSim + 0.20 * topicSim);
    }
  }

  // Build candidate hard precedence edges (strictly DAG-verified) and soft precedence edges
  const hardCandidates = []; // { u, v, priority }
  const softEdges = [];      // { u, v, weight }
  const softEdgeSet = new Set();

  function addSoftEdge(u, v, weight) {
    if (u === v || weight <= 0) return;
    const key = `${u}->${v}`;
    if (softEdgeSet.has(key)) return;
    softEdgeSet.add(key);
    softEdges.push({ u, v, weight });
  }

  for (let i = 0; i < n; i += 1) {
    const ci = nodes[i].clues;
    const hi = ci.primaryHeading;
    for (let j = 0; j < n; j += 1) {
      if (i === j) continue;
      const cj = nodes[j].clues;
      const hj = cj.primaryHeading;

      // 1. Heading hierarchy constraints
      if (hi && hj) {
        const cmp = compareRankTuples(hi.key, hj.key);
        if (cmp < 0) {
          if (hi.explicit && hj.explicit) {
            hardCandidates.push({ u: i, v: j, priority: 100 });
          } else {
            // Canonical unnumbered titles (e.g. Introduction < Method < Conclusion)
            hardCandidates.push({ u: i, v: j, priority: 60 });
          }
        } else if (cmp === 0) {
          // Same primary heading: check monotonic embedded table/figure/equation/step numbering
          const minOrd = (arr) => (arr.length ? Math.min(...arr.map((x) => x.ord)) : null);
          const maxOrd = (arr) => (arr.length ? Math.max(...arr.map((x) => x.ord)) : null);

          for (const objKind of ['table', 'figure', 'equation', 'theorem']) {
            const maxI = maxOrd(ci.definedObjects[objKind]);
            const minJ = minOrd(cj.definedObjects[objKind]);
            if (maxI !== null && minJ !== null && maxI < minJ) {
              hardCandidates.push({ u: i, v: j, priority: 75 });
            }
          }
          if (ci.stepNumber !== null && cj.stepNumber !== null && ci.stepNumber < cj.stepNumber) {
            hardCandidates.push({ u: i, v: j, priority: 70 });
          }

          // Discourse position inside same section (intro -> body -> table/summary)
          if (ci.discoursePosition + 0.35 < cj.discoursePosition) {
            addSoftEdge(i, j, 0.7);
          }

          // Mentioning Table/Figure N in prose before Table/Figure N body within same section
          for (const objKind of ['table', 'figure']) {
            const jDefs = cj.definedObjects[objKind];
            const iDefs = new Set(ci.definedObjects[objKind].map((x) => x.id));
            for (const def of jDefs) {
              if (ci.mentionedObjects[objKind].has(def.id) && !iDefs.has(def.id) && !ci.isTableDominant) {
                addSoftEdge(i, j, 0.85);
              }
            }
          }
        }
      } else {
        // One or both fragments lack headings: check monotonic object/step numbering across them
        const minOrd = (arr) => (arr.length ? Math.min(...arr.map((x) => x.ord)) : null);
        const maxOrd = (arr) => (arr.length ? Math.max(...arr.map((x) => x.ord)) : null);
        for (const objKind of ['table', 'figure', 'equation', 'theorem']) {
          const maxI = maxOrd(ci.definedObjects[objKind]);
          const minJ = minOrd(cj.definedObjects[objKind]);
          if (maxI !== null && minJ !== null && maxI < minJ) {
            hardCandidates.push({ u: i, v: j, priority: 55 });
          }
        }
        if (ci.stepNumber !== null && cj.stepNumber !== null && ci.stepNumber < cj.stepNumber) {
          hardCandidates.push({ u: i, v: j, priority: 65 });
        }
      }

      // 2. Explicit backward & forward section references
      if (hi && cj.backwardRefs.has(hi.sectionId)) {
        addSoftEdge(i, j, 1.1);
      }
      if (hj && ci.forwardRefs.has(hj.sectionId)) {
        addSoftEdge(i, j, 1.0);
      }

      // 3. Unambiguous acronym / term first-mention -> re-occurrence partial order
      let termPrecedenceScore = 0;
      for (const dt of ci.definedTerms) {
        if ((termDefinerCount.get(dt) || 0) !== 1) continue;
        if (cj.definedTerms.has(dt)) continue;
        if (dt.startsWith('acr:') && cj.usedAcronyms.has(dt)) {
          termPrecedenceScore += 1.0;
        } else if (dt.startsWith('term:')) {
          const tParts = dt.slice(5).split('_');
          if (tParts.every((p) => cj.allTokensSet.has(p))) {
            termPrecedenceScore += 0.65;
          }
        }
      }
      if (termPrecedenceScore > 0) {
        // Only promote to soft edge (or medium hard edge when no explicit heading conflict)
        const headingAllows = !hi || !hj || compareRankTuples(hi.key, hj.key) <= 0;
        if (headingAllows) {
          addSoftEdge(i, j, Math.min(1.5, termPrecedenceScore));
        }
      }
    }
  }

  // 4. Generic sibling subheading enumeration order detector (purely text-driven):
  // When multiple unnumbered child subheadings share a parent section, detect whether
  // any fragment enumerates their titles in order (e.g., "SubA, SubB, and SubC") -> SubA < SubB < SubC.
  const siblingGroups = new Map();
  for (let i = 0; i < n; i += 1) {
    const hi = nodes[i].clues.primaryHeading;
    if (!hi || !hi.hasUnnumberedChild || !hi.deepestTitle) continue;
    const parentKey = hi.key.slice(0, 3).join('.');
    if (!siblingGroups.has(parentKey)) siblingGroups.set(parentKey, new Map());
    const byTitle = siblingGroups.get(parentKey);
    const titleNorm = hi.deepestTitle.toLowerCase().trim();
    if (!byTitle.has(titleNorm)) byTitle.set(titleNorm, []);
    byTitle.get(titleNorm).push(i);
  }
  for (const [, byTitle] of siblingGroups.entries()) {
    const titles = Array.from(byTitle.keys()).filter((t) => t.length >= 4);
    if (titles.length < 2) continue;
    const pairVotes = new Map();
    for (let k = 0; k < n; k += 1) {
      const bodyLow = nodes[k].clues.body.toLowerCase();
      const positions = [];
      for (const t of titles) {
        let pos = bodyLow.indexOf(t);
        if (pos === -1) {
          const words = tokenizeGeneralText(t, { dropStopwords: true });
          if (words.length >= 1) {
            const mWord = new RegExp(`\\b${words[0].replace(/[.*+?^${}()|[\]\\]/g, '\\$&')}\\b`).exec(bodyLow);
            if (mWord) pos = mWord.index;
          }
        }
        if (pos >= 0) positions.push({ t, pos });
      }
      if (positions.length >= 2) {
        positions.sort((a, b) => a.pos - b.pos);
        for (let a = 0; a < positions.length; a += 1) {
          for (let b = a + 1; b < positions.length; b += 1) {
            const pk = `${positions[a].t}|||${positions[b].t}`;
            pairVotes.set(pk, (pairVotes.get(pk) || 0) + 1);
          }
        }
      }
    }
    for (let a = 0; a < titles.length; a += 1) {
      for (let b = a + 1; b < titles.length; b += 1) {
        const ta = titles[a];
        const tb = titles[b];
        const vAB = pairVotes.get(`${ta}|||${tb}`) || 0;
        const vBA = pairVotes.get(`${tb}|||${ta}`) || 0;
        if (vAB > vBA) {
          for (const u of byTitle.get(ta)) {
            for (const v of byTitle.get(tb)) addSoftEdge(u, v, 0.95);
          }
        } else if (vBA > vAB) {
          for (const u of byTitle.get(tb)) {
            for (const v of byTitle.get(ta)) addSoftEdge(u, v, 0.95);
          }
        }
      }
    }
  }

  // Build strictly acyclic hard DAG (highest-priority edges first; cycle-creating edges degrade to soft edges)
  hardCandidates.sort((a, b) => b.priority - a.priority || a.u - b.u || a.v - b.v);
  const hardAdj = Array.from({ length: n }, () => []);
  const hardPredCount = new Int32Array(n);
  const hardEdgeMatrix = Array.from({ length: n }, () => new Uint8Array(n));
  let hardEdgeCount = 0;

  for (const hc of hardCandidates) {
    if (hardEdgeMatrix[hc.u][hc.v]) continue;
    if (!wouldCreateCycle(hardAdj, hc.u, hc.v, n)) {
      hardAdj[hc.u].push(hc.v);
      hardPredCount[hc.v] += 1;
      hardEdgeMatrix[hc.u][hc.v] = 1;
      hardEdgeCount += 1;
    } else {
      addSoftEdge(hc.u, hc.v, 0.8);
    }
  }

  // Pairwise transition cost matrix c_{ij} = alpha*c_heading + beta*c_citation + chi*c_term + delta*c_continuity
  const costMatrix = Array.from({ length: n }, () => new Float64Array(n));
  const softWeightMatrix = Array.from({ length: n }, () => new Float64Array(n));
  for (const se of softEdges) {
    softWeightMatrix[se.u][se.v] = Math.max(softWeightMatrix[se.u][se.v], se.weight);
  }

  for (let i = 0; i < n; i += 1) {
    const hi = nodes[i].clues.primaryHeading;
    for (let j = 0; j < n; j += 1) {
      if (i === j) continue;
      const hj = nodes[j].clues.primaryHeading;

      // c_heading in [0, 2]: identical full heading strongly coheres; adjacent next section has low cost
      let cHeading = 0.5;
      if (hi && hj) {
        const cmp = compareRankTuples(hi.key, hj.key);
        if (cmp === 0) {
          cHeading = (hi.fullHeading && hj.fullHeading && hi.fullHeading === hj.fullHeading) ? 0.02 : 0.42;
        } else if (cmp < 0) {
          const lvlDiff = hj.key[0] - hi.key[0];
          const majDiff = Math.abs(hj.key[1] - hi.key[1]);
          const minDiff = Math.abs(hj.key[2] - hi.key[2]);
          if (lvlDiff === 0 && majDiff === 0 && minDiff <= 1) cHeading = 0.12;
          else if (lvlDiff === 0 && majDiff <= 1) cHeading = 0.25;
          else cHeading = Math.min(1.0, 0.35 + 0.15 * (lvlDiff * 3 + majDiff));
        } else {
          cHeading = 2.0;
        }
      }

      // c_citation in [0, 1]: forward/supporting citation lowers transition cost; reverse raises it
      let cCitation = 0.5;
      const fwdSupport = softWeightMatrix[i][j];
      const revConflict = softWeightMatrix[j][i];
      if (fwdSupport > 0) cCitation = Math.max(0.05, 0.5 - 0.35 * Math.min(1, fwdSupport));
      if (revConflict > 0) cCitation = Math.min(1.4, cCitation + 0.55 * Math.min(1, revConflict));

      // c_term in [0, 1]: term definition -> re-occurrence lowers cost
      let cTerm = 0.5;
      let iDefinesForJ = 0;
      let jDefinesForI = 0;
      for (const dt of nodes[i].clues.definedTerms) {
        if (dt.startsWith('acr:') && nodes[j].clues.usedAcronyms.has(dt) && !nodes[j].clues.definedTerms.has(dt)) {
          iDefinesForJ += 1;
        }
      }
      for (const dt of nodes[j].clues.definedTerms) {
        if (dt.startsWith('acr:') && nodes[i].clues.usedAcronyms.has(dt) && !nodes[i].clues.definedTerms.has(dt)) {
          jDefinesForI += 1;
        }
      }
      if (iDefinesForJ > 0) cTerm = Math.max(0.05, 0.5 - 0.25 * Math.min(2, iDefinesForJ));
      if (jDefinesForI > 0) cTerm = Math.min(1.2, cTerm + 0.45 * Math.min(2, jDefinesForI));

      // c_continuity in [0, 1]: 1 - contSim(i -> j)
      const cContinuity = 1 - contSim[i][j];

      costMatrix[i][j] = weights.alpha * cHeading
        + weights.beta * cCitation
        + weights.chi * cTerm
        + weights.delta * cContinuity;
    }
  }

  // Initial node start-cost (prefers earliest heading & lowest discoursePosition at t=0)
  const startCost = new Float64Array(n);
  const headedCount = nodes.filter((nd) => nd.clues.primaryHeading !== null).length;
  const unheadedBias = headedCount >= Math.ceil(n * 0.5) ? 5.5 : 1.5;
  for (let i = 0; i < n; i += 1) {
    const hi = nodes[i].clues.primaryHeading;
    const rankBias = hi ? (hi.key[0] * 4 + hi.key[1] * 0.25 + hi.key[2] * 0.05 + hi.key[3] * 0.02) : unheadedBias;
    startCost[i] = rankBias + nodes[i].clues.discoursePosition * 0.45;
  }

  // Full path objective evaluator: sum c_{\pi_t, \pi_{t+1}} + lambda * sum I[soft violated]
  function evaluateSequence(seq) {
    const pos = new Int32Array(n);
    for (let t = 0; t < seq.length; t += 1) pos[seq[t]] = t;

    let transCost = startCost[seq[0]] * 0.25;
    for (let t = 0; t + 1 < seq.length; t += 1) {
      transCost += costMatrix[seq[t]][seq[t + 1]];
    }

    let softPenalty = 0;
    let violatedSoft = 0;
    for (let k = 0; k < softEdges.length; k += 1) {
      const se = softEdges[k];
      if (pos[se.u] > pos[se.v]) {
        softPenalty += weights.lambdaSoft * se.weight;
        violatedSoft += 1;
      }
    }

    return { total: transCost + softPenalty, violatedSoft };
  }

  function isHardFeasible(seq) {
    const pos = new Int32Array(n);
    for (let t = 0; t < seq.length; t += 1) pos[seq[t]] = t;
    for (let u = 0; u < n; u += 1) {
      const adj = hardAdj[u];
      const pu = pos[u];
      for (let k = 0; k < adj.length; k += 1) {
        if (pu > pos[adj[k]]) return false;
      }
    }
    return true;
  }

  // Step 1: Kahn-constrained Beam Search (beamWidth = 8, O(B_w * n^2))
  // Each beam state tracks { seq, used: Uint8Array, indeg: Int32Array, cost }
  const initialReady = [];
  for (let i = 0; i < n; i += 1) {
    if (hardPredCount[i] === 0) initialReady.push(i);
  }
  initialReady.sort((a, b) => startCost[a] - startCost[b] || a - b);

  let beam = initialReady.slice(0, beamWidth).map((firstIdx) => {
    const used = new Uint8Array(n);
    used[firstIdx] = 1;
    const indeg = Int32Array.from(hardPredCount);
    for (const nxt of hardAdj[firstIdx]) indeg[nxt] -= 1;
    return {
      seq: [firstIdx],
      used,
      indeg,
      cost: startCost[firstIdx] * 0.25,
    };
  });

  // Pre-index incoming soft edges per node so beam search accounts for soft violations incrementally
  const softPredecessors = Array.from({ length: n }, () => []);
  for (const se of softEdges) {
    softPredecessors[se.v].push({ u: se.u, weight: se.weight });
  }

  for (let step = 1; step < n; step += 1) {
    const nextBeam = [];
    for (let b = 0; b < beam.length; b += 1) {
      const state = beam[b];
      const last = state.seq[state.seq.length - 1];

      for (let cand = 0; cand < n; cand += 1) {
        if (state.used[cand] || state.indeg[cand] !== 0) continue;

        // Incremental cost = transition cost + penalty for any soft predecessor not yet placed
        let incSoftPen = 0;
        const sp = softPredecessors[cand];
        for (let k = 0; k < sp.length; k += 1) {
          if (!state.used[sp[k].u]) {
            incSoftPen += weights.lambdaSoft * sp[k].weight;
          }
        }
        const candCost = state.cost + costMatrix[last][cand] + incSoftPen;
        nextBeam.push({ parentIdx: b, cand, cost: candCost });
      }
    }

    nextBeam.sort((a, b) => a.cost - b.cost || a.cand - b.cand);

    // Deduplicate beam states with identical (lastNode, usedSignature) to preserve diversity
    const chosen = [];
    const seenSig = new Set();
    for (let k = 0; k < nextBeam.length && chosen.length < beamWidth; k += 1) {
      const item = nextBeam[k];
      const parent = beam[item.parentIdx];
      const used = Uint8Array.from(parent.used);
      used[item.cand] = 1;
      // Compact signature: last node + bit-packed string of used flags
      let sig = `${item.cand}:`;
      for (let u = 0; u < n; u += 1) sig += used[u] ? '1' : '0';
      if (seenSig.has(sig)) continue;
      seenSig.add(sig);

      const indeg = Int32Array.from(parent.indeg);
      for (const nxt of hardAdj[item.cand]) indeg[nxt] -= 1;
      chosen.push({
        seq: [...parent.seq, item.cand],
        used,
        indeg,
        cost: item.cost,
      });
    }

    if (chosen.length === 0) break;
    beam = chosen;
  }

  let bestSeq = beam[0]?.seq || Array.from({ length: n }, (_, i) => i);
  let bestEval = evaluateSequence(bestSeq);
  for (let b = 1; b < beam.length; b += 1) {
    const ev = evaluateSequence(beam[b].seq);
    if (ev.total < bestEval.total) {
      bestEval = ev;
      bestSeq = beam[b].seq;
    }
  }
  bestSeq = [...bestSeq];

  // Step 2: Feasible 2-opt segment reversal + 1-opt relocation local search (O(n^2) per pass)
  let twoOptImprovements = 0;
  for (let pass = 0; pass < max2OptPasses; pass += 1) {
    let improved = false;

    // 2-opt reversal of sub-segment [i..j]
    for (let i = 0; i < n - 1; i += 1) {
      for (let j = i + 1; j < n; j += 1) {
        const trial = bestSeq.slice();
        let lo = i;
        let hi = j;
        while (lo < hi) {
          const tmp = trial[lo];
          trial[lo] = trial[hi];
          trial[hi] = tmp;
          lo += 1;
          hi -= 1;
        }
        if (!isHardFeasible(trial)) continue;
        const ev = evaluateSequence(trial);
        if (ev.total + 1e-9 < bestEval.total) {
          bestSeq = trial;
          bestEval = ev;
          twoOptImprovements += 1;
          improved = true;
        }
      }
    }

    // 1-opt relocation: move node from index i to index j
    for (let i = 0; i < n; i += 1) {
      for (let j = 0; j < n; j += 1) {
        if (i === j || j === i - 1) continue;
        const trial = bestSeq.slice();
        const [moved] = trial.splice(i, 1);
        trial.splice(j, 0, moved);
        if (!isHardFeasible(trial)) continue;
        const ev = evaluateSequence(trial);
        if (ev.total + 1e-9 < bestEval.total) {
          bestSeq = trial;
          bestEval = ev;
          twoOptImprovements += 1;
          improved = true;
        }
      }
    }

    if (!improved) break;
  }

  // Final hard constraint verification
  const finalPos = new Int32Array(n);
  for (let t = 0; t < bestSeq.length; t += 1) finalPos[bestSeq[t]] = t;
  let violatedHardConstraints = 0;
  for (let u = 0; u < n; u += 1) {
    for (const v of hardAdj[u]) {
      if (finalPos[u] > finalPos[v]) violatedHardConstraints += 1;
    }
  }

  return {
    orderedIds: bestSeq.map((idx) => nodes[idx].id),
    orderedFragments: bestSeq.map((idx) => input[idx]),
    totalCost: Number(bestEval.total.toFixed(6)),
    violatedHardConstraints,
    violatedSoftConstraints: bestEval.violatedSoft,
    diagnostics: {
      hardEdgeCount,
      softEdgeCount: softEdges.length,
      twoOptImprovements,
      beamWidth,
    },
  };
}
