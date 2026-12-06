// experts.mjs —— AI 专家档案库、本地 SKILL.md 自动发现/校验/受控预加载 与 结构化评审 findings 标准化。
//
// 设计原则（对标 Antigravity AI 专家机制 × 异构模型评审防盲区）：
//   1. 内置 5 类高频异种审核视角专家（架构 / 安全红队 / 工程务实 / 规格挑刺 / 体验交互），
//      开箱即用且不绑死模型与宿主，让异构底模按需挂载异种专家技能；
//   2. 支持持久化自定义专家档案（<dataDir>/experts/*.json、<dataDir>/experts.json、config.json.experts），
//      每次读取自动热加载，同名档案可覆盖内置专家；
//   3. 真实解析与校验本地 SKILL.md（支持显式路径或按技能名在 skillRoots 自动发现），
//      提取 YAML frontmatter 与受控方法论正文预加载进任务包，避免模型跳过读取；
//   4. 严格安全边界：拒绝非 .md 文件、拒绝凭据类文件名、限制单文件大小，永不在公开脱敏面暴露本机绝对路径。

import crypto from 'node:crypto';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';

export const SKILL_INLINE_MODES = Object.freeze(['summary', 'full', 'path_only']);

export const FINDING_SEVERITIES = Object.freeze(['critical', 'high', 'medium', 'low', 'info']);

const SEVERITY_ALIASES = Object.freeze({
  critical: 'critical',
  blocker: 'critical',
  fatal: 'critical',
  p0: 'critical',
  sev0: 'critical',
  sev1: 'critical',
  high: 'high',
  major: 'high',
  severe: 'high',
  p1: 'high',
  error: 'high',
  medium: 'medium',
  moderate: 'medium',
  warn: 'medium',
  warning: 'medium',
  p2: 'medium',
  low: 'low',
  minor: 'low',
  nit: 'low',
  p3: 'low',
  info: 'info',
  note: 'info',
  suggestion: 'info',
  p4: 'info',
});

const UNSAFE_BASENAME_RE = /^(?:\.env(?:\..*)?|token\.txt|id_rsa.*|id_ed25519.*|.*(?:secret|credential|password|private[_-]?key).*)$/i;
const MAX_SKILL_FILE_BYTES = 256 * 1024;
const DEFAULT_MAX_CHARS_PER_SKILL = 2400;
const DEFAULT_MAX_TOTAL_SKILL_CHARS = 6000;
const FULL_MAX_CHARS_PER_SKILL = 8000;
const FULL_MAX_TOTAL_SKILL_CHARS = 16000;

