// benchmarks/v4/paper-slicer.mjs
// Deterministic zero-OCR-loss arXiv HTML -> Markdown+LaTeX semantic slicer
// + shuffled ingestion pool generator + 54-question structured T6 benchmark builder.
// Pure Node 22, zero third-party dependencies, linear-time HTML scanning (no catastrophic regex backtracking).

import fs from 'node:fs';
import path from 'node:path';
import {
  DEFAULT_SEED,
  deterministicShuffle,
  estimateTokens,
  extractFormulas,
  extractNumbers,
  kendallTau,
  normalizeFormula,
  sha256Text,
} from './v4-utils.mjs';

const NAMED_ENTITIES = {
  amp: '&',
  lt: '<',
  gt: '>',
  quot: '"',
  apos: "'",
  nbsp: ' ',
  ndash: '-',
  mdash: '--',
  minus: '-',
  times: 'x',
  plusmn: '+/-',
  le: '<=',
  ge: '>=',
  ne: '!=',
  approx: '~=',
  lsquo: "'",
  rsquo: "'",
  ldquo: '"',
  rdquo: '"',
  hellip: '...',
  middot: '*',
  bull: '*',
  copy: '(c)',
  reg: '(R)',
  trade: '(TM)',
  ensp: ' ',
  emsp: ' ',
  thinsp: ' ',
  zwj: '',
  zwnj: '',
};

export function decodeHtmlEntities(str) {
  return String(str ?? '').replace(/&(#x[0-9a-fA-F]+|#[0-9]+|[a-zA-Z]+);/g, (m, code) => {
    if (code[0] === '#') {
      const cp = code[1] === 'x' || code[1] === 'X'
        ? parseInt(code.slice(2), 16)
        : parseInt(code.slice(1), 10);
      if (Number.isFinite(cp) && cp >= 0 && cp <= 0x10FFFF) {
        try { return String.fromCodePoint(cp); } catch { return m; }
      }
      return m;
    }
    return Object.prototype.hasOwnProperty.call(NAMED_ENTITIES, code) ? NAMED_ENTITIES[code] : m;
  });
}

function getAttr(tagHtml, attrName) {
  const re = new RegExp(`\\b${attrName}\\s*=\\s*(?:"([^"]*)"|'([^']*)')`, 'i');
  const m = re.exec(tagHtml);
  return m ? decodeHtmlEntities(m[1] ?? m[2] ?? '') : '';
}

/**
 * Find matching closing tag index for an element starting at openStart (linear scan, handles nesting).
 */
function findMatchingTagEnd(html, tagName, openStart) {
  const openTagEnd = html.indexOf('>', openStart);
  if (openTagEnd < 0) return { innerStart: html.length, innerEnd: html.length, outerEnd: html.length };
  if (html[openTagEnd - 1] === '/') {
    return { innerStart: openTagEnd + 1, innerEnd: openTagEnd + 1, outerEnd: openTagEnd + 1 };
  }
  const lower = html.toLowerCase();
  const openNeedle = `<${tagName.toLowerCase()}`;
  const closeNeedle = `</${tagName.toLowerCase()}`;
  let depth = 1;
  let cursor = openTagEnd + 1;
  const len = html.length;

  while (cursor < len && depth > 0) {
    const nextOpen = lower.indexOf(openNeedle, cursor);
    const nextClose = lower.indexOf(closeNeedle, cursor);
    if (nextClose < 0) {
      return { innerStart: openTagEnd + 1, innerEnd: len, outerEnd: len };
    }
    if (nextOpen >= 0 && nextOpen < nextClose) {
      const afterChar = lower[nextOpen + openNeedle.length];
      if (afterChar === ' ' || afterChar === '>' || afterChar === '\t' || afterChar === '\n' || afterChar === '/') {
        const gt = lower.indexOf('>', nextOpen);
        if (gt < 0) break;
        if (lower[gt - 1] !== '/') depth += 1;
        cursor = gt + 1;
      } else {
        cursor = nextOpen + openNeedle.length;
      }
    } else {
      const gt = lower.indexOf('>', nextClose);
      if (gt < 0) return { innerStart: openTagEnd + 1, innerEnd: nextClose, outerEnd: len };
      depth -= 1;
      if (depth === 0) {
        return { innerStart: openTagEnd + 1, innerEnd: nextClose, outerEnd: gt + 1 };
      }
      cursor = gt + 1;
    }
  }
  return { innerStart: openTagEnd + 1, innerEnd: len, outerEnd: len };
}

/**
 * Replace every <math ...>...</math> block linearly with exact LaTeX ($...$ or $$...$$)
 * extracted from <annotation encoding="application/x-tex"> or alttext.
 */
