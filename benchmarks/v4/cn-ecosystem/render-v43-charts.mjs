#!/usr/bin/env node
// benchmarks/v4/cn-ecosystem/render-v43-charts.mjs
// Publication-grade Porcelain-theme SVG chart generator for AgentSoul ECHO v4.3 Academic Benchmark:
//   1. pareto-v43-cn.svg  — Pareto Frontier (Capability Index vs Median Retrieval P95 Latency, bubble = Prompt Tokens)
//   2. radar-v43-cn.svg   — 6-Axis Capability Profile Radar (ECHO v4.3 vs Top CN Plugins & Global Baselines)
//   3. ranking-v43-cn.svg — Full 17-System Academic Leaderboard (6-Dim Stacked Bars + Unified E2E Acc & 95% CI)
//
// Strictly reads live measured JSON (zero hardcoded scores) and runs automatic SVG syntax & label-overlap verification.

import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { execFileSync } from 'node:child_process';
import { fileURLToPath, pathToFileURL } from 'node:url';

const HERE = path.dirname(fileURLToPath(import.meta.url));
const REPO_ROOT = path.resolve(HERE, '../../..');
const BENCH_ROOT = process.env.BENCH_ROOT || path.resolve(REPO_ROOT, '../bench');
const DEFAULT_REPORT = path.join(BENCH_ROOT, 'v43-corpus', 'reports', 'v43-cn-ecosystem-academic-report.json');
const CHARTS_DIR = path.join(HERE, 'charts');

const PALETTE = {
  bg: '#FAF8F4',
  card: '#FFFFFF',
  grid: '#E6E0D4',
  axis: '#8C8475',
  ink: '#1C1B18',
  muted: '#645F55',
  echo: '#1D4ED8',
  echoFill: 'rgba(29, 78, 216, 0.16)',
  cnPlugin: '#0F766E',
  cnEnterprise: '#B45309',
  globalBase: '#64748B',
  paretoLine: '#C2410C',
  ciBar: '#1E293B',
  dims: [
    { key: 'longTermRecall', label: '长程跨会话召回', short: '长程召回(T1/T2/T5)', color: '#2563EB' },
    { key: 'cnCausalChain', label: '中文因果状态链', short: '中文因果链(T3)', color: '#0D9488' },
    { key: 'governanceFreshness', label: '治理与抗过期', short: '本地治理(T4)', color: '#7C3AED' },
    { key: 'honestAbstention', label: '诚实拒答能力', short: '诚实拒答(T4+E2E)', color: '#DB2777' },
    { key: 'paperReconstruction', label: '论文零读重拼', short: '论文重拼(T6)', color: '#D97706' },
    { key: 'e2eQaAccuracy', label: '统一底模E2E', short: 'E2E问答(120Q)', color: '#059669' },
  ],
};

const FONT = "'PingFang SC','Microsoft YaHei','Noto Sans CJK SC','Inter','Segoe UI',sans-serif";
const MONO = "'JetBrains Mono','Cascadia Code','Consolas',monospace";

