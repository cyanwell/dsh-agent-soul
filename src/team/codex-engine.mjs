// src/team/codex-engine.mjs —— AgentSoul 原生零依赖 Codex 专家台 v3.0 核心引擎
//
// 严格纯 Node.js >= 22 内置模块（零 node-pty / ws / zod）：
//   - child_process.spawn 后台驱动 `codex exec` / `codex exec resume`
//   - 三池智能路由（smart/auto/official/ssll/deepseek）与单向容灾 DAG（deepseek -> official -> ssll）
//   - 5 大角色预设、差异化权限 + Windows 工作区围栏 + DeepSeek focusGuard & leanContext + 本地工具链注入
//   - Rollout JSONL 增量尾读 + stdout/stderr 实时流 + `-o lastMsgFile` 终态兜底
//   - 卡顿看门狗（90s）与输出预算熔断（384K）
//   - 红蓝对抗议会（原子回滚）与串联自动接力流水线（单遍安全替换）
//   - 凭据最小隔离、全量脱敏、原子持久化台账（最近 60 条）与 Markdown 战报导出

import fs from 'node:fs';
import path from 'node:path';
import os from 'node:os';
import net from 'node:net';
import crypto from 'node:crypto';
import { spawn, execFile, execFileSync } from 'node:child_process';
import { EventEmitter } from 'node:events';
import { StringDecoder } from 'node:string_decoder';
import {
  getDeepSeekPricingStatus,
  estimateAgentCost,
  summarizePoolSavings,
} from './codex-cost-radar.mjs';
import { getRepoDiffSummary, getFileDiff } from './codex-git-diff.mjs';
import { scanCodexSessions } from './codex-sessions.mjs';

const MAX_BUFFER_BYTES = 512 * 1024;
const EXIT_GRACE_MS = 3500;
const DEFAULT_COOLDOWN_MS = 30 * 60 * 1000;
const DEFAULT_AUTO_THRESHOLD_PCT = 98;
const ENV_CACHE_TTL_MS = 30_000;
const MAX_CLI_PROMPT_CHARS = 8000;
const MAX_HISTORY_ENTRIES = 60;
const MAX_PIPELINE_STAGES = 10;
const MAX_TIMELINE_EVENTS = 40;
const MAX_AGENT_MESSAGES = 40;
const MAX_MESSAGE_TEXT_CHARS = 6000;
const DEFAULT_DEEPSEEK_STALL_WARN_SEC = 90;
const DEFAULT_DEEPSEEK_MAX_OUTPUT_TOKENS = 393216; // 384K

const DEFAULT_LOCAL_PROXY_HOST = '127.0.0.1';
const DEFAULT_LOCAL_PROXY_PORT = 7897;
const DEFAULT_LOCAL_PROXY_URL = `http://${DEFAULT_LOCAL_PROXY_HOST}:${DEFAULT_LOCAL_PROXY_PORT}`;
const DEFAULT_NO_PROXY = '127.0.0.1,localhost,::1';

const ALL_PROVIDERS = Object.freeze(['official', 'ssll', 'deepseek']);
const ALL_ROUTE_MODES = Object.freeze(['smart', 'auto', 'official', 'ssll', 'deepseek']);
const SESSION_UUID_RE = /^[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}$/i;
const TERMINAL_AGENT_STATUSES = Object.freeze(new Set(['done', 'error', 'aborted', 'stopped', 'failover', 'failed', 'cancelled']));

function isAgentActive(agent) {
  if (!agent) return false;
  if (agent.status === 'running') return true;
  return Boolean(agent.child && !TERMINAL_AGENT_STATUSES.has(String(agent.status || '').toLowerCase()));
}

const SSLL_PROVIDER_CONFIG = Object.freeze({
  name: 'ssll',
  baseUrl: 'https://api2.ssll.asia/v1',
  envKey: 'SSLL_API_KEY',
  wireApi: 'responses',
});

const DEEPSEEK_PROVIDER_CONFIG = Object.freeze({
  name: 'ssll_deepseek',
  baseUrl: 'https://api2.ssll.asia/v1',
  envKey: 'SSLL_DEEPSEEK_API_KEY',
  wireApi: 'responses',
  defaultModel: 'deepseek-v4.1-flash',
  contextWindow: 1048576,
  autoCompactTokenLimit: 262144,
  maxModelOutputTokens: DEFAULT_DEEPSEEK_MAX_OUTPUT_TOKENS,
  toolOutputTokenLimit: 16000,
  supportedEfforts: Object.freeze(['none', 'minimal', 'low', 'medium', 'high', 'xhigh', 'max']),
  modelCatalogPath: path.join(os.homedir(), '.codex', 'deepseek-models.json'),
});

const GENERIC_SECRET_PATTERNS = [
  /\bsk-[A-Za-z0-9_-]{16,}\b/g,
  /\bgh[pousr]_[A-Za-z0-9]{20,}\b/g,
  /\bAIza[0-9A-Za-z\-_]{25,}\b/g,
  /(Bearer\s+)[A-Za-z0-9._\-]{20,}/gi,
  /((?:https?|socks5h?):\/\/[^:\s/@]+:)[^@\s/]+(@)/gi,
];