export const BUILTIN_EXPERTS = Object.freeze([
  Object.freeze({
    id: 'arch-reviewer',
    name: '架构与边界严审专家',
    role: '架构与边界严审专家',
    focus: '重点审查架构分层、模块职责边界、状态机不变量、跨进程/跨宿主契约、并发竞态与死锁、单点故障及演进弹性',
    methodology: '先还原核心数据流、控制流与状态跃迁图，逐条核对不变量与异常恢复路径；优先深挖结构性耦合、多源状态漂移和隐含生命周期漏洞，最后再评局部代码细节。',
    checklist: Object.freeze([
      '核心状态机是否存在非法跃迁、孤儿锁、竞态条件或半写入崩溃风险',
      '模块职责与事实真相源是否单一清晰，有无多源状态漂移隐患',
      '跨边界接口（API/IPC/MCP/文件契约）是否向后兼容且错误语义明确',
      '异常路径、失败回退与清理逻辑是否闭合，无隐性资源泄漏',
    ]),
    skills: Object.freeze([]),
    reportGuidance: '优先聚焦最关键的结构性风险；在 findings 中按「严重度 + 模块定位 + 触发链路 + 修正方案」逐条列出，并在 reportBody 输出完整架构评审报告。',
    source: 'builtin',
  }),
  Object.freeze({
    id: 'security-auditor',
    name: '安全与红队审计专家',
    role: '安全与红队审计专家',
    focus: '重点审查权限边界与越权路径、凭据/隐私防泄露、密封与匿名化侧信道、路径穿越、命令/提示词注入及不可信输入校验',
    methodology: '从攻击者与越权调用者双视角建模：枚举全部外部入口、信任边界与敏感资产，逐项核验鉴权、路径规范化、输出白名单脱敏与失败闭环（fail-closed）。',
    checklist: Object.freeze([
      '是否存在权限绕过、跨角色越权、身份伪造或重放攻击面',
      '所有文件路径与外部输入是否拦截 ../ 穿越、绝对路径逃逸、空字节与注入攻击',
      '凭据、本机绝对路径、私有侧车路径与密封数据是否在接口、事件与日志中彻底剥离',
      '是否存在时间顺序、响应结构差异或报错文案造成的信息侧信道',
    ]),
    skills: Object.freeze([]),
    reportGuidance: '每条安全 findings 必须明确攻击面/触发条件、影响范围与最小修复方案；确认存在泄密或越权风险时必须记入 blockers。',
    source: 'builtin',
  }),
  Object.freeze({
    id: 'engineering-pragmatist',
    name: '工程落地与成本务实专家',
    role: '工程落地与成本务实专家',
    focus: '重点审查实机落地可行性、改造成本与 ROI、回归测试可验证性、跨平台（含 Windows）兼容坑、Token/延迟开销及安全回滚路径',
    methodology: '坚持实证与最小可行闭环：先对照真实代码基线与运行约束，剔除纸面假设与过度设计，验证每项改造是否有确定性测试、清晰回滚点与可控运维成本。',
    checklist: Object.freeze([
      '方案是否与当前生产源码基线严格对齐，有无脱离现状的假设',
      '是否存在可精简的过度抽象，或可用零 Token 程序化方案替代的重仪式',
      'Windows 路径、编码、原子写盘、并发锁、进程重启与降级恢复是否可靠',
      '是否具备可自动跑通的回归单测、明确验收标准与可回滚兜底',
    ]),
    skills: Object.freeze([]),
    reportGuidance: '把「必须前置修补的真隐患」与「可后置迭代优化」清晰分层，给出最小可行改动路径与具体验证命令。',
    source: 'builtin',
  }),
  Object.freeze({
    id: 'spec-critic',
    name: '规格与盲区挑刺专家',
    role: '规格与盲区挑刺专家',
    focus: '重点审查需求遗漏、目标与实现偏差、规格前后自相矛盾、隐含前提假设、极端边界输入以及验收标准的可测性',
    methodology: '将核心需求拆解为逐条可证伪命题，与提案/Schema/代码逐项交叉比对；专门挖掘文档未写但线上必踩的空值、超时、重试、幂等与多端协同盲区。',
    checklist: Object.freeze([
      '是否完整命中目标诉求，有无偏题、漏项或擅自偷换约束',
      '文档、工具 Schema、服务端校验与提示词之间是否存在口径冲突或自锁死矛盾',
      '超时、缺席、重复提交、空集合、超长输入、离线降级等极端边界是否定义明确',
      '每项验收标准是否客观可证伪，避免主观模糊表述',
    ]),
    skills: Object.freeze([]),
    reportGuidance: '用逐条对照方式点出逻辑矛盾与未覆盖盲区，将必须补齐的边界契约写入 findings 与 conditions。',
    source: 'builtin',
  }),
  Object.freeze({
    id: 'ux-reviewer',
    name: '体验与交互审视专家',
    role: '体验与交互审视专家',
    focus: '重点审查人机交互清晰度、信息密度与主次层级、报错可读性、只读/写操作安全边界、双主题与小视口适配及渐进降级体验',
    methodology: '站在真实使用者而非代码作者视角走查主链路与异常态：核查核心状态是否一眼可读、异常时是否提供可操作引导、是否避免噪音轰炸与误触发。',
    checklist: Object.freeze([
      '关键结论、风险预警与进度状态是否主次分明，无信息过载',
      '接口异常、空态、超长文本截断与错误提示是否清晰可操作',
      '只读观测面与写操作边界是否明确，杜绝误导性交互',
      '双主题变量绑定、小视口响应、键盘访问与动态文本转义是否完备',
    ]),
    skills: Object.freeze([]),
    reportGuidance: '按使用链路列出体验断点、认知负担与具体改法，区分阻塞级体验缺陷与一般润色建议。',
    source: 'builtin',
  }),
]);

