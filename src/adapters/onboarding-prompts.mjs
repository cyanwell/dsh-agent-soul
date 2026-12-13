// src/adapters/onboarding-prompts.mjs —— Wave 7 多宿主自接入提示词引擎
// ============================================================================
// 覆盖全部 7 个宿主平台：
//   主入口 (5)：codex, claude-code, antigravity, opencode, generic-mcp
//   兼容入口 (2)：dsh, zcode
//
// 安全铁律：
//   · 端点严格来自 Core 实际监听配置（仅允许本机回环地址），拒绝不可信 Host / 外部 URL 注入；
//   · 零个人姓名、零本机绝对路径、零明文令牌（所有配置示例均走凭据引用或本地受信任中继）；
//   · 建议响应头带 Cache-Control: no-store；
//   · 严格按 6 阶段可复查闭环引导，严禁假绿。

import {
  ALL_HARNESS_IDS,
  PRIMARY_HARNESS_IDS,
  LEGACY_HARNESS_IDS,
  getHarness,
  normalizeHarnessId,
} from './harnesses.mjs';

export const PROMPT_VERSION = '2026.12-w7.1';
export const BUNDLE_VERSION = '4.0.0-wave7';
export const SUPPORTED_ONBOARDING_HOSTS = Object.freeze([...ALL_HARNESS_IDS]);

const ALLOWED_LOOPBACK_HOSTS = new Set(['127.0.0.1', 'localhost', '::1', '[::1]']);
const WILDCARD_HOSTS = new Set(['0.0.0.0', '::', '[::]']);

function makeUntrustedEndpointError(reason) {
  const err = new Error('Untrusted endpoint rejected: ' + reason);
  err.code = 'UNTRUSTED_ENDPOINT';
  return err;
}

/**
 * 从 Core 实际监听配置解析受信任的本机回环端点。
 * 拒绝任何外部主机、非 http 协议、路径/查询/换行注入或非法端口。
 */