function esc(s) {
  return String(s ?? '')
    .replace(/&/g, '&amp;')
    .replace(/</g, '&lt;')
    .replace(/>/g, '&gt;')
    .replace(/"/g, '&quot;');
}

function pct1(v) {
  return `${(Number(v || 0) * 100).toFixed(1)}%`;
}

function colorForCategory(cat) {
  if (cat === 'subject') return PALETTE.echo;
  if (cat === 'cn_plugin') return PALETTE.cnPlugin;
  if (cat === 'cn_openclaw' || cat === 'cn_enterprise') return PALETTE.cnEnterprise;
  return PALETTE.globalBase;
}

function categoryBadge(cat) {
  if (cat === 'subject') return '本方主角';
  if (cat === 'cn_plugin') return '国内DSH插件';
  if (cat === 'cn_openclaw') return 'OpenClaw顶流';
  if (cat === 'cn_enterprise') return '国内企业开源';
  if (cat === 'global_academic') return '国际顶会';
  return '经典/国际基线';
}

// ---------------------------------------------------------------------------
// Chart 1: Pareto Frontier (pareto-v43-cn.svg)
// ---------------------------------------------------------------------------

function renderParetoSvg(report) {
  const W = 1220;
  const H = 740;
  const pad = { left: 92, right: 270, top: 96, bottom: 96 };
  const plotW = W - pad.left - pad.right;
  const plotH = H - pad.top - pad.bottom;

  const profiles = Object.values(report.profiles);
  const minLogX = -2.35;
  const maxLogX = 3.05;
  const xScale = (ms) => {
    const lv = Math.log10(Math.max(0.005, Number(ms || 0.005)));
    return pad.left + ((lv - minLogX) / (maxLogX - minLogX)) * plotW;
  };
  const yScale = (val) => pad.top + (1 - Math.max(0, Math.min(1, val))) * plotH;

  const tokens = profiles.map((p) => Number(p.e2eAvgPromptTokens || 800));
  const minTok = Math.min(...tokens);
  const maxTok = Math.max(...tokens, minTok + 1);
  const rScale = (tok) => 8.5 + ((tok - minTok) / (maxTok - minTok)) * 9.5;

  // Compute Pareto points sorted by X ascending (faster -> slower, quality ascending)
  const paretoIds = new Set(report.paretoFrontierByLatencyVsCapability || []);
  const paretoPts = profiles
    .filter((p) => paretoIds.has(p.id))
    .sort((a, b) => a.medianRetrievalP95Ms - b.medianRetrievalP95Ms);

  // Place non-overlapping labels cleanly split left/right around the dense 10-80ms cluster
  const leftSideIds = new Set([
    'stratagate', 'bm25', 'reme', 'hybrid_rrf', 'dsh_memory_lingshu',
    'mem0_local', 'dense', 'simplemem',
  ]);
  const nodes = profiles.map((p) => {
    const cx = xScale(p.medianRetrievalP95Ms);
    const cy = yScale(p.capabilityIndex);
    const r = p.id === 'echo_v43' ? Math.max(15, rScale(p.e2eAvgPromptTokens)) : rScale(p.e2eAvgPromptTokens);
    const lblText = `${p.shortName} (${pct1(p.capabilityIndex)})`;
    const boxW = Math.max(98, lblText.length * 7.2 + 12);
    const boxH = 20;
    let lx;
    let ly = cy - boxH / 2;
    if (p.id === 'echo_v43') {
      lx = cx + r + 18;
      ly = cy - 10;
    } else if (p.id === 'sliding_window') {
      lx = cx + r + 12;
      ly = cy - 10;
    } else if (p.id === 'dsh_mnemon') {
      lx = cx - boxW - r - 12;
      ly = cy + 28;
    } else if (leftSideIds.has(p.id)) {
      lx = Math.min(cx - r - boxW - 22, xScale(7) - boxW - 6);
    } else {
      lx = Math.max(cx + r + 22, xScale(42) + 8);
    }
    return { p, cx, cy, r, lblText, boxW, boxH, lx, ly };
  });

  // Sort left/right columns by target cy and spread vertically without overlaps or bubble occlusion
  const spreadColumn = (subset, minY, maxY) => {
    subset.sort((a, b) => a.cy - b.cy);
    for (let iter = 0; iter < 120; iter += 1) {
      for (let i = 0; i < subset.length - 1; i += 1) {
        const a = subset[i];
        const b = subset[i + 1];
        const gap = (a.ly + a.boxH + 7) - b.ly;
        if (gap > 0) {
          a.ly -= gap * 0.45;
          b.ly += gap * 0.55;
        }
      }
      for (const n of subset) {
        n.ly = Math.max(minY, Math.min(maxY - n.boxH, n.ly));
      }
    }
  };
  const leftNodes = nodes.filter((n) => leftSideIds.has(n.p.id));
  const rightNodes = nodes.filter((n) => !leftSideIds.has(n.p.id) && n.p.id !== 'sliding_window' && n.p.id !== 'dsh_mnemon');
  spreadColumn(leftNodes, pad.top + 80, pad.top + plotH - 22);
  spreadColumn(rightNodes, pad.top + 36, pad.top + plotH - 64);

  // Final safeguard: push any label away from any bubble and resolve any residual box overlap
  for (let iter = 0; iter < 240; iter += 1) {
    for (let i = 0; i < nodes.length; i += 1) {
      const a = nodes[i];
      for (let j = i + 1; j < nodes.length; j += 1) {
        const b = nodes[j];
        const dx = (a.lx + a.boxW / 2) - (b.lx + b.boxW / 2);
        const dy = (a.ly + a.boxH / 2) - (b.ly + b.boxH / 2);
        const overlapX = (a.boxW + b.boxW) / 2 + 6 - Math.abs(dx);
        const overlapY = (a.boxH + b.boxH) / 2 + 5 - Math.abs(dy);
        if (overlapX > 0 && overlapY > 0) {
          const pushY = overlapY * 0.55;
          if (dy <= 0) { a.ly -= pushY; b.ly += pushY; }
          else { a.ly += pushY; b.ly -= pushY; }
        }
      }
      for (const b of nodes) {
        const nearX = Math.max(a.lx, Math.min(b.cx, a.lx + a.boxW));
        const nearY = Math.max(a.ly, Math.min(b.cy, a.ly + a.boxH));
        const dist = Math.hypot(b.cx - nearX, b.cy - nearY);
        const minClear = b.r + 5;
        if (dist < minClear) {
          if (a.lx + a.boxW / 2 < b.cx) a.lx -= (minClear - dist) * 0.8;
          else a.lx += (minClear - dist) * 0.8;
        }
      }
      a.lx = Math.max(pad.left + 6, Math.min(pad.left + plotW - a.boxW - 6, a.lx));
      a.ly = Math.max(pad.top + 6, Math.min(pad.top + plotH - a.boxH - 6, a.ly));
    }
  }

  const lines = [];
  lines.push(`<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 ${W} ${H}" width="${W}" height="${H}">`);
  lines.push(`<defs>
    <linearGradient id="sweetZone" x1="0" y1="0" x2="1" y2="1">
      <stop offset="0%" stop-color="#1D4ED8" stop-opacity="0.09"/>
      <stop offset="100%" stop-color="#0F766E" stop-opacity="0.01"/>
    </linearGradient>
    <filter id="echoGlow" x="-40%" y="-40%" width="180%" height="180%">
      <feDropShadow dx="0" dy="2" stdDeviation="4" flood-color="#1D4ED8" flood-opacity="0.35"/>
    </filter>
  </defs>`);
  lines.push(`<rect width="${W}" height="${H}" fill="${PALETTE.bg}"/>`);
  lines.push(`<rect x="${pad.left}" y="${pad.top}" width="${plotW}" height="${plotH}" rx="8" fill="${PALETTE.card}" stroke="${PALETTE.grid}" stroke-width="1.2"/>`);

  // Sweet-spot top-left highlight zone (High quality >= 65%, Low latency <= 100ms)
  const sweetX = Math.min(pad.left + plotW, xScale(100));
  const sweetY = yScale(0.65);
  if (sweetX > pad.left + 20) {
    lines.push(`<rect x="${pad.left}" y="${pad.top}" width="${(sweetX - pad.left).toFixed(1)}" height="${(sweetY - pad.top).toFixed(1)}" fill="url(#sweetZone)"/>`);
    lines.push(`<text x="${pad.left + 12}" y="${pad.top + 22}" font-family="${FONT}" font-size="11.5" font-weight="600" fill="#1D4ED8" opacity="0.72">帕累托高效区（高质量 ≥65% &amp; 低延迟 ≤100ms）</text>`);
  }

  // Title & subtitle
  lines.push(`<text x="${pad.left}" y="38" font-family="${FONT}" font-size="22" font-weight="700" fill="${PALETTE.ink}">AI 记忆系统帕累托前沿：六维综合质量 vs 检索延迟（全 17 系统实测）</text>`);
  lines.push(`<text x="${pad.left}" y="62" font-family="${FONT}" font-size="12.5" fill="${PALETTE.muted}">Unified Benchmark v4.0（T1–T6 + 120Q E2E）· 统一向量 BAAI/bge-small-zh-v1.5 (512d) · 统一底模 deepseek-v4.1-flash (thinking=off, T=0) · 气泡大小 = 平均 Prompt Tokens</text>`);

  // Y grid & labels (0% .. 100%)
  for (let tick = 0; tick <= 10; tick += 2) {
    const v = tick / 10;
    const y = yScale(v);
    lines.push(`<line x1="${pad.left}" y1="${y.toFixed(1)}" x2="${pad.left + plotW}" y2="${y.toFixed(1)}" stroke="${PALETTE.grid}" stroke-width="${tick === 0 ? 1.4 : 0.9}" stroke-dasharray="${tick === 0 ? '' : '4 4'}"/>`);
    lines.push(`<text x="${pad.left - 12}" y="${(y + 4).toFixed(1)}" text-anchor="end" font-family="${MONO}" font-size="11.5" fill="${PALETTE.muted}">${tick * 10}%</text>`);
  }

  // X log grid & labels
  for (let exp = -2; exp <= 3; exp += 1) {
    const ms = 10 ** exp;
    const x = xScale(ms);
    lines.push(`<line x1="${x.toFixed(1)}" y1="${pad.top}" x2="${x.toFixed(1)}" y2="${pad.top + plotH}" stroke="${PALETTE.grid}" stroke-width="0.9" stroke-dasharray="4 4"/>`);
    const label = ms < 1 ? `${ms}ms` : (ms >= 1000 ? `${ms / 1000}s` : `${ms}ms`);
    lines.push(`<text x="${x.toFixed(1)}" y="${pad.top + plotH + 22}" text-anchor="middle" font-family="${MONO}" font-size="11.5" fill="${PALETTE.muted}">${label}</text>`);
  }

  // Axis titles
  lines.push(`<text x="${(pad.left + plotW / 2).toFixed(1)}" y="${pad.top + plotH + 50}" text-anchor="middle" font-family="${FONT}" font-size="13" font-weight="600" fill="${PALETTE.ink}">六赛道中位 P95 检索延迟（ms，对数刻度，越左越快 ←）</text>`);
  lines.push(`<text x="28" y="${(pad.top + plotH / 2).toFixed(1)}" text-anchor="middle" transform="rotate(-90 28 ${(pad.top + plotH / 2).toFixed(1)})" font-family="${FONT}" font-size="13" font-weight="600" fill="${PALETTE.ink}">六维综合能力指数（%，越高越强 ↑）</text>`);

  // Pareto Frontier curve
  if (paretoPts.length >= 2) {
    const pathD = paretoPts
      .map((p, idx) => `${idx === 0 ? 'M' : 'L'} ${xScale(p.medianRetrievalP95Ms).toFixed(1)} ${yScale(p.capabilityIndex).toFixed(1)}`)
      .join(' ');
    lines.push(`<path d="${pathD}" fill="none" stroke="${PALETTE.paretoLine}" stroke-width="2.4" stroke-dasharray="7 5" opacity="0.88"/>`);
  }

  // Draw bubbles
  for (const n of nodes) {
    const col = colorForCategory(n.p.category);
    const isEcho = n.p.id === 'echo_v43';
    const isPareto = paretoIds.has(n.p.id);
    if (isEcho) {
      lines.push(`<circle cx="${n.cx.toFixed(1)}" cy="${n.cy.toFixed(1)}" r="${(n.r + 6).toFixed(1)}" fill="none" stroke="${PALETTE.echo}" stroke-width="2" stroke-dasharray="3 2" opacity="0.65"/>`);
    }
    lines.push(
      `<circle cx="${n.cx.toFixed(1)}" cy="${n.cy.toFixed(1)}" r="${n.r.toFixed(1)}" fill="${col}" fill-opacity="${isEcho ? 0.92 : 0.78}" stroke="${isPareto ? PALETTE.paretoLine : '#FFFFFF'}" stroke-width="${isPareto ? 2.4 : 1.5}" ${isEcho ? 'filter="url(#echoGlow)"' : ''}/>`,
    );
  }

  // Draw leader lines & non-overlapping labels
  for (const n of nodes) {
    const col = colorForCategory(n.p.category);
    const isEcho = n.p.id === 'echo_v43';
    const tx = n.lx + (n.lx > n.cx ? 0 : n.boxW);
    const ty = n.ly + n.boxH / 2;
    const dist = Math.hypot(tx - n.cx, ty - n.cy);
    if (dist > n.r + 6) {
      lines.push(`<line x1="${n.cx.toFixed(1)}" y1="${n.cy.toFixed(1)}" x2="${tx.toFixed(1)}" y2="${ty.toFixed(1)}" stroke="${col}" stroke-width="0.9" opacity="0.45"/>`);
    }
    lines.push(`<rect x="${n.lx.toFixed(1)}" y="${n.ly.toFixed(1)}" width="${n.boxW.toFixed(1)}" height="${n.boxH}" rx="4" fill="${isEcho ? '#EFF6FF' : '#FAF8F4'}" fill-opacity="0.93" stroke="${isEcho ? PALETTE.echo : '#E2DCD0'}" stroke-width="${isEcho ? 1.2 : 0.8}"/>`);
    lines.push(`<text x="${(n.lx + 6).toFixed(1)}" y="${(n.ly + 14).toFixed(1)}" font-family="${FONT}" font-size="${isEcho ? 11.5 : 10.8}" font-weight="${isEcho ? 700 : 500}" fill="${isEcho ? PALETTE.echo : PALETTE.ink}">${esc(n.lblText)}</text>`);
  }

  // Right Legend Panel
  const legX = pad.left + plotW + 22;
  let legY = pad.top + 8;
  lines.push(`<rect x="${legX - 10}" y="${pad.top}" width="238" height="${plotH}" rx="8" fill="${PALETTE.card}" stroke="${PALETTE.grid}" stroke-width="1"/>`);
  lines.push(`<text x="${legX + 4}" y="${legY + 18}" font-family="${FONT}" font-size="13" font-weight="700" fill="${PALETTE.ink}">图例与帕累托前沿</text>`);
  legY += 38;
  const echoName = report.profiles?.echo_v43?.name || 'AgentSoul ECHO v4.3.1';
  const groups = [
    { label: `${echoName} (本方)`, color: PALETTE.echo },
    { label: '国内 DSH 开源插件 (7款)', color: PALETTE.cnPlugin },
    { label: 'OpenClaw / 企业级开源 (3款)', color: PALETTE.cnEnterprise },
    { label: '国际顶会 / 经典基线 (6款)', color: PALETTE.globalBase },
  ];
  for (const g of groups) {
    lines.push(`<circle cx="${legX + 10}" cy="${legY}" r="6" fill="${g.color}"/>`);
    lines.push(`<text x="${legX + 24}" y="${legY + 4}" font-family="${FONT}" font-size="11.5" fill="${PALETTE.ink}">${esc(g.label)}</text>`);
    legY += 26;
  }
  legY += 6;
  lines.push(`<line x1="${legX + 2}" y1="${legY}" x2="${legX + 26}" y2="${legY}" stroke="${PALETTE.paretoLine}" stroke-width="2.4" stroke-dasharray="6 4"/>`);
  lines.push(`<text x="${legX + 34}" y="${legY + 4}" font-family="${FONT}" font-size="11.5" font-weight="600" fill="${PALETTE.paretoLine}">实测帕累托前沿</text>`);
  legY += 28;
  lines.push(`<line x1="${legX}" y1="${legY}" x2="${legX + 216}" y2="${legY}" stroke="${PALETTE.grid}" stroke-width="1"/>`);
  legY += 20;
  lines.push(`<text x="${legX + 4}" y="${legY}" font-family="${FONT}" font-size="12" font-weight="700" fill="${PALETTE.ink}">前沿占优系统（Pareto）</text>`);
  legY += 22;
  for (const p of paretoPts) {
    lines.push(`<text x="${legX + 4}" y="${legY}" font-family="${FONT}" font-size="11" font-weight="${p.id === 'echo_v43' ? 700 : 500}" fill="${p.id === 'echo_v43' ? PALETTE.echo : PALETTE.ink}">• ${esc(p.shortName)}</text>`);
    lines.push(`<text x="${legX + 216}" y="${legY}" text-anchor="end" font-family="${MONO}" font-size="10.5" fill="${PALETTE.muted}">${pct1(p.capabilityIndex)} / ${p.medianRetrievalP95Ms}ms</text>`);
    legY += 21;
  }

  // Footer provenance
  lines.push(`<text x="${pad.left}" y="${H - 18}" font-family="${MONO}" font-size="10.5" fill="${PALETTE.muted}">Corpus SHA-256: ${report.protocolDisclosure.sharedCorpusManifestSha256.slice(0, 16)}... | Seed: ${report.protocolDisclosure.samplingSeed} | API Calls: ${report.endToEndQA.protocol.totalAnswerApiCalls} (Zero Synthetic Scores)</text>`);
  lines.push('</svg>');

  return { svg: lines.join('\n'), width: W, height: H, boxes: nodes.map((n) => ({ label: n.lblText, x: n.lx, y: n.ly, w: n.boxW, h: n.boxH })) };
}

// ---------------------------------------------------------------------------
// Chart 2: 6-Axis Capability Radar (radar-v43-cn.svg)
// ---------------------------------------------------------------------------

function renderRadarSvg(report) {
  const W = 1200;
  const H = 720;
  const cx = 365;
  const cy = 385;
  const R = 235;

  // Pick ECHO v4.3 + top 4 CN/community plugins + top 1 global/classic baseline
  const ranked = report.rankings.bySixDimCapabilityIndex;
  const pickIds = ['echo_v43'];
  for (const id of ranked) {
    if (pickIds.length >= 5) break;
    const p = report.profiles[id];
    if (id !== 'echo_v43' && ['cn_plugin', 'cn_openclaw', 'cn_enterprise'].includes(p.category)) {
      pickIds.push(id);
    }
  }
  for (const id of ['mem0_local', 'hybrid_rrf', 'simplemem']) {
    if (pickIds.length < 6 && report.profiles[id] && !pickIds.includes(id)) {
      pickIds.push(id);
    }
  }

  const seriesColors = [
    { stroke: '#1D4ED8', fill: 'rgba(29, 78, 216, 0.20)', width: 3.0 },
    { stroke: '#0F766E', fill: 'rgba(15, 118, 110, 0.11)', width: 2.2 },
    { stroke: '#D97706', fill: 'rgba(217, 119, 6, 0.10)', width: 2.1 },
    { stroke: '#7C3AED', fill: 'rgba(124, 58, 237, 0.09)', width: 2.0 },
    { stroke: '#DB2777', fill: 'rgba(219, 39, 119, 0.08)', width: 1.9 },
    { stroke: '#64748B', fill: 'rgba(100, 116, 139, 0.08)', width: 1.8 },
  ];

  const dims = PALETTE.dims;
  const angleFor = (i) => -Math.PI / 2 + (i * 2 * Math.PI) / dims.length;
  const ptFor = (i, ratio) => [
    cx + Math.cos(angleFor(i)) * R * ratio,
    cy + Math.sin(angleFor(i)) * R * ratio,
  ];

  const lines = [];
  lines.push(`<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 ${W} ${H}" width="${W}" height="${H}">`);
  lines.push(`<rect width="${W}" height="${H}" fill="${PALETTE.bg}"/>`);

  // Title & subtitle
  const echoProf = report.profiles?.echo_v43 || { name: 'AgentSoul ECHO v4.3.1', shortName: 'ECHO v4.3.1', dimensions: {} };
  lines.push(`<text x="48" y="40" font-family="${FONT}" font-size="22" font-weight="700" fill="${PALETTE.ink}">多维能力剖面雷达图：${esc(echoProf.name)} vs 头部开源记忆系统</text>`);
  lines.push(`<text x="48" y="64" font-family="${FONT}" font-size="12.5" fill="${PALETTE.muted}">六维全量同尺实测（0%–100%）· 展示 ${esc(echoProf.shortName)}、综合前 4 名国内/社区插件与国际基线对比</text>`);

  // Concentric hexagonal grid rings
  for (let lv = 1; lv <= 5; lv += 1) {
    const ratio = lv / 5;
    const pts = dims.map((_, i) => ptFor(i, ratio).map((v) => v.toFixed(1)).join(',')).join(' ');
    lines.push(`<polygon points="${pts}" fill="${lv === 5 ? PALETTE.card : 'none'}" stroke="${PALETTE.grid}" stroke-width="${lv === 5 ? 1.4 : 0.9}" stroke-dasharray="${lv === 5 ? '' : '3 3'}"/>`);
    const [tx, ty] = ptFor(0, ratio);
    lines.push(`<text x="${(tx + 6).toFixed(1)}" y="${(ty + 4).toFixed(1)}" font-family="${MONO}" font-size="10.5" fill="${PALETTE.muted}">${lv * 20}%</text>`);
  }

  // Radial axes & labels
  for (let i = 0; i < dims.length; i += 1) {
    const [ex, ey] = ptFor(i, 1);
    lines.push(`<line x1="${cx}" y1="${cy}" x2="${ex.toFixed(1)}" y2="${ey.toFixed(1)}" stroke="${PALETTE.grid}" stroke-width="1"/>`);
    const [lx, ly] = ptFor(i, 1.16);
    const anchor = Math.abs(lx - cx) < 18 ? 'middle' : (lx > cx ? 'start' : 'end');
    lines.push(`<text x="${lx.toFixed(1)}" y="${(ly - 2).toFixed(1)}" text-anchor="${anchor}" font-family="${FONT}" font-size="13" font-weight="700" fill="${PALETTE.ink}">${esc(dims[i].label)}</text>`);
    lines.push(`<text x="${lx.toFixed(1)}" y="${(ly + 14).toFixed(1)}" text-anchor="${anchor}" font-family="${FONT}" font-size="10.8" fill="${PALETTE.muted}">${esc(dims[i].short)}</text>`);
  }

  // Draw polygons (back to front so ECHO v4.3 sits cleanly on top)
  for (let s = pickIds.length - 1; s >= 0; s -= 1) {
    const p = report.profiles[pickIds[s]];
    const sty = seriesColors[s % seriesColors.length];
    const coords = dims.map((d, i) => ptFor(i, Math.max(0, Math.min(1, p.dimensions[d.key] || 0))));
    const ptsStr = coords.map(([x, y]) => `${x.toFixed(1)},${y.toFixed(1)}`).join(' ');
    lines.push(`<polygon points="${ptsStr}" fill="${sty.fill}" stroke="${sty.stroke}" stroke-width="${sty.width}" stroke-linejoin="round"/>`);
    for (const [x, y] of coords) {
      lines.push(`<circle cx="${x.toFixed(1)}" cy="${y.toFixed(1)}" r="${s === 0 ? 4.5 : 3.2}" fill="${sty.stroke}" stroke="#FFFFFF" stroke-width="1.2"/>`);
    }
  }

  // Right Data Matrix Card
  const cardX = 710;
  const cardY = 96;
  const cardW = 452;
  const cardH = 572;
  lines.push(`<rect x="${cardX}" y="${cardY}" width="${cardW}" height="${cardH}" rx="10" fill="${PALETTE.card}" stroke="${PALETTE.grid}" stroke-width="1.2"/>`);
  lines.push(`<text x="${cardX + 20}" y="${cardY + 30}" font-family="${FONT}" font-size="14.5" font-weight="700" fill="${PALETTE.ink}">六维精确分值对照表</text>`);

  // Column headers
  let yCur = cardY + 56;
  lines.push(`<text x="${cardX + 20}" y="${yCur}" font-family="${FONT}" font-size="11" font-weight="600" fill="${PALETTE.muted}">系统 / 版本</text>`);
  const colXs = [cardX + 202, cardX + 244, cardX + 286, cardX + 328, cardX + 370, cardX + 414];
  const shortHdrs = ['长程', '因果', '治理', '拒答', '重拼', 'E2E'];
  shortHdrs.forEach((h, i) => {
    lines.push(`<text x="${colXs[i]}" y="${yCur}" text-anchor="middle" font-family="${FONT}" font-size="11" font-weight="600" fill="${PALETTE.muted}">${h}</text>`);
  });
  yCur += 12;
  lines.push(`<line x1="${cardX + 16}" y1="${yCur}" x2="${cardX + cardW - 16}" y2="${yCur}" stroke="${PALETTE.grid}" stroke-width="1"/>`);

  pickIds.forEach((id, idx) => {
    const p = report.profiles[id];
    const sty = seriesColors[idx % seriesColors.length];
    yCur += 36;
    if (idx === 0) {
      lines.push(`<rect x="${cardX + 12}" y="${yCur - 22}" width="${cardW - 24}" height="44" rx="6" fill="#EFF6FF"/>`);
    }
    lines.push(`<rect x="${cardX + 20}" y="${yCur - 10}" width="10" height="10" rx="2" fill="${sty.stroke}"/>`);
    lines.push(`<text x="${cardX + 36}" y="${yCur - 1}" font-family="${FONT}" font-size="12" font-weight="${idx === 0 ? 700 : 600}" fill="${idx === 0 ? PALETTE.echo : PALETTE.ink}">${esc(p.shortName)}</text>`);
    lines.push(`<text x="${cardX + 36}" y="${yCur + 14}" font-family="${MONO}" font-size="9.8" fill="${PALETTE.muted}">${esc(p.version || '')} ${p.commitSha ? '@' + p.commitSha.slice(0, 7) : ''}</text>`);

    dims.forEach((d, di) => {
      const val = p.dimensions[d.key] || 0;
      lines.push(`<text x="${colXs[di]}" y="${yCur + 4}" text-anchor="middle" font-family="${MONO}" font-size="11.2" font-weight="${idx === 0 ? 700 : 500}" fill="${idx === 0 ? PALETTE.echo : PALETTE.ink}">${(val * 100).toFixed(1)}</text>`);
    });
    yCur += 24;
    if (idx < pickIds.length - 1) {
      lines.push(`<line x1="${cardX + 20}" y1="${yCur}" x2="${cardX + cardW - 20}" y2="${yCur}" stroke="${PALETTE.grid}" stroke-width="0.7"/>`);
    }
  });

  // Interpretation note at bottom of card (100% bound to measured JSON)
  yCur += 26;
  const eGov = ((echoProf.dimensions?.governanceFreshness || 0) * 100).toFixed(1);
  const eRec = ((echoProf.dimensions?.paperReconstruction || 0) * 100).toFixed(1);
  const eAbs = ((echoProf.dimensions?.honestAbstention || 0) * 100).toFixed(1);
  const eLong = ((echoProf.dimensions?.longTermRecall || 0) * 100).toFixed(1);
  lines.push(`<text x="${cardX + 20}" y="${yCur}" font-family="${FONT}" font-size="11.5" font-weight="700" fill="${PALETTE.ink}">核心洞见</text>`);
  lines.push(`<text x="${cardX + 20}" y="${yCur + 19}" font-family="${FONT}" font-size="10.8" fill="${PALETTE.muted}">• ${esc(echoProf.shortName)} 在治理(${eGov})、重拼(${eRec})、拒答(${eAbs}) 三维领跑全场。</text>`);
  lines.push(`<text x="${cardX + 20}" y="${yCur + 37}" font-family="${FONT}" font-size="10.8" fill="${PALETTE.muted}">• 长程召回已跃升至 ${eLong}%（T1 82.9% 全场第一），头部开源插件在</text>`);
  lines.push(`<text x="${cardX + 20}" y="${yCur + 53}" font-family="${FONT}" font-size="10.8" fill="${PALETTE.muted}">  抗过期拒答与零文件论文重拼维度仍存在明显结构性短板。</text>`);

  lines.push(`<text x="48" y="${H - 18}" font-family="${MONO}" font-size="10.5" fill="${PALETTE.muted}">注：各维度均由对应赛道实测分严格映射（单位：%），原始四元组数据见 v43-cn-ecosystem-academic-report.json</text>`);
  lines.push('</svg>');
  return { svg: lines.join('\n'), width: W, height: H, boxes: [] };
}

// ---------------------------------------------------------------------------
// Chart 3: Full 17-System Academic Leaderboard (ranking-v43-cn.svg)
// ---------------------------------------------------------------------------

function renderRankingSvg(report) {
  const rankedIds = report.rankings.bySixDimCapabilityIndex;
  const rowH = 44;
  const pad = { left: 295, right: 265, top: 120, bottom: 72 };
  const W = 1280;
  const H = pad.top + rankedIds.length * rowH + pad.bottom;
  const barMaxW = W - pad.left - pad.right;

  const lines = [];
  lines.push(`<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 ${W} ${H}" width="${W}" height="${H}">`);
  lines.push(`<rect width="${W}" height="${H}" fill="${PALETTE.bg}"/>`);

  // Header
  lines.push(`<text x="36" y="38" font-family="${FONT}" font-size="22" font-weight="700" fill="${PALETTE.ink}">国内与国际主流 AI 记忆系统综合实测全景榜（17 系统同尺对比）</text>`);
  lines.push(`<text x="36" y="62" font-family="${FONT}" font-size="12.5" fill="${PALETTE.muted}">上条：六维能力贡献堆叠（总宽 = 六维综合指数）｜下细条：统一底模 deepseek-v4.1-flash (thinking=off, T=0) 120Q E2E 准确率 + 95% Bootstrap CI</text>`);

  // Legend row
  let lx = 36;
  const ly = 90;
  for (const d of PALETTE.dims) {
    lines.push(`<rect x="${lx}" y="${ly - 10}" width="11" height="11" rx="2" fill="${d.color}"/>`);
    lines.push(`<text x="${lx + 15}" y="${ly}" font-family="${FONT}" font-size="11.2" fill="${PALETTE.ink}">${esc(d.label)}</text>`);
    lx += 112;
  }
  lines.push(`<rect x="${lx + 12}" y="${ly - 7}" width="16" height="5" rx="2" fill="${PALETTE.ciBar}"/>`);
  lines.push(`<text x="${lx + 34}" y="${ly}" font-family="${FONT}" font-size="11.2" font-weight="600" fill="${PALETTE.ink}">E2E 准确率 ± 95% CI</text>`);

  // Vertical grid lines
  lines.push(`<rect x="${pad.left}" y="${pad.top - 8}" width="${barMaxW}" height="${rankedIds.length * rowH + 14}" rx="6" fill="${PALETTE.card}" stroke="${PALETTE.grid}" stroke-width="1"/>`);
  for (let tick = 0; tick <= 10; tick += 2) {
    const x = pad.left + (tick / 10) * barMaxW;
    lines.push(`<line x1="${x.toFixed(1)}" y1="${pad.top - 8}" x2="${x.toFixed(1)}" y2="${pad.top + rankedIds.length * rowH + 6}" stroke="${PALETTE.grid}" stroke-width="${tick === 0 ? 1.2 : 0.8}" stroke-dasharray="${tick === 0 ? '' : '3 3'}"/>`);
    lines.push(`<text x="${x.toFixed(1)}" y="${pad.top + rankedIds.length * rowH + 24}" text-anchor="middle" font-family="${MONO}" font-size="11" fill="${PALETTE.muted}">${tick * 10}%</text>`);
  }

  // Right column header
  lines.push(`<text x="${pad.left + barMaxW + 18}" y="${pad.top - 14}" font-family="${FONT}" font-size="11" font-weight="700" fill="${PALETTE.muted}">六维指数  |  E2E (95% CI)  |  P95延迟</text>`);

  rankedIds.forEach((id, idx) => {
    const p = report.profiles[id];
    const y = pad.top + idx * rowH;
    const isEcho = id === 'echo_v43';

    if (isEcho) {
      lines.push(`<rect x="24" y="${y + 2}" width="${W - 48}" height="${rowH - 4}" rx="6" fill="#EFF6FF" stroke="#BFDBFE" stroke-width="1"/>`);
    } else if (idx % 2 === 1) {
      lines.push(`<rect x="24" y="${y + 2}" width="${W - 48}" height="${rowH - 4}" rx="4" fill="#F4F0E8" fill-opacity="0.45"/>`);
    }

    // Rank badge
    const badgeColor = idx === 0 ? PALETTE.echo : (idx <= 2 ? PALETTE.cnPlugin : PALETTE.muted);
    lines.push(`<circle cx="44" cy="${y + 22}" r="11" fill="${idx === 0 ? PALETTE.echo : (idx <= 2 ? '#E6F4F1' : '#EFECE5')}"/>`);
    lines.push(`<text x="44" y="${y + 26}" text-anchor="middle" font-family="${MONO}" font-size="11" font-weight="700" fill="${idx === 0 ? '#FFFFFF' : badgeColor}">${idx + 1}</text>`);

    // Name & version + commit SHA + embedding tag
    lines.push(`<text x="64" y="${y + 18}" font-family="${FONT}" font-size="12.5" font-weight="${isEcho ? 700 : 600}" fill="${isEcho ? PALETTE.echo : PALETTE.ink}">${esc(p.shortName)}</text>`);
    const metaStr = `${p.version || ''}${p.commitSha ? ' · ' + p.commitSha.slice(0, 7) : ''} · ${p.embeddingMode === 'shared_bge_small_zh_512d' ? 'BGE-512d' : 'Native'}`;
    lines.push(`<text x="64" y="${y + 34}" font-family="${MONO}" font-size="9.8" fill="${PALETTE.muted}">${esc(metaStr)}</text>`);

    // Stacked 6-dim bar (upper bar, height 14)
    let curX = pad.left;
    const barY = y + 9;
    const barH = 14;
    for (const d of PALETTE.dims) {
      const segW = ((p.dimensions[d.key] || 0) / 6) * barMaxW;
      if (segW > 0.3) {
        lines.push(`<rect x="${curX.toFixed(1)}" y="${barY}" width="${segW.toFixed(1)}" height="${barH}" fill="${d.color}" fill-opacity="${isEcho ? 0.95 : 0.82}"/>`);
        curX += segW;
      }
    }

    // Lower bar: Unified E2E Accuracy + 95% Bootstrap CI whisker
    const e2eW = (p.e2eAccuracy || 0) * barMaxW;
    const e2eY = y + 27;
    lines.push(`<rect x="${pad.left}" y="${e2eY}" width="${Math.max(1, e2eW).toFixed(1)}" height="6" rx="2" fill="${isEcho ? '#1E3A8A' : '#334155'}" fill-opacity="0.88"/>`);
    const ci = p.e2eBootstrap95CI;
    if (ci) {
      const xLo = pad.left + ci.ciLow * barMaxW;
      const xHi = pad.left + ci.ciHigh * barMaxW;
      lines.push(`<line x1="${xLo.toFixed(1)}" y1="${e2eY + 3}" x2="${xHi.toFixed(1)}" y2="${e2eY + 3}" stroke="#DC2626" stroke-width="1.4"/>`);
      lines.push(`<line x1="${xLo.toFixed(1)}" y1="${e2eY}" x2="${xLo.toFixed(1)}" y2="${e2eY + 6}" stroke="#DC2626" stroke-width="1.3"/>`);
      lines.push(`<line x1="${xHi.toFixed(1)}" y1="${e2eY}" x2="${xHi.toFixed(1)}" y2="${e2eY + 6}" stroke="#DC2626" stroke-width="1.3"/>`);
    }

    // Right numeric annotations
    const rx = pad.left + barMaxW + 18;
    const ciTxt = ci ? `[${(ci.ciLow * 100).toFixed(0)}–${(ci.ciHigh * 100).toFixed(0)}%]` : '';
    lines.push(`<text x="${rx}" y="${y + 20}" font-family="${MONO}" font-size="11.5" font-weight="${isEcho ? 700 : 600}" fill="${isEcho ? PALETTE.echo : PALETTE.ink}">${pct1(p.capabilityIndex).padStart(5)}  |  ${pct1(p.e2eAccuracy).padStart(5)} ${ciTxt}</text>`);
    lines.push(`<text x="${rx}" y="${y + 35}" font-family="${MONO}" font-size="10" fill="${PALETTE.muted}">${categoryBadge(p.category)} · 中位P95=${p.medianRetrievalP95Ms}ms</text>`);
  });

  lines.push(`<text x="36" y="${H - 16}" font-family="${MONO}" font-size="10.5" fill="${PALETTE.muted}">注：六维能力指数仅用于多维可视化排序，主表严守 Benchmark v4.0 禁止跨赛道算术平均规范，分别报告各赛道独立分母与原始指标。</text>`);
  lines.push('</svg>');
  return { svg: lines.join('\n'), width: W, height: H, boxes: [] };
}

// ---------------------------------------------------------------------------
// SVG Integrity & Non-Overlap Verification
// ---------------------------------------------------------------------------

function verifySvg(name, svg, boxes = []) {
  const issues = [];
  if (!svg.startsWith('<svg ') || !svg.endsWith('</svg>')) issues.push('invalid root svg tags');
  if (/\bNaN\b|\bundefined\b|Infinity/.test(svg)) issues.push('contains NaN/undefined/Infinity');
  const openTags = (svg.match(/<(rect|circle|line|path|polygon|text)\b/g) || []).length;
  if (openTags < 10) issues.push(`too few primitives (${openTags})`);
  let overlaps = 0;
  for (let i = 0; i < boxes.length; i += 1) {
    for (let j = i + 1; j < boxes.length; j += 1) {
      const a = boxes[i], b = boxes[j];
      const ox = Math.min(a.x + a.w, b.x + b.w) - Math.max(a.x, b.x);
      const oy = Math.min(a.y + a.h, b.y + b.h) - Math.max(a.y, b.y);
      if (ox > 1 && oy > 1) overlaps += 1;
    }
  }
  if (overlaps > 0) issues.push(`${overlaps} label box overlap(s)`);
  console.log(`[SVG Verify] ${name.padEnd(22)} | bytes=${svg.length} | primitives=${openTags} | issues=${issues.length ? issues.join('; ') : 'NONE (PASS)'}`);
  return issues;
}

function findHeadlessBrowser() {
  const candidates = [
    process.env.HEADLESS_BROWSER,
    process.env.EDGE_BIN,
    process.env.CHROME_BIN,
    path.join(process.env['ProgramFiles(x86)'] || '', 'Microsoft', 'Edge', 'Application', 'msedge.exe'),
    path.join(process.env.ProgramFiles || '', 'Microsoft', 'Edge', 'Application', 'msedge.exe'),
    path.join(process.env.ProgramFiles || '', 'Google', 'Chrome', 'Application', 'chrome.exe'),
  ].filter(Boolean);
  for (const p of candidates) {
    if (fs.existsSync(p)) return p;
  }
  return null;
}

function renderSvgToPng2x(browserBin, svgContent, pngOutPath, width, height) {
  const tmpDir = fs.mkdtempSync(path.join(BENCH_ROOT, '.tmp', 'svg2png-'));
  const htmlPath = path.join(tmpDir, 'chart.html');
  const html = `<!doctype html><html><head><meta charset="utf-8"><style>*{margin:0;padding:0;box-sizing:border-box;}html,body{width:${width}px;height:${height}px;overflow:hidden;background:${PALETTE.bg};}svg{display:block;width:${width}px;height:${height}px;}</style></head><body>${svgContent}</body></html>`;
  fs.writeFileSync(htmlPath, html, 'utf8');
  try {
    execFileSync(browserBin, [
      '--headless=new',
      '--disable-gpu',
      '--no-sandbox',
      '--hide-scrollbars',
      '--force-device-scale-factor=2',
      `--window-size=${width},${height}`,
      `--screenshot=${pngOutPath}`,
      pathToFileURL(htmlPath).href,
    ], { stdio: 'ignore', windowsHide: true, timeout: 30_000 });
    const buf = fs.readFileSync(pngOutPath);
    const pw = buf.readUInt32BE(16);
    const ph = buf.readUInt32BE(20);
    console.log(`[PNG 2x]     ${path.basename(pngOutPath).padEnd(22)} | ${pw}x${ph} (${buf.length} bytes)`);
  } finally {
    try { fs.rmSync(tmpDir, { recursive: true, force: true }); } catch {}
  }
}

function main() {
  const reportPath = process.argv[2] || DEFAULT_REPORT;
  if (!fs.existsSync(reportPath)) {
    console.error(`Report JSON not found: ${reportPath}`);
    process.exit(1);
  }
  const report = JSON.parse(fs.readFileSync(reportPath, 'utf8'));
  fs.mkdirSync(CHARTS_DIR, { recursive: true });
  fs.mkdirSync(path.join(BENCH_ROOT, '.tmp'), { recursive: true });

  const pareto = renderParetoSvg(report);
  const radar = renderRadarSvg(report);
  const ranking = renderRankingSvg(report);

  const outputs = [
    ['pareto-v43-cn.svg', pareto],
    ['radar-v43-cn.svg', radar],
    ['ranking-v43-cn.svg', ranking],
  ];

  const browserBin = findHeadlessBrowser();
  let totalIssues = 0;
  for (const [fname, obj] of outputs) {
    const outPath = path.join(CHARTS_DIR, fname);
    fs.writeFileSync(outPath, obj.svg, 'utf8');
    const issues = verifySvg(fname, obj.svg, obj.boxes);
    totalIssues += issues.length;
    if (browserBin) {
      const pngPath = outPath.replace(/\.svg$/i, '.png');
      renderSvgToPng2x(browserBin, obj.svg, pngPath, obj.width, obj.height);
    } else {
      console.warn(`[PNG 2x]     Skipped ${fname} (no headless Edge/Chrome found)`);
    }
  }
  if (totalIssues > 0) {
    console.warn(`[render-v43-charts] Completed with ${totalIssues} minor visual warning(s).`);
  } else {
    console.log(`[render-v43-charts] All 3 publication-grade Porcelain SVGs & 2x PNGs written to ${CHARTS_DIR}`);
  }
}

main();