const ANSI_REGEX =
  // eslint-disable-next-line no-control-regex
  /[\u001b\u009b][[()#;?]*(?:[0-9]{1,4}(?:;[0-9]{0,4})*)?[0-9A-ORZcf-nqry=><~]|\u001b\][^\u0007\u001b]*(?:\u0007|\u001b\\)/g;

export function stripAnsi(text) {
  if (!text) return '';
  return String(text).replace(ANSI_REGEX, '').replace(/\r\n/g, '\n').replace(/\r/g, '\n');
}

export function redactSecrets(text, extraSecrets = []) {
  if (!text) return '';
  let out = String(text);
  for (const s of extraSecrets) {
    if (s && s.length >= 8 && out.includes(s)) {
      out = out.split(s).join('[REDACTED]');
    }
  }
  return out
    .replace(GENERIC_SECRET_PATTERNS[0], '[REDACTED]')
    .replace(GENERIC_SECRET_PATTERNS[1], '[REDACTED]')
    .replace(GENERIC_SECRET_PATTERNS[2], '[REDACTED]')
    .replace(GENERIC_SECRET_PATTERNS[3], '$1[REDACTED]')
    .replace(GENERIC_SECRET_PATTERNS[4], '$1[REDACTED]$2');
}

export const ROLE_PRESETS = Object.freeze({
  architect: Object.freeze({
    id: 'architect',
    label: '架构总师',
    provider: 'auto',
    taskTier: 'heavy',
    permissionPreset: 'full',
    reasoningEffort: 'xhigh',
    leanContext: false,
    focusGuard: false,
    description: 'GPT 深度思考，第一性原理架构设计与结构性改造',
    instructions:
      '[Role: Chief Architect] Think from first principles. Verify real code and invariants before proposing or applying structural changes; never apply fragile band-aids.',
  }),
  coder: Object.freeze({
    id: 'coder',
    label: '全栈主力',
    provider: 'auto',
    taskTier: 'heavy',
    permissionPreset: 'full',
    reasoningEffort: 'high',
    leanContext: false,
    focusGuard: false,
    description: 'GPT 端到端全栈实现、构建与实测验真',
    instructions:
      '[Role: Lead Engineer] Implement cleanly end-to-end, run real builds/tests to prove correctness, and report concrete verified outputs instead of assumptions.',
  }),
  worker: Object.freeze({
    id: 'worker',
    label: '高频苦力',
    provider: 'deepseek',
    taskTier: 'light',
    permissionPreset: 'workspace',
    reasoningEffort: 'medium',
    focusGuard: true,
    leanContext: true,
    description: 'DeepSeek 聚焦工作区围栏，高性价比批量编码/单测/重构',
    instructions:
      '[Role: Focused Worker] Execute well-scoped coding/testing/refactoring tasks quickly and accurately strictly inside your workspace fence.',
  }),
  auditor: Object.freeze({
    id: 'auditor',
    label: '红队QA',
    provider: 'auto',
    taskTier: 'heavy',
    permissionPreset: 'readonly',
    reasoningEffort: 'high',
    leanContext: false,
    focusGuard: false,
    description: 'GPT 严格只读红队审计，抓安全漏洞、竞态与边界回归',
    instructions:
      '[Role: Independent Red-Team QA Auditor] READ-ONLY audit. NEVER edit project files. Hunt for security/credential leaks, race conditions, state bugs, edge cases, and regressions. Categorize findings strictly into Blocking / Recommended / Verified with exact file:line citations.',
  }),
  researcher: Object.freeze({
    id: 'researcher',
    label: '极速调研',
    provider: 'deepseek',
    taskTier: 'light',
    permissionPreset: 'readonly',
    reasoningEffort: 'medium',
    focusGuard: true,
    leanContext: true,
    description: 'DeepSeek 只读极速代码摸底与证据采集',
    instructions:
      '[Role: Fast Researcher] READ-ONLY codebase scan and research. Gather primary evidence with exact file paths, line numbers, or URLs; never invent facts.',
  }),
});

export const PIPELINE_PRESETS = Object.freeze({
  build_audit_fix: Object.freeze({
    id: 'build_audit_fix',
    name: '实现 → 红队审计 → 修复终验',
    stages: ['coder', 'auditor', 'coder'],
    description: '全栈实现后自动交红队只读审计并注入 Diff，最后按阻塞项修复终验',
  }),
  research_build_verify: Object.freeze({
    id: 'research_build_verify',
    name: '摸底调研 → 核心实现 → 补测验真',
    stages: ['researcher', 'coder', 'worker'],
    description: '先由 DeepSeek 极速摸底，再由 GPT 核心实现，最后由 DeepSeek 补测回归',
  }),
});

export const PERMISSION_PRESETS = Object.freeze({
  workspace: Object.freeze({
    label: '工作区自治',
    sandbox: 'danger-full-access',
    approvalPolicy: 'never',
    bypassAll: false,
    enforceWorkspaceScope: true,
  }),
  full: Object.freeze({
    label: '全机解放',
    sandbox: 'danger-full-access',
    approvalPolicy: 'never',
    bypassAll: true,
    enforceWorkspaceScope: false,
  }),
  ask: Object.freeze({
    label: '工作区审批',
    sandbox: 'danger-full-access',
    approvalPolicy: 'on-request',
    bypassAll: false,
    enforceWorkspaceScope: true,
  }),
  readonly: Object.freeze({
    label: '只读审计',
    sandbox: 'read-only',
    approvalPolicy: 'never',
    bypassAll: false,
    enforceWorkspaceScope: false,
  }),
});

const STRICT_QUOTA_ERROR_PATTERNS = [
  /you['’]ve\s+(?:hit|reached)\s+your\s+usage\s+limit/i,
  /usage\s+limit\s+(?:reached|exceeded)/i,
  /\brate_limit_exceeded\b/i,
  /\binsufficient_quota\b/i,
  /\bspend_control_reached\b/i,
  /codex.*(?:usage|rate)\s+limit/i,
  /upgrade\s+to\s+pro\s+or\s+try\s+again/i,
];

const DEEPSEEK_RETRYABLE_ERROR_PATTERNS = [
  /\b429\b/i,
  /\b50[234]\b/i,
  /too\s+many\s+requests/i,
  /rate[_\s-]*limit/i,
  /overloaded|service\s+unavailable|upstream\s+(?:timeout|error)/i,
  /insufficient[_\s-]*(?:quota|balance)/i,
];

const HEAVY_TASK_PATTERNS = [
  /架构|重构|refactor|architecture|内核|底层|核心引擎|总师|全栈/i,
  /跨系统|跨仓|多模块|multi-file|migration|迁移/i,
  /webgl|shader|glsl|opengl|wgpu|live2d|光流|渲染管线|视觉美学|p3r|动效/i,
  /数学|证明|反例|科研|算法|物理|xrd|rietveld|量子|消融/i,
  /红队|深度审计|安全审计|竞态|死锁|性能调优|benchmark|并发/i,
];

const LIGHT_TASK_PATTERNS = [
  /单测|单元测试|unit\s*test|补测|测试覆盖/i,
  /文档|readme|注释|comment|翻译|translate|总结|摘要/i,
  /格式化|format|lint|eslint|prettier|类型标注|typecheck/i,
  /批量替换|重命名|rename|小\s*bug|typo|拼写|简单脚本|脚本工具|数据清洗|日志提取|扫描|盘点/i,
];

function isDeepSeekModelName(model) {
  return typeof model === 'string' && /deepseek/i.test(model);
}

function isGptModelName(model) {
  return typeof model === 'string' && /(?:^|\/)(?:gpt-|o[134](?:[-_.]|\b)|codex)/i.test(model);
}

function clampDeepSeekEffort(effort) {
  if (!effort) return 'medium';
  if (DEEPSEEK_PROVIDER_CONFIG.supportedEfforts.includes(effort)) return effort;
  return 'max';
}

export function classifyTaskTier({ prompt = '', title = '', name = '', reasoningEffort, permissionPreset, model } = {}) {
  if (isDeepSeekModelName(model)) {
    return { tier: 'light', reason: `指定模型 ${model}` };
  }
  if (isGptModelName(model)) {
    return { tier: 'heavy', reason: `指定模型 ${model}` };
  }
  if (reasoningEffort && ['xhigh', 'max', 'ultra', 'persistent'].includes(reasoningEffort)) {
    return { tier: 'heavy', reason: `深度思考档位 effort=${reasoningEffort}` };
  }
  if (permissionPreset === 'full') {
    return { tier: 'heavy', reason: '显式要求全机放权(full)' };
  }

  const text = `${title || name || ''}\n${prompt || ''}`.trim();
  if (!text) {
    return { tier: 'heavy', reason: '无任务文本，默认走 GPT 稳妥档' };
  }

  let heavyScore = 0;
  let lightScore = 0;
  for (const rx of HEAVY_TASK_PATTERNS) {
    if (rx.test(text)) heavyScore += 2;
  }
  for (const rx of LIGHT_TASK_PATTERNS) {
    if (rx.test(text)) lightScore += 2;
  }
  if (text.length >= 2400) heavyScore += 2;
  if (reasoningEffort === 'low') lightScore += 1;

  if (lightScore > heavyScore && heavyScore === 0) {
    return { tier: 'light', reason: '启发式判定为常规/聚焦任务(适合 DeepSeek Flash)' };
  }
  if (lightScore >= heavyScore + 2) {
    return { tier: 'light', reason: '启发式判定为高性价比轻量开发任务(适合 DeepSeek Flash)' };
  }
  return {
    tier: 'heavy',
    reason: heavyScore > 0 ? '启发式判定为复杂/长程攻坚任务(适合 GPT)' : '默认归入 GPT 稳妥档',
  };
}

function resolveCodexBinary(override = null) {
  if (override) {
    if (typeof override === 'object' && override.file) {
      const exists = fs.existsSync(override.file);
      return {
        found: exists,
        file: override.file,
        kind: override.kind || (/\.(?:mjs|js|cjs)$/i.test(override.file) ? 'node-js' : 'native'),
      };
    }
    const str = String(override).trim();
    if (str) {
      const exists = fs.existsSync(str);
      const kind = /\.(?:mjs|js|cjs)$/i.test(str)
        ? 'node-js'
        : /\.(?:cmd|bat)$/i.test(str)
        ? 'cmd'
        : 'native';
      return { found: exists, file: str, kind };
    }
  }

  const home = os.homedir();
  const roots = [
    path.join(home, '.workbuddy', 'binaries', 'node', 'versions', '22.22.2-3'),
    path.dirname(process.execPath),
  ];
  if (process.env.APPDATA) {
    roots.push(path.join(process.env.APPDATA, 'npm'));
  }

  for (const root of roots) {
    const nativeExe = path.join(
      root,
      'node_modules',
      '@openai',
      'codex',
      'node_modules',
      '@openai',
      'codex-win32-x64',
      'vendor',
      'x86_64-pc-windows-msvc',
      'bin',
      'codex.exe'
    );
    if (fs.existsSync(nativeExe)) {
      return { found: true, file: nativeExe, kind: 'native' };
    }
  }

  for (const root of roots) {
    const jsEntry = path.join(root, 'node_modules', '@openai', 'codex', 'bin', 'codex.js');
    if (fs.existsSync(jsEntry)) {
      return { found: true, file: jsEntry, kind: 'node-js' };
    }
  }

  const pathVar = process.env.PATH || process.env.Path || '';
  const sep = process.platform === 'win32' ? ';' : ':';
  const names = process.platform === 'win32' ? ['codex.exe', 'codex.cmd', 'codex'] : ['codex'];
  for (const dir of pathVar.split(sep)) {
    const cleanDir = dir.trim().replace(/^"|"$/g, '');
    if (!cleanDir) continue;
    for (const name of names) {
      const candidate = path.join(cleanDir, name);
      if (fs.existsSync(candidate)) {
        const kind = /\.(?:cmd|bat)$/i.test(candidate) ? 'cmd' : 'native';
        return { found: true, file: candidate, kind };
      }
    }
  }

  // 兼容 Microsoft Store 版 OpenAI Codex 桌面端内置的 codex.exe（未加入 PATH）
  if (process.platform === 'win32') {
    try {
      const out = execFileSync(
        'powershell.exe',
        [
          '-NoProfile',
          '-NonInteractive',
          '-Command',
          "(Get-AppxPackage -Name 'OpenAI.Codex' -ErrorAction SilentlyContinue | Select-Object -First 1).InstallLocation",
        ],
        { encoding: 'utf8', windowsHide: true, timeout: 4000 }
      ).trim();
      if (out) {
        const storeExe = path.join(out, 'app', 'resources', 'codex.exe');
        if (fs.existsSync(storeExe)) {
          return { found: true, file: storeExe, kind: 'native' };
        }
      }
    } catch { /* ignore */ }
  }

  return { found: false, file: null, kind: 'missing' };
}

const userEnvCache = new Map();
function readWindowsUserEnv(name, { forceRefresh = false } = {}) {
  if (!/^[A-Za-z_][A-Za-z0-9_]*$/.test(name)) return undefined;
  if (process.platform !== 'win32') return undefined;

  const now = Date.now();
  const cached = userEnvCache.get(name);
  if (!forceRefresh && cached && now < cached.expiresAt) {
    return cached.value;
  }

  let val = undefined;
  try {
    const out = execFileSync(
      'powershell.exe',
      [
        '-NoProfile',
        '-NonInteractive',
        '-Command',
        `[Environment]::GetEnvironmentVariable('${name}', 'User')`,
      ],
      { encoding: 'utf8', windowsHide: true, timeout: 3000 }
    );
    const trimmed = out.trim();
    val = trimmed || undefined;
  } catch {
    val = undefined;
  }
  userEnvCache.set(name, { value: val, expiresAt: now + ENV_CACHE_TTL_MS });
  return val;
}

function readConfigProviderEnvKeys() {
  const keys = new Set(['SSLL_API_KEY', 'SSLL_DEEPSEEK_API_KEY', 'OPENAI_API_KEY', 'DEEPSEEK_API_KEY']);
  try {
    const codexDir = path.join(os.homedir(), '.codex');
    if (fs.existsSync(codexDir)) {
      const files = fs
        .readdirSync(codexDir)
        .filter((f) => f === 'config.toml' || f.endsWith('.config.toml'));
      for (const f of files) {
        try {
          const content = fs.readFileSync(path.join(codexDir, f), 'utf8');
          for (const m of content.matchAll(/env_key\s*=\s*["']([A-Za-z_][A-Za-z0-9_]*)["']/g)) {
            if (m[1]) keys.add(m[1]);
          }
        } catch {}
      }
    }
  } catch {}
  return [...keys];
}

let cachedToolchain = null;
function detectLocalToolchain(binaryInfo = null) {
  if (cachedToolchain) return cachedToolchain;
  const home = os.homedir();
  const pathDirs = [];
  const extraEnv = {};
  const ready = {};

  const pushIfDir = (d, tag) => {
    if (d && fs.existsSync(d)) {
      pathDirs.push(d);
      if (tag) ready[tag] = d;
      return true;
    }
    return false;
  };

  const nodeDir = fs.existsSync(path.join(home, '.workbuddy', 'binaries', 'node', 'versions', '22.22.2-3'))
    ? path.join(home, '.workbuddy', 'binaries', 'node', 'versions', '22.22.2-3')
    : path.dirname(process.execPath);
  pushIfDir(nodeDir, 'node');

  const py312 = path.join(home, 'AppData', 'Local', 'Programs', 'Python', 'Python312');
  if (pushIfDir(py312, 'python')) {
    pushIfDir(path.join(py312, 'Scripts'));
  }

  const gitCandidates = [
    path.join(home, 'AppData', 'Local', 'Programs', 'Git'),
    'C:\\Program Files\\Git',
    path.join(home, '.workbuddy', 'binaries', 'PortableGit'),
  ];
  for (const gRoot of gitCandidates) {
    if (fs.existsSync(path.join(gRoot, 'cmd', 'git.exe'))) {
      pushIfDir(path.join(gRoot, 'cmd'), 'git');
      if (fs.existsSync(path.join(gRoot, 'usr', 'bin', 'bash.exe'))) {
        pushIfDir(path.join(gRoot, 'usr', 'bin'), 'bash');
      }
      break;
    }
  }

  const cargoHomeBin = path.join(home, '.cargo', 'bin');
  if (fs.existsSync(path.join(cargoHomeBin, 'cargo.exe'))) {
    pushIfDir(cargoHomeBin, 'cargo');
  } else {
    const toolchainsDir = path.join(home, '.rustup', 'toolchains');
    if (fs.existsSync(toolchainsDir)) {
      try {
        const entries = fs.readdirSync(toolchainsDir).sort((a, b) => {
          const aStable = a.startsWith('stable-') ? 0 : 1;
          const bStable = b.startsWith('stable-') ? 0 : 1;
          return aStable - bStable || a.localeCompare(b);
        });
        for (const tc of entries) {
          const tcBin = path.join(toolchainsDir, tc, 'bin');
          if (fs.existsSync(path.join(tcBin, 'cargo.exe'))) {
            pushIfDir(tcBin, 'cargo');
            break;
          }
        }
      } catch {}
    }
  }

  if (binaryInfo?.file) {
    const rgDir = path.resolve(path.dirname(binaryInfo.file), '..', 'codex-path');
    if (fs.existsSync(path.join(rgDir, 'rg.exe'))) {
      pushIfDir(rgDir, 'rg');
    }
  }

  const msvcRoot = 'D:\\AI\\tools\\msvc-portable\\msvc';
  try {
    const vcBase = path.join(msvcRoot, 'VC', 'Tools', 'MSVC');
    const sdkBase = path.join(msvcRoot, 'Windows Kits', '10');
    if (fs.existsSync(vcBase) && fs.existsSync(sdkBase)) {
      const vcVers = fs
        .readdirSync(vcBase)
        .filter((d) => fs.existsSync(path.join(vcBase, d, 'bin', 'Hostx64', 'x64', 'cl.exe')))
        .sort((a, b) => b.localeCompare(a, undefined, { numeric: true }));
      const sdkIncBase = path.join(sdkBase, 'Include');
      const sdkVers = fs.existsSync(sdkIncBase)
        ? fs
            .readdirSync(sdkIncBase)
            .filter((d) => fs.existsSync(path.join(sdkBase, 'bin', d, 'x64')))
            .sort((a, b) => b.localeCompare(a, undefined, { numeric: true }))
        : [];
      if (vcVers.length > 0 && sdkVers.length > 0) {
        const vcVer = vcVers[0];
        const sdkVer = sdkVers[0];
        const vcDir = path.join(vcBase, vcVer);
        pushIfDir(path.join(vcDir, 'bin', 'Hostx64', 'x64'), 'msvc');
        pushIfDir(path.join(sdkBase, 'bin', sdkVer, 'x64'));
        pushIfDir(path.join(sdkBase, 'bin', sdkVer, 'x64', 'ucrt'));
        extraEnv.VSCMD_ARG_HOST_ARCH = 'x64';
        extraEnv.VSCMD_ARG_TGT_ARCH = 'x64';
        extraEnv.VCToolsVersion = vcVer;
        extraEnv.WindowsSDKVersion = `${sdkVer}\\`;
        extraEnv.VCToolsInstallDir = `${vcDir}\\`;
        extraEnv.WindowsSdkBinPath = `${path.join(sdkBase, 'bin')}\\`;
        extraEnv.INCLUDE = [
          path.join(vcDir, 'include'),
          path.join(sdkBase, 'Include', sdkVer, 'ucrt'),
          path.join(sdkBase, 'Include', sdkVer, 'shared'),
          path.join(sdkBase, 'Include', sdkVer, 'um'),
          path.join(sdkBase, 'Include', sdkVer, 'winrt'),
          path.join(sdkBase, 'Include', sdkVer, 'cppwinrt'),
        ].join(';');
        extraEnv.LIB = [
          path.join(vcDir, 'lib', 'x64'),
          path.join(sdkBase, 'Lib', sdkVer, 'ucrt', 'x64'),
          path.join(sdkBase, 'Lib', sdkVer, 'um', 'x64'),
        ].join(';');
      }
    }
  } catch {}

  pushIfDir('C:\\Program Files\\GitHub CLI', 'gh');
  pushIfDir(path.join(home, '.local', 'bin'), 'uv');

  cachedToolchain = { pathDirs, extraEnv, ready };
  return cachedToolchain;
}

function mergeWindowsPath(priorityDirs, existingPath) {
  const existing = (existingPath || '').split(';').map((s) => s.trim()).filter(Boolean);
  const windowsApps = [];
  const normal = [];
  const seen = new Set();

  for (const d of priorityDirs) {
    const key = d.toLowerCase().replace(/[\\\/]+$/, '');
    if (!seen.has(key)) {
      seen.add(key);
      normal.push(d);
    }
  }
  for (const d of existing) {
    const key = d.toLowerCase().replace(/\//g, '\\').replace(/\\+$/, '');
    if (seen.has(key)) continue;
    seen.add(key);
    if (key.includes('microsoft\\windowsapps')) {
      windowsApps.push(d);
    } else {
      normal.push(d);
    }
  }
  return [...normal, ...windowsApps].join(';');
}

function setEnvCaseInsensitive(env, key, value, { onlyIfMissing = false } = {}) {
  const lower = key.toLowerCase();
  const existingKeys = Object.keys(env).filter((k) => k.toLowerCase() === lower);
  if (onlyIfMissing && existingKeys.some((k) => env[k])) return;
  for (const k of existingKeys) {
    delete env[k];
  }
  env[key] = value;
}

function deleteEnvCaseInsensitive(env, key) {
  const lower = key.toLowerCase();
  for (const k of Object.keys(env)) {
    if (k.toLowerCase() === lower) delete env[k];
  }
}

function buildDevEnvInstructions(toolchainReady = {}) {
  const available = Object.keys(toolchainReady);
  return [
    '[Local Windows Dev Environment & Zero-Detour Fast Path]',
    `Pre-injected in PATH (ready to call directly): ${available.join(', ') || 'node, python'}.`,
    '- Shell rules: Windows PowerShell 5.1 does NOT support `&&` (use `;` and check `$LASTEXITCODE`) and blocks unsigned `.ps1` scripts. Prefer `npm.cmd`/`npx.cmd`, `python`, `rg`, `git`, `cargo`, or `bash -lc "..."`.',
    toolchainReady.msvc
      ? '- Rust/C++ builds: `cargo`, `rustc`, and Portable MSVC (`cl.exe`/`link.exe`/`INCLUDE`/`LIB`) are already configured.'
      : '- Use native tools directly from PATH; avoid unnecessary environment-probing loops.',
  ].join('\n');
}

function buildDeepSeekFocusGuardInstructions({ allowedRoots, allowedFiles = [] }) {
  const lines = [
    '[DeepSeek Workspace Fence & Attention Guard]',
    `1) STRICT WRITE BOUNDARY: You may read reference files elsewhere, but MUST ONLY create, edit, or delete files inside: ${allowedRoots.join('; ')}.`,
  ];
  if (allowedFiles.length > 0) {
    lines.push(`   Explicit file allowlist (stay strictly within these targets): ${allowedFiles.join(', ')}.`);
  }
  lines.push(
    '2) STAY FOCUSED (NO SCOPE CREEP): Do NOT refactor unrelated modules, rename untouched symbols, or expand scope beyond the explicit task.',
    '3) CHECKLIST ANCHOR: Before editing, list <=5 concrete atomic steps and verify each step against the goal.',
    '4) FAST FAIL-STOP: If the exact same command/error fails twice, STOP immediately and report the concrete error, file paths, and blocker cleanly.'
  );
  return lines.join('\n');
}

function probeTcpAsync(host, port, timeoutMs = 250) {
  return new Promise((resolve) => {
    const socket = net.createConnection({ host, port });
    let settled = false;
    const done = (ok) => {
      if (settled) return;
      settled = true;
      try { socket.destroy(); } catch {}
      resolve(ok);
    };
    socket.setTimeout(timeoutMs);
    socket.once('connect', () => done(true));
    socket.once('timeout', () => done(false));
    socket.once('error', () => done(false));
  });
}

function killChildProcessTree(child) {
  if (!child) return;
  const pid = child.pid;
  try {
    child.kill('SIGTERM');
  } catch {}
  if (process.platform === 'win32' && pid && Number.isInteger(pid) && pid > 0) {
    try {
      execFile(
        'taskkill.exe',
        ['/PID', String(pid), '/T', '/F'],
        { windowsHide: true, timeout: 5000 },
        () => {}
      );
    } catch {}
  } else if (pid && Number.isInteger(pid) && pid > 0) {
    try {
      process.kill(pid, 'SIGKILL');
    } catch {}
  }
}

function readFirstLineSync(filePath, maxBytes = 262144) {
  const fd = fs.openSync(filePath, 'r');
  try {
    const chunkSize = 16384;
    const parts = [];
    let total = 0;
    let offset = 0;
    while (total < maxBytes) {
      const buf = Buffer.allocUnsafe(chunkSize);
      const n = fs.readSync(fd, buf, 0, chunkSize, offset);
      if (n <= 0) break;
      const slice = buf.subarray(0, n);
      const nl = slice.indexOf(0x0a);
      if (nl !== -1) {
        parts.push(slice.subarray(0, nl));
        return Buffer.concat(parts).toString('utf8');
      }
      parts.push(slice);
      total += n;
      offset += n;
    }
    return parts.length > 0 ? Buffer.concat(parts).toString('utf8') : '';
  } finally {
    fs.closeSync(fd);
  }
}

function extractSessionIdFromFilename(filePath) {
  const base = path.basename(filePath, '.jsonl');
  const m = base.match(/([0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12})$/i);
  return m ? m[1] : null;
}

function normalizePathKey(p) {
  return path.resolve(p || process.cwd()).toLowerCase();
}

function isMeaningfulRateLimits(rl) {
  if (!rl || typeof rl !== 'object') return false;
  return (
    typeof rl.primary?.used_percent === 'number' ||
    typeof rl.secondary?.used_percent === 'number' ||
    Boolean(rl.rate_limit_reached_type) ||
    Boolean(rl.spend_control_reached)
  );
}

function parseRateLimitsFromRolloutTail(filePath) {
  try {
    const stat = fs.statSync(filePath);
    const readSize = Math.min(stat.size, 131072);
    if (readSize <= 0) return null;
    const buf = Buffer.allocUnsafe(readSize);
    const fd = fs.openSync(filePath, 'r');
    let read = 0;
    try {
      read = fs.readSync(fd, buf, 0, readSize, Math.max(0, stat.size - readSize));
    } finally {
      fs.closeSync(fd);
    }
    const lines = buf.toString('utf8', 0, read).split('\n');
    for (let i = lines.length - 1; i >= 0; i--) {
      const l = lines[i].trim();
      if (!l || !l.includes('rate_limits')) continue;
      try {
        const ev = JSON.parse(l);
        if (ev.type === 'event_msg' && ev.payload?.type === 'token_count' && isMeaningfulRateLimits(ev.payload.rate_limits)) {
          const ts = ev.timestamp ? Date.parse(ev.timestamp) : stat.mtimeMs;
          return {
            rateLimits: ev.payload.rate_limits,
            updatedAt: Number.isFinite(ts) ? ts : stat.mtimeMs,
          };
        }
      } catch {}
    }
  } catch {}
  return null;
}

function resolvePermissionConfig(options = {}, resolvedProvider = 'official') {
  const defaultPreset = resolvedProvider === 'deepseek' ? 'workspace' : 'full';
  const presetName =
    options.permissionPreset && PERMISSION_PRESETS[options.permissionPreset]
      ? options.permissionPreset
      : options.sandbox || options.approvalPolicy
      ? 'custom'
      : defaultPreset;

  const base = PERMISSION_PRESETS[presetName] || {
    label: '自定义权限',
    sandbox: 'danger-full-access',
    approvalPolicy: 'never',
    bypassAll: false,
    enforceWorkspaceScope: resolvedProvider === 'deepseek',
  };

  const sandbox = options.sandbox || base.sandbox;
  const approvalPolicy = options.approvalPolicy || base.approvalPolicy;
  const bypassAll =
    typeof options.bypassAll === 'boolean'
      ? options.bypassAll
      : presetName === 'full' && !options.sandbox && !options.approvalPolicy;

  const rawDirs = Array.isArray(options.addDirs) ? options.addDirs : [];
  const addDirs = [];
  const seen = new Set();
  for (const d of rawDirs) {
    if (typeof d !== 'string' || !d.trim()) continue;
    const abs = path.resolve(d.trim());
    if (!fs.existsSync(abs)) {
      throw new Error(`附加可写目录不存在: ${abs}`);
    }
    const key = abs.toLowerCase();
    if (!seen.has(key)) {
      seen.add(key);
      addDirs.push(abs);
    }
  }

  const allowedFiles = Array.isArray(options.allowedFiles)
    ? options.allowedFiles.map((f) => String(f || '').trim()).filter(Boolean)
    : [];

  return {
    preset: presetName,
    label: resolvedProvider === 'deepseek' && presetName === 'workspace' ? '工作区围栏' : base.label,
    sandbox,
    approvalPolicy,
    bypassAll,
    enforceWorkspaceScope:
      Boolean(base.enforceWorkspaceScope) ||
      (resolvedProvider === 'deepseek' && presetName !== 'full' && presetName !== 'readonly'),
    addDirs,
    allowedFiles,
  };
}

export class CodexEngine extends EventEmitter {
  constructor({
    dataDir = null,
    config = null,
    codexBinOverride = null,
    sessionsDir = null,
    envOverride = null,
    pollIntervalMs = 500,
    enableProxyProbe = true,
  } = {}) {
    super();
    this.config = config || null;
    this.envOverride = envOverride && typeof envOverride === 'object' ? { ...envOverride } : null;
    this.sessionsDir = sessionsDir ? path.resolve(sessionsDir) : path.join(os.homedir(), '.codex', 'sessions');
    this.baseDir = dataDir ? path.join(path.resolve(dataDir), 'codex-deck') : null;
    if (this.baseDir) {
      fs.mkdirSync(this.baseDir, { recursive: true });
    }
    this.poolConfigPath = this.baseDir ? path.join(this.baseDir, 'pool-config.json') : null;
    this.historyPath = this.baseDir ? path.join(this.baseDir, 'agents-history.json') : null;

    this._saveHistoryTimer = null;
    this._cleanStaleTempFiles();

    this.agents = new Map();
    this.pipelines = new Map();
    this.rolloutOwners = new Map();
    this.secrets = new Set();
    this._disposed = false;

    this.binary = resolveCodexBinary(codexBinOverride);
    this.toolchain = detectLocalToolchain(this.binary);
    this.localProxyReachable = false;
    this._lastProxyProbeAt = 0;
    this._enableProxyProbe = Boolean(enableProxyProbe) && !this.envOverride;
    if (this._enableProxyProbe) {
      this._probeLocalProxy();
    }

    this._preloadSecrets();

    this.pool = {
      routingMode: 'smart', // smart | auto | official | ssll | deepseek
      autoThresholdPct: DEFAULT_AUTO_THRESHOLD_PCT,
      officialExhaustedUntil: null,
      officialExhaustedReason: null,
      cooldownClearedAt: 0,
      failoverCount: 0,
      lastFailoverAt: null,
      officialQuota: {
        primaryUsedPct: null,
        primaryWindowMin: 300,
        primaryResetsAt: null,
        secondaryUsedPct: null,
        secondaryWindowMin: 10080,
        secondaryResetsAt: null,
        planType: null,
        rateLimitReachedType: null,
        spendControlReached: false,
        updatedAt: null,
      },
    };

    this._loadPoolConfig();
    this._loadHistoryFromDisk();
    if (!this.envOverride) {
      this._bootstrapOfficialQuotaFromDisk();
    }
    this._lastPricingTier = getDeepSeekPricingStatus().tier;
    this._lastPoolEmitAt = 0;

    const interval = Math.max(100, Number(pollIntervalMs) || 500);
    this.pollTimer = setInterval(() => this._tick(), interval);
    this.pollTimer.unref?.();
  }

  isAvailable() {
    return Boolean(this.binary && this.binary.found);
  }

  _readEnvKey(name, { forceRefresh = false } = {}) {
    if (this.envOverride) {
      const v = this.envOverride[name];
      return typeof v === 'string' && v.trim() ? v.trim() : undefined;
    }
    if (process.env[name] && String(process.env[name]).trim()) {
      return String(process.env[name]).trim();
    }
    return readWindowsUserEnv(name, { forceRefresh });
  }

  _resolveSsllApiKey({ forceRefresh = false } = {}) {
    const fromEnv = this._readEnvKey(SSLL_PROVIDER_CONFIG.envKey, { forceRefresh });
    if (fromEnv) return fromEnv;
    const fromCfg = this.config?.llm?.providers?.ssll?.apiKey;
    if (typeof fromCfg === 'string' && fromCfg.trim().length >= 8) {
      return fromCfg.trim();
    }
    return undefined;
  }

  _resolveDeepSeekApiKey({ forceRefresh = false } = {}) {
    const fromEnv = this._readEnvKey(DEEPSEEK_PROVIDER_CONFIG.envKey, { forceRefresh });
    if (fromEnv) return fromEnv;
    const providers = this.config?.llm?.providers || {};
    const candidates = [
      providers.ssll_deepseek?.apiKey,
      providers.deepseek?.apiKey,
      providers.ssll?.apiKey,
    ];
    for (const c of candidates) {
      if (typeof c === 'string' && c.trim().length >= 8) {
        return c.trim();
      }
    }
    return undefined;
  }

  _preloadSecrets() {
    try {
      const ssll = this._resolveSsllApiKey();
      if (ssll && ssll.length >= 8) this.secrets.add(ssll);
      const ds = this._resolveDeepSeekApiKey();
      if (ds && ds.length >= 8) this.secrets.add(ds);
      const providers = this.config?.llm?.providers || {};
      for (const p of Object.values(providers)) {
        if (p && typeof p.apiKey === 'string' && p.apiKey.trim().length >= 8) {
          this.secrets.add(p.apiKey.trim());
        }
      }
      if (!this.envOverride) {
        for (const k of readConfigProviderEnvKeys()) {
          const val = this._readEnvKey(k);
          if (val && val.length >= 8) this.secrets.add(val);
        }
      } else {
        for (const [k, v] of Object.entries(this.envOverride)) {
          if (/KEY|TOKEN|SECRET/i.test(k) && typeof v === 'string' && v.trim().length >= 8) {
            this.secrets.add(v.trim());
          }
        }
      }
    } catch {}
  }

  _redact(text) {
    return redactSecrets(text, this.secrets);
  }

  _buildChildEnv({ enableNetwork = true, proxyUrl = null, provider = 'official' } = {}) {
    const env = { ...process.env };
    if (this.envOverride) {
      for (const [k, v] of Object.entries(this.envOverride)) {
        if (v === undefined || v === null) deleteEnvCaseInsensitive(env, k);
        else env[k] = String(v);
      }
    }

    const ssllVal = this._resolveSsllApiKey();
    const dsVal = this._resolveDeepSeekApiKey();
    if (ssllVal && ssllVal.length >= 8) this.secrets.add(ssllVal);
    if (dsVal && dsVal.length >= 8) this.secrets.add(dsVal);

    // 凭据最小隔离：先清空所有池/Provider 密钥，仅注入目标 provider 单一密钥
    const keysToScrub = new Set([
      SSLL_PROVIDER_CONFIG.envKey,
      DEEPSEEK_PROVIDER_CONFIG.envKey,
      'OPENAI_API_KEY',
      'DEEPSEEK_API_KEY',
      ...(this.envOverride ? [] : readConfigProviderEnvKeys()),
    ]);
    for (const k of keysToScrub) {
      const cur = env[k];
      if (cur && String(cur).length >= 8) this.secrets.add(String(cur));
      deleteEnvCaseInsensitive(env, k);
    }

    if (provider === 'ssll' && ssllVal) {
      env[SSLL_PROVIDER_CONFIG.envKey] = ssllVal;
    } else if (provider === 'deepseek' && dsVal) {
      env[DEEPSEEK_PROVIDER_CONFIG.envKey] = dsVal;
    }

    if (process.platform === 'win32') {
      const pathKeys = Object.keys(env).filter((k) => k.toLowerCase() === 'path');
      const curPath = pathKeys.map((k) => env[k]).filter(Boolean).join(';');
      const mergedPath = mergeWindowsPath(this.toolchain.pathDirs, curPath);
      setEnvCaseInsensitive(env, 'PATH', mergedPath);
      for (const [k, v] of Object.entries(this.toolchain.extraEnv)) {
        setEnvCaseInsensitive(env, k, v, { onlyIfMissing: true });
      }
    }

    if (enableNetwork && proxyUrl) {
      if (!env.HTTP_PROXY) env.HTTP_PROXY = proxyUrl;
      if (!env.HTTPS_PROXY) env.HTTPS_PROXY = proxyUrl;
      if (!env.ALL_PROXY) env.ALL_PROXY = proxyUrl;
      if (!env.http_proxy) env.http_proxy = proxyUrl;
      if (!env.https_proxy) env.https_proxy = proxyUrl;
      const curNo = env.NO_PROXY || env.no_proxy || '';
      const mergedNo = curNo
        ? [...new Set([...curNo.split(',').map((s) => s.trim()).filter(Boolean), ...DEFAULT_NO_PROXY.split(',')])].join(',')
        : DEFAULT_NO_PROXY;
      env.NO_PROXY = mergedNo;
      env.no_proxy = mergedNo;
    }

    env.NO_COLOR = '1';
    delete env.FORCE_COLOR;
    return { env, toolchainReady: this.toolchain.ready };
  }

  _probeLocalProxy() {
    const now = Date.now();
    if (now - this._lastProxyProbeAt < 15000) return;
    this._lastProxyProbeAt = now;
    probeTcpAsync(DEFAULT_LOCAL_PROXY_HOST, DEFAULT_LOCAL_PROXY_PORT, 250)
      .then((ok) => {
        this.localProxyReachable = ok;
      })
      .catch(() => {
        this.localProxyReachable = false;
      });
  }

  _getTodaySessionDirs() {
    const dirs = [];
    const now = new Date();
    for (const deltaDays of [0, -1]) {
      const d = new Date(now.getTime() + deltaDays * 86400 * 1000);
      const yyyy = String(d.getFullYear());
      const mm = String(d.getMonth() + 1).padStart(2, '0');
      const dd = String(d.getDate()).padStart(2, '0');
      const full = path.join(this.sessionsDir, yyyy, mm, dd);
      if (fs.existsSync(full)) dirs.push(full);
    }
    return dirs;
  }

  _listRecentRolloutFiles() {
    const files = [];
    for (const dir of this._getTodaySessionDirs()) {
      try {
        for (const name of fs.readdirSync(dir)) {
          if (name.startsWith('rollout-') && name.endsWith('.jsonl')) {
            files.push(path.join(dir, name));
          }
        }
      } catch {}
    }
    return files;
  }

  _tick() {
    if (this._disposed) return;
    this._checkCooldownExpiry({ emit: true });
    this._pollRollouts();
    this._checkStallWatchdogs();
    if (this._enableProxyProbe) this._probeLocalProxy();
    const curTier = getDeepSeekPricingStatus().tier;
    if (curTier !== this._lastPricingTier) {
      this._lastPricingTier = curTier;
      this.emit('pool', this.getPoolStatus());
    }
  }

  _checkStallWatchdogs() {
    const now = Date.now();
    for (const agent of this.agents.values()) {
      if (!agent.child || agent.status !== 'running') {
        if (agent.stallWarning) {
          agent.stallWarning = false;
          agent.stallSeconds = 0;
          agent._lastStallEmitSec = -1;
          this.emit('state', this.getSummary(agent));
        }
        continue;
      }
      const warnSec = Number(agent.stallWarnSec) || 0;
      if (warnSec <= 0) continue;
      const idleSec = Math.floor((now - (agent.lastActivityAt || agent.startedAt)) / 1000);
      if (idleSec >= warnSec) {
        const shouldRefresh =
          !agent.stallWarning || (idleSec % 15 === 0 && agent._lastStallEmitSec !== idleSec);
        if (shouldRefresh) {
          agent.stallWarning = true;
          agent.stallSeconds = idleSec;
          agent._lastStallEmitSec = idleSec;
          this._pushTimeline(agent, 'stall', '卡顿看门狗告警', `已静默 ${idleSec}s`);
          this.emit('state', this.getSummary(agent));
        }
      } else if (agent.stallWarning) {
        agent.stallWarning = false;
        agent.stallSeconds = 0;
        agent._lastStallEmitSec = -1;
        this.emit('state', this.getSummary(agent));
      }
    }
  }

  _pushTimeline(agent, kind, title, detail = '') {
    if (!agent.timeline) agent.timeline = [];
    const cleanDetail = detail ? this._redact(String(detail)).replace(/\s+/g, ' ').slice(0, 160) : '';
    const last = agent.timeline[agent.timeline.length - 1];
    if (kind === 'thinking' && last && last.kind === 'thinking') {
      last.at = new Date().toISOString();
      return;
    }
    agent.timeline.push({
      at: new Date().toISOString(),
      kind,
      title: String(title || kind).slice(0, 48),
      detail: cleanDetail,
    });
    if (agent.timeline.length > MAX_TIMELINE_EVENTS) {
      agent.timeline = agent.timeline.slice(-MAX_TIMELINE_EVENTS);
    }
  }

  _pushMessage(agent, { role = 'user', text = '', turnIndex = 1, provider = null, model = null, at = null } = {}) {
    if (!agent) return null;
    if (!Array.isArray(agent.messages)) agent.messages = [];
    const normRole = role === 'assistant' || role === 'system' ? role : 'user';
    const cleanText = this._redact(String(text || '').trim()).slice(0, MAX_MESSAGE_TEXT_CHARS);
    if (!cleanText) return null;
    const normTurn = Number.isInteger(Number(turnIndex)) && Number(turnIndex) > 0 ? Number(turnIndex) : 1;

    if (normRole === 'assistant') {
      const existing = agent.messages.find((m) => m && m.role === 'assistant' && m.turnIndex === normTurn);
      if (existing) {
        if (cleanText.length > existing.text.length) {
          existing.text = cleanText;
          existing.at = at || existing.at || new Date().toISOString();
          existing.provider = provider || agent.provider;
          existing.model = model || agent.model;
        }
        return existing;
      }
    }

    if (!Number.isInteger(agent._nextMsgSeq) || agent._nextMsgSeq < 1) {
      agent._nextMsgSeq = agent.messages.length + 1;
    }
    const entry = {
      id: `msg-${normTurn}-${normRole}-${agent._nextMsgSeq++}`,
      role: normRole,
      text: cleanText,
      at: at || new Date().toISOString(),
      turnIndex: normTurn,
      provider: provider || agent.provider,
      model: model || agent.model,
    };
    agent.messages.push(entry);
    if (agent.messages.length > MAX_AGENT_MESSAGES) {
      agent.messages = agent.messages.slice(-MAX_AGENT_MESSAGES);
    }
    return entry;
  }

  _hasAssistantMessageForTurn(agent, turnIndex) {
    if (!agent || !Array.isArray(agent.messages)) return false;
    return agent.messages.some((m) => m && m.role === 'assistant' && m.turnIndex === turnIndex);
  }

  _buildSummaryMessages(agent) {
    if (Array.isArray(agent.messages) && agent.messages.length > 0) {
      return agent.messages.slice(-MAX_AGENT_MESSAGES).map((m) => ({
        id: m.id,
        role: m.role,
        text: this._redact(String(m.text || '')).slice(0, MAX_MESSAGE_TEXT_CHARS),
        at: m.at || null,
        turnIndex: Number(m.turnIndex) || 1,
        provider: m.provider || agent.provider,
        model: m.model || agent.model,
      }));
    }
    const fallback = [];
    const promptText = this._redact(String(agent.originalPrompt || agent.prompt || '').trim()).slice(0, MAX_MESSAGE_TEXT_CHARS);
    if (promptText) {
      fallback.push({
        id: 'legacy-1-user',
        role: 'user',
        text: promptText,
        at: new Date(agent.startedAt || Date.now()).toISOString(),
        turnIndex: 1,
        provider: agent.provider,
        model: agent.model,
      });
    }
    const replyText = this._redact(String(agent.lastMessage || '').trim()).slice(0, MAX_MESSAGE_TEXT_CHARS);
    if (replyText) {
      fallback.push({
        id: 'legacy-1-assistant',
        role: 'assistant',
        text: replyText,
        at: new Date(agent.finishedAt || agent.lastActivityAt || agent.startedAt || Date.now()).toISOString(),
        turnIndex: 1,
        provider: agent.provider,
        model: agent.model,
      });
    }
    return fallback;
  }

  _loadPoolConfig() {
    if (!this.poolConfigPath || !fs.existsSync(this.poolConfigPath)) return;
    try {
      const saved = JSON.parse(fs.readFileSync(this.poolConfigPath, 'utf8'));
      const mode = saved.routingMode || saved.routeMode;
      if (ALL_ROUTE_MODES.includes(mode)) {
        this.pool.routingMode = mode;
      }
      if (
        typeof saved.autoThresholdPct === 'number' &&
        saved.autoThresholdPct >= 50 &&
        saved.autoThresholdPct <= 100
      ) {
        this.pool.autoThresholdPct = saved.autoThresholdPct;
      }
      if (typeof saved.officialExhaustedUntil === 'number' && saved.officialExhaustedUntil > Date.now()) {
        this.pool.officialExhaustedUntil = saved.officialExhaustedUntil;
        this.pool.officialExhaustedReason = saved.officialExhaustedReason || null;
      }
      if (typeof saved.cooldownClearedAt === 'number') {
        this.pool.cooldownClearedAt = saved.cooldownClearedAt;
      }
    } catch {}
  }

  _savePoolConfig() {
    if (!this.poolConfigPath) return;
    try {
      const payload = JSON.stringify(
        {
          routingMode: this.pool.routingMode,
          autoThresholdPct: this.pool.autoThresholdPct,
          officialExhaustedUntil: this.pool.officialExhaustedUntil,
          officialExhaustedReason: this.pool.officialExhaustedReason,
          cooldownClearedAt: this.pool.cooldownClearedAt,
        },
        null,
        2
      );
      const tmp = `${this.poolConfigPath}.${process.pid}.${Date.now()}.tmp`;
      fs.writeFileSync(tmp, payload, 'utf8');
      try {
        fs.renameSync(tmp, this.poolConfigPath);
      } catch {
        fs.copyFileSync(tmp, this.poolConfigPath);
        try { fs.unlinkSync(tmp); } catch {}
      }
    } catch {}
  }

  _loadHistoryFromDisk() {
    if (!this.historyPath || !fs.existsSync(this.historyPath)) return;
    try {
      const saved = JSON.parse(fs.readFileSync(this.historyPath, 'utf8'));
      if (!Array.isArray(saved)) return;
      for (const item of saved.slice(-MAX_HISTORY_ENTRIES)) {
        if (!item || typeof item.id !== 'string' || this.agents.has(item.id)) continue;
        const wasAlive = item.status === 'running';
        const restored = {
          id: item.id,
          name: item.name || item.title || item.id,
          provider: ALL_PROVIDERS.includes(item.provider) ? item.provider : 'official',
          rolePreset: item.rolePreset || null,
          taskTier: item.taskTier || 'heavy',
          routedReason: item.routedReason || null,
          leanContext: Boolean(item.leanContext),
          autoFailover: true,
          autoFailoverDepth: 0,
          failoverTriggered: item.status === 'failover',
          failoverFromId: item.failoverFromId || null,
          failoverToId: item.failoverToId || null,
          failoverReason: item.failoverReason || null,
          cwd: item.cwd || process.cwd(),
          cwdKey: normalizePathKey(item.cwd || process.cwd()),
          addDirs: Array.isArray(item.addDirs) ? item.addDirs : [],
          allowedFiles: Array.isArray(item.allowedFiles) ? item.allowedFiles : [],
          focusGuard: Boolean(item.focusGuard),
          permissionPreset: item.permissionPreset || 'full',
          permissionLabel: item.permissionLabel || '全机解放',
          bypassAll: Boolean(item.bypassAll),
          sandbox: item.sandbox || 'danger-full-access',
          approvalPolicy: item.approvalPolicy || 'never',
          prompt: item.prompt || '',
          originalPrompt: item.prompt || '',
          model: item.model || 'config-default',
          reasoningEffort: item.reasoningEffort || 'high',
          reasoningSummary: item.reasoningSummary || 'detailed',
          verbosity: item.verbosity || undefined,
          serviceTier: item.serviceTier || 'priority',
          enableNetwork: item.enableNetwork !== false,
          proxyUrl: null,
          pid: 0,
          child: null,
          pendingSteers: [],
          stoppedByUser: item.status === 'stopped',
          budgetExceeded: Boolean(item.budgetExceeded),
          stallWarnSec: Number(item.stallWarnSec) || 0,
          stallWarning: false,
          stallSeconds: 0,
          _lastStallEmitSec: -1,
          maxOutputTokens: Number(item.maxOutputTokens) || 0,
          status: wasAlive ? 'stopped' : item.status || 'done',
          phase: wasAlive ? 'stopped' : item.phase || 'done',
          startedAt: Number(item.startedAt) || Date.now(),
          finishedAt: Number(item.finishedAt) || Number(item.startedAt) || Date.now(),
          lastActivityAt: Number(item.lastActivityAt) || Date.now(),
          exitCode: item.exitCode ?? 0,
          sessionId: item.sessionId || null,
          rolloutPath: null,
          rolloutOffset: 0,
          rolloutDecoder: new StringDecoder('utf8'),
          rolloutPartial: '',
          rolloutFrozen: true,
          knownRolloutBefore: new Set(),
          lastMsgFile: null,
          lastMessage: item.lastMessage || '',
          _turnLastMessage: '',
          turnCount: Number(item.turnCount) || 0,
          _currentTurnIndex: (() => {
            const maxMsgTurn = Array.isArray(item.messages)
              ? item.messages.reduce((mx, m) => Math.max(mx, Number(m?.turnIndex) || 0), 0)
              : 0;
            return Math.max(Number(item.turnCount) || 0, maxMsgTurn, 1);
          })(),
          messages: Array.isArray(item.messages)
            ? item.messages
                .slice(-MAX_AGENT_MESSAGES)
                .filter((m) => m && typeof m.text === 'string' && m.text.trim())
                .map((m, idx) => ({
                  id: String(m.id || `restored-${idx + 1}`),
                  role: m.role === 'assistant' || m.role === 'system' ? m.role : 'user',
                  text: this._redact(m.text).slice(0, MAX_MESSAGE_TEXT_CHARS),
                  at: m.at || new Date(Number(item.startedAt) || Date.now()).toISOString(),
                  turnIndex: Number(m.turnIndex) || 1,
                  provider: m.provider || (ALL_PROVIDERS.includes(item.provider) ? item.provider : 'official'),
                  model: m.model || item.model || 'config-default',
                }))
            : [],
          _nextMsgSeq: Array.isArray(item.messages) ? item.messages.length + 1 : 1,
          turnStartedAtMs: null,
          firstTokenAtMs: null,
          lastTokenAtMs: null,
          turnBaseOutputTokens: 0,
          tokens: item.tokens || { input: 0, cachedInput: 0, output: 0, reasoningOutput: 0, total: 0 },
          tokPerSec: item.tokPerSec ?? null,
          chunks: [],
          bufferBytes: 0,
          nextSeq: 1,
          waiters: new Set(),
          timeline: Array.isArray(item.timeline) ? item.timeline.slice(-MAX_TIMELINE_EVENTS) : [],
          diffSummary: item.diffSummary || null,
          pipelineId: item.pipelineId || null,
          pipelineStageIndex: Number.isInteger(item.pipelineStageIndex) ? item.pipelineStageIndex : null,
          councilId: item.councilId || null,
          _cleanTail: item.outputTail || '',
        };
        this.agents.set(restored.id, restored);
      }
    } catch {}
  }

  _scheduleSaveHistory() {
    if (!this.historyPath || this._disposed) return;
    if (this._saveHistoryTimer) return;
    this._saveHistoryTimer = setTimeout(() => {
      this._saveHistoryTimer = null;
      this._saveHistoryNow();
    }, 600);
    this._saveHistoryTimer.unref?.();
  }

  _saveHistoryNow() {
    if (!this.historyPath) return;
    try {
      const list = [...this.agents.values()]
        .sort((a, b) => a.startedAt - b.startedAt)
        .slice(-MAX_HISTORY_ENTRIES)
        .map((a) => {
          const s = this.getSummary(a);
          return {
            id: s.id,
            name: this._redact(s.name),
            provider: s.provider,
            rolePreset: s.rolePreset,
            taskTier: a.taskTier,
            routedReason: this._redact(s.routedReason || ''),
            leanContext: Boolean(a.leanContext),
            failoverFromId: s.failoverFromId,
            failoverToId: s.failoverToId,
            failoverReason: s.failoverReason ? this._redact(s.failoverReason) : null,
            cwd: s.cwd,
            addDirs: a.addDirs,
            allowedFiles: a.allowedFiles,
            focusGuard: Boolean(a.focusGuard),
            permissionPreset: s.permissionPreset,
            permissionLabel: a.permissionLabel,
            bypassAll: Boolean(a.bypassAll),
            sandbox: a.sandbox,
            approvalPolicy: a.approvalPolicy,
            prompt: this._redact(String(a.originalPrompt || a.prompt || '').slice(0, 600)),
            model: s.model,
            reasoningEffort: s.reasoningEffort,
            status: s.status,
            phase: this._redact(s.phase),
            exitCode: s.exitCode,
            sessionId: s.sessionId,
            startedAt: s.startedAt,
            finishedAt: s.finishedAt,
            lastActivityAt: a.lastActivityAt,
            turnCount: s.turnCount,
            tokens: s.tokens,
            tokPerSec: s.tokPerSec,
            lastMessage: this._redact(String(s.lastMessage || '').slice(0, 1600)),
            messages: Array.isArray(s.messages)
              ? s.messages.slice(-MAX_AGENT_MESSAGES).map((m) => ({
                  id: m.id,
                  role: m.role,
                  text: this._redact(String(m.text || '')).slice(0, MAX_MESSAGE_TEXT_CHARS),
                  at: m.at,
                  turnIndex: m.turnIndex,
                  provider: m.provider,
                  model: m.model,
                }))
              : [],
            outputTail: this._redact(String(s.outputTail || '').slice(0, 1200)),
            timeline: s.timeline,
            diffSummary: s.diffSummary,
            pipelineId: s.pipelineId,
            pipelineStageIndex: a.pipelineStageIndex,
            councilId: s.councilId,
            stallWarnSec: Number(a.stallWarnSec) || 0,
            maxOutputTokens: Number(a.maxOutputTokens) || 0,
            budgetExceeded: Boolean(s.budgetExceeded),
          };
        });
      const tmp = `${this.historyPath}.${process.pid}.${Date.now()}.tmp`;
      fs.writeFileSync(tmp, JSON.stringify(list, null, 2), 'utf8');
      try {
        fs.renameSync(tmp, this.historyPath);
      } catch {
        fs.copyFileSync(tmp, this.historyPath);
        try { fs.unlinkSync(tmp); } catch {}
      }
    } catch {}
  }

  _cleanStaleTempFiles() {
    if (!this.baseDir || !fs.existsSync(this.baseDir)) return;
    try {
      const cutoff = Date.now() - 24 * 3600 * 1000;
      for (const name of fs.readdirSync(this.baseDir)) {
        if (!name.endsWith('-last-message.txt') && !name.startsWith('handoff-')) continue;
        const full = path.join(this.baseDir, name);
        try {
          const st = fs.statSync(full);
          if (st.mtimeMs < cutoff) fs.unlinkSync(full);
        } catch {}
      }
    } catch {}
  }

  _bootstrapOfficialQuotaFromDisk() {
    try {
      const files = this._listRecentRolloutFiles()
        .map((f) => ({ f, mtime: fs.statSync(f).mtimeMs }))
        .sort((a, b) => b.mtime - a.mtime)
        .slice(0, 36);
      for (const { f } of files) {
        const res = parseRateLimitsFromRolloutTail(f);
        if (res && isMeaningfulRateLimits(res.rateLimits)) {
          this._ingestRateLimits(res.rateLimits, res.updatedAt, { emit: false, allowTrigger: false });
          break;
        }
      }
    } catch {}
  }

  _pickResetUntilMs(q, { preferSecondary = false } = {}) {
    const now = Date.now();
    const pValid = q.primaryResetsAt && q.primaryResetsAt > now ? q.primaryResetsAt : null;
    const sValid = q.secondaryResetsAt && q.secondaryResetsAt > now ? q.secondaryResetsAt : null;
    if (preferSecondary && sValid) return sValid;
    if (pValid) return pValid;
    if (sValid) return sValid;
    return now + DEFAULT_COOLDOWN_MS;
  }

  _ingestRateLimits(rl, updatedAt, { emit = true, allowTrigger = true } = {}) {
    if (!isMeaningfulRateLimits(rl)) return false;
    const q = this.pool.officialQuota;
    const ts = Number.isFinite(updatedAt) ? updatedAt : Date.now();
    if (q.updatedAt && ts < q.updatedAt) return false;

    q.primaryUsedPct = typeof rl.primary?.used_percent === 'number' ? rl.primary.used_percent : q.primaryUsedPct;
    q.primaryWindowMin = rl.primary?.window_minutes || q.primaryWindowMin;
    q.primaryResetsAt = rl.primary?.resets_at ? rl.primary.resets_at * 1000 : q.primaryResetsAt;
    q.secondaryUsedPct = typeof rl.secondary?.used_percent === 'number' ? rl.secondary.used_percent : q.secondaryUsedPct;
    q.secondaryWindowMin = rl.secondary?.window_minutes || q.secondaryWindowMin;
    q.secondaryResetsAt = rl.secondary?.resets_at ? rl.secondary.resets_at * 1000 : q.secondaryResetsAt;
    q.planType = rl.plan_type || q.planType;
    q.rateLimitReachedType = rl.rate_limit_reached_type || null;
    q.spendControlReached = Boolean(rl.spend_control_reached);
    q.updatedAt = ts;

    const now = Date.now();
    const pActive = !q.primaryResetsAt || q.primaryResetsAt > now;
    const sActive = !q.secondaryResetsAt || q.secondaryResetsAt > now;
    const hitPrimary = typeof q.primaryUsedPct === 'number' && q.primaryUsedPct >= this.pool.autoThresholdPct && pActive;
    const hitSecondary = typeof q.secondaryUsedPct === 'number' && q.secondaryUsedPct >= this.pool.autoThresholdPct && sActive;
    const hitExplicit = Boolean(q.rateLimitReachedType) || q.spendControlReached;

    if (allowTrigger) {
      if (hitExplicit || hitPrimary || hitSecondary) {
        const until = this._pickResetUntilMs(q, {
          preferSecondary: hitSecondary || /secondary|week/i.test(String(q.rateLimitReachedType || '')),
        });
        const reason = hitExplicit
          ? `官方额度已达上限 (${q.rateLimitReachedType || 'spend_control'})`
          : hitSecondary
          ? `官方周额度已用 ${q.secondaryUsedPct}% (≥${this.pool.autoThresholdPct}%)`
          : `官方 5h 额度已用 ${q.primaryUsedPct}% (≥${this.pool.autoThresholdPct}%)`;
        this._markOfficialExhausted(reason, until, { emit: false });
      } else if (this.pool.officialExhaustedUntil) {
        this.pool.officialExhaustedUntil = null;
        this.pool.officialExhaustedReason = null;
        this._savePoolConfig();
      }
    }

    if (emit) this.emit('pool', this.getPoolStatus());
    return true;
  }

  _markOfficialExhausted(reason, untilMs, { emit = true } = {}) {
    const now = Date.now();
    const targetUntil = untilMs && untilMs > now ? untilMs : now + DEFAULT_COOLDOWN_MS;
    this.pool.officialExhaustedUntil = Math.max(this.pool.officialExhaustedUntil || 0, targetUntil);
    this.pool.officialExhaustedReason = reason;
    this._savePoolConfig();
    if (emit) this.emit('pool', this.getPoolStatus());
  }

  _checkCooldownExpiry({ emit = false } = {}) {
    if (!this.pool.officialExhaustedUntil) return false;
    if (Date.now() >= this.pool.officialExhaustedUntil) {
      this.pool.officialExhaustedUntil = null;
      this.pool.officialExhaustedReason = null;
      this._savePoolConfig();
      if (emit) this.emit('pool', this.getPoolStatus());
      return false;
    }
    return true;
  }

  _isProactivelyExhausted(now = Date.now()) {
    const q = this.pool.officialQuota;
    if (q.updatedAt && this.pool.cooldownClearedAt && q.updatedAt <= this.pool.cooldownClearedAt) {
      return false;
    }
    const pActive = !q.primaryResetsAt || now < q.primaryResetsAt;
    const sActive = !q.secondaryResetsAt || now < q.secondaryResetsAt;
    const hitPrimary = typeof q.primaryUsedPct === 'number' && q.primaryUsedPct >= this.pool.autoThresholdPct && pActive;
    const hitSecondary = typeof q.secondaryUsedPct === 'number' && q.secondaryUsedPct >= this.pool.autoThresholdPct && sActive;
    const isWeeklyLimit = /secondary|week/i.test(String(q.rateLimitReachedType || ''));
    const limitWindowActive = isWeeklyLimit ? sActive : pActive;
    const hitExplicit = (Boolean(q.rateLimitReachedType) && limitWindowActive) || q.spendControlReached;
    return hitPrimary || hitSecondary || hitExplicit;
  }

  _resolveGptFallbackProvider({ ssllReady } = {}) {
    const hasSsll = typeof ssllReady === 'boolean' ? ssllReady : Boolean(this._resolveSsllApiKey());
    const now = Date.now();
    const cooling = this._checkCooldownExpiry({ emit: false });
    if ((cooling || this._isProactivelyExhausted(now)) && hasSsll) {
      return 'ssll';
    }
    return 'official';
  }

  resolveProviderWithMeta(requested, opts = {}) {
    const hasSsll = typeof opts.ssllReady === 'boolean' ? opts.ssllReady : Boolean(this._resolveSsllApiKey());
    const hasDeepSeek =
      typeof opts.deepseekReady === 'boolean' ? opts.deepseekReady : Boolean(this._resolveDeepSeekApiKey());

    const explicitTier = opts.taskTier === 'light' || opts.taskTier === 'heavy' ? opts.taskTier : null;
    const autoClassified = classifyTaskTier({
      prompt: opts.prompt,
      title: opts.title,
      name: opts.name,
      reasoningEffort: opts.reasoningEffort,
      permissionPreset: opts.permissionPreset,
      model: opts.model,
    });
    const effectiveTier = explicitTier || autoClassified.tier;

    if (requested === 'official') {
      return { provider: 'official', taskTier: effectiveTier, routedReason: '显式指定官方池' };
    }
    if (requested === 'ssll') {
      if (!hasSsll) {
        throw new Error(`环境变量 ${SSLL_PROVIDER_CONFIG.envKey} 未设置，无法切换到 SSLL 池`);
      }
      return { provider: 'ssll', taskTier: effectiveTier, routedReason: '显式指定 SSLL GPT 池' };
    }
    if (requested === 'deepseek') {
      if (!hasDeepSeek) {
        throw new Error(`未检测到 ${DEEPSEEK_PROVIDER_CONFIG.envKey}（或配置中的 DeepSeek Key），无法切换到 DeepSeek 池`);
      }
      return { provider: 'deepseek', taskTier: explicitTier || 'light', routedReason: '显式指定 SSLL DeepSeek 池' };
    }

    if (
      (explicitTier === 'light' || isDeepSeekModelName(opts.model)) &&
      this.pool.routingMode !== 'official' &&
      this.pool.routingMode !== 'ssll'
    ) {
      if (hasDeepSeek) {
        return {
          provider: 'deepseek',
          taskTier: 'light',
          routedReason: explicitTier === 'light' ? '显式指定轻量任务 → DeepSeek 池' : '指定 DeepSeek 模型 → DeepSeek 池',
        };
      }
    }

    if (this.pool.routingMode === 'ssll') {
      if (!hasSsll) {
        throw new Error(`当前全局模式为 SSLL，但环境变量 ${SSLL_PROVIDER_CONFIG.envKey} 未设置`);
      }
      return { provider: 'ssll', taskTier: effectiveTier, routedReason: '全局强制 SSLL GPT 池' };
    }
    if (this.pool.routingMode === 'official') {
      return { provider: 'official', taskTier: effectiveTier, routedReason: '全局强制官方池' };
    }
    if (this.pool.routingMode === 'deepseek') {
      if (!hasDeepSeek) {
        throw new Error(`当前全局模式为 DeepSeek，但未检测到 ${DEEPSEEK_PROVIDER_CONFIG.envKey}`);
      }
      return { provider: 'deepseek', taskTier: explicitTier || 'light', routedReason: '全局强制 SSLL DeepSeek 池' };
    }

    if (this.pool.routingMode === 'smart') {
      if (effectiveTier === 'light' && hasDeepSeek) {
        return {
          provider: 'deepseek',
          taskTier: 'light',
          routedReason: `智能路由(${autoClassified.reason}) → DeepSeek`,
        };
      }
      const gptProvider = this._resolveGptFallbackProvider({ ssllReady: hasSsll });
      return {
        provider: gptProvider,
        taskTier: effectiveTier,
        routedReason: `智能路由(${explicitTier ? '显式重型任务' : autoClassified.reason}) → ${gptProvider === 'ssll' ? 'SSLL GPT' : '官方 GPT'}`,
      };
    }

    const gptProvider = this._resolveGptFallbackProvider({ ssllReady: hasSsll });
    return {
      provider: gptProvider,
      taskTier: effectiveTier,
      routedReason: gptProvider === 'ssll' ? '自动模式(官方额度受限) → SSLL GPT' : '自动模式 → 官方 GPT',
    };
  }

  resolveProvider(requested, opts = {}) {
    return this.resolveProviderWithMeta(requested, opts).provider;
  }

  getPoolStatus({ refreshEnv = false } = {}) {
    const ssllReady = Boolean(this._resolveSsllApiKey({ forceRefresh: refreshEnv }));
    const deepseekReady = Boolean(this._resolveDeepSeekApiKey({ forceRefresh: refreshEnv }));
    const cooling = this._checkCooldownExpiry({ emit: false });
    const savings = summarizePoolSavings([...this.agents.values()]);
    const deepseekPricing = getDeepSeekPricingStatus();
    const q = this.pool.officialQuota;

    return {
      available: this.isAvailable(),
      codexBinaryFound: this.isAvailable(),
      routingMode: this.pool.routingMode,
      autoThresholdPct: this.pool.autoThresholdPct,
      providers: {
        official: {
          ready: true,
          coolingDown: cooling,
          cooldownUntil: cooling ? this.pool.officialExhaustedUntil : null,
          cooldownReason: cooling ? this.pool.officialExhaustedReason : null,
          ...savings.pools.official,
        },
        ssll: {
          ready: ssllReady,
          baseUrl: SSLL_PROVIDER_CONFIG.baseUrl,
          ...savings.pools.ssll,
        },
        deepseek: {
          ready: deepseekReady,
          baseUrl: DEEPSEEK_PROVIDER_CONFIG.baseUrl,
          defaultModel: DEEPSEEK_PROVIDER_CONFIG.defaultModel,
          ...savings.pools.deepseek,
        },
      },
      officialQuota: {
        used5hPct: q.primaryUsedPct,
        used7dPct: q.secondaryUsedPct,
        cooldownUntil: cooling ? this.pool.officialExhaustedUntil : null,
        cooldownReason: cooling ? this.pool.officialExhaustedReason : null,
        primaryResetsAt: q.primaryResetsAt,
        secondaryResetsAt: q.secondaryResetsAt,
        planType: q.planType,
        updatedAt: q.updatedAt,
      },
      deepseekPricing: {
        tier: deepseekPricing.tier,
        multiplier: deepseekPricing.multiplier,
        label: deepseekPricing.label,
        nextSwitchText: deepseekPricing.nextSwitchText,
        bjTime: deepseekPricing.bjTime,
        ratesPerMillionCny: deepseekPricing.ratesPerMillionCny,
      },
      totals: { ...savings.totals },
      failoverCount: this.pool.failoverCount,
      lastFailoverAt: this.pool.lastFailoverAt,
      toolchainReady: Object.keys(this.toolchain.ready || {}),
    };
  }

  setPoolConfig({ routingMode, routeMode, autoThresholdPct, clearCooldown } = {}) {
    const mode = routingMode !== undefined ? routingMode : routeMode;
    const ssllReady = Boolean(this._resolveSsllApiKey({ forceRefresh: true }));
    const deepseekReady = Boolean(this._resolveDeepSeekApiKey({ forceRefresh: true }));

    if (mode !== undefined) {
      if (!ALL_ROUTE_MODES.includes(mode)) {
        throw new Error(`无效路由模式: ${mode}`);
      }
      if (mode === 'ssll' && !ssllReady) {
        throw new Error(`环境变量 ${SSLL_PROVIDER_CONFIG.envKey} 未设置，无法切到 SSLL 池`);
      }
      if (mode === 'deepseek' && !deepseekReady) {
        throw new Error(`未检测到 ${DEEPSEEK_PROVIDER_CONFIG.envKey}，无法切到 DeepSeek 池`);
      }
      this.pool.routingMode = mode;
    }
    if (autoThresholdPct !== undefined) {
      const n = Number(autoThresholdPct);
      if (!Number.isFinite(n)) throw new Error('autoThresholdPct 必须为数字');
      this.pool.autoThresholdPct = Math.max(50, Math.min(100, Math.round(n)));
    }
    if (clearCooldown) {
      this.pool.officialExhaustedUntil = null;
      this.pool.officialExhaustedReason = null;
      this.pool.officialQuota.rateLimitReachedType = null;
      this.pool.officialQuota.spendControlReached = false;
      this.pool.cooldownClearedAt = Date.now();
    }
    this._savePoolConfig();
    const status = this.getPoolStatus();
    this.emit('pool', status);
    return status;
  }

  _buildCliArgs({
    subMode = 'exec',
    sessionId = null,
    cwd,
    lastMsgFile,
    provider,
    model,
    reasoningEffort,
    reasoningSummary,
    verbosity,
    serviceTier,
    leanContext,
    perm = {},
    devInstructions,
    prompt,
  }) {
    const isDeepSeek = provider === 'deepseek';
    const isResume = subMode === 'resume';
    const args = [];

    if (isResume) {
      // `codex exec resume [OPTIONS] [SESSION_ID] [PROMPT]`
      // 严禁传 --color / -C / --cd / -s / --sandbox / --add-dir（真实 codex.exe 会报参数非法）
      args.push('exec', 'resume', '--skip-git-repo-check');
      if (leanContext) {
        args.push('--ignore-user-config');
      } else {
        args.push('--trust');
      }
    } else {
      args.push('exec', '--color', 'never', '--skip-git-repo-check');
      if (leanContext) {
        args.push('--ignore-user-config');
      } else {
        args.push('--trust');
      }
      if (cwd) {
        args.push('-C', cwd);
      }
    }

    if (lastMsgFile) {
      args.push('-o', lastMsgFile);
    }

    if (provider === 'ssll') {
      args.push(
        '-c', 'model_provider="ssll"',
        '-c', `model_providers.ssll.name="${SSLL_PROVIDER_CONFIG.name}"`,
        '-c', `model_providers.ssll.base_url="${SSLL_PROVIDER_CONFIG.baseUrl}"`,
        '-c', `model_providers.ssll.env_key="${SSLL_PROVIDER_CONFIG.envKey}"`,
        '-c', `model_providers.ssll.wire_api="${SSLL_PROVIDER_CONFIG.wireApi}"`
      );
    } else if (provider === 'deepseek') {
      if (fs.existsSync(DEEPSEEK_PROVIDER_CONFIG.modelCatalogPath)) {
        args.push(
          '-c',
          `model_catalog_json=${JSON.stringify(DEEPSEEK_PROVIDER_CONFIG.modelCatalogPath.replace(/\\/g, '/'))}`
        );
      }
      args.push(
        '-c', `model_provider="${DEEPSEEK_PROVIDER_CONFIG.name}"`,
        '-c', `model_providers.${DEEPSEEK_PROVIDER_CONFIG.name}.name="${DEEPSEEK_PROVIDER_CONFIG.name}"`,
        '-c', `model_providers.${DEEPSEEK_PROVIDER_CONFIG.name}.base_url="${DEEPSEEK_PROVIDER_CONFIG.baseUrl}"`,
        '-c', `model_providers.${DEEPSEEK_PROVIDER_CONFIG.name}.env_key="${DEEPSEEK_PROVIDER_CONFIG.envKey}"`,
        '-c', `model_providers.${DEEPSEEK_PROVIDER_CONFIG.name}.wire_api="${DEEPSEEK_PROVIDER_CONFIG.wireApi}"`,
        '-c', `model_context_window=${DEEPSEEK_PROVIDER_CONFIG.contextWindow}`,
        '-c', `model_auto_compact_token_limit=${DEEPSEEK_PROVIDER_CONFIG.autoCompactTokenLimit}`,
        '-c', `tool_output_token_limit=${DEEPSEEK_PROVIDER_CONFIG.toolOutputTokenLimit}`,
        '-c', 'hide_agent_reasoning=false',
        '-c', 'show_raw_agent_reasoning=true'
      );
    } else {
      args.push('-c', 'model_provider="openai"');
    }

    if (model && model !== 'config-default') args.push('-m', String(model));
    if (reasoningEffort && reasoningEffort !== 'config-default') {
      args.push('-c', `model_reasoning_effort=${JSON.stringify(String(reasoningEffort))}`);
    }
    if (reasoningSummary) args.push('-c', `model_reasoning_summary=${JSON.stringify(String(reasoningSummary))}`);
    if (verbosity) args.push('-c', `model_verbosity=${JSON.stringify(String(verbosity))}`);
    if (!isDeepSeek && serviceTier) args.push('-c', `service_tier=${JSON.stringify(String(serviceTier))}`);

    if (perm?.bypassAll) {
      args.push('--dangerously-bypass-approvals-and-sandbox');
    } else {
      if (perm?.sandbox) {
        if (isResume) {
          args.push('-c', `sandbox_mode=${JSON.stringify(String(perm.sandbox))}`);
        } else {
          args.push('-s', String(perm.sandbox));
        }
      }
      if (perm?.approvalPolicy) {
        args.push('-c', `approval_policy=${JSON.stringify(String(perm.approvalPolicy))}`);
      }
    }
    if (!isResume) {
      for (const extraDir of perm?.addDirs || []) {
        args.push('--add-dir', extraDir);
      }
    }

    if (Array.isArray(devInstructions) && devInstructions.length > 0) {
      args.push('-c', `developer_instructions=${JSON.stringify(devInstructions.join('\n\n'))}`);
    }

    if (isResume) {
      const cleanSid = sessionId ? String(sessionId).trim() : '';
      if (!cleanSid) {
        throw new Error('codex exec resume 缺少合法的 sessionId');
      }
      const hasPrompt = Boolean(prompt && String(prompt).trim());
      if (hasPrompt) {
        const rawPrompt = String(prompt);
        const safePrompt = rawPrompt.trim() === '-' ? '（用户输入: -）' : rawPrompt;
        args.push('--', cleanSid, safePrompt);
      } else {
        args.push('--', cleanSid);
      }
    } else if (prompt && String(prompt).trim()) {
      const rawPrompt = String(prompt);
      const safePrompt = rawPrompt.trim() === '-' ? '（用户输入: -）' : rawPrompt;
      args.push('--', safePrompt);
    }

    return args;
  }

  _spawnCliProcess(args, { cwd, env }) {
    if (!this.binary || !this.binary.found || !this.binary.file) {
      throw new Error('未在本机找到 Codex CLI (codex.exe / codex.cmd / @openai/codex)');
    }
    let spawnFile;
    let spawnArgs;
    if (this.binary.kind === 'node-js') {
      spawnFile = process.execPath;
      spawnArgs = [this.binary.file, ...args];
    } else if (this.binary.kind === 'cmd' && process.platform === 'win32') {
      spawnFile = process.env.ComSpec || 'cmd.exe';
      spawnArgs = ['/d', '/c', this.binary.file, ...args];
    } else {
      spawnFile = this.binary.file;
      spawnArgs = args;
    }

    const child = spawn(spawnFile, spawnArgs, {
      cwd,
      env,
      stdio: ['pipe', 'pipe', 'pipe'],
      windowsHide: true,
    });
    try {
      child.stdin?.end();
    } catch {}
    return child;
  }

  _attachChildHandlers(agent, child) {
    const outDecoder = new StringDecoder('utf8');
    const errDecoder = new StringDecoder('utf8');

    child.stdout?.on('data', (chunk) => {
      if (agent.child !== child) return;
      const text = outDecoder.write(chunk);
      if (text) this._handleChildOutput(agent, text);
    });
    child.stderr?.on('data', (chunk) => {
      if (agent.child !== child) return;
      const text = errDecoder.write(chunk);
      if (text) this._handleChildOutput(agent, text);
    });
    child.on('error', (err) => {
      if (agent.child !== child) return;
      this._handleChildOutput(agent, `\n[spawn error] ${String(err?.message || err)}\n`);
      this._handleChildExit(agent, child, 1);
    });
    child.on('close', (code) => {
      const remOut = outDecoder.end();
      const remErr = errDecoder.end();
      if (agent.child === child) {
        if (remOut) this._handleChildOutput(agent, remOut);
        if (remErr) this._handleChildOutput(agent, remErr);
        this._handleChildExit(agent, child, typeof code === 'number' ? code : 1);
      }
    });
  }

  _buildSafeHandoffPrompt(prevAgent, targetProvider, extraInstruction = '') {
    const providerLabel =
      targetProvider === 'deepseek' ? 'SSLL DeepSeek 池' : targetProvider === 'ssll' ? 'SSLL GPT 池' : 'OpenAI 官方池';
    const lines = [`[通道接力 / Provider Handoff -> ${providerLabel}]`];
    if (prevAgent.failoverReason) {
      lines.push(`切换原因: ${prevAgent.failoverReason}`);
    }

    const origPrompt = prevAgent.originalPrompt || prevAgent.prompt || '';
    if (origPrompt.length > 5000 && this.baseDir) {
      const handoffFile = path.join(this.baseDir, `handoff-${prevAgent.id}.md`);
      try {
        fs.writeFileSync(handoffFile, this._redact(origPrompt), 'utf8');
        lines.push(`\n原始完整任务指令已保存到文件: ${handoffFile}（请先读取该文件了解完整要求）。`);
        lines.push(`任务摘要: ${origPrompt.slice(0, 600)}...`);
      } catch {
        lines.push(`\n原始任务要求（节选）:\n${origPrompt.slice(0, 4500)}`);
      }
    } else if (origPrompt) {
      lines.push(`\n原始任务要求:\n${origPrompt}`);
    }

    if (prevAgent.lastMessage) {
      lines.push(`\n上一个通道已产出的最近进展:\n${prevAgent.lastMessage.slice(-1800)}`);
    } else if (prevAgent._cleanTail) {
      const tail = prevAgent._cleanTail
        .split('\n')
        .map((l) => l.trimEnd())
        .filter((l) => l.trim().length > 0)
        .slice(-14)
        .join('\n');
      if (tail) {
        lines.push(`\n上一个通道中断前输出节选:\n${tail.slice(-1200)}`);
      }
    }

    if (extraInstruction && extraInstruction.trim()) {
      lines.push(`\n补充指令:\n${extraInstruction.trim()}`);
    }
    lines.push(`\n请直接在当前工作目录 (${prevAgent.cwd}) 检查已有状态，无缝继续完成上述任务。`);
    const full = lines.join('\n');
    return full.length > MAX_CLI_PROMPT_CHARS ? full.slice(0, MAX_CLI_PROMPT_CHARS) : full;
  }

  /**
   * 为新拉起的子代理分配唯一 ID：
   * - 用户显式指定 id 且已有同 ID 处于活跃运行态（running）：严格抛出冲突错误；
   * - 已有同 ID 已处于终态（done / error / aborted / stopped / failover 等），或来自 rolePreset 默认名（如 worker / coder）：
   *   自动轮转分配短递增后缀（worker-2 / worker-3 ...），同时保留历史终态记录可查，避免二次启动/流水线撞名。
   */
  _allocateAgentId({ explicitId = '', presetBaseId = '', idPrefix = 'gpt' } = {}) {
    const cleanExplicit = String(explicitId || '').trim();
    if (cleanExplicit && !/^[A-Za-z0-9_-]{1,64}$/.test(cleanExplicit)) {
      throw new Error(`非法子代理 ID（仅允许 1-64 位字母、数字、_ 或 -）: ${cleanExplicit.slice(0, 32)}`);
    }
    const baseId = cleanExplicit || String(presetBaseId || '').trim();
    if (baseId) {
      if (!/^[A-Za-z0-9_-]{1,64}$/.test(baseId)) {
        throw new Error(`非法子代理 ID（仅允许 1-64 位字母、数字、_ 或 -）: ${baseId.slice(0, 32)}`);
      }
      if (!this.agents.has(baseId)) {
        return baseId;
      }
      const existing = this.agents.get(baseId);
      if (cleanExplicit && isAgentActive(existing)) {
        throw new Error(`子代理 ID 已存在: ${baseId}`);
      }
      const makeSuffixed = (suffix) => {
        const suffixStr = `-${suffix}`;
        const maxBaseLen = Math.max(1, 64 - suffixStr.length);
        return `${baseId.slice(0, maxBaseLen)}${suffixStr}`;
      };
      for (let seq = 2; seq <= 999; seq++) {
        const cand = makeSuffixed(String(seq));
        if (!this.agents.has(cand)) return cand;
      }
      for (let attempt = 0; attempt < 16; attempt++) {
        const cand = makeSuffixed(crypto.randomBytes(2).toString('hex'));
        if (!this.agents.has(cand)) return cand;
      }
      return makeSuffixed(Date.now().toString(36).slice(-6));
    }

    for (let attempt = 0; attempt < 16; attempt++) {
      const randId = `${idPrefix}-${crypto.randomBytes(3).toString('hex')}`;
      if (!this.agents.has(randId)) return randId;
    }
    return `${idPrefix}-${Date.now().toString(36).slice(-6)}`;
  }

  spawnAgent(rawOptions = {}) {
    if (!this.isAvailable()) {
      throw new Error('Codex CLI 不可用：未在本机检测到 codex.exe / codex.cmd / @openai/codex');
    }

    const rolePresetKey =
      rawOptions.rolePreset && ROLE_PRESETS[rawOptions.rolePreset] ? rawOptions.rolePreset : null;
    const roleCfg = rolePresetKey ? ROLE_PRESETS[rolePresetKey] : null;

    const definedRaw = {};
    for (const [k, v] of Object.entries(rawOptions || {})) {
      if (v !== undefined) definedRaw[k] = v;
    }
    if (roleCfg && definedRaw.provider === 'auto' && roleCfg.provider && roleCfg.provider !== 'auto') {
      delete definedRaw.provider;
    }
    if (roleCfg && definedRaw.taskTier === 'auto' && roleCfg.taskTier && roleCfg.taskTier !== 'auto') {
      delete definedRaw.taskTier;
    }
    const roleCfgWithoutId = roleCfg ? { ...roleCfg } : null;
    if (roleCfgWithoutId) delete roleCfgWithoutId.id;
    const options = roleCfgWithoutId ? { ...roleCfgWithoutId, ...definedRaw } : definedRaw;

    const cwd = path.resolve(options.cwd || process.cwd());
    if (!fs.existsSync(cwd)) {
      throw new Error(`工作目录不存在: ${cwd}`);
    }

    const subMode = options._resumeSessionId ? 'resume' : 'exec';
    if (subMode === 'resume' && !SESSION_UUID_RE.test(String(options._resumeSessionId).trim())) {
      throw new Error('resume 模式必须提供合法的 UUID 格式 sessionId');
    }

    const requestedProvider = options._fixedProvider || options.provider || 'auto';
    const routeInfo = this.resolveProviderWithMeta(requestedProvider, {
      taskTier: options.taskTier,
      prompt: options.prompt,
      title: options.title,
      name: options.name,
      reasoningEffort: options.reasoningEffort,
      permissionPreset: options.permissionPreset,
      model: options.model,
    });
    const provider = routeInfo.provider;
    const isDeepSeek = provider === 'deepseek';

    const idPrefix = isDeepSeek ? 'ds' : 'gpt';
    const explicitId = definedRaw.id != null ? String(definedRaw.id).trim() : '';
    const presetBaseId = roleCfg && roleCfg.id ? String(roleCfg.id).trim() : '';
    const id = this._allocateAgentId({ explicitId, presetBaseId, idPrefix });

    const perm = resolvePermissionConfig(options, provider);
    const rawName =
      String(options.name || options.title || '').trim() ||
      (roleCfg
        ? `[${roleCfg.label}] ${String(options.prompt || id).slice(0, 24)}`
        : options.prompt
        ? String(options.prompt).slice(0, 28)
        : `${isDeepSeek ? 'DeepSeek' : 'Codex'} ${id}`);
    const name = this._redact(rawName);

    let model = options.model || undefined;
    if (isDeepSeek) {
      if (!model || isGptModelName(model)) {
        model = DEEPSEEK_PROVIDER_CONFIG.defaultModel;
      }
    } else if (model && isDeepSeekModelName(model)) {
      model = undefined;
    }

    const reasoningEffort = isDeepSeek
      ? clampDeepSeekEffort(options.reasoningEffort)
      : options.reasoningEffort || 'high';
    const reasoningSummary = options.reasoningSummary || (reasoningEffort === 'none' ? 'none' : 'detailed');
    const verbosity = options.verbosity || (isDeepSeek ? 'medium' : undefined);
    const serviceTier = isDeepSeek ? 'default' : options.serviceTier || 'priority';
    const enableNetwork = options.enableNetwork !== undefined ? Boolean(options.enableNetwork) : true;
    const focusGuard =
      typeof options.focusGuard === 'boolean' ? options.focusGuard : isDeepSeek && perm.preset !== 'readonly';
    const leanContext = typeof options.leanContext === 'boolean' ? options.leanContext : isDeepSeek;

    const lastMsgFile = this.baseDir
      ? path.join(this.baseDir, `${id}-last-message.txt`)
      : path.join(os.tmpdir(), `agentsoul-codex-${id}-last-message.txt`);
    if (fs.existsSync(lastMsgFile)) {
      try { fs.unlinkSync(lastMsgFile); } catch {}
    }

    const knownBefore = new Set(this._listRecentRolloutFiles());
    const proxyUrl = enableNetwork ? (options.proxyUrl || (this.localProxyReachable ? DEFAULT_LOCAL_PROXY_URL : null)) : null;
    const { env, toolchainReady } = this._buildChildEnv({ enableNetwork, proxyUrl, provider });

    const devInstructions = [];
    if (roleCfg?.instructions) devInstructions.push(roleCfg.instructions);
    if (isDeepSeek && (perm.enforceWorkspaceScope || focusGuard)) {
      devInstructions.push(
        buildDeepSeekFocusGuardInstructions({
          allowedRoots: [cwd, ...perm.addDirs],
          allowedFiles: perm.allowedFiles,
        })
      );
    } else if (perm.enforceWorkspaceScope) {
      const allowedRoots = [cwd, ...perm.addDirs];
      devInstructions.push(
        `[Workspace Scope Policy] You have autonomous execution rights strictly inside: ${allowedRoots.join('; ')}.`
      );
    }
    devInstructions.push(buildDevEnvInstructions(toolchainReady));

    const args = this._buildCliArgs({
      subMode,
      sessionId: options._resumeSessionId || null,
      cwd,
      lastMsgFile,
      provider,
      model,
      reasoningEffort,
      reasoningSummary,
      verbosity,
      serviceTier,
      leanContext,
      perm,
      devInstructions,
      prompt: options.prompt || '',
    });

    const child = this._spawnCliProcess(args, { cwd, env });
    const now = Date.now();
    const initialTokens = options._initialTokens
      ? { ...options._initialTokens }
      : { input: 0, cachedInput: 0, output: 0, reasoningOutput: 0, total: 0 };

    const maxOutputTokens =
      typeof options.maxOutputTokens === 'number' && options.maxOutputTokens >= 0
        ? Math.floor(options.maxOutputTokens)
        : isDeepSeek
        ? DEFAULT_DEEPSEEK_MAX_OUTPUT_TOKENS
        : 0;

    const stallWarnSec =
      typeof options.stallWarnSec === 'number'
        ? Math.max(0, options.stallWarnSec)
        : isDeepSeek
        ? DEFAULT_DEEPSEEK_STALL_WARN_SEC
        : 0;

    const agent = {
      id,
      name,
      provider,
      rolePreset: rolePresetKey,
      taskTier: routeInfo.taskTier,
      routedReason: options._failoverReason || routeInfo.routedReason,
      leanContext,
      stoppedByUser: false,
      autoFailover: options.autoFailover !== false,
      autoFailoverDepth: Number(options._autoFailoverDepth) || 0,
      failoverTriggered: false,
      failoverFromId: options._failoverFromId || null,
      failoverToId: null,
      failoverReason: options._failoverReason || null,
      cwd,
      cwdKey: normalizePathKey(cwd),
      pipelineId: options._pipelineId || null,
      pipelineStageIndex: Number.isInteger(options._pipelineStageIndex) ? options._pipelineStageIndex : null,
      councilId: options._councilId || null,
      diffSummary: null,
      addDirs: perm.addDirs,
      allowedFiles: perm.allowedFiles,
      focusGuard,
      permissionPreset: perm.preset,
      permissionLabel: perm.label,
      bypassAll: perm.bypassAll,
      sandbox: perm.sandbox,
      approvalPolicy: perm.approvalPolicy,
      prompt: options.prompt || '',
      originalPrompt: options._originalPrompt || options.prompt || '',
      model: model || 'config-default',
      reasoningEffort,
      reasoningSummary,
      verbosity,
      serviceTier,
      enableNetwork,
      proxyUrl,
      devInstructions,
      pid: child.pid || 0,
      child,
      pendingSteers: [],
      status: 'running',
      phase: 'starting',
      startedAt: now,
      finishedAt: null,
      lastActivityAt: now,
      exitCode: null,
      sessionId: options._resumeSessionId || null,
      rolloutPath: options._initialRolloutPath || null,
      rolloutOffset: Number(options._initialRolloutOffset) || 0,
      rolloutDecoder: new StringDecoder('utf8'),
      rolloutPartial: '',
      rolloutFrozen: false,
      knownRolloutBefore: knownBefore,
      lastMsgFile,
      lastMessage: '',
      _turnLastMessage: '',
      turnCount: 0,
      _currentTurnIndex: 1,
      messages: [],
      _nextMsgSeq: 1,
      turnStartedAtMs: now,
      firstTokenAtMs: null,
      lastTokenAtMs: null,
      turnBaseOutputTokens: initialTokens.output,
      tokens: initialTokens,
      tokPerSec: null,
      chunks: [],
      bufferBytes: 0,
      nextSeq: 1,
      waiters: new Set(),
      timeline: [
        {
          at: new Date(now).toISOString(),
          kind: 'start',
          title: '拉起专家',
          detail: `${provider}(${model || 'default'}) · ${perm.label}${leanContext ? ' · 精简' : ''}`,
        },
      ],
      stallWarnSec,
      stallWarning: false,
      stallSeconds: 0,
      _lastStallEmitSec: -1,
      maxOutputTokens,
      budgetExceeded: false,
      _cleanTail: '',
    };

    if (options.prompt && String(options.prompt).trim()) {
      this._pushMessage(agent, {
        role: 'user',
        text: options.prompt,
        turnIndex: 1,
        provider: agent.provider,
        model: agent.model,
        at: new Date(now).toISOString(),
      });
    }

    if (agent.rolloutPath) {
      this.rolloutOwners.set(agent.rolloutPath, agent.id);
    }

    this.agents.set(id, agent);
    this._attachChildHandlers(agent, child);

    const summary = this.getSummary(agent);
    this.emit('state', summary);
    this.emit('pool', this.getPoolStatus());
    this._scheduleSaveHistory();
    return summary;
  }

  /**
   * 多轮追问 / 纠偏：
   * - 运行中：入队待当前回合结束后自动续跑；
   * - 已完成/空闲：立即在同一 agent 实例上拉起 `codex exec resume <sessionId>`（无 sessionId 时接力续跑）。
   */
  steerAgent(agentId, rawText) {
    const agent = this.agents.get(agentId);
    if (!agent) {
      const err = new Error(`未找到子代理: ${agentId}`);
      err.code = 'AGENT_NOT_FOUND';
      err.status = 404;
      throw err;
    }
    const text = String(rawText || '').trim();
    if (!text) {
      const err = new Error('追问内容不能为空');
      err.code = 'EMPTY_MESSAGE';
      err.status = 400;
      throw err;
    }
    if (agent.status === 'failover' && agent.failoverToId && this.agents.has(agent.failoverToId)) {
      return this.steerAgent(agent.failoverToId, text);
    }

    if (agent.child && agent.status === 'running') {
      const queuedTurnIndex = Math.max(agent._currentTurnIndex || 1, agent.turnCount || 1) + agent.pendingSteers.length + 1;
      agent.pendingSteers.push({ text, turnIndex: queuedTurnIndex });
      this._pushMessage(agent, {
        role: 'user',
        text,
        turnIndex: queuedTurnIndex,
        provider: agent.provider,
        model: agent.model,
      });
      this._pushTimeline(agent, 'steer', '追问排队', text.slice(0, 100));
      const summary = this.getSummary(agent);
      this.emit('state', summary);
      this._scheduleSaveHistory();
      return summary;
    }

    const nextTurnIndex = (agent.turnCount || 1) + 1;
    this._pushMessage(agent, {
      role: 'user',
      text,
      turnIndex: nextTurnIndex,
      provider: agent.provider,
      model: agent.model,
    });
    return this._launchSteerFollowup(agent, text, { turnIndex: nextTurnIndex });
  }

  _launchSteerFollowup(agent, text, { turnIndex = null } = {}) {
    if (!this.isAvailable()) {
      throw new Error('Codex CLI 不可用，无法续跑追问');
    }

    const hasValidSession = Boolean(agent.sessionId && SESSION_UUID_RE.test(String(agent.sessionId).trim()));
    const subMode = hasValidSession ? 'resume' : 'exec';
    const promptToSend = hasValidSession
      ? text
      : `${this._buildSafeHandoffPrompt(agent, agent.provider, text)}`;

    if (agent.lastMsgFile && fs.existsSync(agent.lastMsgFile)) {
      try { fs.unlinkSync(agent.lastMsgFile); } catch {}
    }

    const { env } = this._buildChildEnv({
      enableNetwork: agent.enableNetwork,
      proxyUrl: agent.proxyUrl,
      provider: agent.provider,
    });

    const perm = {
      sandbox: agent.sandbox,
      approvalPolicy: agent.approvalPolicy,
      bypassAll: agent.bypassAll,
      addDirs: agent.addDirs,
    };

    const args = this._buildCliArgs({
      subMode,
      sessionId: hasValidSession ? agent.sessionId : null,
      cwd: agent.cwd,
      lastMsgFile: agent.lastMsgFile,
      provider: agent.provider,
      model: agent.model === 'config-default' ? undefined : agent.model,
      reasoningEffort: agent.reasoningEffort,
      reasoningSummary: agent.reasoningSummary,
      verbosity: agent.verbosity,
      serviceTier: agent.serviceTier,
      leanContext: agent.leanContext,
      perm,
      devInstructions: agent.devInstructions || [],
      prompt: promptToSend,
    });

    const child = this._spawnCliProcess(args, { cwd: agent.cwd, env });
    const now = Date.now();
    agent.child = child;
    agent.pid = child.pid || 0;
    agent.status = 'running';
    agent.phase = 'starting';
    agent.stoppedByUser = false;
    agent.budgetExceeded = false;
    agent.stallWarning = false;
    agent.stallSeconds = 0;
    agent.finishedAt = null;
    agent.exitCode = null;
    agent.rolloutFrozen = false;
    agent.lastActivityAt = now;
    agent.turnStartedAtMs = now;
    agent.turnBaseOutputTokens = agent.tokens.output;
    agent._currentTurnIndex = Number.isInteger(turnIndex) && turnIndex > 0
      ? turnIndex
      : Math.max(agent.turnCount || 1, agent._currentTurnIndex || 1) + 1;
    agent._turnLastMessage = '';
    agent._turnThinkingParts = [];
    agent.lastThinking = '';

    this._pushTimeline(
      agent,
      'steer',
      hasValidSession ? '多轮追问 (resume)' : '多轮追问 (接力)',
      text.slice(0, 120)
    );
    this._attachChildHandlers(agent, child);

    const summary = this.getSummary(agent);
    this.emit('state', summary);
    this.emit('pool', this.getPoolStatus());
    this._scheduleSaveHistory();
    return summary;
  }

  _matchStrictQuotaError(text) {
    if (!text) return null;
    for (const rx of STRICT_QUOTA_ERROR_PATTERNS) {
      const m = text.match(rx);
      if (m) return m[0];
    }
    return null;
  }

  _matchDeepSeekRetryableError(text) {
    if (!text) return null;
    for (const rx of DEEPSEEK_RETRYABLE_ERROR_PATTERNS) {
      const m = text.match(rx);
      if (m) return m[0];
    }
    return null;
  }

  _triggerAutoFailoverFromDeepSeek(agent, reason) {
    if (agent.provider !== 'deepseek') return null;
    if (!agent.autoFailover || agent.failoverTriggered || agent.autoFailoverDepth >= 1) return null;
    if (this.pool.routingMode === 'deepseek') return null;

    const targetProvider = this._resolveGptFallbackProvider();
    if (targetProvider === 'ssll' && !this._resolveSsllApiKey()) return null;

    agent.failoverTriggered = true;
    const handoffPrompt = this._buildSafeHandoffPrompt({ ...agent, failoverReason: reason }, targetProvider);
    const cleanName = agent.name.replace(/^\[(?:SSLL|官方|DeepSeek|GPT升级)接力\]\s*/, '');

    let successor;
    try {
      successor = this.spawnAgent({
        name: `[GPT升级接力] ${cleanName}`,
        provider: targetProvider,
        autoFailover: targetProvider === 'official',
        cwd: agent.cwd,
        addDirs: agent.addDirs,
        permissionPreset:
          agent.permissionPreset === 'readonly' || agent.permissionPreset === 'ask'
            ? agent.permissionPreset
            : 'full',
        prompt: handoffPrompt,
        reasoningEffort: 'high',
        enableNetwork: agent.enableNetwork,
        maxOutputTokens: agent.maxOutputTokens || undefined,
        stallWarnSec: 0,
        _autoFailoverDepth: agent.autoFailoverDepth + 1,
        _failoverFromId: agent.id,
        _failoverReason: reason,
        _originalPrompt: agent.originalPrompt || agent.prompt,
      });
    } catch (err) {
      agent.failoverTriggered = false;
      agent.phase = `failover失败:${String(err?.message || err).slice(0, 40)}`;
      this.emit('state', this.getSummary(agent));
      return null;
    }

    agent.failoverReason = reason;
    agent.failoverToId = successor.id;
    agent.status = 'failover';
    agent.phase = `已升至 ${successor.id}`;
    this._pushTimeline(agent, 'failover', '自动升级GPT', `${successor.id} (${reason})`);
    this.pool.failoverCount += 1;
    this.pool.lastFailoverAt = Date.now();
    this.emit('pool', this.getPoolStatus());

    if (agent.child) killChildProcessTree(agent.child);
    this._notifyWaiters(agent, 'failover');
    this.emit('state', this.getSummary(agent));
    this.emit('failover', {
      fromAgentId: agent.id,
      toAgentId: successor.id,
      fromProvider: 'deepseek',
      toProvider: targetProvider,
      reason,
    });
    return successor;
  }

  _triggerAutoFailoverToSsll(agent, reason, { preferSecondary = false } = {}) {
    if (agent.provider !== 'official') return null;
    if (!agent.autoFailover || agent.failoverTriggered || agent.autoFailoverDepth >= 2) return null;
    if (this.pool.routingMode === 'official') return null;
    if (!this._resolveSsllApiKey()) return null;

    agent.failoverTriggered = true;
    const handoffPrompt = this._buildSafeHandoffPrompt({ ...agent, failoverReason: reason }, 'ssll');
    const cleanName = agent.name.replace(/^\[(?:SSLL|官方|DeepSeek|GPT升级)接力\]\s*/, '');

    let successor;
    try {
      successor = this.spawnAgent({
        name: `[SSLL接力] ${cleanName}`,
        provider: 'ssll',
        autoFailover: false,
        cwd: agent.cwd,
        addDirs: agent.addDirs,
        allowedFiles: agent.allowedFiles,
        focusGuard: agent.focusGuard,
        permissionPreset: agent.permissionPreset === 'custom' ? undefined : agent.permissionPreset,
        sandbox: agent.sandbox,
        approvalPolicy: agent.approvalPolicy,
        bypassAll: agent.bypassAll,
        prompt: handoffPrompt,
        model: agent.model === 'config-default' ? undefined : agent.model,
        reasoningEffort: agent.reasoningEffort === 'config-default' ? undefined : agent.reasoningEffort,
        enableNetwork: agent.enableNetwork,
        maxOutputTokens: agent.maxOutputTokens || undefined,
        stallWarnSec: agent.stallWarnSec || undefined,
        _autoFailoverDepth: agent.autoFailoverDepth + 1,
        _failoverFromId: agent.id,
        _failoverReason: reason,
        _originalPrompt: agent.originalPrompt || agent.prompt,
      });
    } catch (err) {
      agent.failoverTriggered = false;
      agent.phase = `failover失败:${String(err?.message || err).slice(0, 40)}`;
      this.emit('state', this.getSummary(agent));
      return null;
    }

    agent.failoverReason = reason;
    agent.failoverToId = successor.id;
    agent.status = 'failover';
    agent.phase = `已切至 ${successor.id}`;
    this._pushTimeline(agent, 'failover', '自动接力SSLL', `${successor.id} (${reason})`);

    const until = this._pickResetUntilMs(this.pool.officialQuota, { preferSecondary });
    this._markOfficialExhausted(reason, until, { emit: false });
    this.pool.failoverCount += 1;
    this.pool.lastFailoverAt = Date.now();
    this.emit('pool', this.getPoolStatus());

    if (agent.child) killChildProcessTree(agent.child);
    this._notifyWaiters(agent, 'failover');
    this.emit('state', this.getSummary(agent));
    this.emit('failover', {
      fromAgentId: agent.id,
      toAgentId: successor.id,
      fromProvider: 'official',
      toProvider: 'ssll',
      reason,
    });
    return successor;
  }

  switchAgentProvider(agentId, targetProvider, { extraInstruction = '', stopOld = true } = {}) {
    const prev = this.agents.get(agentId);
    if (!prev) {
      const err = new Error(`未找到子代理: ${agentId}`);
      err.code = 'AGENT_NOT_FOUND';
      err.status = 404;
      throw err;
    }

    let resolvedTarget;
    if (ALL_PROVIDERS.includes(targetProvider)) {
      resolvedTarget = targetProvider;
    } else if (prev.provider === 'deepseek') {
      resolvedTarget = this._resolveGptFallbackProvider();
    } else if (prev.provider === 'official') {
      resolvedTarget = 'ssll';
    } else {
      resolvedTarget = 'official';
    }

    if (resolvedTarget === prev.provider) {
      const err = new Error(`子代理 ${agentId} 当前已在 ${resolvedTarget} 池中`);
      err.code = 'SAME_PROVIDER';
      err.status = 400;
      throw err;
    }
    if (resolvedTarget === 'ssll' && !this._resolveSsllApiKey({ forceRefresh: true })) {
      throw new Error(`环境变量 ${SSLL_PROVIDER_CONFIG.envKey} 未设置，无法切换到 SSLL 池`);
    }
    if (resolvedTarget === 'deepseek' && !this._resolveDeepSeekApiKey({ forceRefresh: true })) {
      throw new Error(`未检测到 ${DEEPSEEK_PROVIDER_CONFIG.envKey}，无法切换到 DeepSeek 池`);
    }

    this._readAgentRollout(prev);

    const reason = `手动热切：${prev.provider} -> ${resolvedTarget}`;
    const handoffPrompt = this._buildSafeHandoffPrompt(
      { ...prev, failoverReason: reason },
      resolvedTarget,
      extraInstruction
    );
    const cleanName = prev.name.replace(/^\[(?:SSLL|官方|DeepSeek|GPT升级)接力\]\s*/, '');
    const prefix =
      resolvedTarget === 'deepseek'
        ? '[DeepSeek接力]'
        : resolvedTarget === 'ssll'
        ? '[SSLL接力]'
        : '[官方接力]';

    const crossingFamily = (prev.provider === 'deepseek') !== (resolvedTarget === 'deepseek');
    const nextPreset =
      prev.permissionPreset === 'readonly' || prev.permissionPreset === 'ask'
        ? prev.permissionPreset
        : crossingFamily
        ? resolvedTarget === 'deepseek'
          ? 'workspace'
          : 'full'
        : prev.permissionPreset === 'custom'
        ? undefined
        : prev.permissionPreset;

    const nextModel = crossingFamily ? undefined : prev.model === 'config-default' ? undefined : prev.model;

    const successor = this.spawnAgent({
      name: `${prefix} ${cleanName}`,
      provider: resolvedTarget,
      autoFailover: resolvedTarget === 'official' || resolvedTarget === 'deepseek',
      cwd: prev.cwd,
      addDirs: prev.addDirs,
      allowedFiles: nextPreset === 'full' ? [] : prev.allowedFiles,
      focusGuard: crossingFamily ? undefined : prev.focusGuard,
      permissionPreset: nextPreset,
      sandbox: crossingFamily ? undefined : prev.sandbox,
      approvalPolicy: crossingFamily ? undefined : prev.approvalPolicy,
      bypassAll: crossingFamily ? undefined : prev.bypassAll,
      prompt: handoffPrompt,
      model: nextModel,
      reasoningEffort: prev.reasoningEffort === 'config-default' ? undefined : prev.reasoningEffort,
      enableNetwork: prev.enableNetwork,
      maxOutputTokens: crossingFamily ? undefined : prev.maxOutputTokens || undefined,
      stallWarnSec: crossingFamily ? undefined : prev.stallWarnSec,
      _autoFailoverDepth: 0,
      _failoverFromId: prev.id,
      _failoverReason: reason,
      _originalPrompt: prev.originalPrompt || prev.prompt,
    });

    prev.failoverTriggered = true;
    prev.failoverReason = reason;
    prev.failoverToId = successor.id;
    prev.status = 'failover';
    prev.phase = `已切至 ${successor.id}`;
    prev.pendingSteers = [];
    this._pushTimeline(prev, 'failover', '跨池热切', `${successor.id} (${reason})`);

    if (stopOld && prev.child) {
      killChildProcessTree(prev.child);
    }

    this._notifyWaiters(prev, 'failover');
    this.emit('state', this.getSummary(prev));
    this.emit('failover', {
      fromAgentId: prev.id,
      toAgentId: successor.id,
      fromProvider: prev.provider,
      toProvider: resolvedTarget,
      reason,
    });
    return successor;
  }

  _handleChildOutput(agent, rawData) {
    const data = this._redact(rawData);
    const seq = agent.nextSeq++;
    const byteLen = Buffer.byteLength(data, 'utf8');
    agent.chunks.push({ seq, data, byteLen });
    agent.bufferBytes += byteLen;

    if (agent.bufferBytes > MAX_BUFFER_BYTES && agent.chunks.length > 1) {
      let dropIdx = 0;
      let bytes = agent.bufferBytes;
      while (bytes > MAX_BUFFER_BYTES && dropIdx < agent.chunks.length - 1) {
        bytes -= agent.chunks[dropIdx].byteLen;
        dropIdx++;
      }
      if (dropIdx > 0) {
        agent.chunks = agent.chunks.slice(dropIdx);
        agent.bufferBytes = bytes;
      }
    }

    agent.lastActivityAt = Date.now();
    if (agent.stallWarning) {
      agent.stallWarning = false;
      agent.stallSeconds = 0;
      agent._lastStallEmitSec = -1;
      this.emit('state', this.getSummary(agent));
    }

    const clean = stripAnsi(data);
    agent._cleanTail = (agent._cleanTail + clean).slice(-4000);

    if (!agent.sessionId) {
      const m = agent._cleanTail.match(
        /session[_\s-]*id:\s*([0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12})/i
      );
      if (m) {
        agent.sessionId = m[1];
        this.emit('state', this.getSummary(agent));
      }
    }

    if (agent.phase === 'starting' && clean.trim()) {
      agent.phase = 'thinking';
      this.emit('state', this.getSummary(agent));
    }

    this.emit('output', { agentId: agent.id, seq, data });
  }

  _handleChildExit(agent, child, exitCode) {
    if (agent._removed || agent.child !== child) return;
    agent.child = null;
    agent.exitCode = exitCode;
    agent.finishedAt = Date.now();

    if (!agent.rolloutFrozen) {
      const allFiles = this._listRecentRolloutFiles();
      const reservedSessionIds = this._collectReservedSessionIds();
      if (!agent.rolloutPath) this._tryBindBySessionId(agent, allFiles);
      if (!agent.rolloutPath) this._tryBindHeuristic(agent, allFiles, reservedSessionIds);
      this._readAgentRollout(agent);
    }

    if (agent.lastMsgFile && fs.existsSync(agent.lastMsgFile)) {
      try {
        const msg = this._redact(fs.readFileSync(agent.lastMsgFile, 'utf8').trim());
        if (msg) {
          agent.lastMessage = msg;
          agent._turnLastMessage = msg;
        }
      } catch {}
    }

    const currentTurnIdx = agent._currentTurnIndex || agent.turnCount || 1;
    if (agent._turnLastMessage && !agent.failoverTriggered) {
      this._pushMessage(agent, {
        role: 'assistant',
        text: agent._turnLastMessage,
        turnIndex: currentTurnIdx,
        provider: agent.provider,
        model: agent.model,
        at: new Date(agent.finishedAt).toISOString(),
      });
    }

    if (exitCode !== 0 && !agent.stoppedByUser && !agent.failoverTriggered && !agent.budgetExceeded && agent.turnCount === 0) {
      const tail12 = agent._cleanTail
        .split('\n')
        .map((l) => l.trim())
        .filter(Boolean)
        .slice(-12)
        .join('\n');
      if (agent.provider === 'official') {
        const hit = this._matchStrictQuotaError(tail12);
        if (hit) {
          this._triggerAutoFailoverToSsll(agent, `官方进程因额度上限退出 (${hit})`);
        }
      } else if (agent.provider === 'deepseek') {
        const hit = this._matchDeepSeekRetryableError(tail12);
        if (hit) {
          this._triggerAutoFailoverFromDeepSeek(agent, `DeepSeek 限流/上游波动 (${hit})，自动升级 GPT 接力`);
        }
      }
    }

    // 若队列中有等待中的多轮追问且本轮正常完成，自动无缝续跑下一轮
    if (
      exitCode === 0 &&
      !agent.stoppedByUser &&
      !agent.failoverTriggered &&
      !agent.budgetExceeded &&
      agent.pendingSteers.length > 0
    ) {
      const nextEntry = agent.pendingSteers.shift();
      const nextText = typeof nextEntry === 'string' ? nextEntry : nextEntry?.text || '';
      const nextTurnIndex = typeof nextEntry === 'object' && nextEntry?.turnIndex
        ? nextEntry.turnIndex
        : currentTurnIdx + 1;
      if (agent.turnCount < currentTurnIdx) agent.turnCount = currentTurnIdx;
      try {
        this._launchSteerFollowup(agent, nextText, { turnIndex: nextTurnIndex });
        return;
      } catch (err) {
        this._pushTimeline(agent, 'error', '续跑追问失败', String(err?.message || err));
      }
    }

    agent.stallWarning = false;
    agent.stallSeconds = 0;
    agent._lastStallEmitSec = -1;

    if (agent.failoverTriggered) {
      agent.status = 'failover';
      agent.phase = `已切至 ${agent.failoverToId || 'ssll'}`;
    } else if (agent.budgetExceeded) {
      agent.status = 'error';
      agent.phase = 'budget_exceeded';
      if (!this._hasAssistantMessageForTurn(agent, currentTurnIdx)) {
        this._pushMessage(agent, {
          role: 'system',
          text: `第 ${currentTurnIdx} 轮触发输出预算熔断 (${agent.tokens.output}/${agent.maxOutputTokens} tok)`,
          turnIndex: currentTurnIdx,
          provider: agent.provider,
          model: agent.model,
          at: new Date(agent.finishedAt).toISOString(),
        });
      }
    } else if (agent.stoppedByUser) {
      agent.status = 'stopped';
      agent.phase = 'stopped';
    } else if (exitCode === 0) {
      agent.status = 'done';
      agent.phase = 'done';
      if (agent.turnCount < currentTurnIdx) agent.turnCount = currentTurnIdx;
      this._pushTimeline(agent, 'done', `回合 #${agent.turnCount} 完成`, agent.lastMessage.slice(0, 90));
    } else {
      agent.status = 'error';
      agent.phase = 'error';
      this._pushTimeline(agent, 'error', `进程异常退出 (${exitCode})`, agent._cleanTail.slice(-120));
      if (!this._hasAssistantMessageForTurn(agent, currentTurnIdx)) {
        const errSnippet = agent._cleanTail
          .split('\n')
          .map((l) => l.trim())
          .filter(Boolean)
          .slice(-3)
          .join(' | ')
          .slice(0, 260);
        this._pushMessage(agent, {
          role: 'system',
          text: `第 ${currentTurnIdx} 轮执行异常退出 (exitCode=${exitCode})${errSnippet ? `：${errSnippet}` : ''}`,
          turnIndex: currentTurnIdx,
          provider: agent.provider,
          model: agent.model,
          at: new Date(agent.finishedAt).toISOString(),
        });
      }
    }

    this._notifyWaiters(agent, agent.failoverTriggered ? 'failover' : 'exit');
    this.emit('state', this.getSummary(agent));
    this.emit('pool', this.getPoolStatus());
    this._scheduleSaveHistory();

    if (!this._disposed && !agent.failoverTriggered && agent.permissionPreset !== 'readonly') {
      getRepoDiffSummary(agent.cwd)
        .then((diff) => {
          if (diff?.isRepo) {
            agent.diffSummary = {
              changedFiles: diff.changedFiles,
              insertions: diff.insertions,
              deletions: diff.deletions,
              files: (diff.files || []).slice(0, 60).map((f) => ({
                path: f.path,
                status: f.status,
                insertions: f.insertions,
                deletions: f.deletions,
              })),
            };
            this.emit('state', this.getSummary(agent));
            this._scheduleSaveHistory();
          }
        })
        .catch(() => {});
    }
  }

  _isEligibleForRolloutPoll(agent, now) {
    if (agent.rolloutFrozen) return false;
    if (agent.child) return true;
    return agent.finishedAt !== null && now - agent.finishedAt <= EXIT_GRACE_MS;
  }

  _collectReservedSessionIds() {
    const map = new Map();
    for (const a of this.agents.values()) {
      if (!a.rolloutFrozen && a.sessionId) {
        map.set(a.sessionId, a.id);
      }
    }
    return map;
  }

  _pollRollouts() {
    if (this.agents.size === 0) return;
    const now = Date.now();
    const eligible = [...this.agents.values()].filter((a) => this._isEligibleForRolloutPoll(a, now));
    if (eligible.length === 0) return;

    const allFiles = this._listRecentRolloutFiles();
    const reservedSessionIds = this._collectReservedSessionIds();

    for (const agent of eligible) {
      if (!agent.rolloutPath && agent.sessionId) {
        this._tryBindBySessionId(agent, allFiles);
      }
    }
    for (const agent of eligible) {
      if (!agent.rolloutPath && !agent.sessionId) {
        this._tryBindHeuristic(agent, allFiles, reservedSessionIds);
      }
    }
    for (const agent of eligible) {
      if (agent.rolloutPath) {
        this._readAgentRollout(agent);
      }
    }
  }

  _tryBindBySessionId(agent, allFiles) {
    if (!agent.sessionId) return false;
    const match = allFiles.find((f) => f.includes(agent.sessionId));
    if (!match) return false;
    const existingOwner = this.rolloutOwners.get(match);
    if (existingOwner && existingOwner !== agent.id) {
      const ownerAgent = this.agents.get(existingOwner);
      if (ownerAgent && !ownerAgent.rolloutFrozen && ownerAgent.sessionId === agent.sessionId) {
        return false;
      }
      if (ownerAgent && !ownerAgent.sessionId) {
        ownerAgent.rolloutPath = null;
        ownerAgent.rolloutOffset = 0;
        ownerAgent.rolloutPartial = '';
      }
    }
    agent.rolloutPath = match;
    this.rolloutOwners.set(match, agent.id);
    return true;
  }

  _tryBindHeuristic(agent, allFiles, reservedSessionIds) {
    const candidates = allFiles.filter((f) => !agent.knownRolloutBefore.has(f) && !this.rolloutOwners.has(f));
    if (candidates.length === 0) return false;

    let best = null;
    for (const file of candidates) {
      try {
        const fileSid = extractSessionIdFromFilename(file);
        if (fileSid) {
          const ownerId = reservedSessionIds.get(fileSid);
          if (ownerId && ownerId !== agent.id) continue;
        }
        const stat = fs.statSync(file);
        if (stat.mtimeMs < agent.startedAt - 3000) continue;

        const firstLine = readFirstLineSync(file);
        if (!firstLine) continue;
        const parsed = JSON.parse(firstLine);
        if (parsed.type !== 'session_meta' || !parsed.payload) continue;

        const metaCwd = parsed.payload.cwd ? normalizePathKey(parsed.payload.cwd) : null;
        if (metaCwd && metaCwd !== agent.cwdKey) continue;

        const metaTs = parsed.timestamp ? Date.parse(parsed.timestamp) : stat.birthtimeMs || stat.mtimeMs;
        if (Number.isFinite(metaTs)) {
          if (metaTs < agent.startedAt - 2500) continue;
          if (agent.finishedAt !== null && metaTs > agent.finishedAt + 2500) continue;
        }

        const sid = parsed.payload.session_id || parsed.payload.id || fileSid;
        if (sid) {
          const ownerId = reservedSessionIds.get(sid);
          if (ownerId && ownerId !== agent.id) continue;
        }

        const delta = Number.isFinite(metaTs) ? Math.abs(metaTs - agent.startedAt) : 999999;
        if (!best || delta < best.delta) {
          best = { file, sid, delta };
        }
      } catch {}
    }

    if (best) {
      agent.rolloutPath = best.file;
      if (best.sid) {
        agent.sessionId = best.sid;
        reservedSessionIds.set(best.sid, agent.id);
      }
      this.rolloutOwners.set(best.file, agent.id);
      this.emit('state', this.getSummary(agent));
      return true;
    }
    return false;
  }

  _readAgentRollout(agent) {
    if (agent.rolloutFrozen || !agent.rolloutPath || !fs.existsSync(agent.rolloutPath)) return;
    let changed = false;
    try {
      const stat = fs.statSync(agent.rolloutPath);
      if (stat.size <= agent.rolloutOffset) return;
      const toRead = stat.size - agent.rolloutOffset;
      const buf = Buffer.allocUnsafe(toRead);
      let read = 0;
      const fd = fs.openSync(agent.rolloutPath, 'r');
      try {
        read = fs.readSync(fd, buf, 0, toRead, agent.rolloutOffset);
      } finally {
        fs.closeSync(fd);
      }
      if (read <= 0) return;
      agent.rolloutOffset += read;

      const text = agent.rolloutPartial + agent.rolloutDecoder.write(buf.subarray(0, read));
      const lines = text.split('\n');
      agent.rolloutPartial = lines.pop() ?? '';

      for (const line of lines) {
        if (!line.trim()) continue;
        let ev;
        try {
          ev = JSON.parse(line);
        } catch {
          continue;
        }
        const parsedTs = ev.timestamp ? Date.parse(ev.timestamp) : NaN;
        const tsMs = Number.isFinite(parsedTs) ? parsedTs : Date.now();

        if (ev.type === 'turn_context' && ev.payload) {
          if (ev.payload.model) agent.model = ev.payload.model;
          if (ev.payload.effort) agent.reasoningEffort = ev.payload.effort;
          changed = true;
        } else if (ev.type === 'event_msg' && ev.payload) {
          const p = ev.payload;
          if (p.type === 'task_started') {
            if (agent.child) {
              agent.status = 'running';
              agent.phase = 'thinking';
            }
            agent.turnStartedAtMs = tsMs;
            agent.firstTokenAtMs = null;
            agent.turnBaseOutputTokens = agent.tokens.output;
            agent.lastActivityAt = Date.now();
            this._pushTimeline(agent, 'thinking', '开始思考', `轮次 #${agent.turnCount + 1}`);
            changed = true;
          } else if (p.type === 'token_count') {
            agent.lastActivityAt = Date.now();
            if (agent.provider === 'official' && isMeaningfulRateLimits(p.rate_limits)) {
              this._ingestRateLimits(p.rate_limits, tsMs, { emit: true, allowTrigger: true });
              if (
                (p.rate_limits.rate_limit_reached_type || p.rate_limits.spend_control_reached) &&
                !agent.failoverTriggered
              ) {
                this._triggerAutoFailoverToSsll(
                  agent,
                  `官方遥测报告额度耗尽 (${p.rate_limits.rate_limit_reached_type || 'spend_control'})`,
                  { preferSecondary: /secondary|week/i.test(String(p.rate_limits.rate_limit_reached_type || '')) }
                );
              }
            }
            if (p.info?.total_token_usage) {
              const u = p.info.total_token_usage;
              agent.tokens = {
                input: Number(u.input_tokens) || 0,
                cachedInput: Number(u.cached_input_tokens) || 0,
                output: Number(u.output_tokens) || 0,
                reasoningOutput: Number(u.reasoning_output_tokens) || 0,
                total: Number(u.total_tokens) || 0,
              };
              if (!agent.firstTokenAtMs && agent.tokens.output > agent.turnBaseOutputTokens) {
                agent.firstTokenAtMs = tsMs;
              }
              agent.lastTokenAtMs = tsMs;
              const turnOut = agent.tokens.output - agent.turnBaseOutputTokens;
              const startRef = agent.turnStartedAtMs || agent.startedAt;
              const elapsedSec = Math.max(0.2, (tsMs - startRef) / 1000);
              if (turnOut > 0) {
                agent.tokPerSec = Number((turnOut / elapsedSec).toFixed(1));
              }
              if (
                agent.child &&
                agent.maxOutputTokens > 0 &&
                agent.tokens.output >= agent.maxOutputTokens &&
                !agent.budgetExceeded
              ) {
                agent.budgetExceeded = true;
                agent.status = 'error';
                agent.phase = 'budget_exceeded';
                this._pushTimeline(agent, 'budget', '触发输出预算熔断', `${agent.tokens.output} >= ${agent.maxOutputTokens} tok`);
                killChildProcessTree(agent.child);
              }
              const nowEmit = Date.now();
              if (nowEmit - (this._lastPoolEmitAt || 0) >= 3000) {
                this._lastPoolEmitAt = nowEmit;
                this.emit('pool', this.getPoolStatus());
              }
              changed = true;
            }
          } else if (p.type === 'error' && agent.provider === 'official') {
            const errMsg = String(p.message || p.error || '');
            this._pushTimeline(agent, 'error', '官方通道错误', errMsg);
            const hit = this._matchStrictQuotaError(errMsg);
            if (hit && !agent.failoverTriggered) {
              this._triggerAutoFailoverToSsll(agent, `官方结构化错误 (${hit})`);
            }
            changed = true;
          } else if (p.type === 'error' && agent.provider === 'deepseek') {
            const errMsg = String(p.message || p.error || '');
            this._pushTimeline(agent, 'error', 'DeepSeek 错误', errMsg);
            const hit = this._matchDeepSeekRetryableError(errMsg);
            if (hit && !agent.failoverTriggered) {
              this._triggerAutoFailoverFromDeepSeek(agent, `DeepSeek 结构化错误 (${hit})，自动升级 GPT 接力`);
            }
            changed = true;
          } else if (p.type === 'error' && agent.provider === 'ssll') {
            const errMsg = String(p.message || p.error || '');
            this._pushTimeline(agent, 'error', 'SSLL-GPT 错误', errMsg);
            changed = true;
          } else if (p.type === 'agent_reasoning' && p.text) {
            const rt = String(p.text || '').trim();
            if (rt) {
              if (!Array.isArray(agent._turnThinkingParts)) agent._turnThinkingParts = [];
              if (!agent._turnThinkingParts.includes(rt)) agent._turnThinkingParts.push(rt);
              agent.lastThinking = this._redact(agent._turnThinkingParts.join('\n\n')).slice(0, 4000);
              changed = true;
            }
          } else if (p.type === 'task_complete') {
            agent.turnCount += 1;
            const turnIdx = agent._currentTurnIndex || agent.turnCount || 1;
            if (p.last_agent_message) {
              const cleanReply = this._redact(p.last_agent_message);
              agent.lastMessage = cleanReply;
              agent._turnLastMessage = cleanReply;
              this._pushMessage(agent, {
                role: 'assistant',
                text: cleanReply,
                turnIndex: turnIdx,
                provider: agent.provider,
                model: agent.model,
                at: new Date(tsMs).toISOString(),
              });
            }
            this._pushTimeline(agent, 'done', `轮次 #${agent.turnCount} 完成`, agent.lastMessage.slice(0, 90));
            this._scheduleSaveHistory();
            changed = true;
          }
        } else if (ev.type === 'response_item' && ev.payload) {
          if (ev.payload.type === 'function_call' || ev.payload.type === 'custom_tool_call') {
            agent.lastActivityAt = Date.now();
            const toolName = ev.payload.name || 'exec';
            let argBrief = '';
            try {
              const rawArgs = ev.payload.arguments || ev.payload.input || '';
              if (typeof rawArgs === 'string' && rawArgs.trim().startsWith('{')) {
                const parsedArgs = JSON.parse(rawArgs);
                argBrief = parsedArgs.cmd || parsedArgs.command || parsedArgs.path || parsedArgs.file_path || rawArgs;
              } else {
                argBrief = String(rawArgs);
              }
            } catch {}
            this._pushTimeline(agent, 'tool', `工具:${toolName}`, argBrief);
            if (agent.child) {
              agent.phase = `tool:${toolName}`;
              changed = true;
            }
          } else if (ev.payload.type === 'reasoning') {
            agent.lastActivityAt = Date.now();
            const sumArr = Array.isArray(ev.payload.summary) ? ev.payload.summary : [];
            for (const item of sumArr) {
              const stxt = String((item && (item.text || item.summary_text)) || (typeof item === 'string' ? item : '')).trim();
              if (stxt) {
                if (!Array.isArray(agent._turnThinkingParts)) agent._turnThinkingParts = [];
                if (!agent._turnThinkingParts.includes(stxt)) agent._turnThinkingParts.push(stxt);
                agent.lastThinking = this._redact(agent._turnThinkingParts.join('\n\n')).slice(0, 4000);
              }
            }
            this._pushTimeline(agent, 'thinking', '深度推理');
            if (agent.child && agent.status === 'running') {
              agent.phase = 'thinking';
              changed = true;
            }
          }
        }
      }
    } catch {}
    if (changed) {
      this.emit('state', this.getSummary(agent));
    }
  }

  _notifyWaiters(agent, reason) {
    for (const waiter of [...agent.waiters]) {
      try { waiter(reason); } catch {}
    }
  }

  stopAgent(agentId, { remove = false } = {}) {
    const agent = this.agents.get(agentId);
    if (!agent) {
      const err = new Error(`未找到子代理: ${agentId}`);
      err.code = 'AGENT_NOT_FOUND';
      err.status = 404;
      throw err;
    }
    agent.stoppedByUser = true;
    agent.pendingSteers = [];
    agent.stallWarning = false;
    agent.stallSeconds = 0;

    if (agent.child) {
      const childRef = agent.child;
      killChildProcessTree(childRef);
      agent.status = 'stopped';
      agent.phase = 'stopped';
      agent.finishedAt = Date.now();
      this._pushTimeline(agent, 'stopped', '已手动停止');
    } else if (agent.status === 'running') {
      agent.status = 'stopped';
      agent.phase = 'stopped';
      agent.finishedAt = Date.now();
    }

    if (remove) {
      agent._removed = true;
      agent.child = null;
      agent.rolloutFrozen = true;
      if (agent.rolloutPath && this.rolloutOwners.get(agent.rolloutPath) === agent.id) {
        this.rolloutOwners.delete(agent.rolloutPath);
      }
      if (agent.lastMsgFile && fs.existsSync(agent.lastMsgFile)) {
        try { fs.unlinkSync(agent.lastMsgFile); } catch {}
      }
      this._notifyWaiters(agent, 'removed');
      const snap = this.getSummary(agent);
      this.agents.delete(agentId);
      this.emit('removed', { agentId });
      this.emit('pool', this.getPoolStatus());
      this._scheduleSaveHistory();
      return snap;
    }

    const summary = this.getSummary(agent);
    this.emit('state', summary);
    this.emit('pool', this.getPoolStatus());
    this._scheduleSaveHistory();
    return summary;
  }

  clearFinishedAgents() {
    const removed = [];
    for (const [id, agent] of [...this.agents.entries()]) {
      if (agent.child && agent.status === 'running') continue;
      agent.rolloutFrozen = true;
      if (agent.rolloutPath && this.rolloutOwners.get(agent.rolloutPath) === agent.id) {
        this.rolloutOwners.delete(agent.rolloutPath);
      }
      if (agent.lastMsgFile && fs.existsSync(agent.lastMsgFile)) {
        try { fs.unlinkSync(agent.lastMsgFile); } catch {}
      }
      this._notifyWaiters(agent, 'removed');
      this.agents.delete(id);
      removed.push(id);
      this.emit('removed', { agentId: id });
    }
    if (removed.length > 0) {
      this.emit('pool', this.getPoolStatus());
      this._scheduleSaveHistory();
    }
    return { removed: removed.length, removedIds: removed };
  }

  async waitForAgent(
    agentId,
    { timeoutMs = 120000, followFailover = true, _visited = new Set(), _maxHops = 5 } = {}
  ) {
    let currentId = agentId;
    const deadline = Date.now() + Math.max(500, timeoutMs);
    let firstFromId = null;
    let lastReason = null;

    for (let hop = 0; hop <= _maxHops; hop++) {
      if (_visited.has(currentId)) {
        throw new Error(`检测到接力环路: ${currentId}`);
      }
      _visited.add(currentId);

      const agent = this.agents.get(currentId);
      if (!agent) throw new Error(`未找到子代理: ${currentId}`);

      if (followFailover && agent.failoverToId && this.agents.has(agent.failoverToId)) {
        if (!firstFromId) firstFromId = agent.id;
        lastReason = agent.failoverReason;
        currentId = agent.failoverToId;
        continue;
      }

      const remaining = Math.max(100, deadline - Date.now());
      let stepRes;
      if (!agent.child && agent.status !== 'running') {
        stepRes = {
          timedOut: false,
          reason: agent.failoverTriggered ? 'failover' : 'exit',
          summary: this.getSummary(agent),
          lastMessage: agent.lastMessage,
        };
      } else {
        stepRes = await new Promise((resolve) => {
          let settled = false;
          const finish = (timedOut, reason) => {
            if (settled) return;
            settled = true;
            clearTimeout(timer);
            agent.waiters.delete(onEvent);
            this._readAgentRollout(agent);
            resolve({
              timedOut,
              reason,
              summary: this.getSummary(agent),
              lastMessage: agent.lastMessage,
            });
          };
          const onEvent = (reason) => {
            if (reason === 'exit' || reason === 'removed' || reason === 'failover') {
              finish(false, reason);
            }
          };
          agent.waiters.add(onEvent);
          const timer = setTimeout(() => finish(true, 'timeout'), remaining);
          timer.unref?.();
        });
      }

      if (
        followFailover &&
        stepRes.reason === 'failover' &&
        agent.failoverToId &&
        this.agents.has(agent.failoverToId) &&
        Date.now() < deadline
      ) {
        if (!firstFromId) firstFromId = agent.id;
        lastReason = agent.failoverReason;
        currentId = agent.failoverToId;
        continue;
      }

      return {
        ...stepRes,
        effectiveAgentId: stepRes.summary.id,
        ...(firstFromId
          ? {
              failedOverFrom: firstFromId,
              failoverToId: stepRes.summary.id,
              failoverReason: lastReason,
            }
          : {}),
      };
    }

    const lastAgent = this.agents.get(currentId);
    return {
      timedOut: true,
      reason: 'max_hops_exceeded',
      effectiveAgentId: currentId,
      summary: lastAgent ? this.getSummary(lastAgent) : null,
      lastMessage: lastAgent?.lastMessage || '',
    };
  }

  startCouncil({
    topic,
    cwd = process.cwd(),
    includeResearcher = true,
    architectEffort = 'xhigh',
    auditorEffort = 'high',
    addDirs = [],
  } = {}) {
    const cleanTopic = String(topic || '').trim();
    if (!cleanTopic) throw new Error('红蓝议会必须提供议题 topic');
    const absCwd = path.resolve(cwd || process.cwd());
    if (!fs.existsSync(absCwd)) throw new Error(`工作目录不存在: ${absCwd}`);

    const councilId = `council-${crypto.randomBytes(3).toString('hex')}`;
    const spawnedAgents = [];
    const members = [];

    try {
      const blue = this.spawnAgent({
        name: `蓝方·架构设计 | ${cleanTopic.slice(0, 18)}`,
        cwd: absCwd,
        addDirs,
        rolePreset: 'architect',
        permissionPreset: 'readonly',
        reasoningEffort: architectEffort || 'xhigh',
        prompt: `【红蓝对抗议会 · 蓝方架构设计】\n议题：${cleanTopic}\n\n请只读调研当前工作区（禁止修改文件），从第一性原理出发提出最优架构与落盘方案，明确模块边界、关键接口与验收标准。`,
        _councilId: councilId,
      });
      spawnedAgents.push(blue);
      members.push({ seat: 'blue_architect', agent: blue });

      const red = this.spawnAgent({
        name: `红方·毒舌审稿 | ${cleanTopic.slice(0, 18)}`,
        cwd: absCwd,
        addDirs,
        rolePreset: 'auditor',
        permissionPreset: 'readonly',
        reasoningEffort: auditorEffort || 'high',
        prompt: `【红蓝对抗议会 · 红方红队审计】\n议题：${cleanTopic}\n\n请只读审视当前工作区与议题的潜在死穴（禁止修改文件），专门寻找边界反例、竞态、安全隐患与隐性耦合风险。`,
        _councilId: councilId,
      });
      spawnedAgents.push(red);
      members.push({ seat: 'red_auditor', agent: red });

      if (includeResearcher && this._resolveDeepSeekApiKey()) {
        const scout = this.spawnAgent({
          name: `情报·现状扫描 | ${cleanTopic.slice(0, 18)}`,
          cwd: absCwd,
          addDirs,
          rolePreset: 'researcher',
          permissionPreset: 'readonly',
          prompt: `【红蓝对抗议会 · 极速情报员】\n议题：${cleanTopic}\n\n请快速扫描工作区中与该议题直接相关的文件、依赖与历史实现（禁止修改文件），提供一手代码地图与行号。`,
          _councilId: councilId,
        });
        spawnedAgents.push(scout);
        members.push({ seat: 'scout_researcher', agent: scout });
      }
    } catch (err) {
      // 原子回滚已拉起的席位
      for (const a of spawnedAgents) {
        try {
          this.stopAgent(a.id, { remove: true });
        } catch {}
      }
      throw err;
    }

    return {
      councilId,
      topic: cleanTopic,
      cwd: absCwd,
      agents: spawnedAgents,
      members,
    };
  }

  listPipelines() {
    return [...this.pipelines.values()].map((p) => ({
      id: p.id,
      name: p.name,
      preset: p.preset || null,
      cwd: p.cwd,
      status: p.status,
      currentStageIndex: p.currentStageIndex,
      createdAt: p.createdAt,
      finishedAt: p.finishedAt,
      error: p.error,
      stages: p.stages.map((s, idx) => ({
        index: idx,
        title: s.title,
        rolePreset: s.rolePreset || null,
        provider: s.provider || 'auto',
        status: s.status,
        agentId: s.agentId || null,
        effectiveAgentId: s.effectiveAgentId || s.agentId || null,
      })),
    }));
  }

  startPipeline({ name = '专家串联流水线', cwd = process.cwd(), preset = '', goal = '', taskPrompt = '', stages = [] } = {}) {
    const absCwd = path.resolve(cwd || process.cwd());
    if (!fs.existsSync(absCwd)) {
      throw new Error(`工作目录不存在: ${absCwd}`);
    }

    let resolvedStages = Array.isArray(stages) && stages.length > 0 ? stages : [];
    const task = String(goal || taskPrompt || '').trim();
    if (resolvedStages.length === 0 && preset) {
      if (!task) throw new Error(`使用流水线预设 ${preset} 时必须提供 goal`);
      if (preset === 'build_audit_fix') {
        resolvedStages = [
          {
            title: '1/3 代码实现',
            rolePreset: 'coder',
            prompt: `${task}\n\n完成实现并跑一次基础验证，最后清晰列出改动文件与结果摘要。`,
          },
          {
            title: '2/3 红队只读审计',
            rolePreset: 'auditor',
            prompt: `请对上一阶段的实现做独立红队只读审计（禁止修改任何文件）。\n原始需求：\n${task}\n\n上一阶段汇报：\n{{prev_output}}\n\n当前工作区 Diff 摘要：\n{{prev_diff}}\n\n请按「阻塞级 / 建议修 / 通过项」输出带 file:line 的审查结论。`,
          },
          {
            title: '3/3 修复与终验',
            rolePreset: 'coder',
            prompt: `请根据红队 QA 的审查结论修复全部阻塞项与高价值建议项，并重新跑测试验真。\n原始需求：\n${task}\n\n红队审计意见：\n{{prev_output}}\n\n交付最终验证证据。`,
          },
        ];
      } else if (preset === 'research_build_verify' || preset === 'research_build_test') {
        resolvedStages = [
          {
            title: '1/3 极速摸底调研',
            rolePreset: 'researcher',
            prompt: `请先对以下任务涉及的代码库文件与现状做只读摸底调研，给出精确文件路径、关键接口与潜在坑点：\n${task}`,
          },
          {
            title: '2/3 核心实现落盘',
            rolePreset: 'coder',
            prompt: `基于调研结果完成实现并自测：\n原始需求：\n${task}\n\n调研摸底报告：\n{{prev_output}}`,
          },
          {
            title: '3/3 补测与回归验真',
            rolePreset: 'worker',
            prompt: `请针对本次改动补充必要单测/回归验证并运行确认全绿：\n原始需求：\n${task}\n\n实现汇报：\n{{prev_output}}\n\n当前 Diff：\n{{prev_diff}}`,
          },
        ];
      } else {
        throw new Error(`未知流水线预设: ${preset}`);
      }
    }

    if (resolvedStages.length === 0) {
      throw new Error('流水线至少需要 1 个阶段');
    }
    if (resolvedStages.length > MAX_PIPELINE_STAGES) {
      throw new Error(`流水线最多支持 ${MAX_PIPELINE_STAGES} 个阶段`);
    }

    const pipelineId = `pipe-${crypto.randomBytes(3).toString('hex')}`;
    const pipeline = {
      id: pipelineId,
      name: String(name || (preset && PIPELINE_PRESETS[preset]?.name) || '专家串联流水线').trim(),
      preset: preset || null,
      cwd: absCwd,
      status: 'running',
      currentStageIndex: 0,
      createdAt: Date.now(),
      finishedAt: null,
      error: null,
      cancelled: false,
      stages: resolvedStages.map((s, idx) => ({
        title: s.title || `阶段 ${idx + 1}/${resolvedStages.length}`,
        prompt: String(s.prompt || ''),
        rolePreset: s.rolePreset || undefined,
        provider: s.provider || undefined,
        taskTier: s.taskTier || undefined,
        permissionPreset: s.permissionPreset || undefined,
        reasoningEffort: s.reasoningEffort || undefined,
        addDirs: Array.isArray(s.addDirs) ? s.addDirs : undefined,
        allowedFiles: Array.isArray(s.allowedFiles) ? s.allowedFiles : undefined,
        leanContext: typeof s.leanContext === 'boolean' ? s.leanContext : undefined,
        maxOutputTokens: Number(s.maxOutputTokens) > 0 ? Math.floor(Number(s.maxOutputTokens)) : undefined,
        stallWarnSec: typeof s.stallWarnSec === 'number' ? Math.max(0, Math.floor(s.stallWarnSec)) : undefined,
        timeoutSeconds: Math.max(5, Math.min(1800, Number(s.timeoutSeconds) || 480)),
        status: 'pending',
        agentId: null,
        effectiveAgentId: null,
      })),
    };

    this.pipelines.set(pipelineId, pipeline);
    const emitPipe = () => this.emit('pipeline', this.listPipelines().find((p) => p.id === pipelineId));
    emitPipe();

    (async () => {
      let prevOutput = '';
      for (let i = 0; i < pipeline.stages.length; i++) {
        if (pipeline.cancelled || this._disposed) break;
        const st = pipeline.stages[i];
        pipeline.currentStageIndex = i;
        st.status = 'running';
        emitPipe();

        let prevDiffText = '(无 Git Diff)';
        if (i > 0) {
          try {
            const diffSum = await getRepoDiffSummary(absCwd);
            if (diffSum.isRepo && diffSum.files.length > 0) {
              prevDiffText =
                `Branch: ${diffSum.branch} | Files: ${diffSum.changedFiles} (+${diffSum.insertions}/-${diffSum.deletions})\n` +
                diffSum.files
                  .slice(0, 30)
                  .map((f) => `  [${f.status}] ${f.path} (+${f.insertions}/-${f.deletions})`)
                  .join('\n');
            }
          } catch {}
        }

        const safePrevOut = (prevOutput || '(上一阶段无文本摘要)').slice(0, 4500);
        const safePrevDiff = prevDiffText.slice(0, 2000);
        // 安全单遍回调替换：避免 $& / $$ 损坏与二次模板注入
        let renderedPrompt = st.prompt.replace(/\{\{(prev_output|prev_diff)\}\}/g, (_, key) =>
          key === 'prev_output' ? safePrevOut : safePrevDiff
        );
        if (renderedPrompt.length > MAX_CLI_PROMPT_CHARS && this.baseDir) {
          const promptFile = path.join(this.baseDir, `handoff-${pipelineId}-s${i}.md`);
          try {
            fs.writeFileSync(promptFile, renderedPrompt, 'utf8');
            renderedPrompt = `完整阶段指令已保存至 ${promptFile}（请先读取该文件并按其中全部要求执行）。\n摘要：\n${renderedPrompt.slice(0, 800)}`;
          } catch {
            renderedPrompt = renderedPrompt.slice(0, MAX_CLI_PROMPT_CHARS);
          }
        }
        if (pipeline.cancelled || this._disposed) break;

        let spawned;
        try {
          spawned = this.spawnAgent({
            name: `[流水线 ${i + 1}/${pipeline.stages.length}] ${st.title}`,
            cwd: absCwd,
            rolePreset: st.rolePreset,
            provider: st.provider,
            taskTier: st.taskTier,
            permissionPreset: st.permissionPreset,
            reasoningEffort: st.reasoningEffort,
            addDirs: st.addDirs,
            allowedFiles: st.allowedFiles,
            leanContext: st.leanContext,
            maxOutputTokens: st.maxOutputTokens,
            stallWarnSec: st.stallWarnSec,
            prompt: renderedPrompt,
            _pipelineId: pipelineId,
            _pipelineStageIndex: i,
          });
          st.agentId = spawned.id;
          st.effectiveAgentId = spawned.id;
          emitPipe();
        } catch (err) {
          st.status = 'failed';
          pipeline.status = 'failed';
          pipeline.error = `阶段 ${i + 1} 启动失败: ${err.message}`;
          pipeline.finishedAt = Date.now();
          for (let j = i + 1; j < pipeline.stages.length; j++) pipeline.stages[j].status = 'skipped';
          emitPipe();
          return;
        }

        const waitRes = await this.waitForAgent(spawned.id, {
          timeoutMs: st.timeoutSeconds * 1000,
          followFailover: true,
        });
        st.effectiveAgentId = waitRes.effectiveAgentId || spawned.id;
        const ok =
          !pipeline.cancelled &&
          !waitRes.timedOut &&
          waitRes.summary &&
          waitRes.summary.status === 'done';

        if (!ok) {
          if (waitRes.timedOut && st.effectiveAgentId && this.agents.has(st.effectiveAgentId)) {
            try { this.stopAgent(st.effectiveAgentId); } catch {}
          }
          st.status = 'failed';
          const wasCancelled =
            pipeline.cancelled || waitRes.reason === 'removed' || waitRes.summary?.status === 'stopped';
          pipeline.status = wasCancelled ? 'cancelled' : 'failed';
          pipeline.error = waitRes.timedOut
            ? `阶段 ${i + 1} 超时 (${st.timeoutSeconds}s)`
            : waitRes.summary?.phase === 'budget_exceeded'
            ? `阶段 ${i + 1} 触发输出预算熔断`
            : wasCancelled
            ? `阶段 ${i + 1} 已被中止`
            : `阶段 ${i + 1} 未正常完成 (${waitRes.summary?.status || waitRes.reason})`;
          pipeline.finishedAt = Date.now();
          for (let j = i + 1; j < pipeline.stages.length; j++) pipeline.stages[j].status = 'skipped';
          emitPipe();
          return;
        }

        st.status = 'done';
        prevOutput = waitRes.lastMessage || this.getCleanOutputTail(st.effectiveAgentId, 20);
        emitPipe();
      }

      if (!pipeline.cancelled && !this._disposed) {
        pipeline.status = 'completed';
        pipeline.finishedAt = Date.now();
        emitPipe();
      }
    })().catch((err) => {
      pipeline.status = 'failed';
      pipeline.error = String(err?.message || err);
      pipeline.finishedAt = Date.now();
      emitPipe();
    });

    return this.listPipelines().find((p) => p.id === pipelineId);
  }

  async getAgentDiff(agentId, relFile = '') {
    const agent = this.agents.get(agentId);
    if (!agent) {
      const err = new Error(`未找到子代理: ${agentId}`);
      err.code = 'AGENT_NOT_FOUND';
      err.status = 404;
      throw err;
    }
    const summary = await getRepoDiffSummary(agent.cwd);
    if (summary.isRepo) {
      agent.diffSummary = {
        changedFiles: summary.changedFiles,
        insertions: summary.insertions,
        deletions: summary.deletions,
        files: (summary.files || []).slice(0, 60).map((f) => ({
          path: f.path,
          status: f.status,
          insertions: f.insertions,
          deletions: f.deletions,
        })),
      };
      this.emit('state', this.getSummary(agent));
    }

    let fileDiff = null;
    if (relFile && String(relFile).trim()) {
      fileDiff = await getFileDiff(agent.cwd, String(relFile).trim(), (s) => this._redact(s));
    }
    return { summary, fileDiff };
  }

  listSessions({ days = 14, limit = 50, cwdFilter = '', query = '' } = {}) {
    return scanCodexSessions({
      days,
      limit,
      cwdFilter,
      query,
      sessionsDir: this.sessionsDir,
      redactFn: (s) => this._redact(s),
    });
  }

  resumeSession({ sessionId, prompt = '', cwd = process.cwd(), provider = 'auto', name = '' } = {}) {
    if (!sessionId || typeof sessionId !== 'string' || !SESSION_UUID_RE.test(sessionId.trim())) {
      const err = new Error('必须提供合法的 UUID 格式 sessionId');
      err.code = 'BAD_SESSION_ID';
      err.status = 400;
      throw err;
    }
    const cleanSid = sessionId.trim();
    const absCwd = path.resolve(cwd && fs.existsSync(cwd) ? cwd : process.cwd());
    const resolvedProvider = this.resolveProvider(provider || 'auto');

    return this.spawnAgent({
      name: String(name || '').trim() || `打捞会话 ${cleanSid.slice(0, 8)}`,
      cwd: absCwd,
      prompt: String(prompt || '').trim() || '请读取当前会话上下文并汇总进展，等待下一步指令。',
      _resumeSessionId: cleanSid,
      _fixedProvider: resolvedProvider,
      permissionPreset: resolvedProvider === 'deepseek' ? 'workspace' : 'full',
    });
  }

  buildMarkdownReport({ agentIds = null } = {}) {
    const selected =
      Array.isArray(agentIds) && agentIds.length > 0
        ? agentIds.map((id) => this.agents.get(id)).filter(Boolean)
        : [...this.agents.values()];
    const pool = this.getPoolStatus();
    const lines = [
      `# AgentSoul Codex 专家台战报 (${new Date().toISOString()})`,
      '',
      `- 路由模式: \`${pool.routingMode}\` | DeepSeek 分时: **${pool.deepseekPricing.label}** | 专家总数: **${pool.totals.totalAgents}** | 累计估算花费: **¥${pool.totals.totalCostCny.toFixed(3)}** | 相对 GPT-6.3 基线累计节省: **≈¥${pool.totals.totalSavedCny.toFixed(3)}**`,
      '',
    ];
    if (selected.length === 0) {
      lines.push('_当前暂无 Codex 专家运行记录。_');
      return this._redact(lines.join('\n'));
    }
    for (const a of selected) {
      const s = this.getSummary(a);
      const diffLine = s.diffSummary
        ? ` | Diff: ${s.diffSummary.changedFiles}f (+${s.diffSummary.insertions}/-${s.diffSummary.deletions})`
        : '';
      lines.push(`## [${s.id}] ${s.name}`);
      lines.push(
        `- 池: \`${s.provider}\` (${s.model}) | 角色: ${s.rolePreset || 'custom'} | 权限: ${s.permissionPreset} | 状态: ${s.status}/${s.phase} | 耗时: ${(s.durationMs / 1000).toFixed(1)}s | 输出: ${s.tokens.output} tok (缓存命中 ${s.cacheHitPct}%) | 估算: ¥${s.costCny.toFixed(4)} / 省 ¥${s.savedCny.toFixed(4)}${diffLine}`
      );
      if (s.lastMessage) {
        lines.push('', s.lastMessage.slice(0, 1400));
      }
      lines.push('');
    }
    return this._redact(lines.join('\n'));
  }

  getCleanOutputTail(agentId, maxLines = 16) {
    const agent = this.agents.get(agentId);
    if (!agent) return '';
    const lines = String(agent._cleanTail || '')
      .split('\n')
      .map((l) => l.trimEnd())
      .filter((l) => l.trim().length > 0);
    return lines.slice(-maxLines).join('\n');
  }

  getTurnReply(agentId) {
    const agent = this.agents.get(agentId);
    return agent?.status === 'done' ? String(agent._turnLastMessage || '').trim() : '';
  }

  getAgent(agentId) {
    const agent = this.agents.get(agentId);
    if (!agent) return null;
    this._readAgentRollout(agent);
    return this.getSummary(agent);
  }

  getSummary(agent) {
    const now = agent.finishedAt || Date.now();
    const cost = estimateAgentCost({
      provider: agent.provider,
      tokens: agent.tokens,
      startedAt: agent.startedAt,
    });
    return {
      id: agent.id,
      name: agent.name,
      rolePreset: agent.rolePreset || null,
      provider: agent.provider,
      model: agent.model,
      reasoningEffort: agent.reasoningEffort,
      permissionPreset: agent.permissionPreset,
      cwd: agent.cwd,
      status: agent.status,
      phase: agent.phase,
      sessionId: agent.sessionId,
      startedAt: agent.startedAt,
      finishedAt: agent.finishedAt,
      durationMs: Math.max(0, now - agent.startedAt),
      stallWarning: Boolean(agent.stallWarning),
      stallSeconds: Number(agent.stallSeconds) || 0,
      budgetExceeded: Boolean(agent.budgetExceeded),
      tokens: {
        input: Number(agent.tokens?.input) || 0,
        cachedInput: Number(agent.tokens?.cachedInput) || 0,
        output: Number(agent.tokens?.output) || 0,
        reasoningOutput: Number(agent.tokens?.reasoningOutput) || 0,
        total: Number(agent.tokens?.total) || 0,
      },
      tokPerSec: agent.tokPerSec ?? null,
      cacheHitPct: cost.cacheHitPct,
      costCny: cost.costCny,
      savedCny: cost.savedCny,
      lastMessage: agent.lastMessage ? agent.lastMessage.slice(0, 1600) : '',
      lastThinking: agent.lastThinking ? agent.lastThinking.slice(0, 3200) : '',
      messages: this._buildSummaryMessages(agent),
      outputTail: this.getCleanOutputTail(agent.id, 16),
      timeline: Array.isArray(agent.timeline) ? agent.timeline.slice(-MAX_TIMELINE_EVENTS) : [],
      diffSummary: agent.diffSummary ? { ...agent.diffSummary } : null,
      pipelineId: agent.pipelineId || null,
      councilId: agent.councilId || null,
      failoverFromId: agent.failoverFromId || null,
      failoverToId: agent.failoverToId || null,
      failoverReason: agent.failoverReason || null,
      routedReason: agent.routedReason || null,
      turnCount: Number(agent.turnCount) || 0,
      exitCode: agent.exitCode,
    };
  }

  listAgents() {
    return [...this.agents.values()]
      .sort((a, b) => b.startedAt - a.startedAt)
      .map((a) => this.getSummary(a));
  }

  getOverview() {
    return {
      pool: this.getPoolStatus(),
      roles: ROLE_PRESETS,
      pipelines: PIPELINE_PRESETS,
      agents: this.listAgents(),
      activePipelines: this.listPipelines(),
    };
  }

  emitSnapshot() {
    const snap = this.getOverview();
    this.emit('snapshot', snap);
    return snap;
  }

  dispose() {
    if (this._disposed) return;
    this._disposed = true;
    clearInterval(this.pollTimer);
    for (const p of this.pipelines.values()) {
      p.cancelled = true;
    }
    if (this._saveHistoryTimer) {
      clearTimeout(this._saveHistoryTimer);
      this._saveHistoryTimer = null;
    }
    this._saveHistoryNow();
    for (const agent of this.agents.values()) {
      agent.rolloutFrozen = true;
      agent.pendingSteers = [];
      if (agent.child) {
        agent.stoppedByUser = true;
        killChildProcessTree(agent.child);
        agent.child = null;
      }
      if (agent.lastMsgFile && fs.existsSync(agent.lastMsgFile)) {
        try { fs.unlinkSync(agent.lastMsgFile); } catch {}
      }
      this._notifyWaiters(agent, 'removed');
    }
  }
}

export function createCodexEngine(options = {}) {
  return new CodexEngine(options);
}