export function normalizeSkillInlineMode(raw, fallback = 'summary') {
  const s = String(raw || '').trim().toLowerCase();
  return SKILL_INLINE_MODES.includes(s) ? s : fallback;
}

export function normalizeExpertId(raw) {
  const s = String(raw || '').trim();
  if (!s || !/^[a-zA-Z0-9][a-zA-Z0-9_-]{0,47}$/.test(s)) return null;
  return s;
}

function normalizeStringList(raw, { maxItems = 12, maxLen = 240 } = {}) {
  if (!Array.isArray(raw)) return [];
  const out = [];
  const seen = new Set();
  for (const x of raw) {
    const t = String(x || '').trim().slice(0, maxLen);
    if (!t || seen.has(t)) continue;
    seen.add(t);
    out.push(t);
    if (out.length >= maxItems) break;
  }
  return out;
}

export function normalizeExpertProfile(raw, { source = 'custom', overridesBuiltin = false } = {}) {
  if (!raw || typeof raw !== 'object') return null;
  const id = normalizeExpertId(raw.id || raw.expertId || raw.name);
  if (!id) return null;
  const name = String(raw.name || raw.displayName || raw.role || id).trim().slice(0, 80) || id;
  const role = String(raw.role || name).trim().slice(0, 80) || name;
  return {
    id,
    name,
    role,
    focus: String(raw.focus || '').trim().slice(0, 400),
    methodology: String(raw.methodology || '').trim().slice(0, 1200),
    checklist: normalizeStringList(raw.checklist, { maxItems: 10, maxLen: 220 }),
    skills: normalizeStringList(raw.skills, { maxItems: 12, maxLen: 360 }),
    reportGuidance: String(raw.reportGuidance || raw.report_guidance || '').trim().slice(0, 400),
    defaultHost: raw.defaultHost ? String(raw.defaultHost).trim().toLowerCase() : null,
    defaultProvider: raw.defaultProvider ? String(raw.defaultProvider).trim() : null,
    defaultModel: raw.defaultModel ? String(raw.defaultModel).trim() : null,
    defaultPreset: raw.defaultPreset ? String(raw.defaultPreset).trim() : null,
    source,
    overridesBuiltin: Boolean(overridesBuiltin),
  };
}

function readJsonFileSafe(filePath) {
  try {
    if (!fs.existsSync(filePath)) return null;
    const raw = fs.readFileSync(filePath, 'utf8').replace(/^\uFEFF/, '');
    return JSON.parse(raw);
  } catch {
    return null;
  }
}

function extractExpertEntries(raw) {
  if (!raw) return [];
  if (Array.isArray(raw)) return raw;
  if (typeof raw === 'object') {
    if (Array.isArray(raw.experts)) return raw.experts;
    // 兼容 { "my-expert": { role, focus, ... } } 字典写法
    if (raw.id || raw.role || raw.focus || raw.methodology) return [raw];
    return Object.entries(raw).map(([k, v]) => (
      v && typeof v === 'object' ? { id: v.id || k, ...v } : null
    )).filter(Boolean);
  }
  return [];
}

/**
 * 加载专家注册表：内置预设 + config.json.experts + <dataDir>/experts.json + <dataDir>/experts/*.json。
 * 每次调用热读磁盘，新增专家档案无需重启宿主即可立即生效。
 */