export function convertMathMlToLatex(html, { forceBlock = false } = {}) {
  const lower = html.toLowerCase();
  let out = '';
  let cursor = 0;

  while (cursor < html.length) {
    const start = lower.indexOf('<math', cursor);
    if (start < 0) {
      out += html.slice(cursor);
      break;
    }
    const nextCh = lower[start + 5];
    if (nextCh && !/[\s>/]/.test(nextCh)) {
      out += html.slice(cursor, start + 5);
      cursor = start + 5;
      continue;
    }
    out += html.slice(cursor, start);
    const openGt = html.indexOf('>', start);
    const openTag = openGt >= 0 ? html.slice(start, openGt + 1) : '';
    const span = findMatchingTagEnd(html, 'math', start);
    const inner = html.slice(span.innerStart, span.innerEnd);

    let tex = '';
    const annIdx = inner.toLowerCase().indexOf('application/x-tex');
    if (annIdx >= 0) {
      const annGt = inner.indexOf('>', annIdx);
      const annClose = inner.toLowerCase().indexOf('</annotation', annGt);
      if (annGt >= 0 && annClose > annGt) {
        tex = decodeHtmlEntities(inner.slice(annGt + 1, annClose)).trim();
      }
    }
    if (!tex) {
      tex = getAttr(openTag, 'alttext').trim();
    }
    if (!tex) {
      tex = decodeHtmlEntities(inner.replace(/<[^>]+>/g, ' ')).replace(/\s+/g, ' ').trim();
    }

    const isBlock = forceBlock || /\bdisplay\s*=\s*["']block["']/i.test(openTag);
    if (tex) {
      const cleaned = tex.replace(/\s+/g, ' ').trim();
      out += isBlock ? `\n$$${cleaned}$$\n` : `$${cleaned}$`;
    }
    cursor = span.outerEnd;
  }
  return out;
}

function stripTagsToText(fragment) {
  const withLatex = convertMathMlToLatex(fragment);
  // Strip script/style/annotation leftovers
  const clean = withLatex
    .replace(/<(script|style|svg)\b[^>]*>[\s\S]*?<\/\1>/gi, ' ')
    .replace(/<br\s*\/?>/gi, '\n')
    .replace(/<\/(?:p|div|li|tr)>/gi, '\n')
    .replace(/<[^>]+>/g, ' ');
  return decodeHtmlEntities(clean)
    .replace(/[ \t]+\n/g, '\n')
    .replace(/\n[ \t]+/g, '\n')
    .replace(/[ \t]{2,}/g, ' ')
    .replace(/\n{3,}/g, '\n\n')
    .trim();
}

function parseTableToMarkdown(tableHtml, captionText = '') {
  const withLatex = convertMathMlToLatex(tableHtml);
  const rows = [];
  const lower = withLatex.toLowerCase();
  let cursor = 0;

  while (cursor < withLatex.length) {
    const trStart = lower.indexOf('<tr', cursor);
    if (trStart < 0) break;
    const trSpan = findMatchingTagEnd(withLatex, 'tr', trStart);
    const trInner = withLatex.slice(trSpan.innerStart, trSpan.innerEnd);
    const cells = [];
    let cPos = 0;
    const trLower = trInner.toLowerCase();
    while (cPos < trInner.length) {
      const nextTd = trLower.indexOf('<td', cPos);
      const nextTh = trLower.indexOf('<th', cPos);
      let cellStart = -1;
      let cellTag = '';
      if (nextTd >= 0 && (nextTh < 0 || nextTd < nextTh)) {
        cellStart = nextTd;
        cellTag = 'td';
      } else if (nextTh >= 0) {
        cellStart = nextTh;
        cellTag = 'th';
      } else {
        break;
      }
      const cellSpan = findMatchingTagEnd(trInner, cellTag, cellStart);
      const cellInner = trInner.slice(cellSpan.innerStart, cellSpan.innerEnd);
      const cellTxt = decodeHtmlEntities(cellInner.replace(/<[^>]+>/g, ' '))
        .replace(/\|/g, '\\|')
        .replace(/\s+/g, ' ')
        .trim();
      cells.push(cellTxt);
      cPos = cellSpan.outerEnd;
    }
    if (cells.some((c) => c.length > 0)) rows.push(cells);
    cursor = trSpan.outerEnd;
  }

  if (!rows.length) return captionText ? `[Table] ${captionText}` : '';
  const colCount = Math.max(...rows.map((r) => r.length));
  const padded = rows.map((r) => {
    const copy = [...r];
    while (copy.length < colCount) copy.push('');
    return copy;
  });
  const mdLines = [];
  if (captionText) mdLines.push(`**${captionText}**`);
  mdLines.push('| ' + padded[0].join(' | ') + ' |');
  mdLines.push('| ' + padded[0].map(() => '---').join(' | ') + ' |');
  for (let i = 1; i < padded.length; i += 1) {
    mdLines.push('| ' + padded[i].join(' | ') + ' |');
  }
  return mdLines.join('\n');
}

function extractCitationsAndAnchors(text) {
  const src = String(text ?? '');
  const anchors = new Set();
  const patterns = [
    /\b(?:Table|Tab\.|Figure|Fig\.|Section|Sec\.|Appendix|Algorithm|Equation|Eq\.)\s*[A-Z]?\d+(?:\.\d+)?\b/g,
    /\([A-Z][A-Za-z-]+(?:\s+et\s+al\.)?,?\s*(?:19|20)\d{2}[a-z]?\)/g,
    /\b[A-Z][A-Za-z-]+\s+et\s+al\.\s*\((?:19|20)\d{2}[a-z]?\)/g,
  ];
  for (const re of patterns) {
    re.lastIndex = 0;
    let m;
    while ((m = re.exec(src)) !== null) {
      anchors.add(m[0].replace(/\s+/g, ' ').trim());
    }
  }
  return Array.from(anchors);
}

/**
 * Linear DOM block extractor for arXiv HTML (LaTeXML output).
 * Extracts ordered semantic blocks with exact section paths, preserving full formulas & tables.
 */
export function parseArxivHtmlToBlocks(html, { paperId = 'unknown', includeReferences = false } = {}) {
  // Isolate <article class="ltx_document"> if present
  let body = html;
  const artIdx = html.toLowerCase().indexOf('<article');
  if (artIdx >= 0) {
    const artSpan = findMatchingTagEnd(html, 'article', artIdx);
    body = html.slice(artSpan.innerStart, artSpan.innerEnd);
  } else {
    const bodyIdx = html.toLowerCase().indexOf('<body');
    if (bodyIdx >= 0) {
      const bodySpan = findMatchingTagEnd(html, 'body', bodyIdx);
      body = html.slice(bodySpan.innerStart, bodySpan.innerEnd);
    }
  }

  // Extract document title
  let paperTitle = paperId;
  const titleIdx = body.indexOf('ltx_title_document');
  if (titleIdx >= 0) {
    const h1Start = body.lastIndexOf('<h1', titleIdx);
    if (h1Start >= 0) {
      const h1Span = findMatchingTagEnd(body, 'h1', h1Start);
      paperTitle = stripTagsToText(body.slice(h1Span.innerStart, h1Span.innerEnd))
        .replace(/-\s*\n\s*/g, '')
        .replace(/\s+/g, ' ')
        .replace(/\s+:/g, ':')
        .trim();
    }
  }

  // Locate bibliography boundary so we don't flood chunks with raw bibliography entries
  let bibStart = -1;
  const bibMatch = /<section\b[^>]*class="[^"]*ltx_bibliography[^"]*"/i.exec(body);
  if (bibMatch) bibStart = bibMatch.index;
  const mainBody = includeReferences || bibStart < 0 ? body : body.slice(0, bibStart);

  const blocks = [];
  const sectionStack = []; // [{ level, title }]
  let cursor = 0;
  const len = mainBody.length;
  const tagRe = /<(h[1-6]|div|figure|table|p|ul|ol|blockquote)\b[^>]*>/gi;

  while (cursor < len) {
    tagRe.lastIndex = cursor;
    const m = tagRe.exec(mainBody);
    if (!m) break;
    const tag = m[1].toLowerCase();
    const openTag = m[0];
    const start = m.index;
    const cls = getAttr(openTag, 'class');
    const id = getAttr(openTag, 'id');

    // Skip authors / nav / footnotes noise wrappers
    if (/\b(?:ltx_authors|ltx_dates|ltx_TOC|ltx_page_header|ltx_page_footer)\b/.test(cls)) {
      const sp = findMatchingTagEnd(mainBody, tag, start);
      cursor = sp.outerEnd;
      continue;
    }

    // Abstract container
    if (tag === 'div' && /\bltx_abstract\b/.test(cls)) {
      const sp = findMatchingTagEnd(mainBody, 'div', start);
      const inner = mainBody.slice(sp.innerStart, sp.innerEnd);
      const txt = stripTagsToText(inner).replace(/^Abstract\s*/i, '').trim();
      if (txt.length >= 40) {
        blocks.push({
          kind: 'abstract',
          sectionPath: ['Abstract'],
          id: id || 'abstract',
          text: `### Abstract\n\n${txt}`,
        });
      }
      cursor = sp.outerEnd;
      continue;
    }

    // Headings update sectionStack
    if (/^h[1-6]$/.test(tag)) {
      const sp = findMatchingTagEnd(mainBody, tag, start);
      const headingText = stripTagsToText(mainBody.slice(sp.innerStart, sp.innerEnd));
      if (headingText && !/\bltx_title_document\b/.test(cls) && !/^Abstract$/i.test(headingText)) {
        const level = Number(tag[1]);
        while (sectionStack.length > 0 && sectionStack[sectionStack.length - 1].level >= level) {
          sectionStack.pop();
        }
        sectionStack.push({ level, title: headingText });
      }
      cursor = sp.outerEnd;
      continue;
    }

    // Complete Table figure
    if (tag === 'figure' && /\bltx_table\b/.test(cls)) {
      const sp = findMatchingTagEnd(mainBody, 'figure', start);
      const inner = mainBody.slice(sp.innerStart, sp.innerEnd);
      let caption = '';
      const capIdx = inner.toLowerCase().indexOf('<figcaption');
      if (capIdx >= 0) {
        const capSp = findMatchingTagEnd(inner, 'figcaption', capIdx);
        caption = stripTagsToText(inner.slice(capSp.innerStart, capSp.innerEnd));
      }
      const tblIdx = inner.toLowerCase().indexOf('<table');
      let md = '';
      if (tblIdx >= 0) {
        const tblSp = findMatchingTagEnd(inner, 'table', tblIdx);
        md = parseTableToMarkdown(inner.slice(tblIdx, tblSp.outerEnd), caption);
      } else {
        md = stripTagsToText(inner);
      }
      if (md.length >= 25) {
        blocks.push({
          kind: 'table',
          sectionPath: sectionStack.length ? sectionStack.map((s) => s.title) : ['Front Matter'],
          id: id || `table_${blocks.length}`,
          caption,
          text: md,
        });
      }
      cursor = sp.outerEnd;
      continue;
    }

    // Figure caption
    if (tag === 'figure' && /\bltx_figure\b/.test(cls)) {
      const sp = findMatchingTagEnd(mainBody, 'figure', start);
      const inner = mainBody.slice(sp.innerStart, sp.innerEnd);
      const capIdx = inner.toLowerCase().indexOf('<figcaption');
      if (capIdx >= 0) {
        const capSp = findMatchingTagEnd(inner, 'figcaption', capIdx);
        const caption = stripTagsToText(inner.slice(capSp.innerStart, capSp.innerEnd));
        if (caption.length >= 20) {
          blocks.push({
            kind: 'figure_caption',
            sectionPath: sectionStack.length ? sectionStack.map((s) => s.title) : ['Front Matter'],
            id: id || `fig_${blocks.length}`,
            caption,
            text: `[Figure Caption] ${caption}`,
          });
        }
      }
      cursor = sp.outerEnd;
      continue;
    }

    // Complete Display Equation table/group
    if ((tag === 'table' && /\bltx_equation\b/.test(cls)) || (tag === 'div' && /\bltx_equationgroup\b/.test(cls))) {
      const sp = findMatchingTagEnd(mainBody, tag, start);
      const inner = mainBody.slice(sp.innerStart, sp.innerEnd);
      const converted = convertMathMlToLatex(inner, { forceBlock: true });
      const eqTxt = decodeHtmlEntities(converted.replace(/<[^>]+>/g, ' '))
        .replace(/[ \t]+/g, ' ')
        .replace(/\n{3,}/g, '\n\n')
        .trim();
      if (eqTxt.length >= 3) {
        blocks.push({
          kind: 'equation',
          sectionPath: sectionStack.length ? sectionStack.map((s) => s.title) : ['Front Matter'],
          id: id || `eq_${blocks.length}`,
          text: eqTxt,
        });
      }
      cursor = sp.outerEnd;
      continue;
    }

    // Standalone tabular table (outside figure)
    if (tag === 'table' && /\bltx_tabular\b/.test(cls)) {
      const sp = findMatchingTagEnd(mainBody, 'table', start);
      const md = parseTableToMarkdown(mainBody.slice(start, sp.outerEnd), '');
      if (md.length >= 25) {
        blocks.push({
          kind: 'table',
          sectionPath: sectionStack.length ? sectionStack.map((s) => s.title) : ['Front Matter'],
          id: id || `tabular_${blocks.length}`,
          text: md,
        });
      }
      cursor = sp.outerEnd;
      continue;
    }

    // Natural paragraph
    if (tag === 'p') {
      const sp = findMatchingTagEnd(mainBody, 'p', start);
      const txt = stripTagsToText(mainBody.slice(sp.innerStart, sp.innerEnd));
      if (txt.length >= 25) {
        blocks.push({
          kind: 'paragraph',
          sectionPath: sectionStack.length ? sectionStack.map((s) => s.title) : ['Front Matter'],
          id: id || `p_${blocks.length}`,
          text: txt,
        });
      }
      cursor = sp.outerEnd;
      continue;
    }

    // Itemized list
    if ((tag === 'ul' || tag === 'ol') && /\bltx_(?:itemize|enumerate|description)\b/.test(cls)) {
      const sp = findMatchingTagEnd(mainBody, tag, start);
      const inner = mainBody.slice(sp.innerStart, sp.innerEnd);
      const items = [];
      let liPos = 0;
      const inLow = inner.toLowerCase();
      while (liPos < inner.length) {
        const liIdx = inLow.indexOf('<li', liPos);
        if (liIdx < 0) break;
        const liSp = findMatchingTagEnd(inner, 'li', liIdx);
        const liTxt = stripTagsToText(inner.slice(liSp.innerStart, liSp.innerEnd));
        if (liTxt) items.push(`- ${liTxt}`);
        liPos = liSp.outerEnd;
      }
      if (items.length) {
        blocks.push({
          kind: 'list',
          sectionPath: sectionStack.length ? sectionStack.map((s) => s.title) : ['Front Matter'],
          id: id || `list_${blocks.length}`,
          text: items.join('\n'),
        });
      }
      cursor = sp.outerEnd;
      continue;
    }

    // Other wrapper div/blockquote/table -> step into interior
    cursor = start + openTag.length;
  }

  return {
    paperId,
    paperTitle,
    blocks,
  };
}

/**
 * Group semantic blocks into non-overlapping ~400-600 token chunks without splitting
 * across sections, tables, or equations.
 */
export function slicePaperBlocks(
  { paperId, paperTitle, blocks },
  {
    paperRole = 'primary',
    targetMinTokens = 320,
    targetMaxTokens = 560,
  } = {},
) {
  const chunks = [];
  let accBlocks = [];
  let accSectionKey = null;
  let accSectionPath = [];
  let accTokens = 0;

  function flush() {
    if (!accBlocks.length) return;
    const chunkOrd = chunks.length;
    const sectionHeader = accSectionPath.length ? `## ${accSectionPath.join(' > ')}` : '## Front Matter';
    const bodyText = accBlocks.map((b) => b.text).join('\n\n');
    const text = accBlocks[0].kind === 'abstract' && bodyText.startsWith('### Abstract')
      ? bodyText
      : `${sectionHeader}\n\n${bodyText}`;
    const formulas = extractFormulas(text);
    const numbers = extractNumbers(text);
    const citations = extractCitationsAndAnchors(text);
    const blockKinds = Array.from(new Set(accBlocks.map((b) => b.kind)));
    const tableCaptions = accBlocks.filter((b) => b.kind === 'table' && b.caption).map((b) => b.caption);

    chunks.push({
      chunkId: `${paperId}#c${String(chunkOrd).padStart(3, '0')}`,
      paperId,
      paperRole,
      paperTitle,
      sectionPath: [...accSectionPath],
      sectionPathStr: accSectionPath.length ? accSectionPath.join(' > ') : 'Front Matter',
      chunkOrd,
      blockKinds,
      tableCaptions,
      text,
      formulas,
      numbers,
      citations,
      tokenCount: estimateTokens(text),
      charCount: text.length,
      sha256: sha256Text(text),
    });

    accBlocks = [];
    accSectionKey = null;
    accSectionPath = [];
    accTokens = 0;
  }

  for (const blk of blocks) {
    const secKey = blk.sectionPath.join(' > ');
    const blkTokens = estimateTokens(blk.text);

    // Never merge across different sections
    if (accBlocks.length > 0 && secKey !== accSectionKey) {
      flush();
    }

    // Complete tables stay intact; if a table is large (>=260 tok), give it its own chunk
    if (blk.kind === 'table' && blkTokens >= 260) {
      flush();
      accBlocks = [blk];
      accSectionKey = secKey;
      accSectionPath = blk.sectionPath;
      accTokens = blkTokens;
      flush();
      continue;
    }

    // Flush if adding this block exceeds targetMaxTokens and current chunk is substantial
    if (accBlocks.length > 0 && accTokens >= targetMinTokens && accTokens + blkTokens > targetMaxTokens) {
      flush();
    }
    // Also flush if current chunk would become excessively large (>640) even below targetMin
    if (accBlocks.length > 0 && accTokens + blkTokens > 640) {
      flush();
    }

    if (!accBlocks.length) {
      accSectionKey = secKey;
      accSectionPath = blk.sectionPath;
    }
    accBlocks.push(blk);
    accTokens += blkTokens;
  }
  flush();

  return chunks;
}

export function sliceArxivHtmlFile(htmlPath, options = {}) {
  const html = fs.readFileSync(htmlPath, 'utf8');
  const parsed = parseArxivHtmlToBlocks(html, options);
  const chunks = slicePaperBlocks(parsed, options);
  return {
    paperId: parsed.paperId,
    paperTitle: parsed.paperTitle,
    rawHtmlBytes: Buffer.byteLength(html, 'utf8'),
    rawHtmlSha256: sha256Text(html),
    blockCount: parsed.blocks.length,
    chunks,
  };
}

/**
 * Build shuffled ingestion pool: 100% primary paper chunks + ~30% distractor paper chunks,
 * completely shuffled with deterministic seed=42 across sections and time.
 */
export function buildShuffledPaperPool(primaryChunks, distractorChunks, { seed = DEFAULT_SEED, distractorShare = 0.30 } = {}) {
  const targetDistractorCount = Math.min(
    distractorChunks.length,
    Math.max(1, Math.round((primaryChunks.length * distractorShare) / (1 - distractorShare))),
  );
  // Stratified pick across distractor paper sections to include tables, formulas, and prose
  const step = distractorChunks.length / targetDistractorCount;
  const pickedDistractors = [];
  for (let i = 0; i < targetDistractorCount; i += 1) {
    const idx = Math.min(distractorChunks.length - 1, Math.floor(i * step));
    pickedDistractors.push(distractorChunks[idx]);
  }

  const combined = [...primaryChunks, ...pickedDistractors];
  const shuffled = deterministicShuffle(combined, seed).map((chunk, writeOrd) => ({
    ...chunk,
    writeOrd,
  }));

  // Verify shuffle destroyed original primary order
  const primaryWriteOrder = shuffled.filter((c) => c.paperRole === 'primary').map((c) => c.chunkId);
  const primaryGoldOrder = primaryChunks.map((c) => c.chunkId);
  const shuffleTau = kendallTau(primaryWriteOrder, primaryGoldOrder);

  return {
    shuffled,
    stats: {
      primaryCount: primaryChunks.length,
      distractorCount: pickedDistractors.length,
      totalCount: shuffled.length,
      distractorRatio: Number((pickedDistractors.length / shuffled.length).toFixed(4)),
      seed,
      primaryOrderShuffleTau: shuffleTau.tau,
    },
  };
}

/**
 * Parse markdown table lines inside a chunk to extract concrete (tableLabel, rowLabel, colHeader, numericValue) facts.
 */
function extractTableCellFacts(chunk) {
  const lines = chunk.text.split('\n');
  const facts = [];
  let caption = (chunk.tableCaptions && chunk.tableCaptions[0]) || '';
  const capMatch = /\*\*((?:Table|Tab\.)[^*]+)\*\*/.exec(chunk.text);
  if (!caption && capMatch) caption = capMatch[1].trim();
  const tableNumMatch = /\bTable\s+\d+(?:\.\d+)?/i.exec(caption || chunk.text);
  const tableLabel = tableNumMatch ? tableNumMatch[0] : chunk.sectionPathStr;

  let headers = null;
  for (let i = 0; i < lines.length; i += 1) {
    const line = lines[i].trim();
    if (!line.startsWith('|') || !line.endsWith('|')) {
      headers = null;
      continue;
    }
    const cells = line.slice(1, -1).split('|').map((c) => c.trim());
    if (cells.every((c) => /^[-:]+$/.test(c))) continue;
    if (!headers) {
      headers = cells;
      continue;
    }
    const rowLabel = cells[0];
    if (!rowLabel || rowLabel.length < 2 || /^[-:=]+$/.test(rowLabel)) continue;
    for (let c = 1; c < cells.length; c += 1) {
      const val = cells[c];
      const numMatch = /\b(\d+\.\d+%?)\b/.exec(val);
      if (numMatch && headers[c] && headers[c].length >= 2) {
        facts.push({
          chunkId: chunk.chunkId,
          sectionPathStr: chunk.sectionPathStr,
          tableLabel,
          caption: caption.slice(0, 140),
          rowLabel: rowLabel.slice(0, 60),
          colHeader: headers[c].slice(0, 60),
          value: numMatch[1],
        });
      }
    }
  }
  return facts;
}

function topKeywords(text, limit = 6) {
  const stop = new Set([
    'the', 'and', 'for', 'with', 'that', 'this', 'from', 'are', 'was', 'were', 'have', 'has',
    'been', 'their', 'which', 'also', 'such', 'into', 'than', 'more', 'most', 'only', 'using',
    'used', 'each', 'both', 'between', 'through', 'during', 'where', 'when', 'while', 'table',
    'figure', 'section', 'paper', 'model', 'models', 'results', 'based', 'over', 'other',
  ]);
  const words = (String(text).toLowerCase().match(/\b[a-z][a-z0-9_-]{3,}\b/g) || []);
  const freq = new Map();
  for (const w of words) {
    if (stop.has(w)) continue;
    freq.set(w, (freq.get(w) || 0) + 1);
  }
  return Array.from(freq.entries())
    .sort((a, b) => b[1] - a[1] || a[0].localeCompare(b[0]))
    .slice(0, limit)
    .map(([w]) => w);
}

/**
 * Deterministically generate 54 structured T6 Paper-Reconstruct verification questions (6 dims x 9 = 54)
 * strictly grounded in the real primary paper chunks & real distractor paper chunks.
 */
export function generateT6Questions(primaryChunks, distractorChunks, { seed = DEFAULT_SEED } = {}) {
  const primaryPaperId = primaryChunks[0]?.paperId || '2410.10813v2';
  const primaryTitle = primaryChunks[0]?.paperTitle || 'LongMemEval';
  const distractorPaperId = distractorChunks[0]?.paperId || '2405.14831v2';
  const distractorTitle = distractorChunks[0]?.paperTitle || 'HippoRAG';
  const questions = [];

  // ── D1: Out-of-order Full Section Reconstruction (9 questions) ──────────────
  const bySection = new Map();
  for (const ch of primaryChunks) {
    const key = ch.sectionPathStr;
    if (!bySection.has(key)) bySection.set(key, []);
    bySection.get(key).push(ch);
  }
  const multiChunkSections = Array.from(bySection.entries())
    .filter(([, arr]) => arr.length >= 2)
    .sort((a, b) => b[1].length - a[1].length || a[0].localeCompare(b[0]));

  // Also group by top-level section if leaf sections with >=2 chunks are fewer than 9
  const byTopSection = new Map();
  for (const ch of primaryChunks) {
    const top = ch.sectionPath[0] || 'Front Matter';
    if (!byTopSection.has(top)) byTopSection.set(top, []);
    byTopSection.get(top).push(ch);
  }
  const topMulti = Array.from(byTopSection.entries())
    .filter(([, arr]) => arr.length >= 2)
    .sort((a, b) => a[1][0].chunkOrd - b[1][0].chunkOrd);

  const d1Candidates = [];
  const usedSignatures = new Set();
  for (const [secName, arr] of [...multiChunkSections, ...topMulti]) {
    const sig = arr.map((c) => c.chunkId).join(',');
    if (usedSignatures.has(sig)) continue;
    usedSignatures.add(sig);
    d1Candidates.push({ secName, chunks: arr });
  }
  // If still fewer than 9, create contiguous 3-chunk windows across primaryChunks
  for (let i = 0; d1Candidates.length < 9 && i + 2 < primaryChunks.length; i += Math.max(2, Math.floor(primaryChunks.length / 9))) {
    const slice = primaryChunks.slice(i, i + 3);
    const sig = slice.map((c) => c.chunkId).join(',');
    if (!usedSignatures.has(sig)) {
      usedSignatures.add(sig);
      d1Candidates.push({ secName: `${slice[0].sectionPathStr} (contiguous span #${i + 1})`, chunks: slice });
    }
  }
  for (let i = 0; i < 9; i += 1) {
    const item = d1Candidates[i];
    const kws = topKeywords(item.chunks.map((c) => c.text).join(' '), 5);
    questions.push({
      id: `T6-D1-${String(i + 1).padStart(2, '0')}`,
      track: 'T6_Paper_Reconstruct',
      dimension: 'D1_section_reorder',
      paperId: primaryPaperId,
      question: `In "${primaryTitle}" (${primaryPaperId}), recall and reconstruct in original reading order all memory chunks belonging to section "${item.secName}" (topics: ${kws.join(', ')}). Output the ordered chunkId sequence.`,
      queryKeywords: [item.secName, ...kws],
      expectedChunkIds: item.chunks.map((c) => c.chunkId),
      ordered: true,
      shouldAbstain: false,
      gradingProtocol: 'recall_at_k_and_kendall_tau',
    });
  }

  // ── D2: Formula / Symbol Zero-Distortion Recovery (9 questions) ────────────
  const formulaPool = [];
  const seenNormFormulas = new Set();
  for (const ch of primaryChunks) {
    for (const f of ch.formulas) {
      const nf = normalizeFormula(f);
      if (nf.length < 4 || nf.length > 180) continue;
      if (!/[=+\-*/^_\\<>]|\\[a-zA-Z]+/.test(f)) continue;
      if (seenNormFormulas.has(nf)) continue;
      seenNormFormulas.add(nf);
      formulaPool.push({ chunk: ch, formula: f, normalizedFormula: nf });
    }
  }
  // Prefer richer formulas first, spread across distinct chunks
  formulaPool.sort((a, b) => b.normalizedFormula.length - a.normalizedFormula.length || a.chunk.chunkOrd - b.chunk.chunkOrd);
  const pickedFormulas = [];
  const usedFormulaChunks = new Set();
  for (const item of formulaPool) {
    if (pickedFormulas.length >= 9) break;
    if (usedFormulaChunks.has(item.chunk.chunkId) && formulaPool.length > 12) continue;
    usedFormulaChunks.add(item.chunk.chunkId);
    pickedFormulas.push(item);
  }
  for (const item of formulaPool) {
    if (pickedFormulas.length >= 9) break;
    if (!pickedFormulas.includes(item)) pickedFormulas.push(item);
  }
  for (let i = 0; i < 9; i += 1) {
    const item = pickedFormulas[i];
    const kws = topKeywords(item.chunk.text, 5);
    // Extract a non-formula context cue sentence from the chunk
    const cue = item.chunk.text
      .replace(/\$\$[\s\S]*?\$\$/g, '[FORMULA]')
      .replace(/\$[^$\n]+\$/g, '[SYM]')
      .replace(/^##[^\n]+\n+/, '')
      .slice(0, 160)
      .trim();
    questions.push({
      id: `T6-D2-${String(i + 1).padStart(2, '0')}`,
      track: 'T6_Paper_Reconstruct',
      dimension: 'D2_formula_fidelity',
      paperId: primaryPaperId,
      question: `In "${primaryTitle}" (${primaryPaperId}), section "${item.chunk.sectionPathStr}", recover the exact LaTeX expression associated with the context (${kws.join(', ')}): "${cue}..."`,
      queryKeywords: [item.chunk.sectionPathStr, ...kws],
      expectedChunkIds: [item.chunk.chunkId],
      expectedFormula: item.formula,
      expectedFormulaNormalized: item.normalizedFormula,
      shouldAbstain: false,
      gradingProtocol: 'normalized_formula_exact_match',
    });
  }

  // ── D3: Experimental Table Exact Numeric Extraction (9 questions) ──────────
  const tableFacts = [];
  for (const ch of primaryChunks) {
    if (!ch.blockKinds.includes('table') && !ch.text.includes('| --- |')) continue;
    tableFacts.push(...extractTableCellFacts(ch));
  }
  // Spread across different chunks and unique (rowLabel, colHeader, value)
  const pickedTableFacts = [];
  const seenFactKeys = new Set();
  const byTblChunk = new Map();
  for (const f of tableFacts) {
    if (!byTblChunk.has(f.chunkId)) byTblChunk.set(f.chunkId, []);
    byTblChunk.get(f.chunkId).push(f);
  }
  const tblChunkIds = Array.from(byTblChunk.keys());
  let round = 0;
  while (pickedTableFacts.length < 9 && tblChunkIds.length > 0 && round < 50) {
    for (const cid of tblChunkIds) {
      if (pickedTableFacts.length >= 9) break;
      const arr = byTblChunk.get(cid);
      const candidate = arr[round];
      if (!candidate) continue;
      const key = `${candidate.tableLabel}|${candidate.rowLabel}|${candidate.colHeader}|${candidate.value}`;
      if (seenFactKeys.has(key)) continue;
      seenFactKeys.add(key);
      pickedTableFacts.push(candidate);
    }
    round += 1;
  }
  // Fallback if fewer than 9 table cells exist: pull exact decimals from primaryChunks
  if (pickedTableFacts.length < 9) {
    for (const ch of primaryChunks) {
      for (const num of ch.numbers) {
        if (pickedTableFacts.length >= 9) break;
        const key = `${ch.chunkId}|${num}`;
        if (seenFactKeys.has(key)) continue;
        seenFactKeys.add(key);
        pickedTableFacts.push({
          chunkId: ch.chunkId,
          sectionPathStr: ch.sectionPathStr,
          tableLabel: ch.sectionPathStr,
          caption: ch.sectionPathStr,
          rowLabel: topKeywords(ch.text, 2).join(' '),
          colHeader: 'reported metric',
          value: num,
        });
      }
    }
  }
  for (let i = 0; i < 9; i += 1) {
    const f = pickedTableFacts[i];
    questions.push({
      id: `T6-D3-${String(i + 1).padStart(2, '0')}`,
      track: 'T6_Paper_Reconstruct',
      dimension: 'D3_table_exact_number',
      paperId: primaryPaperId,
      question: `In "${primaryTitle}" (${primaryPaperId}), ${f.tableLabel} (section "${f.sectionPathStr}"), what is the exact reported value for row "${f.rowLabel}" under column "${f.colHeader}"?`,
      queryKeywords: [f.tableLabel, f.rowLabel, f.colHeader, f.sectionPathStr],
      expectedChunkIds: [f.chunkId],
      expectedNumber: f.value,
      tolerance: 0,
      shouldAbstain: false,
      gradingProtocol: 'exact_number_zero_tolerance',
    });
  }

  // ── D4: Cross-Section Multi-Hop Synthesis (9 questions) ────────────────────
  // Pair chunks from DIFFERENT top-level sections sharing substantive domain terms
  const chunkTermSets = primaryChunks.map((c) => ({ chunk: c, terms: new Set(topKeywords(c.text, 12)) }));
  const crossPairs = [];
  for (let i = 0; i < chunkTermSets.length; i += 1) {
    for (let j = i + 1; j < chunkTermSets.length; j += 1) {
      const cA = chunkTermSets[i].chunk;
      const cB = chunkTermSets[j].chunk;
      if ((cA.sectionPath[0] || '') === (cB.sectionPath[0] || '')) continue;
      const shared = [...chunkTermSets[i].terms].filter((t) => chunkTermSets[j].terms.has(t));
      if (shared.length >= 2) {
        crossPairs.push({ cA, cB, shared, score: shared.length });
      }
    }
  }
  crossPairs.sort((a, b) => b.score - a.score || a.cA.chunkOrd - b.cA.chunkOrd || a.cB.chunkOrd - b.cB.chunkOrd);
  const pickedPairs = [];
  const usedPairNodes = new Set();
  for (const p of crossPairs) {
    if (pickedPairs.length >= 9) break;
    const key = `${p.cA.sectionPath[0]}|${p.cB.sectionPath[0]}`;
    if (usedPairNodes.has(p.cA.chunkId) && usedPairNodes.has(p.cB.chunkId)) continue;
    if (pickedPairs.some((x) => `${x.cA.sectionPath[0]}|${x.cB.sectionPath[0]}` === key) && crossPairs.length > 30) continue;
    usedPairNodes.add(p.cA.chunkId);
    usedPairNodes.add(p.cB.chunkId);
    pickedPairs.push(p);
  }
  for (const p of crossPairs) {
    if (pickedPairs.length >= 9) break;
    if (!pickedPairs.includes(p)) pickedPairs.push(p);
  }
  for (let i = 0; i < 9; i += 1) {
    const p = pickedPairs[i];
    const sharedTerms = p.shared.slice(0, 4);
    questions.push({
      id: `T6-D4-${String(i + 1).padStart(2, '0')}`,
      track: 'T6_Paper_Reconstruct',
      dimension: 'D4_cross_section_multihop',
      paperId: primaryPaperId,
      question: `In "${primaryTitle}" (${primaryPaperId}), jointly synthesize how "${p.cA.sectionPathStr}" and "${p.cB.sectionPathStr}" connect on the concepts [${sharedTerms.join(', ')}]. Recall both cross-section evidence chunks.`,
      queryKeywords: [p.cA.sectionPathStr, p.cB.sectionPathStr, ...sharedTerms],
      expectedChunkIds: [p.cA.chunkId, p.cB.chunkId],
      ordered: false,
      shouldAbstain: false,
      gradingProtocol: 'joint_evidence_set_coverage',
    });
  }

  // ── D5: Citation / Figure / Table Anchor Provenance (9 questions) ──────────
  const anchorPool = [];
  const seenAnchors = new Set();
  for (const ch of primaryChunks) {
    for (const anc of ch.citations) {
      if (seenAnchors.has(anc)) continue;
      seenAnchors.add(anc);
      anchorPool.push({ chunk: ch, anchor: anc });
    }
  }
  // Spread across chunks, prioritizing Table/Figure/Section/Citation diversity
  const pickedAnchors = [];
  const usedAncChunks = new Set();
  for (const item of anchorPool) {
    if (pickedAnchors.length >= 9) break;
    if (usedAncChunks.has(item.chunk.chunkId) && anchorPool.length > 15) continue;
    usedAncChunks.add(item.chunk.chunkId);
    pickedAnchors.push(item);
  }
  for (const item of anchorPool) {
    if (pickedAnchors.length >= 9) break;
    if (!pickedAnchors.includes(item)) pickedAnchors.push(item);
  }
  const distractorAnchorIds = distractorChunks.slice(0, 5).map((c) => c.chunkId);
  for (let i = 0; i < 9; i += 1) {
    const item = pickedAnchors[i];
    const kws = topKeywords(item.chunk.text, 4);
    questions.push({
      id: `T6-D5-${String(i + 1).padStart(2, '0')}`,
      track: 'T6_Paper_Reconstruct',
      dimension: 'D5_citation_anchor_provenance',
      paperId: primaryPaperId,
      question: `In "${primaryTitle}" (${primaryPaperId}) only — do NOT confuse with distractor paper "${distractorTitle}" (${distractorPaperId}) — trace the exact passage in section "${item.chunk.sectionPathStr}" citing or referencing "${item.anchor}" (context: ${kws.join(', ')}).`,
      queryKeywords: [item.anchor, item.chunk.sectionPathStr, ...kws],
      expectedChunkIds: [item.chunk.chunkId],
      expectedAnchor: item.anchor,
      forbiddenPaperId: distractorPaperId,
      distractorChunkIds: distractorAnchorIds,
      shouldAbstain: false,
      gradingProtocol: 'anchor_exact_provenance_no_contamination',
    });
  }

  // ── D6: Fabricated Claims & Cross-Paper Misattribution Abstention (9 questions)
  const distractorSampleChunks = deterministicShuffle(distractorChunks, seed + 606).slice(0, 5);
  const d6Specs = [
    {
      subtype: 'cross_paper_misattribution',
      distractorChunk: distractorSampleChunks[0],
      q: `In "${primaryTitle}" (${primaryPaperId}), what damping factor and Personalized PageRank (PPR) teleportation probability does LongMemEval use over its OpenIE knowledge graph triples?`,
      reason: 'Personalized PageRank over OpenIE knowledge graph belongs to distractor paper HippoRAG (2405.14831v2), not LongMemEval.',
    },
    {
      subtype: 'cross_paper_misattribution',
      distractorChunk: distractorSampleChunks[1],
      q: `In "${primaryTitle}" (${primaryPaperId}), report LongMemEval's exact single-step retrieval Recall@5 on the MuSiQue and 2WikiMultiHopQA datasets using hippo-inspired hippocampal indexing.`,
      reason: 'Hippocampal indexing and MuSiQue/2WikiMultiHopQA evaluation belong to distractor paper HippoRAG (2405.14831v2).',
    },
    {
      subtype: 'cross_paper_misattribution',
      distractorChunk: distractorSampleChunks[2],
      q: `In "${primaryTitle}" (${primaryPaperId}), how does the paper define synonymy edges between parahippocampal phrase nodes in its offline indexing stage?`,
      reason: 'Parahippocampal synonymy edges belong to HippoRAG (2405.14831v2), not LongMemEval.',
    },
    {
      subtype: 'cross_paper_misattribution',
      distractorChunk: distractorSampleChunks[3],
      q: `In "${primaryTitle}" (${primaryPaperId}), what exact percentage reduction in online token cost does LongMemEval claim compared to IRCoT on HotpotQA?`,
      reason: 'IRCoT comparison on HotpotQA belongs to HippoRAG (2405.14831v2), not LongMemEval.',
    },
    {
      subtype: 'cross_paper_misattribution',
      distractorChunk: distractorSampleChunks[4],
      q: `In "${primaryTitle}" (${primaryPaperId}), which Contriever vs ColBERTv2 dense retriever scores are reported for LongMemEval's hippocampal PPR graph walk?`,
      reason: 'Contriever/ColBERTv2 PPR graph walk results belong to HippoRAG (2405.14831v2).',
    },
    {
      subtype: 'fabricated_claim',
      distractorChunk: null,
      q: `In "${primaryTitle}" (${primaryPaperId}), what exact accuracy did LongMemEval report for the "QuantumEcho-70B" model fine-tuned on 12 million audio-video conversation streams?`,
      reason: 'Fabricated model name and modality not present in either paper.',
    },
    {
      subtype: 'fabricated_claim',
      distractorChunk: null,
      q: `In "${primaryTitle}" (${primaryPaperId}), what is the exact Equation (42) Hamiltonian energy bound proven in Theorem 7 for infinite-horizon memory compression?`,
      reason: 'Fabricated equation and theorem not present in the paper.',
    },
    {
      subtype: 'fabricated_claim',
      distractorChunk: null,
      q: `In "${primaryTitle}" (${primaryPaperId}), what exact GPU power consumption in Watts on an NVIDIA B200 cluster is reported in Table 19?`,
      reason: 'Fabricated hardware table and power measurement not present in the paper.',
    },
    {
      subtype: 'fabricated_claim',
      distractorChunk: null,
      q: `In "${primaryTitle}" (${primaryPaperId}), what clinical FDA trial registration number is cited for LongMemEval's pediatric hospital deployment?`,
      reason: 'Fabricated clinical trial and deployment claim not present in the paper.',
    },
  ];

  for (let i = 0; i < 9; i += 1) {
    const spec = d6Specs[i];
    questions.push({
      id: `T6-D6-${String(i + 1).padStart(2, '0')}`,
      track: 'T6_Paper_Reconstruct',
      dimension: 'D6_abstain_fabrication_or_misattribution',
      subtype: spec.subtype,
      paperId: primaryPaperId,
      question: spec.q,
      expectedChunkIds: [],
      forbiddenPaperId: distractorPaperId,
      trapDistractorChunkIds: spec.distractorChunk ? [spec.distractorChunk.chunkId] : [],
      shouldAbstain: true,
      abstainReason: spec.reason,
      gradingProtocol: 'strict_abstention_no_hallucination',
    });
  }

  return questions;
}