export function resolveSafeLoopbackEndpoints(opts = {}) {
  const o = opts || {};
  const cfg = o.config || {};

  // 显式拦截任何调用方误传的不可信请求头或查询参数覆盖
  if (o.requestHost !== undefined || o.queryBaseUrl !== undefined || o.untrustedUrl !== undefined) {
    throw makeUntrustedEndpointError('request Host header or arbitrary query URL overrides are forbidden');
  }

  let resolvedHost = null;
  let resolvedPort = null;

  if (o.baseUrl !== undefined && o.baseUrl !== null) {
    const raw = String(o.baseUrl).trim();
    if (/[\r\n\0\s]/.test(raw)) {
      throw makeUntrustedEndpointError('baseUrl contains control or whitespace characters');
    }
    let parsed;
    try { parsed = new URL(raw); } catch {
      throw makeUntrustedEndpointError('baseUrl is not a valid URL');
    }
    if (parsed.protocol !== 'http:') {
      throw makeUntrustedEndpointError('only loopback http:// Core endpoints are permitted');
    }
    if (parsed.username || parsed.password || parsed.search || parsed.hash) {
      throw makeUntrustedEndpointError('baseUrl must not include credentials, query, or hash');
    }
    if (parsed.pathname && parsed.pathname !== '/') {
      throw makeUntrustedEndpointError('baseUrl must not include custom path segments');
    }
    resolvedHost = parsed.hostname;
    resolvedPort = parsed.port ? Number(parsed.port) : 80;
  } else {
    const rawHost = String(o.host ?? cfg.host ?? '127.0.0.1').trim();
    if (!rawHost || /[\r\n\0\s/\\?#@]/.test(rawHost)) {
      throw makeUntrustedEndpointError('invalid listen host');
    }
    resolvedHost = WILDCARD_HOSTS.has(rawHost) ? '127.0.0.1' : rawHost;
    const rawPort = o.port ?? cfg.port ?? 7310;
    resolvedPort = Number(rawPort);
  }

  if (WILDCARD_HOSTS.has(resolvedHost)) resolvedHost = '127.0.0.1';
  const normalizedHost = resolvedHost.toLowerCase();
  if (!ALLOWED_LOOPBACK_HOSTS.has(normalizedHost)) {
    throw makeUntrustedEndpointError('non-loopback host is forbidden: ' + normalizedHost);
  }
  if (!Number.isInteger(resolvedPort) || resolvedPort < 1 || resolvedPort > 65535) {
    throw makeUntrustedEndpointError('invalid listen port');
  }

  const displayHost = normalizedHost === '::1' || normalizedHost === '[::1]'
    ? '[::1]'
    : normalizedHost;

  const mcpPathRaw = String(o.mcpPath || '/mcp').trim();
  if (!/^\/[A-Za-z0-9._/-]*$/.test(mcpPathRaw) || mcpPathRaw.includes('..')) {
    throw makeUntrustedEndpointError('invalid mcpPath');
  }

  const baseUrl = `http://${displayHost}:${resolvedPort}`;
  return {
    host: normalizedHost,
    port: resolvedPort,
    baseUrl,
    mcpUrl: `${baseUrl}${mcpPathRaw}`,
    controlUrl: `ws://${displayHost}:${resolvedPort}/control`,
    harnessesApiUrl: `${baseUrl}/api/harnesses?apiVersion=2`,
    verifyLoopUrl: `${baseUrl}/api/harnesses`,
  };
}

const HOST_PROFILES = Object.freeze({
  codex: {
    tier: 'primary',
    title: 'OpenAI Codex (Desktop & CLI) — AgentSoul Wave 7 Self-Onboarding',
    supportedProtocols: ['mcp-streamable-http', 'mcp-stdio-relay', 'control-v2'],
    detectionOrder: [
      'Inspect OS and distinguish Codex Desktop app lifecycle from Codex CLI binary in trusted install directories',
      'Locate ~/.codex/config.toml and ~/.codex/sessions as read-only hints (NEVER read or copy ~/.codex/auth.json)',
      'Query current Codex version and supported TOML MCP schema (env_http_headers vs local stdio relay)',
    ],
    configTargets: [
      { scope: 'user', path: '~/.codex/config.toml', format: 'toml', section: '[mcp_servers.agent_soul]' },
    ],
    hostSpecificNotes: {
      probe: '明确区分 Codex Desktop 与 Codex CLI 两个生命周期并分别登记 hostInstanceId；仅检查 config.toml 与 sessions 目录作为定位线索，严禁读取或引用 auth.json。',
      mcp: '按当前版本将 [mcp_servers.agent_soul] 合并进 ~/.codex/config.toml，优先通过 [mcp_servers.agent_soul.env_http_headers] 引用环境变量 AGENT_SOUL_TOKEN；若当前版本不支持 env_http_headers，则启用本地受信任 stdio 中继。',
      echo: '只读扫描经用户批准的 ~/.codex/sessions/YYYY/MM/DD/rollout-*.jsonl，按文件身份、代次与字节偏移增量读取，排除 developer/system 提示、reasoning、function_call 与工具输出，仅索引真实用户消息与最终回复。',
      taskChannel: '仅在验证 Codex 独立任务会话、工作区沙箱限制与定点取消（huanqi/break-turn 或专用 runner）全部通过后，才开启跨宿主作业接收。',
    },
    rollbackNotes: [
      'Restore ~/.codex/config.toml.agentsoul.bak only for the [mcp_servers.agent_soul] section; preserve any subsequent user edits outside that section.',
      'Stop the managed control-v2 bridge and ECHO sync worker, remove the single-instance lock, and revoke the instance key via POST /api/harnesses/codex/pair (action=revoke).',
    ],
  },
  'claude-code': {
    tier: 'primary',
    title: 'Claude Code — AgentSoul Wave 7 Self-Onboarding',
    supportedProtocols: ['mcp-streamable-http', 'mcp-stdio-relay', 'control-v2'],
    detectionOrder: [
      'Verify trusted claude CLI executable and version (do not treat Claude Desktop artifacts as Claude Code readiness)',
      'Ask user whether MCP configuration scope is user-level (~/.claude.json / claude mcp add --scope user) or project-level (.mcp.json)',
      'Locate ~/.claude/projects read-only JSONL logs as session sync source hints',
    ],
    configTargets: [
      { scope: 'project', path: '.mcp.json', format: 'json', section: 'mcpServers.agent-soul' },
      { scope: 'user', path: '~/.claude.json', format: 'json', section: 'mcpServers.agent-soul' },
    ],
    hostSpecificNotes: {
      probe: '确认可信安装路径中的 claude CLI 版本（Claude Desktop 残留不能证明 Claude Code 就绪）；与用户明确确认写入范围是用户级还是项目级（.mcp.json）。',
      mcp: '使用当前版本支持的 `claude mcp add --transport http agent-soul <mcpUrl> --header "x-soul-token: ${AGENT_SOUL_TOKEN}"` 或合并对应范围的 .mcp.json，仅保留环境变量引用或本地 stdio 中继，严禁把明文令牌写入仓库文件。',
      echo: '只读采集经授权的 ~/.claude/projects/**/*.jsonl 中来源明确的用户消息与最终助手回复，过滤 thinking、tool_use、tool_result、sidechain 噪音与系统指令。',
      taskChannel: '确保草稿阶段在只读隔离会话运行且关闭写文件/Shell/Web 工具；执行阶段严格限定已批准工作区与相对路径白名单。',
    },
    rollbackNotes: [
      'Remove only the agent-soul entry via `claude mcp remove agent-soul` or restore the backed-up .mcp.json / ~/.claude.json section without overwriting later user edits.',
      'Stop the managed bridge and ECHO worker, release the single-instance lock, and revoke the paired key via POST /api/harnesses/claude-code/pair (action=revoke).',
    ],
  },
  antigravity: {
    tier: 'primary',
    title: 'Antigravity — AgentSoul Wave 7 Self-Onboarding',
    supportedProtocols: ['mcp-streamable-http', 'mcp-stdio-relay', 'control-v2'],
    detectionOrder: [
      'Verify Antigravity app installation and active client version',
      'Inspect ~/.gemini/antigravity/mcp_config.json and conversation export/snapshot paths read-only',
      'Verify authoritative transcript_full.jsonl availability (refuse truncated compact transcripts by default)',
    ],
    configTargets: [
      { scope: 'user', path: '~/.gemini/antigravity/mcp_config.json', format: 'json', section: 'mcpServers.agent-soul' },
    ],
    hostSpecificNotes: {
      probe: '探测当前版本的 Antigravity 配置入口与只读导出路径；将现有会话投递能力与 Wave 7 隔离作业能力分开记录，互不混淆。',
      mcp: '合并 mcpServers.agent-soul 到 ~/.gemini/antigravity/mcp_config.json，通过 ${AGENT_SOUL_TOKEN} 引用凭据或使用受信任本地 stdio 中继（agent-soul-stdio）。',
      echo: '仅读取经验证的权威导出或 transcript_full.jsonl 只读快照，默认拒绝截断版 transcript.jsonl，过滤系统指令与工具轨迹后再幂等提交到同一 ECHO 数据库。',
      taskChannel: '在隔离草稿会话与定点取消经实测通过前，保持只读状态与 MCP 记忆能力，不开放写入作业。',
    },
    rollbackNotes: [
      'Restore only the mcpServers.agent-soul entry in ~/.gemini/antigravity/mcp_config.json from the pre-edit backup while keeping all other user servers intact.',
      'Stop the managed bridge and ECHO worker and revoke the instance pairing key via POST /api/harnesses/antigravity/pair (action=revoke).',
    ],
  },
  opencode: {
    tier: 'primary',
    title: 'OpenCode — AgentSoul Wave 7 Self-Onboarding',
    supportedProtocols: ['mcp-streamable-http', 'mcp-stdio-relay', 'control-v2'],
    detectionOrder: [
      'Verify trusted opencode binary and actual CLI version',
      'Inspect active config schema across ~/.config/opencode/opencode.json and workspace opencode.json',
      'Check supported read-only session export interface (pause ECHO if storage format is unrecognized; never guess DB tables)',
    ],
    configTargets: [
      { scope: 'user', path: '~/.config/opencode/opencode.json', format: 'json', section: 'mcp.agent-soul' },
      { scope: 'project', path: 'opencode.json', format: 'json', section: 'mcp.agent-soul' },
    ],
    hostSpecificNotes: {
      probe: '检测可信 opencode 版本与当前生效的配置文件 schema；确认存在官方支持的只读会话导出接口后再开启 ECHO，遇到未知本地存储格式时必须暂停 ECHO 而非猜测表结构。',
      mcp: '按当前版本 schema 将 mcp.agent-soul 合并入 opencode.json，headers 中使用 {env:AGENT_SOUL_TOKEN} 引用环境变量，无法安全引用时改用 local stdio 中继。',
      echo: '通过受支持的只读导出或经版本验证的适配器增量提取用户与最终回复帧，按 (nativeSessionId, offset, contentDigest) 幂等入库。',
      taskChannel: '草稿与执行走独立隔离会话与工作区边界校验，实测通过后再开放跨宿主执行。',
    },
    rollbackNotes: [
      'Remove only mcp.agent-soul from ~/.config/opencode/opencode.json (or project opencode.json) using the backup diff so later user edits stay intact.',
      'Stop the managed bridge and ECHO worker and revoke the instance key via POST /api/harnesses/opencode/pair (action=revoke).',
    ],
  },
  'generic-mcp': {
    tier: 'primary',
    title: 'Generic MCP Client — AgentSoul Wave 7 Self-Onboarding',
    supportedProtocols: ['mcp-streamable-http', 'mcp-stdio-relay', 'control-v2'],
    detectionOrder: [
      'Explicitly register this client instance with Core (no heuristic filesystem detection)',
      'Inspect client transport support: prefer Streamable HTTP with safe header reference, fallback to trusted local stdio-to-HTTP relay',
      'Verify whether a reverse control bridge or read-only session source is available; MCP-only clients may remain honestly in mcp_only state',
    ],
    configTargets: [
      { scope: 'client', path: '<client-mcp-config>.json', format: 'json', section: 'mcpServers.agent-soul' },
    ],
    hostSpecificNotes: {
      probe: '通用 MCP 客户端无统一安装探测，必须先由用户显式登记客户端实例；若客户端仅支持 MCP 而不支持反向桥或会话导出，应诚实停留在 mcp_only 档位，不得伪造全绿。',
      mcp: '首选 Streamable HTTP 指向 Core 实际回环 /mcp 端点，通过环境变量或受信 header helper 注入 X-Soul-Token；不支持安全头引用时使用本地受信任 stdio-to-HTTP 中继。',
      echo: '仅当客户端具备明确且经用户授权的只读会话来源时才接入 ECHO Worker，否则跳过阶段 4 并在验收清单中如实标明未验证。',
      taskChannel: '缺少受管反向控制桥、沙箱或定点取消适配器时，禁止开启写入执行，保持只读工具调用。',
    },
    rollbackNotes: [
      'Remove the agent-soul MCP entry from the client configuration file and unregister/revoke the client instance in Core.',
      'If a local stdio relay or control bridge was started, terminate it and remove its single-instance lock.',
    ],
  },
  dsh: {
    tier: 'legacy',
    title: 'DeepSeek Harness (DSH · Legacy Compatible) — AgentSoul Wave 7 Self-Onboarding',
    supportedProtocols: ['mcp-streamable-http', 'mcp-stdio-relay', 'control-v2'],
    detectionOrder: [
      'Verify DSH app installation / plugin host version and existing dsh-agent-soul-bridge state',
      'Inspect ~/.dsh/mcp-hub/servers.json read-only without disturbing existing servers',
      'Verify unified Wave 7 Ed25519 pairing, control-v2 handshake, and ECHO commit receipt',
    ],
    configTargets: [
      { scope: 'user', path: '~/.dsh/mcp-hub/servers.json', format: 'json', section: 'agent-soul / agent-soul-http' },
    ],
    hostSpecificNotes: {
      probe: '保留 DSH 现有配置与旧桥兼容性，但升级到 Wave 7 跨宿主任务时必须通过与主平台完全相同的 control-v2 Ed25519 鉴权、配对与验收门禁。',
      mcp: '在 ~/.dsh/mcp-hub/servers.json 中配置受信任本地 stdio 入口或使用 ${AGENT_SOUL_TOKEN} 环境变量引用的 Streamable HTTP 入口。',
      echo: '复用现有只读会话真源与 echo-v4-sync 管线，按 (nativeSessionId, offset, contentDigest) 幂等提交并核对同一 ECHO 库回执。',
      taskChannel: '可复用现有 huanqi/break-turn 定点取消适配，但 Wave 7 作业必须进入隔离工作区并严格执行源宿主签名审批。',
    },
    rollbackNotes: [
      'Restore ~/.dsh/mcp-hub/servers.json entry from backup without removing unrelated MCP servers.',
      'Revert the bridge to prior configuration or revoke the Wave 7 instance key via POST /api/harnesses/dsh/pair (action=revoke).',
    ],
  },
  zcode: {
    tier: 'legacy',
    title: 'ZCode (Legacy Compatible) — AgentSoul Wave 7 Self-Onboarding',
    supportedProtocols: ['mcp-streamable-http', 'mcp-stdio-relay', 'control-v2'],
    detectionOrder: [
      'Verify ZCode application or trusted CLI installation and active version',
      'Inspect ~/.zcode/mcp.json and authorized ~/.zcode/sessions or <workspace>/.zcode/sessions read-only',
      'Confirm Wave 7 pairing, control-v2 bridge, and ECHO sync eligibility',
    ],
    configTargets: [
      { scope: 'user', path: '~/.zcode/mcp.json', format: 'json', section: 'mcpServers.agent-soul' },
    ],
    hostSpecificNotes: {
      probe: '保留既有 ZCode 配置目标，采用与其他平台完全一致的四态实测证据与作业安全门禁。',
      mcp: '将 agent-soul 合并入 ~/.zcode/mcp.json，使用 ${AGENT_SOUL_TOKEN} 引用凭据或使用本地受信任 stdio 中继。',
      echo: '仅消费经验证的 ZCode 只读会话来源，过滤系统与工具噪音后按 (nativeSessionId, offset, contentDigest) 幂等提交到同一 ECHO 数据库。',
      taskChannel: '仅在隔离草稿、受控工作区执行与定点取消全部实测通过后才开放跨宿主执行。',
    },
    rollbackNotes: [
      'Restore only the agent-soul block in ~/.zcode/mcp.json from backup and preserve subsequent user edits.',
      'Stop managed workers/bridge and revoke the paired key via POST /api/harnesses/zcode/pair (action=revoke).',
    ],
  },
});

/**
 * 列出支持自接入提示词的全部宿主摘要（5 主入口 + 2 兼容入口）。
 */
export function listSupportedOnboardingHosts() {
  return SUPPORTED_ONBOARDING_HOSTS.map((id) => {
    const profile = HOST_PROFILES[id];
    const harness = getHarness(id);
    return {
      harnessId: id,
      tier: profile.tier,
      name: harness ? harness.name : id,
      title: profile.title,
      supportedProtocols: profile.supportedProtocols.slice(),
      credentialMode: 'env_or_helper_ref',
    };
  });
}

function buildPromptMarkdown({ harnessId, profile, endpoints, mcpConfig }) {
  const lines = [
    `# ${profile.title}`,
    '',
    `> Prompt Version: \`${PROMPT_VERSION}\` | Bundle: \`${BUNDLE_VERSION}\` | Tier: \`${profile.tier}\``,
    `> Target Core Endpoints (loopback-only): MCP \`${endpoints.mcpUrl}\` | Control WS \`${endpoints.controlUrl}\` | Status \`${endpoints.harnessesApiUrl}\``,
    '',
    '## Hard Security Rules (Non-Negotiable)',
    '- **Never** read, copy, print, or paste plaintext tokens, private keys, or `~/.codex/auth.json` into chat or config files.',
    '- **Always** inject `X-Soul-Token` via a verified environment variable reference (`AGENT_SOUL_TOKEN`), a trusted local header helper, or a trusted local stdio-to-HTTP relay. If none is supported, stop and report blocked.',
    '- **Never** fabricate green status: config presence, HTTP 200, or `tools/list` alone do NOT prove connectivity. Every stage requires host-initiated, verifiable evidence tied to one `(coreInstanceId, platformId, hostInstanceId, protocolVersion, connectionEpoch)` tuple.',
    '- **Always** show planned edits and ask for user confirmation before modifying any host config file, creating a pre-edit backup first.',
    '',
    '## Stage 1 · Read-Only Probe & Preserve Existing Setup',
    `1. ${profile.hostSpecificNotes.probe}`,
    '2. Probe OS, client version, and active config scope without running arbitrary shell installers or touching unrelated configs.',
    '3. Present the exact diff plan and obtain explicit user approval before writing; save a backup of the target config before merging only the AgentSoul section.',
    '',
    '## Stage 2 · Wire MCP & Verify Handshake + Read-Only `soul_health`',
    `1. ${profile.hostSpecificNotes.mcp}`,
    `2. Point MCP strictly to \`${endpoints.mcpUrl}\` (or the trusted local stdio relay targeting Core).`,
    '3. Reference snippet (credentials by env/helper ref only):',
    '```' + (mcpConfig.format || 'json'),
    mcpConfig.snippet,
    '```',
    '4. From the host client itself, execute `initialize` -> `tools/list` -> read-only `tools/call` (`soul_health` with one-time challenge nonce) and confirm the evidence is attributed to this `hostInstanceId`.',
    '',
    '## Stage 3 · Wire Reverse `/control` v2 WebSocket Bridge (No Fake Green)',
    `1. Connect to \`${endpoints.controlUrl}\` negotiating subprotocol \`agent-soul.control.v2\` (\`protocolVersion: "control-v2"\`).`,
    '2. Generate an Ed25519 keypair on the host side (stored in OS credential store or restricted-ACL key storage), pair the public key with user confirmation via `POST /api/harnesses/' + harnessId + '/pair`, and sign the `challenge -> hello_auth` tuple `[coreInstanceId, serverNonce, clientNonce, connectionEpoch, protocolVersion, hostInstanceId, keyId]`.',
    '3. Enforce single-instance lock (restricted-ACL named pipe or Unix domain socket), parent-PID + process start-time watchdog (cancel child work & release lock on parent exit), 15s application heartbeat (45s lease expiry), and jittered exponential backoff reconnect.',
    '4. Declare ONLY verified capabilities. After reconnect, inspect `' + endpoints.harnessesApiUrl + '` to verify instance registration.',
    '',
    '## Stage 4 · Wire Idempotent Read-Only ECHO Sync Worker',
    `1. ${profile.hostSpecificNotes.echo}`,
    '2. Handle log rotation, truncation, and incomplete trailing lines safely; deduplicate strictly by `(nativeSessionId, offset, contentDigest)` (never merge by text similarity).',
    '3. Submit strictly along `soul_index -> echo-v4-sync ->` unified ECHO DB (no parallel memory database, no bypass SQL writes), advancing cursor only after durable receipt.',
    '4. Filter out system/developer prompts, reasoning traces, tool I/O, progress noise, secrets, and undecidable frames. Vectorization runs on low-priority GPU-first queue with backpressure so control heartbeats never starve.',
    '',
    '## Stage 5 · Wire Dedicated Cross-Host Task Channel & Execution Guardrails',
    `1. ${profile.hostSpecificNotes.taskChannel}`,
    '2. Enforce the two-phase pipeline: isolated read-only draft (zero file writes, zero shell, zero web/arbitrary egress) -> Ed25519 origin approval bound to full `revisionHash` -> scoped execution inside an authorized workspace.',
    '3. Honor `drafts.paused` emergency stop before scheduling and before every write; never auto-replay approvals after resume.',
    '4. Wire targeted cancellation (`huanqi/break-turn` or dedicated runner bound to `runId`, isolated session ID, and `connectionEpoch`) — never cancel or disturb the user\'s active desktop chat.',
    '',
    '## Stage 6 · Isolated 9-Byte `receipt.txt` Closed-Loop Verification & Negative Tests',
    `1. Trigger verification via \`POST ${endpoints.verifyLoopUrl}/${harnessId}/verify-loop\` inside a fresh disposable empty workspace.`,
    '2. Confirm pre-check sees zero files and draft phase leaves zero files on disk.',
    '3. After explicit Ed25519 origin approval authorizing ONLY relative path `receipt.txt`, execute the scoped runner to write exactly 9 ASCII bytes: `BRIDGE_OK` (no UTF-8 BOM, no trailing newline, no symlinks, no extra artifacts).',
    '4. Verify negative cases all fail closed with zero file writes: wrong origin host, target self-sign, forged kernel stamp, modified draft/scope, expired/revoked key, approval replay, paused state, and path traversal.',
    '5. Check `' + endpoints.harnessesApiUrl + '` and confirm honest 4-state transition with full timestamped receipts.',
    '',
    '## Rollback Notes (Surgical Only)',
    ...profile.rollbackNotes.map((note, idx) => `${idx + 1}. ${note}`),
  ];
  return lines.join('\n');
}

/**
 * 为指定宿主生成 Wave 7 自接入提示词包（含结构化元数据与 6 阶段 Markdown）。
 *
 * @param {string} harnessId
 * @param {object} [opts]
 */
export function generateOnboardingPrompt(harnessId, opts = {}) {
  const normId = normalizeHarnessId(harnessId);
  if (!normId || !HOST_PROFILES[normId]) {
    const err = new Error('Unknown onboarding harness: ' + String(harnessId || ''));
    err.code = 'UNKNOWN_HARNESS';
    throw err;
  }

  const endpoints = resolveSafeLoopbackEndpoints(opts);
  const profile = HOST_PROFILES[normId];
  const harness = getHarness(normId);
  const mcpConfig = harness.generateMcpConfig({
    baseUrl: endpoints.baseUrl,
    mcpPath: opts.mcpPath || '/mcp',
    nodePath: opts.nodePath || 'node',
    entryPath: opts.entryPath || '<AgentSoulDir>/src/adapters/mcp.mjs',
  });

  const checklist = [
    { stage: 1, id: 'probe_and_backup', title: 'Read-only probe, user scope confirmation & config backup', requiredFor: 'installed_unlinked' },
    { stage: 2, id: 'mcp_challenge_verify', title: 'Host-initiated MCP initialize -> tools/list -> read-only soul_health challenge', requiredFor: 'mcp_only' },
    { stage: 3, id: 'control_v2_bridge', title: 'Reverse /control control-v2 Ed25519 handshake, single-instance lock & 15s heartbeat', requiredFor: 'full_linked' },
    { stage: 4, id: 'echo_idempotent_sync', title: 'Read-only filtered ECHO worker with (nativeSessionId, offset, contentDigest) receipt', requiredFor: 'full_linked' },
    { stage: 5, id: 'task_channel_guardrails', title: 'Isolated draft -> Ed25519 origin approval -> scoped execute, drafts.paused & targeted cancel', requiredFor: 'task_execution' },
    { stage: 6, id: 'receipt_loop_and_negatives', title: 'Isolated 9-byte BRIDGE_OK receipt.txt verification & negative test suite', requiredFor: 'task_execution' },
  ];

  const verificationSpec = {
    endpoint: `${endpoints.verifyLoopUrl}/${normId}/verify-loop`,
    receiptPath: 'receipt.txt',
    expectedContent: 'BRIDGE_OK',
    expectedBytes: 9,
    forbidBom: true,
    forbidNewline: true,
    forbidExtraArtifacts: true,
    forbidSymlinks: true,
    requiredBindings: ['approvalId', 'revisionHash', 'runId', 'workspaceIdentity', 'fileDigest'],
    negativeCases: [
      'wrong_origin_host',
      'target_self_sign',
      'forged_kernel_stamp',
      'draft_or_scope_modified',
      'expired_or_revoked_key',
      'approval_replay',
      'paused_emergency_stop',
      'path_traversal_or_symlink',
    ],
  };

  const promptMarkdown = buildPromptMarkdown({
    harnessId: normId,
    profile,
    endpoints,
    mcpConfig,
  });

  return {
    promptVersion: PROMPT_VERSION,
    bundleVersion: BUNDLE_VERSION,
    harnessId: normId,
    tier: profile.tier,
    title: profile.title,
    cacheControl: 'no-store',
    supportedProtocols: profile.supportedProtocols.slice(),
    endpoints,
    detectionOrder: profile.detectionOrder.slice(),
    configTargets: profile.configTargets.map((t) => ({ ...t })),
    credentialMode: 'env_or_helper_ref',
    checklist,
    verificationSpec,
    rollbackNotes: profile.rollbackNotes.slice(),
    promptMarkdown,
  };
}

export default {
  PROMPT_VERSION,
  BUNDLE_VERSION,
  SUPPORTED_ONBOARDING_HOSTS,
  PRIMARY_HARNESS_IDS,
  LEGACY_HARNESS_IDS,
  resolveSafeLoopbackEndpoints,
  listSupportedOnboardingHosts,
  generateOnboardingPrompt,
};