export function loadExpertRegistry({ dataDir = null, configExperts = null } = {}) {
  const map = new Map();
  for (const b of BUILTIN_EXPERTS) {
    const norm = normalizeExpertProfile(b, { source: 'builtin', overridesBuiltin: false });
    if (norm) map.set(norm.id, norm);
  }

  const registerCustom = (item, sourceLabel) => {
    const id = normalizeExpertId(item && (item.id || item.expertId || item.name));
    const overridesBuiltin = Boolean(id && map.has(id) && map.get(id).source === 'builtin');
    const norm = normalizeExpertProfile(item, { source: sourceLabel, overridesBuiltin });
    if (norm) map.set(norm.id, norm);
  };

  for (const entry of extractExpertEntries(configExperts)) {
    registerCustom(entry, 'config');
  }

  if (dataDir) {
    const singleFile = readJsonFileSafe(path.join(dataDir, 'experts.json'));
    for (const entry of extractExpertEntries(singleFile)) {
      registerCustom(entry, 'custom');
    }

    const dir = path.join(dataDir, 'experts');
    try {
      if (fs.existsSync(dir) && fs.statSync(dir).isDirectory()) {
        const files = fs.readdirSync(dir)
          .filter((f) => f.toLowerCase().endsWith('.json'))
          .sort();
        for (const f of files) {
          const parsed = readJsonFileSafe(path.join(dir, f));
          const fallbackId = path.basename(f, '.json');
          const entries = extractExpertEntries(parsed);
          for (const entry of entries) {
            const withId = (entry && !entry.id && entries.length === 1)
              ? { id: fallbackId, ...entry }
              : entry;
            registerCustom(withId, 'custom');
          }
        }
      }
    } catch { /* ignore unreadable custom dir */ }
  }

  return map;
}

/**
 * 构建去重后的本地技能搜索根目录列表（零私人硬编码，按优先级排序）。
 */
export function buildSkillRoots({ cwd = null, skillRoots = [], includeDefaults = true } = {}) {
  const candidates = [];
  if (cwd) {
    candidates.push(path.join(cwd, '.agents', 'skills'));
    candidates.push(path.join(cwd, '.agent', 'skills'));
  }
  if (Array.isArray(skillRoots)) {
    for (const r of skillRoots) {
      const s = String(r || '').trim();
      if (s) candidates.push(s);
    }
  }
  if (process.env.COMMITTEE_SKILL_ROOTS) {
    for (const seg of String(process.env.COMMITTEE_SKILL_ROOTS).split(path.delimiter)) {
      const s = seg.trim();
      if (s) candidates.push(s);
    }
  }
  if (includeDefaults) {
    const home = os.homedir();
    if (home) {
      candidates.push(path.join(home, '.agents', 'skills'));
      candidates.push(path.join(home, '.gemini', 'config', 'skills'));
      candidates.push(path.join(home, '.gemini', 'antigravity', 'builtin', 'skills'));
    }
  }

  const out = [];
  const seen = new Set();
  for (const raw of candidates) {
    const resolved = path.resolve(raw);
    const key = process.platform === 'win32' ? resolved.toLowerCase() : resolved;
    if (seen.has(key)) continue;
    seen.add(key);
    out.push(resolved);
  }
  return out;
}

/**
 * 零依赖轻量 YAML frontmatter 解析器（提取 name / description 及正文）。
 */
export function parseSkillMarkdown(rawText, fallbackName = '') {
  const text = String(rawText || '').replace(/^\uFEFF/, '').replace(/\r\n/g, '\n');
  let name = String(fallbackName || '').trim();
  let description = '';
  let body = text;

  const fmMatch = text.match(/^---\n([\s\S]*?)\n---\n?([\s\S]*)$/);
  if (fmMatch) {
    const fmLines = fmMatch[1].split('\n');
    body = fmMatch[2] || '';
    let activeKey = null;
    const folded = [];

    const flushFolded = () => {
      if (!activeKey) return;
      const val = folded.join(' ').replace(/\s+/g, ' ').trim();
      if (activeKey === 'name' && val) name = val.replace(/^['"]|['"]$/g, '');
      if (activeKey === 'description' && val) description = val.replace(/^['"]|['"]$/g, '');
      activeKey = null;
      folded.length = 0;
    };

    for (const line of fmLines) {
      if (activeKey && (/^\s+/.test(line) || line.trim() === '')) {
        if (line.trim()) folded.push(line.trim());
        continue;
      }
      flushFolded();
      const m = line.match(/^([a-zA-Z0-9_-]+)\s*:\s*(.*)$/);
      if (!m) continue;
      const key = m[1].toLowerCase();
      const val = m[2].trim();
      if (key === 'name' || key === 'description') {
        if (val === '>' || val === '>-' || val === '|' || val === '|-' || val === '') {
          activeKey = key;
        } else {
          const clean = val.replace(/^['"]|['"]$/g, '').trim();
          if (key === 'name' && clean) name = clean;
          if (key === 'description' && clean) description = clean;
        }
      }
    }
    flushFolded();
  }

  body = body.trim();
  if (!name) {
    const h1 = body.match(/^#\s+(.+)$/m);
    if (h1) name = h1[1].trim().slice(0, 80);
  }
  return {
    name: name || fallbackName || 'unnamed-skill',
    description: description.slice(0, 360),
    body,
  };
}

function isSafeMarkdownSkillFile(filePath) {
  const base = path.basename(String(filePath || ''));
  if (!base) return false;
  if (UNSAFE_BASENAME_RE.test(base)) return false;
  return base.toLowerCase().endsWith('.md');
}

function isBareSkillName(ref) {
  const s = String(ref || '').trim();
  if (!s) return false;
  if (s.includes('/') || s.includes('\\') || /^[a-zA-Z]:/.test(s)) return false;
  if (s.startsWith('.') || s.toLowerCase().endsWith('.md')) return false;
  return true;
}

function resolveSingleSkillFile(ref, { cwd = null, roots = [] } = {}) {
  const raw = String(ref || '').trim();
  if (!raw) return { found: false, reason: 'empty_ref' };

  // 1) 按技能名在 skillRoots 中自动发现
  if (isBareSkillName(raw)) {
    const lowerRef = raw.toLowerCase();
    for (const root of roots) {
      const direct = path.join(root, raw, 'SKILL.md');
      if (fs.existsSync(direct) && fs.statSync(direct).isFile()) {
        return { found: true, filePath: direct, via: 'root_lookup' };
      }
      // 大小写不敏感匹配子目录名
      try {
        if (fs.existsSync(root) && fs.statSync(root).isDirectory()) {
          const entries = fs.readdirSync(root, { withFileTypes: true });
          for (const ent of entries) {
            if (!ent.isDirectory()) continue;
            if (ent.name.toLowerCase() === lowerRef) {
              const cand = path.join(root, ent.name, 'SKILL.md');
              if (fs.existsSync(cand) && fs.statSync(cand).isFile()) {
                return { found: true, filePath: cand, via: 'root_lookup' };
              }
            }
          }
        }
      } catch { /* ignore unreadable root */ }
    }
    return { found: false, reason: 'skill_name_not_found' };
  }

  // 2) 路径形式（绝对路径或相对 cwd）
  const candidate = path.isAbsolute(raw) ? path.resolve(raw) : path.resolve(cwd || process.cwd(), raw);
  if (!fs.existsSync(candidate)) {
    return { found: false, filePath: candidate, reason: 'path_not_found' };
  }
  let stat;
  try {
    stat = fs.statSync(candidate);
  } catch {
    return { found: false, filePath: candidate, reason: 'stat_failed' };
  }
  if (stat.isDirectory()) {
    const inside = path.join(candidate, 'SKILL.md');
    if (fs.existsSync(inside) && fs.statSync(inside).isFile()) {
      return { found: true, filePath: inside, via: 'dir_skill_md' };
    }
    return { found: false, filePath: inside, reason: 'dir_missing_skill_md' };
  }
  if (!stat.isFile()) {
    return { found: false, filePath: candidate, reason: 'not_a_file' };
  }
  return { found: true, filePath: candidate, via: 'explicit_path' };
}

/**
 * 批量解析、校验并按预算预加载技能清单（支持 SKILL.md 路径或技能名）。
 */
export function resolveSkills({
  refs = [],
  cwd = null,
  skillRoots = [],
  includeDefaultRoots = true,
  inlineMode = 'summary',
  maxCharsPerSkill = null,
  maxTotalChars = null,
} = {}) {
  const mode = normalizeSkillInlineMode(inlineMode, 'summary');
  const perLimit = Number.isFinite(Number(maxCharsPerSkill)) && Number(maxCharsPerSkill) > 0
    ? Number(maxCharsPerSkill)
    : (mode === 'full' ? FULL_MAX_CHARS_PER_SKILL : DEFAULT_MAX_CHARS_PER_SKILL);
  const totalLimit = Number.isFinite(Number(maxTotalChars)) && Number(maxTotalChars) > 0
    ? Number(maxTotalChars)
    : (mode === 'full' ? FULL_MAX_TOTAL_SKILL_CHARS : DEFAULT_MAX_TOTAL_SKILL_CHARS);

  const roots = buildSkillRoots({ cwd, skillRoots, includeDefaults: includeDefaultRoots });
  const uniqueRefs = normalizeStringList(refs, { maxItems: 12, maxLen: 360 });
  const resolved = [];
  const missing = [];
  const rejected = [];
  const seenFiles = new Set();
  let remainingBudget = mode === 'path_only' ? 0 : totalLimit;

  for (const ref of uniqueRefs) {
    const hit = resolveSingleSkillFile(ref, { cwd, roots });
    if (!hit.found) {
      missing.push({ ref, reason: hit.reason || 'not_found' });
      continue;
    }
    if (!isSafeMarkdownSkillFile(hit.filePath)) {
      rejected.push({ ref, reason: 'unsafe_or_non_markdown_file' });
      continue;
    }
    const dedupKey = process.platform === 'win32' ? hit.filePath.toLowerCase() : hit.filePath;
    if (seenFiles.has(dedupKey)) continue;
    seenFiles.add(dedupKey);

    let stat;
    let rawContent;
    try {
      stat = fs.statSync(hit.filePath);
      if (stat.size > MAX_SKILL_FILE_BYTES) {
        rejected.push({ ref, reason: 'file_too_large' });
        continue;
      }
      rawContent = fs.readFileSync(hit.filePath, 'utf8');
    } catch {
      missing.push({ ref, reason: 'read_failed' });
      continue;
    }

    const fallbackName = path.basename(path.dirname(hit.filePath)) || path.basename(hit.filePath, '.md');
    const parsed = parseSkillMarkdown(rawContent, fallbackName);
    const sha256 = crypto.createHash('sha256').update(rawContent, 'utf8').digest('hex').slice(0, 12);

    let excerpt = '';
    let truncated = false;
    if (mode !== 'path_only' && remainingBudget > 0 && parsed.body) {
      const allow = Math.min(perLimit, remainingBudget);
      if (parsed.body.length > allow) {
        excerpt = parsed.body.slice(0, allow).trimEnd();
        truncated = true;
      } else {
        excerpt = parsed.body;
      }
      remainingBudget = Math.max(0, remainingBudget - excerpt.length);
    } else if (mode === 'path_only' && parsed.body.length > 0) {
      truncated = true;
    }

    resolved.push({
      ref,
      name: parsed.name,
      description: parsed.description,
      path: hit.filePath,
      via: hit.via,
      sha256,
      totalChars: parsed.body.length,
      inlinedChars: excerpt.length,
      truncated,
      excerpt,
    });
  }

  return {
    mode,
    roots,
    resolved,
    missing,
    rejected,
  };
}

/**
 * 扫描本地 skillRoots 中所有可用技能（只读元数据，供 committee_experts 工具与书记点将）。
 */
export function discoverLocalSkills({ cwd = null, skillRoots = [], includeDefaultRoots = true, limit = 80 } = {}) {
  const roots = buildSkillRoots({ cwd, skillRoots, includeDefaults: includeDefaultRoots });
  const items = [];
  const seenNames = new Set();
  const maxItems = Math.max(1, Math.min(Number(limit) || 80, 200));

  for (const root of roots) {
    try {
      if (!fs.existsSync(root) || !fs.statSync(root).isDirectory()) continue;
      const entries = fs.readdirSync(root, { withFileTypes: true })
        .filter((e) => e.isDirectory())
        .sort((a, b) => a.name.localeCompare(b.name));
      for (const ent of entries) {
        if (items.length >= maxItems) break;
        const skillPath = path.join(root, ent.name, 'SKILL.md');
        if (!fs.existsSync(skillPath) || !fs.statSync(skillPath).isFile()) continue;
        if (!isSafeMarkdownSkillFile(skillPath)) continue;
        const stat = fs.statSync(skillPath);
        if (stat.size > MAX_SKILL_FILE_BYTES) continue;
        const key = ent.name.toLowerCase();
        if (seenNames.has(key)) continue;
        seenNames.add(key);
        const raw = fs.readFileSync(skillPath, 'utf8');
        const parsed = parseSkillMarkdown(raw, ent.name);
        items.push({
          skillId: ent.name,
          name: parsed.name,
          description: parsed.description,
          path: skillPath,
          chars: parsed.body.length,
        });
      }
    } catch { /* ignore unreadable root */ }
  }
  return { roots, skills: items };
}

/**
 * 标准化专家评审结构化发现（findings[]）：支持对象数组或字符串数组容错归一化。
 */
export function normalizeFindings(raw) {
  if (!Array.isArray(raw)) return [];
  const out = [];
  for (let i = 0; i < raw.length && out.length < 24; i++) {
    const item = raw[i];
    if (typeof item === 'string') {
      const detail = item.trim().slice(0, 500);
      if (!detail) continue;
      out.push({
        id: `F${out.length + 1}`,
        severity: 'medium',
        category: 'general',
        title: detail.slice(0, 80),
        location: '',
        detail,
        evidence: '',
        suggestion: '',
      });
      continue;
    }
    if (!item || typeof item !== 'object') continue;
    const rawSev = String(item.severity || item.level || item.priority || 'medium').trim().toLowerCase();
    const severity = SEVERITY_ALIASES[rawSev] || 'medium';
    const category = String(item.category || item.domain || item.type || 'general').trim().slice(0, 48) || 'general';
    const detail = String(
      item.detail || item.description || item.desc || item.message || item.issue || item.title || '',
    ).trim().slice(0, 500);
    const title = String(item.title || item.summary || detail.slice(0, 80)).trim().slice(0, 120);
    if (!detail && !title) continue;
    const location = String(item.location || item.file || item.path || item.ref || item.module || '').trim().slice(0, 180);
    const evidence = String(item.evidence || item.proof || item.snippet || '').trim().slice(0, 400);
    const suggestion = String(item.suggestion || item.fix || item.recommendation || '').trim().slice(0, 400);
    const customId = item.id ? String(item.id).trim().slice(0, 24) : '';
    out.push({
      id: customId || `F${out.length + 1}`,
      severity,
      category,
      title: title || detail.slice(0, 80),
      location,
      detail: detail || title,
      evidence,
      suggestion,
    });
  }
  return out;
}

export function summarizeFindings(findings) {
  const counts = { total: 0, critical: 0, high: 0, medium: 0, low: 0, info: 0 };
  if (!Array.isArray(findings)) return counts;
  for (const f of findings) {
    if (!f || typeof f !== 'object') continue;
    const sev = FINDING_SEVERITIES.includes(f.severity) ? f.severity : 'medium';
    counts.total += 1;
    counts[sev] += 1;
  }
  return counts;
}

export function normalizeReportArtifacts(raw) {
  return normalizeStringList(raw, { maxItems: 12, maxLen: 300 });
}

/**
 * 专家清单的公开脱敏投影（不含本机绝对路径，适合 HTTP 回环只读端点）。
 */
export function projectExpertPublic(expert) {
  if (!expert || typeof expert !== 'object') return null;
  return {
    id: expert.id,
    name: expert.name,
    role: expert.role,
    focus: expert.focus || '',
    methodology: expert.methodology || '',
    checklist: Array.isArray(expert.checklist) ? expert.checklist.slice() : [],
    skillsCount: Array.isArray(expert.skills) ? expert.skills.length : 0,
    reportGuidance: expert.reportGuidance || '',
    defaultHost: expert.defaultHost || null,
    defaultModel: expert.defaultModel || null,
    source: expert.source || 'custom',
    overridesBuiltin: Boolean(expert.overridesBuiltin),
  };
}
